//! Lends the system's own mouse pointer to the app's windows over the game.
//!
//! Games hide the pointer, keep it in their window and put it back into the
//! middle on every frame. While it's lent, they only believe to do so: what
//! they ask for is written down, and done once it goes back. So the pointer
//! looks and moves as everywhere else on the desktop.
//!
//! Whether the pointer shows is up to the thread of the window, so that thread
//! takes and returns it, when a message arrives there.
use crate::block::{Inside, Original, unblocked};
use std::{
    ffi::c_void,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{
            CURSOR_SHOWING, CURSORINFO, CallNextHookEx, ClipCursor, GetClientRect, GetClipCursor,
            GetCursorInfo, GetCursorPos, GetForegroundWindow, GetSystemMetrics,
            GetWindowThreadProcessId, HC_ACTION, HCURSOR, HHOOK, IDC_ARROW, LoadCursorW, MSG,
            PostMessageW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN, SetCursor, SetCursorPos, SetWindowsHookExW, ShowCursor,
            UnhookWindowsHookEx, WH_GETMESSAGE, WM_NULL,
        },
    },
    core::{BOOL, PCSTR, s},
};

/// Told apart from everyone else's empty messages.
const MARK: usize = 0x7665_7976;
/// How often the window's thread is reminded.
const AGAIN: Duration = Duration::from_millis(40);
/// How long it may take to do it.
const PATIENCE: Duration = Duration::from_millis(600);
/// The mouse moved this far, and the pointer didn't at all.
const STUCK: u32 = 400;

/// The app should have it.
static WANTED: AtomicBool = AtomicBool::new(false);
/// The app has it.
static LENT: AtomicBool = AtomicBool::new(false);
/// The thread of the game's window.
static THREAD: AtomicU32 = AtomicU32::new(0);
/// What the game believes: how often it's shown, as `ShowCursor` counts, what
/// it looks like, and where it is.
static COUNT: AtomicI32 = AtomicI32::new(0);
static LOOK: AtomicIsize = AtomicIsize::new(0);
static PLACE: AtomicU64 = AtomicU64::new(0);
/// Where the game keeps it in.
static CLIP: Mutex<Option<Rect>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect([i32; 4]);

fn place(point: POINT) -> u64 {
    u64::from(point.x as u32) | u64::from(point.y as u32) << 32
}

fn point(place: u64) -> POINT {
    POINT {
        x: place as u32 as i32,
        y: (place >> 32) as u32 as i32,
    }
}

fn clip_to(rect: Option<Rect>) {
    *CLIP.lock().unwrap_or_else(PoisonError::into_inner) = rect;
}

/// Whether the game only believes to have it. The overlay's own calls are
/// real.
fn is_lent() -> bool {
    LENT.load(Ordering::Acquire) && !crate::block::is_own()
}

fn is_on_its_thread() -> bool {
    // SAFETY: a plain call.
    THREAD.load(Ordering::Relaxed) == unsafe { GetCurrentThreadId() }
}

static PUT: Original = Original::new();
static ASK: Original = Original::new();
static KEEP_IN: Original = Original::new();
static SHOW: Original = Original::new();
static LOOK_LIKE: Original = Original::new();

unsafe extern "system" fn put(x: i32, y: i32) -> BOOL {
    let _inside = Inside::new();
    if is_lent() {
        PLACE.store(place(POINT { x, y }), Ordering::Relaxed);
        return true.into();
    }
    // SAFETY: the hook is only enabled once its original is stored.
    unsafe {
        let original: unsafe extern "system" fn(i32, i32) -> BOOL = std::mem::transmute(PUT.get());
        original(x, y)
    }
}

unsafe extern "system" fn ask(to: *mut POINT) -> BOOL {
    let _inside = Inside::new();
    if is_lent() && !to.is_null() {
        // SAFETY: the game's own pointer to fill in.
        unsafe { *to = point(PLACE.load(Ordering::Relaxed)) };
        return true.into();
    }
    // SAFETY: as above.
    unsafe {
        let original: unsafe extern "system" fn(*mut POINT) -> BOOL =
            std::mem::transmute(ASK.get());
        original(to)
    }
}

unsafe extern "system" fn keep_in(rect: *const RECT) -> BOOL {
    let _inside = Inside::new();
    if is_lent() {
        // SAFETY: nothing, or the game's own rectangle.
        let rect = unsafe { rect.as_ref() };
        clip_to(rect.map(|r| Rect([r.left, r.top, r.right, r.bottom])));
        return true.into();
    }
    // SAFETY: as above.
    unsafe {
        let original: unsafe extern "system" fn(*const RECT) -> BOOL =
            std::mem::transmute(KEEP_IN.get());
        original(rect)
    }
}

unsafe extern "system" fn show(is_shown: BOOL) -> i32 {
    let _inside = Inside::new();
    if is_lent() && is_on_its_thread() {
        // Games call it until the count is what they want.
        let by = if is_shown.as_bool() { 1 } else { -1 };
        return COUNT.fetch_add(by, Ordering::Relaxed) + by;
    }
    // SAFETY: as above.
    unsafe {
        let original: unsafe extern "system" fn(BOOL) -> i32 = std::mem::transmute(SHOW.get());
        original(is_shown)
    }
}

unsafe extern "system" fn look_like(cursor: HCURSOR) -> HCURSOR {
    let _inside = Inside::new();
    if is_lent() && is_on_its_thread() {
        return HCURSOR(LOOK.swap(cursor.0 as isize, Ordering::Relaxed) as _);
    }
    // SAFETY: as above.
    unsafe {
        let original: unsafe extern "system" fn(HCURSOR) -> HCURSOR =
            std::mem::transmute(LOOK_LIKE.get());
        original(cursor)
    }
}

/// What to hook in `user32.dll`, with what stands in for it.
pub fn detours() -> [(PCSTR, *mut c_void, &'static Original); 5] {
    [
        (s!("SetCursorPos"), put as *mut c_void, &PUT),
        (s!("GetCursorPos"), ask as *mut c_void, &ASK),
        (s!("ClipCursor"), keep_in as *mut c_void, &KEEP_IN),
        (s!("ShowCursor"), show as *mut c_void, &SHOW),
        (s!("SetCursor"), look_like as *mut c_void, &LOOK_LIKE),
    ]
}

/// Brings the real count there. Each step is one call.
fn count_to(wanted: i32) {
    for _ in 0..64 {
        // SAFETY: plain calls.
        let now = unsafe {
            ShowCursor(true);
            ShowCursor(false)
        };
        if now == wanted {
            return;
        }
        // SAFETY: as above.
        unsafe { ShowCursor(now < wanted) };
    }
}

/// Takes or returns it, on the thread of the window.
fn obey() {
    let is_lent = LENT.load(Ordering::Acquire);
    unblocked(|| match (is_lent, WANTED.load(Ordering::Acquire)) {
        (_, true) => take(!is_lent),
        (true, false) => give_back(),
        (false, false) => {}
    });
}

fn take(is_first: bool) {
    // SAFETY: plain calls with out-parameters.
    unsafe {
        if is_first {
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            PLACE.store(place(at), Ordering::Relaxed);
            let mut clip = RECT::default();
            let is_known = GetClipCursor(&mut clip).is_ok();
            let clip = Rect([clip.left, clip.top, clip.right, clip.bottom]);
            clip_to(Some(clip).filter(|clip| is_known && !is_everything(*clip)));
            let count = ShowCursor(true) - 1;
            ShowCursor(false);
            COUNT.store(count, Ordering::Relaxed);
        }
        count_to(0);
        let arrow = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let before = SetCursor(Some(arrow));
        if is_first {
            LOOK.store(before.0 as isize, Ordering::Relaxed);
        }
        let _ = ClipCursor(None);
    }
    LENT.store(true, Ordering::Release);
}

fn give_back() {
    LENT.store(false, Ordering::Release);
    let clip = *CLIP.lock().unwrap_or_else(PoisonError::into_inner);
    count_to(COUNT.load(Ordering::Relaxed));
    // SAFETY: plain calls; the handle is the game's own.
    unsafe {
        SetCursor(Some(HCURSOR(LOOK.load(Ordering::Relaxed) as _)));
        // Another program keeps its pointer.
        if GetWindowThreadProcessId(GetForegroundWindow(), None) != THREAD.load(Ordering::Relaxed) {
            return;
        }
        if let Some(Rect([left, top, right, bottom])) = clip {
            let _ = ClipCursor(Some(&RECT {
                left,
                top,
                right,
                bottom,
            }));
        }
        let at = point(PLACE.load(Ordering::Relaxed));
        let _ = SetCursorPos(at.x, at.y);
    }
}

/// Whether the rectangle has all screens in it.
fn is_everything(Rect([left, top, right, bottom]): Rect) -> bool {
    let [x, y, width, height] = screens();
    left <= x && top <= y && right >= x + width && bottom >= y + height
}

fn screens() -> [i32; 4] {
    [
        SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
        SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN,
    ]
    // SAFETY: a plain call.
    .map(|what| unsafe { GetSystemMetrics(what) })
}

unsafe extern "system" fn arrived(code: i32, removed: WPARAM, about: LPARAM) -> LRESULT {
    let _inside = Inside::new();
    if code == HC_ACTION as i32 {
        // SAFETY: that's what Windows passes with this code.
        let message = unsafe { &*(about.0 as *const MSG) };
        if message.message == WM_NULL && message.wParam.0 == MARK {
            obey();
        }
    }
    // SAFETY: passed on as it came.
    unsafe { CallNextHookEx(None, code, removed, about) }
}

/// The window it is lent from.
struct From {
    window: HWND,
    hook: HHOOK,
    since: Instant,
    reminded: Option<Instant>,
}

// SAFETY: handles are numbers that are the same on every thread.
unsafe impl Send for Pointer {}
// SAFETY: as above, and nothing changes through a shared reference.
unsafe impl Sync for Pointer {}

#[derive(Default)]
pub struct Pointer {
    from: Option<From>,
    /// Where it was last, and whether it ever went anywhere.
    last: Option<[i32; 2]>,
    has_moved: bool,
    /// How far the mouse moved without it.
    pushed: u32,
    /// It can't be had this time.
    has_failed: bool,
}

impl Pointer {
    /// Borrow it from this window of the game, or return it.
    pub fn borrow(&mut self, on: bool, window: HWND) {
        if !on {
            self.has_failed = false;
        }
        let on = on && !self.has_failed;
        if on && self.from.is_none() && !window.is_invalid() {
            self.start(window);
        }
        let Some(from) = &mut self.from else {
            return;
        };
        WANTED.store(on, Ordering::Release);
        let is_done = LENT.load(Ordering::Acquire) == on;
        if is_done && !on {
            return self.end();
        }
        if is_done && is_shown() {
            return;
        }
        if on && !is_done && from.since.elapsed() > PATIENCE {
            self.has_failed = true;
            return;
        }
        if from.reminded.is_none_or(|last| last.elapsed() >= AGAIN) {
            from.reminded = Some(Instant::now());
            remind(from.window);
        }
    }

    fn start(&mut self, window: HWND) {
        // SAFETY: plain calls; the procedure is in this process, and the hook
        // goes away before the module does.
        unsafe {
            let thread = GetWindowThreadProcessId(window, None);
            THREAD.store(thread, Ordering::Relaxed);
            match SetWindowsHookExW(WH_GETMESSAGE, Some(arrived), None, thread) {
                Ok(hook) => {
                    self.from = Some(From {
                        window,
                        hook,
                        since: Instant::now(),
                        reminded: None,
                    });
                }
                Err(_) => self.has_failed = true,
            }
        }
        (self.last, self.has_moved, self.pushed) = (None, false, 0);
    }

    fn end(&mut self) {
        if let Some(from) = self.from.take() {
            // SAFETY: the hook that was set above.
            let _ = unsafe { UnhookWindowsHookEx(from.hook) };
        }
    }

    /// Whether it may still be had, or is.
    pub fn is_borrowing(&self) -> bool {
        self.from.is_some() && !self.has_failed
    }

    /// Where it is in the game's picture, while the app has it. `pushed` is how
    /// far the mouse itself moved since the last time.
    pub fn place(&mut self, display: [f32; 2], pushed: u32) -> Option<[f32; 2]> {
        let from = self.from.as_ref()?;
        if self.has_failed || !LENT.load(Ordering::Acquire) {
            return None;
        }
        let mut at = POINT::default();
        let mut client = RECT::default();
        // SAFETY: plain calls with out-parameters.
        let is_known = unsafe {
            unblocked(|| GetCursorPos(&mut at)).is_ok()
                && GetClientRect(from.window, &mut client).is_ok()
        };
        if !is_known || client.right <= 0 || client.bottom <= 0 {
            return None;
        }
        let here = [at.x, at.y];
        self.has_moved |= self.last.replace(here).is_some_and(|last| last != here);
        if !self.has_moved {
            // Windows holds it still for a game that has the mouse for itself.
            self.pushed = self.pushed.saturating_add(pushed);
            if self.pushed > STUCK {
                self.has_failed = true;
                return None;
            }
        }
        // SAFETY: as above.
        if !unsafe { ScreenToClient(from.window, &mut at) }.as_bool() {
            return None;
        }
        Some([
            at.x as f32 * display[0] / client.right as f32,
            at.y as f32 * display[1] / client.bottom as f32,
        ])
    }

    /// Returns it before the module goes away.
    pub fn stop(&mut self) {
        WANTED.store(false, Ordering::Release);
        let Some(from) = &self.from else {
            return;
        };
        if is_on_its_thread() {
            obey();
        } else {
            let end = Instant::now() + Duration::from_millis(300);
            while LENT.load(Ordering::Acquire) && Instant::now() < end {
                remind(from.window);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        LENT.store(false, Ordering::Release);
        self.end();
    }
}

fn remind(window: HWND) {
    if is_on_its_thread() {
        return obey();
    }
    // SAFETY: a plain call.
    let _ = unsafe { PostMessageW(Some(window), WM_NULL, WPARAM(MARK), LPARAM(0)) };
}

/// Whether the pointer can be seen, whoever it belongs to.
fn is_shown() -> bool {
    let mut about = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a plain call with an out-parameter.
    let is_known = unsafe { GetCursorInfo(&mut about) }.is_ok();
    !is_known || (about.flags.0 & CURSOR_SHOWING.0 != 0 && !about.hCursor.0.is_null())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_left_of_the_first_screen_stays_there() {
        for (x, y) in [(0, 0), (-1920, 40), (2560, -3), (i32::MIN, i32::MAX)] {
            let back = point(place(POINT { x, y }));
            assert_eq!((back.x, back.y), (x, y));
        }
    }
}
