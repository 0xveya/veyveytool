//! Requests of X11 as their bytes, over libxcb: it finds the server, logs in
//! and matches answers with questions.
use anyhow::{Result, bail};
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::os::fd::RawFd;
use std::ptr::{NonNull, null, null_mut};

#[repr(C)]
struct Roots {
    data: *const u8,
    rest: c_int,
    index: c_int,
}

#[repr(C)]
struct Request {
    count: usize,
    extension: *mut c_void,
    code: u8,
    is_void: u8,
}

#[link(name = "xcb")]
unsafe extern "C" {
    fn xcb_connect(display: *const c_char, screen: *mut c_int) -> *mut c_void;
    fn xcb_disconnect(connection: *mut c_void);
    fn xcb_connection_has_error(connection: *mut c_void) -> c_int;
    fn xcb_get_file_descriptor(connection: *mut c_void) -> c_int;
    fn xcb_get_setup(connection: *mut c_void) -> *const c_void;
    fn xcb_setup_roots_iterator(setup: *const c_void) -> Roots;
    fn xcb_screen_next(roots: *mut Roots);
    fn xcb_generate_id(connection: *mut c_void) -> u32;
    fn xcb_flush(connection: *mut c_void) -> c_int;
    fn xcb_poll_for_event(connection: *mut c_void) -> *mut u8;
    fn xcb_send_request(
        connection: *mut c_void,
        flags: c_int,
        parts: *mut libc::iovec,
        request: *const Request,
    ) -> c_uint;
    fn xcb_wait_for_reply(
        connection: *mut c_void,
        request: c_uint,
        error: *mut *mut c_void,
    ) -> *mut u8;
}

/// The bytes of a request or of an answer.
#[derive(Clone, Debug, Default)]
pub(in super::super) struct Bytes(pub Vec<u8>);

impl Bytes {
    /// A request with this code, or one of an extension with a code of its own.
    pub fn request(code: u8, second: u8) -> Self {
        // libxcb fills in the length.
        Self(vec![code, second, 0, 0])
    }

    pub fn byte(mut self, value: u8) -> Self {
        self.0.push(value);
        self
    }

    pub fn short(mut self, value: u16) -> Self {
        self.0.extend(value.to_ne_bytes());
        self
    }

    pub fn word(mut self, value: u32) -> Self {
        self.0.extend(value.to_ne_bytes());
        self
    }

    pub fn words(self, values: &[u32]) -> Self {
        values.iter().fold(self, |this, value| this.word(*value))
    }

    /// Adds `bytes` and fills up the last word.
    pub fn text(mut self, bytes: &[u8]) -> Self {
        self.0.extend(bytes);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
        self
    }

    fn part<const N: usize>(&self, at: usize) -> [u8; N] {
        let part = self.0.get(at..at + N);
        part.map_or([0; N], |part| std::array::from_fn(|index| part[index]))
    }

    pub fn byte_at(&self, at: usize) -> u8 {
        self.part::<1>(at)[0]
    }

    pub fn short_at(&self, at: usize) -> u16 {
        u16::from_ne_bytes(self.part(at))
    }

    pub fn word_at(&self, at: usize) -> u32 {
        u32::from_ne_bytes(self.part(at))
    }

    /// A number in steps of 1/65536.
    pub fn fixed_at(&self, at: usize) -> f32 {
        self.word_at(at).cast_signed() as f32 / 65536.
    }

    /// A number with 32 bits before and after the point.
    pub fn long_fixed_at(&self, at: usize) -> f64 {
        let whole = f64::from(self.word_at(at).cast_signed());
        whole + f64::from(self.word_at(at + 4)) / (f64::from(u32::MAX) + 1.)
    }
}

/// A screen and the pixels windows on it can have.
pub(in super::super) struct Root {
    pub window: u32,
    /// Its size in pixels and in millimetres.
    pub size: [u16; 4],
    /// Of red, green and blue with 8 bits each, unless that is what windows
    /// have anyway.
    pub visual: Option<u32>,
}

pub(in super::super) struct Connection(NonNull<c_void>);

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: nobody uses the connection after this.
        unsafe { xcb_disconnect(self.0.as_ptr()) }
    }
}

impl Connection {
    pub fn open() -> Result<(Self, Root)> {
        let mut screen = 0;
        // SAFETY: without a name it takes the one in `DISPLAY`. It returns a
        // connection in any case, which may have an error.
        let connection = unsafe { xcb_connect(null(), &raw mut screen) };
        let Some(connection) = NonNull::new(connection) else {
            bail!("There is no memory for a window");
        };
        let this = Self(connection);
        // SAFETY: the connection is valid.
        if unsafe { xcb_connection_has_error(this.0.as_ptr()) } != 0 {
            bail!("There is no desktop to show a window on");
        }
        let root = this.root(screen)?;
        Ok((this, root))
    }

    fn root(&self, screen: c_int) -> Result<Root> {
        /// Where the depths of a screen begin, and the pixels of a depth.
        const HEAD: usize = 40;
        /// Red, green and blue with 8 bits each, in a word that begins with blue.
        const COLORS: [u32; 3] = [0xff_0000, 0xff00, 0xff];
        // SAFETY: the setup lives as long as the connection. It has the bytes of
        // the protocol, whose lengths are followed here.
        let bytes = unsafe {
            let mut roots = xcb_setup_roots_iterator(xcb_get_setup(self.0.as_ptr()));
            for _ in 0..screen {
                if roots.rest > 1 {
                    xcb_screen_next(&raw mut roots);
                }
            }
            if roots.rest < 1 {
                bail!("The desktop has no screen");
            }
            let data = roots.data;
            let mut length = HEAD;
            for _ in 0..*data.add(HEAD - 1) {
                let depth = data.add(length);
                length += 8 + 24 * usize::from(depth.add(2).cast::<u16>().read_unaligned());
            }
            Bytes(std::slice::from_raw_parts(data, length).to_vec())
        };
        let usual = bytes.word_at(32);
        let mut fitting = Vec::new();
        let mut at = HEAD;
        while at < bytes.0.len() {
            let (depth, count) = (bytes.byte_at(at), usize::from(bytes.short_at(at + 2)));
            for visual in (0..count).map(|index| at + 8 + 24 * index) {
                let colors = [8, 12, 16].map(|part| bytes.word_at(visual + part));
                // Whose colours are the parts of a pixel.
                let is_direct = bytes.byte_at(visual + 4) == 4;
                if depth == 24 && is_direct && colors == COLORS {
                    fitting.push(bytes.word_at(visual));
                }
            }
            at += 8 + 24 * count;
        }
        let Some(first) = fitting.first() else {
            bail!("The desktop doesn't show enough colours");
        };
        Ok(Root {
            window: bytes.word_at(0),
            size: [20, 22, 24, 26].map(|at| bytes.short_at(at)),
            visual: (!fitting.contains(&usual)).then_some(*first),
        })
    }

    pub fn fd(&self) -> RawFd {
        // SAFETY: the connection is valid.
        unsafe { xcb_get_file_descriptor(self.0.as_ptr()) }
    }

    pub fn new_id(&self) -> u32 {
        // SAFETY: the connection is valid.
        unsafe { xcb_generate_id(self.0.as_ptr()) }
    }

    pub fn flush(&self) -> Result<()> {
        // SAFETY: the connection is valid.
        let error = unsafe {
            xcb_flush(self.0.as_ptr());
            xcb_connection_has_error(self.0.as_ptr())
        };
        if error != 0 {
            bail!("The desktop closed the connection");
        }
        Ok(())
    }

    fn write(&self, mut request: Bytes, is_void: bool) -> c_uint {
        debug_assert!(request.0.len().is_multiple_of(4));
        let nothing = libc::iovec {
            iov_base: null_mut(),
            iov_len: 0,
        };
        let head = Request {
            count: 1,
            extension: null_mut(),
            code: request.0[0],
            is_void: u8::from(is_void),
        };
        let part = libc::iovec {
            iov_base: request.0.as_mut_ptr().cast(),
            iov_len: request.0.len(),
        };
        // libxcb uses the two before the first for itself.
        let mut parts = [nothing, nothing, part];
        // SAFETY: the bytes are a whole request with room for its length, and
        // `count` says that it is in one part. libxcb copies or writes it.
        unsafe {
            let first = parts.as_mut_ptr().add(2);
            xcb_send_request(self.0.as_ptr(), 0, first, &raw const head)
        }
    }

    /// Sends a request without an answer. Errors come as events, which nobody
    /// looks at.
    pub fn send(&self, request: Bytes) {
        self.write(request, true);
    }

    /// Sends a request and waits for its answer, if it wasn't refused.
    pub fn ask(&self, request: Bytes) -> Option<Bytes> {
        let request = self.write(request, false);
        let mut error = null_mut();
        // SAFETY: the request is one with an answer. That and the error belong to
        // the caller, who has to free them.
        unsafe {
            let answer = xcb_wait_for_reply(self.0.as_ptr(), request, &raw mut error);
            libc::free(error);
            let words = answer.cast::<u32>();
            let length = 32 + 4 * (!answer.is_null()).then(|| *words.add(1))? as usize;
            let bytes = std::slice::from_raw_parts(answer, length).to_vec();
            libc::free(answer.cast());
            Some(Bytes(bytes))
        }
    }

    pub fn next_event(&self) -> Option<Bytes> {
        /// The kind of events that can be longer.
        const LONG: u8 = 35;
        // SAFETY: the event belongs to the caller. It has 32 bytes and a number
        // from libxcb, and after that the rest if it is a long one.
        unsafe {
            let event = NonNull::new(xcb_poll_for_event(self.0.as_ptr()))?.as_ptr();
            let more = if *event & 0x7f == LONG {
                *event.add(4).cast::<u32>() as usize * 4
            } else {
                0
            };
            let bytes = std::slice::from_raw_parts(event, 36 + more).to_vec();
            libc::free(event.cast());
            Some(Bytes(bytes))
        }
    }

    /// The number of a name, which the server gives.
    pub fn atom(&self, name: &str) -> u32 {
        let request = Bytes::request(16, 0).short(name.len() as u16).short(0);
        let answer = self.ask(request.text(name.as_bytes()));
        answer.map_or(0, |answer| answer.word_at(8))
    }

    /// The first byte of the requests of an extension, and of its events.
    pub fn extension(&self, name: &CStr) -> Option<u8> {
        let name = name.to_bytes();
        let request = Bytes::request(98, 0).short(name.len() as u16).short(0);
        let answer = self.ask(request.text(name))?;
        (answer.byte_at(8) != 0).then(|| answer.byte_at(9))
    }
}
