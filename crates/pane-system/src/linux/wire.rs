//! Talks to a Wayland compositor: messages of numbers and texts on a socket,
//! and files beside them.
use anyhow::{Context as _, Result, bail};
use std::collections::VecDeque;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

pub(super) enum Arg<'a> {
    Uint(u32),
    Int(i32),
    Text(&'a str),
    File(OwnedFd),
}

/// An event of an object.
pub(super) struct Message {
    pub object: u32,
    pub code: u16,
    body: Vec<u8>,
    at: usize,
}

impl Message {
    pub fn uint(&mut self) -> u32 {
        let bytes = self.body.get(self.at..self.at + 4);
        self.at += 4;
        bytes.map_or(0, |bytes| {
            u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        })
    }

    pub fn int(&mut self) -> i32 {
        self.uint().cast_signed()
    }

    /// A number in steps of 1/256.
    pub fn fixed(&mut self) -> f32 {
        self.int() as f32 / 256.
    }

    pub fn text(&mut self) -> String {
        let length = self.uint() as usize;
        let text = self.body.get(self.at..self.at + length.saturating_sub(1));
        self.at += length.next_multiple_of(4);
        String::from_utf8_lossy(text.unwrap_or_default()).into_owned()
    }
}

pub(super) struct Wire {
    stream: UnixStream,
    input: Vec<u8>,
    files: VecDeque<OwnedFd>,
    output: Vec<u8>,
    output_files: Vec<OwnedFd>,
    last_id: u32,
    /// Ids of objects that are gone, which have to be used again first.
    free: Vec<u32>,
}

/// More files than one message has.
const MOST_FILES: usize = 28;

/// Room for a header and that many files, aligned like the header.
type Control = [u64; 16];

impl Wire {
    pub fn connect() -> Result<Self> {
        let stream = if let Some(fd) = std::env::var_os("WAYLAND_SOCKET") {
            let fd = fd.to_str().and_then(|fd| fd.parse::<RawFd>().ok());
            let fd = fd.context("WAYLAND_SOCKET is no file descriptor")?;
            // SAFETY: whoever started the program left this open for it alone.
            unsafe { UnixStream::from_raw_fd(fd) }
        } else {
            let name = std::env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
            let folder = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
            // An absolute name stays as it is.
            let path = PathBuf::from(folder).join(name);
            UnixStream::connect(&path).with_context(|| format!("Can't reach {}", path.display()))?
        };
        Ok(Self {
            stream,
            input: Vec::new(),
            files: VecDeque::new(),
            output: Vec::new(),
            output_files: Vec::new(),
            // The display itself.
            last_id: 1,
            free: Vec::new(),
        })
    }

    pub fn fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }

    /// An id for a new object, which the next message has to create.
    pub fn new_id(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            self.last_id += 1;
            self.last_id
        })
    }

    /// The compositor forgot this object.
    pub fn forget(&mut self, id: u32) {
        self.free.push(id);
    }

    pub fn send<const N: usize>(&mut self, object: u32, code: u16, arguments: [Arg<'_>; N]) {
        let start = self.output.len();
        self.output.extend(object.to_ne_bytes());
        self.output.extend([0; 4]);
        for argument in arguments {
            match argument {
                Arg::Uint(value) => self.output.extend(value.to_ne_bytes()),
                Arg::Int(value) => self.output.extend(value.to_ne_bytes()),
                Arg::Text(text) => {
                    let length = text.len() + 1;
                    self.output.extend((length as u32).to_ne_bytes());
                    self.output.extend(text.as_bytes());
                    let end = length.next_multiple_of(4) - text.len();
                    self.output.extend(std::iter::repeat_n(0, end));
                }
                Arg::File(file) => self.output_files.push(file),
            }
        }
        let size = (self.output.len() - start) as u32;
        let header = (size << 16 | u32::from(code)).to_ne_bytes();
        self.output[start + 4..start + 8].copy_from_slice(&header);
    }

    pub fn flush(&mut self) -> Result<()> {
        while !self.output.is_empty() {
            let mut part = libc::iovec {
                iov_base: self.output.as_mut_ptr().cast(),
                iov_len: self.output.len(),
            };
            let mut control: Control = [0; 16];
            let files: Vec<RawFd> = self.output_files.iter().map(AsRawFd::as_raw_fd).collect();
            // SAFETY: all zeros is a message without anything.
            let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
            message.msg_iov = &raw mut part;
            message.msg_iovlen = 1;
            if !files.is_empty() {
                anyhow::ensure!(files.len() <= MOST_FILES, "Too many files at once");
                let size = size_of_val(&files[..]) as u32;
                message.msg_control = control.as_mut_ptr().cast();
                // SAFETY: `control` has room for the header and `MOST_FILES`, and
                // is aligned for the header.
                unsafe {
                    message.msg_controllen = libc::CMSG_SPACE(size) as _;
                    let header = libc::CMSG_FIRSTHDR(&raw const message);
                    (*header).cmsg_level = libc::SOL_SOCKET;
                    (*header).cmsg_type = libc::SCM_RIGHTS;
                    (*header).cmsg_len = libc::CMSG_LEN(size) as _;
                    let to = libc::CMSG_DATA(header).cast::<RawFd>();
                    std::ptr::copy_nonoverlapping(files.as_ptr(), to, files.len());
                }
            }
            // SAFETY: the message points to `part` and `control`, which are alive.
            let sent = unsafe { libc::sendmsg(self.fd(), &raw const message, libc::MSG_NOSIGNAL) };
            if sent < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error).context("The compositor is gone");
            }
            self.output.drain(..sent as usize);
            self.output_files.clear();
        }
        Ok(())
    }

    /// Reads what there is, or waits for something if `wait` is set.
    pub fn read(&mut self, wait: bool) -> Result<()> {
        let mut bytes = [0_u8; 4096];
        let mut control: Control = [0; 16];
        let mut part = libc::iovec {
            iov_base: bytes.as_mut_ptr().cast(),
            iov_len: bytes.len(),
        };
        // SAFETY: all zeros is a message without anything.
        let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
        message.msg_iov = &raw mut part;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = size_of_val(&control) as _;
        let flags = libc::MSG_CMSG_CLOEXEC | if wait { 0 } else { libc::MSG_DONTWAIT };
        // SAFETY: the message points to `bytes` and `control`, which are alive.
        let read = unsafe { libc::recvmsg(self.fd(), &raw mut message, flags) };
        if read < 0 {
            let error = std::io::Error::last_os_error();
            return match error.kind() {
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted => Ok(()),
                _ => Err(error).context("The compositor is gone"),
            };
        }
        if read == 0 {
            bail!("The compositor closed the connection");
        }
        self.input.extend(&bytes[..read as usize]);
        // SAFETY: the kernel filled `control` in as `message` says, and every file
        // in it is new.
        unsafe {
            let mut header = libc::CMSG_FIRSTHDR(&raw const message);
            while !header.is_null() {
                if (*header).cmsg_type == libc::SCM_RIGHTS {
                    let length = (*header).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                    let files = libc::CMSG_DATA(header).cast::<RawFd>();
                    for index in 0..length / size_of::<RawFd>() {
                        let file = files.add(index).read_unaligned();
                        self.files.push_back(OwnedFd::from_raw_fd(file));
                    }
                }
                header = libc::CMSG_NXTHDR(&raw const message, header);
            }
        }
        Ok(())
    }

    /// The file that belongs to an event.
    pub fn file(&mut self) -> Option<OwnedFd> {
        self.files.pop_front()
    }

    pub fn next(&mut self) -> Option<Message> {
        let header = self.input.get(..8)?;
        let word = |at: usize| {
            let bytes = [header[at], header[at + 1], header[at + 2], header[at + 3]];
            u32::from_ne_bytes(bytes)
        };
        let (object, second) = (word(0), word(4));
        let size = ((second >> 16) as usize).max(8);
        let body = self.input.get(8..size)?.to_vec();
        self.input.drain(..size);
        Some(Message {
            object,
            code: second as u16,
            body,
            at: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Arg, Wire};
    use std::collections::VecDeque;
    use std::io::{Read, Seek, Write};
    use std::os::unix::net::UnixStream;

    fn wire(stream: UnixStream) -> Wire {
        Wire {
            stream,
            input: Vec::new(),
            files: VecDeque::new(),
            output: Vec::new(),
            output_files: Vec::new(),
            last_id: 1,
            free: Vec::new(),
        }
    }

    #[test]
    fn messages_and_files_arrive() {
        let (a, b) = UnixStream::pair().unwrap();
        let (mut a, mut b) = (wire(a), wire(b));
        let mut file = tempfile();
        file.write_all(b"map").unwrap();
        file.rewind().unwrap();
        a.send(3, 7, [Arg::Uint(9), Arg::Text("four"), Arg::Int(-2)]);
        a.send(4, 0, [Arg::File(file.into())]);
        a.flush().unwrap();
        b.read(true).unwrap();
        let mut first = b.next().unwrap();
        assert_eq!((first.object, first.code), (3, 7));
        assert_eq!(
            (first.uint(), first.text(), first.int()),
            (9, "four".into(), -2)
        );
        assert_eq!(b.next().unwrap().object, 4);
        assert!(b.next().is_none());
        let mut text = String::new();
        let file: std::fs::File = b.file().unwrap().into();
        (&file).read_to_string(&mut text).unwrap();
        assert_eq!(text.trim_end_matches('\0'), "map");
    }

    fn tempfile() -> std::fs::File {
        super::super::wayland::memory(16).unwrap()
    }

    #[test]
    fn ids_are_used_again() {
        let mut wire = wire(UnixStream::pair().unwrap().0);
        assert_eq!((wire.new_id(), wire.new_id()), (2, 3));
        wire.forget(2);
        assert_eq!((wire.new_id(), wire.new_id()), (2, 4));
    }
}
