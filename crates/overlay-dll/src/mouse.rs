//! Mouse movement while the camera has the mouse.
//!
//! Games that read the mouse through DirectInput get no raw input at their
//! window, and they put the cursor back into the middle on every frame, so
//! its position says nothing. A low-level hook sees each movement before that.
//! It's only there while the camera has the mouse, on a thread of its own that
//! does nothing else: every mouse event of the desktop waits for it.
use std::{
    sync::{
        atomic::{AtomicI32, Ordering},
        mpsc,
    },
    thread::JoinHandle,
};
use windows::Win32::{
    Foundation::{HINSTANCE, LPARAM, LRESULT, POINT, WPARAM},
    System::Threading::{
        GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    },
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
        WindowsAndMessaging::{
            CallNextHookEx, GetCursorPos, GetMessageW, HC_ACTION, LLMHF_INJECTED, MSG,
            MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
            UnhookWindowsHookEx, WH_MOUSE_LL, WM_MOUSEMOVE, WM_QUIT,
        },
    },
};

static DX: AtomicI32 = AtomicI32::new(0);
static DY: AtomicI32 = AtomicI32::new(0);

unsafe extern "system" fn moved(code: i32, message: WPARAM, about: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && message.0 as u32 == WM_MOUSEMOVE {
        // SAFETY: that's what Windows passes with this code.
        let event = unsafe { &*(about.0 as *const MSLLHOOKSTRUCT) };
        let mut cursor = POINT::default();
        // The cursor is still where it was, wherever the game has put it.
        // SAFETY: a plain call with an out-parameter.
        let is_known = unsafe { GetCursorPos(&mut cursor) }.is_ok();
        if is_known && event.flags & LLMHF_INJECTED == 0 {
            DX.fetch_add(event.pt.x - cursor.x, Ordering::Relaxed);
            DY.fetch_add(event.pt.y - cursor.y, Ordering::Relaxed);
        }
    }
    // SAFETY: passed on as it came.
    unsafe { CallNextHookEx(None, code, message, about) }
}

/// Runs the hook until the thread is told to quit.
fn watch(module: HINSTANCE, started: &mpsc::Sender<Option<u32>>) {
    let mut message = MSG::default();
    // SAFETY: plain calls; the hook is removed on the thread that set it,
    // before the module can go away.
    unsafe {
        // Both positions in pixels, whatever the game says about scaling.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        // Makes the queue that the request to quit arrives in.
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let Ok(hook) = SetWindowsHookExW(WH_MOUSE_LL, Some(moved), Some(module), 0) else {
            let _ = started.send(None);
            return;
        };
        let _ = started.send(Some(GetCurrentThreadId()));
        // 0 is WM_QUIT, -1 an error.
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
        let _ = UnhookWindowsHookEx(hook);
    }
}

#[derive(Default)]
pub struct Mouse {
    thread: Option<(u32, JoinHandle<()>)>,
    /// It didn't work, so it isn't tried on every frame.
    has_failed: bool,
}

impl Mouse {
    /// Follow the mouse, or let go of it.
    pub fn follow(&mut self, module: HINSTANCE, on: bool) {
        if !on {
            self.has_failed = false;
            self.stop();
        } else if self.thread.is_none() && !self.has_failed {
            let module = module.0 as usize;
            let (started, start) = mpsc::channel();
            let thread = std::thread::Builder::new()
                .name("veyveytool-mouse".into())
                .spawn(move || watch(HINSTANCE(module as _), &started));
            match (thread, start.recv().ok().flatten()) {
                (Ok(thread), Some(id)) => self.thread = Some((id, thread)),
                _ => self.has_failed = true,
            }
            self.take();
        }
    }

    pub fn is_following(&self) -> bool {
        self.thread.is_some()
    }

    /// The movement since the last call.
    pub fn take(&self) -> [i32; 2] {
        [&DX, &DY].map(|way| way.swap(0, Ordering::Relaxed))
    }

    fn stop(&mut self) {
        if let Some((id, thread)) = self.thread.take() {
            // SAFETY: the thread has a queue and runs until this arrives.
            let is_told = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) };
            if is_told.is_ok() {
                let _ = thread.join();
            }
        }
    }
}

impl Drop for Mouse {
    fn drop(&mut self) {
        self.stop();
    }
}
