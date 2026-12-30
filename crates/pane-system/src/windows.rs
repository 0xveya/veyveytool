//! Windows: a Win32 window that shows a picture from memory, the system's file
//! dialog, UI Automation for screen readers, and letters from DirectWrite.
mod access;
mod dialog;
mod sys;
mod text;

pub use text::Fonts;

use crate::{
    Asked, Description, Desktop, Event, Keystroke, Modifiers, Next, Options, PathOptions,
    WHEEL_STEP,
};
use anyhow::{Context as _, Result};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::ptr;
use std::rc::Rc;
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::{Duration, Instant};
use sys::{Handle, Point, Rect};
use veyveytool_pane_canvas::{Canvas, Rect as Area};

const CLASS: &str = "veyveytool::Pane";
const WAKE: u32 = sys::WM_APP;
/// Ticks while Windows runs a loop of its own, which it does for as long as
/// someone moves the window or has its menu open.
const TICK: usize = 1;
const EX_STYLE: u32 = sys::WS_EX_APPWINDOW;
const USUAL_DPI: f32 = 96.;

/// Gets the loop to look around, from any thread.
#[derive(Clone, Default)]
pub struct Waker(Arc<Mutex<Option<usize>>>);

impl Waker {
    pub fn wake(&self) {
        let window = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // The loop starts with looking around, so nobody is missed before.
        if let Some(window) = *window {
            // SAFETY: the window is there for as long as it is in here.
            unsafe { sys::PostMessageW(window as Handle, WAKE, 0, 0) };
        }
    }

    fn set(&self, window: Option<Handle>) {
        let window = window.map(|window| window as usize);
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = window;
    }
}

/// What the window shows, to paint it again when Windows wants that.
#[derive(Default)]
struct Shown {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

impl Shown {
    /// Takes over a part of `canvas`, which has the same size.
    fn update(&mut self, canvas: &Canvas, area: Rect) {
        let columns = area.left as usize..area.right as usize;
        for row in area.top as usize..area.bottom as usize {
            let start = row * self.width;
            let row = start + columns.start..start + columns.end;
            self.pixels[row.clone()].copy_from_slice(&canvas.pixels[row]);
        }
    }

    /// The whole pixels of an area that are inside.
    fn clamped(&self, area: Area) -> Rect {
        let inside = |at: f32, end: usize| at.clamp(0., end as f32) as i32;
        Rect {
            left: inside(area.left.floor(), self.width),
            top: inside(area.top.floor(), self.height),
            right: inside(area.right.ceil(), self.width),
            bottom: inside(area.bottom.ceil(), self.height),
        }
    }

    fn paint(&self, dc: Handle, area: Rect) {
        let (width, height) = (self.width as i32, self.height as i32);
        let (left, top) = (area.left.max(0), area.top.max(0));
        let (right, bottom) = (area.right.min(width), area.bottom.min(height));
        if left >= right || top >= bottom {
            return;
        }
        let (across, down) = (right - left, bottom - top);
        let info = sys::BitmapInfo {
            size: size_of::<sys::BitmapInfo>() as u32,
            width,
            height: -down,
            planes: 1,
            bits: 32,
            rest: [0; 6],
        };
        // Only the rows in question, so that it doesn't matter from which end
        // Windows counts them.
        let rows = &self.pixels[top as usize * self.width..bottom as usize * self.width];
        // SAFETY: `info` says how large `rows` is, and both outlive the call.
        unsafe {
            sys::StretchDIBits(
                dc,
                left,
                top,
                across,
                down,
                left,
                0,
                across,
                down,
                rows.as_ptr(),
                &info,
                0,
                sys::SRCCOPY,
            );
        }
    }
}

/// Wakes up in time for the next frame, which the usual ways to wait are up to
/// 16 ms late for.
struct Timer(Option<Handle>);

impl Timer {
    fn new() -> Self {
        const HIGH_RESOLUTION: u32 = 2;
        const ALL_ACCESS: u32 = 0x001F_0003;
        // SAFETY: neither pointer is needed. Windows before 1803 says no.
        let timer = unsafe {
            sys::CreateWaitableTimerExW(ptr::null(), ptr::null(), HIGH_RESOLUTION, ALL_ACCESS)
        };
        Self((!timer.is_null()).then_some(timer))
    }

    /// Waits for a message, but no longer than `most`.
    fn wait(&self, most: Option<Duration>) {
        let mut timer = None;
        let mut milliseconds = sys::INFINITE;
        if let Some(most) = most {
            // In 100 nanoseconds, and negative for from now on.
            let due = -(most.as_nanos() / 100)
                .clamp(1, i64::MAX as u128)
                .cast_signed() as i64;
            timer = self.0.filter(|timer| {
                // SAFETY: the timer is ours, and `due` outlives the call.
                let is_set =
                    unsafe { sys::SetWaitableTimer(*timer, &due, 0, ptr::null(), ptr::null(), 0) };
                is_set != 0
            });
            if timer.is_none() {
                milliseconds = most.as_millis().clamp(1, 60_000) as u32;
            }
        }
        wait_for_message(timer, milliseconds);
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(timer) = self.0 {
            // SAFETY: it is ours and nobody waits for it now.
            unsafe { sys::CloseHandle(timer) };
        }
    }
}

/// Waits for a message, for `handle` if there is one, or for the time to be up.
fn wait_for_message(handle: Option<Handle>, milliseconds: u32) {
    let handles = handle.as_slice();
    // SAFETY: `handles` outlives the call.
    unsafe {
        sys::MsgWaitForMultipleObjectsEx(
            handles.len() as u32,
            handles.as_ptr(),
            milliseconds,
            sys::QS_ALLINPUT,
            sys::MWMO_INPUTAVAILABLE,
        );
    }
}

/// Hands out all messages there are.
fn pump() {
    let mut message = sys::Message {
        window: ptr::null_mut(),
        message: 0,
        wparam: 0,
        lparam: 0,
        time: 0,
        at: Point::default(),
    };
    // SAFETY: `message` is there for all three to read and write.
    unsafe {
        while sys::PeekMessageW(&mut message, ptr::null_mut(), 0, 0, sys::PM_REMOVE) != 0 {
            sys::TranslateMessage(&message);
            sys::DispatchMessageW(&message);
        }
    }
}

type Step = dyn Fn() -> Next;

/// What the window's procedure works with.
struct State {
    window: Cell<Handle>,
    style: u32,
    least: Option<(f32, f32)>,
    events: RefCell<VecDeque<Event>>,
    size: Cell<(usize, usize)>,
    dpi: Cell<u32>,
    shown: RefCell<Shown>,
    arrow: Handle,
    hand: Handle,
    has_pointer: Cell<bool>,
    /// Where the mouse is in the window.
    mouse: Cell<Option<(i16, i16)>>,
    is_pressed: Cell<bool>,
    is_minimized: Cell<bool>,
    reduces_motion: Cell<bool>,
    is_bgr: Cell<bool>,
    /// How long a frame is on the display, and when it takes the next.
    interval: Cell<Duration>,
    next_frame: Cell<Instant>,
    waits_for_frame: Cell<bool>,
    access: access::Access,
    /// What [`Desktop::run`] got, while it runs.
    step: Cell<Option<&'static Step>>,
    is_stepping: Cell<bool>,
}

pub struct Native {
    dialogs: dialog::Dialogs,
    timer: Timer,
    waker: Waker,
    state: Rc<State>,
    /// For UI Automation. The rest works without, so it doesn't matter why it
    /// wouldn't start.
    _com: Option<sys::Com>,
}

impl Desktop for Native {
    fn open(options: &Options, waker: Waker) -> Result<Self> {
        const PER_MONITOR_AWARE_V2: isize = -4;
        // SAFETY: takes no pointer. It only fails if that was set before.
        unsafe { sys::SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2) };
        text::check()?;
        let com = sys::Com::start().ok();
        register_class();

        let mut style = sys::WS_CAPTION | sys::WS_SYSMENU | sys::WS_MINIMIZEBOX;
        if options.least != Some(options.size) {
            style |= sys::WS_THICKFRAME | sys::WS_MAXIMIZEBOX;
        }
        // SAFETY: takes no pointer.
        let monitor =
            unsafe { sys::MonitorFromPoint(Point::default(), sys::MONITOR_DEFAULTTOPRIMARY) };
        let dpi = monitor_dpi(monitor);
        let reduces_motion = reduces_motion();
        let state = Rc::new(State {
            window: Cell::new(ptr::null_mut()),
            style,
            least: options.least,
            events: RefCell::new([Event::ReduceMotion(reduces_motion)].into()),
            size: Cell::default(),
            dpi: Cell::new(dpi),
            shown: RefCell::default(),
            arrow: cursor(sys::IDC_ARROW),
            hand: cursor(sys::IDC_HAND),
            has_pointer: Cell::default(),
            mouse: Cell::default(),
            is_pressed: Cell::default(),
            is_minimized: Cell::default(),
            reduces_motion: Cell::new(reduces_motion),
            is_bgr: Cell::new(text::is_bgr(monitor)),
            interval: Cell::new(frame_interval(monitor)),
            next_frame: Cell::new(Instant::now()),
            waits_for_frame: Cell::default(),
            access: access::Access::new(waker.clone()),
            step: Cell::default(),
            is_stepping: Cell::default(),
        });
        let window = state.create(options, monitor_info(monitor).work)?;
        waker.set(Some(window));
        Ok(Self {
            dialogs: dialog::Dialogs::default(),
            timer: Timer::new(),
            waker,
            state,
            _com: com,
        })
    }

    fn run(&self, step: impl Fn() -> Next) {
        struct Running<'a>(&'a State);
        impl Drop for Running<'_> {
            fn drop(&mut self) {
                self.0.step.set(None);
            }
        }
        let step: &(dyn Fn() -> Next + '_) = &step;
        // SAFETY: this only makes it live longer, and `Running` takes it out of
        // the state again before `step` is gone.
        let step = unsafe { std::mem::transmute::<&(dyn Fn() -> Next + '_), &'static Step>(step) };
        self.state.step.set(Some(step));
        let _running = Running(&self.state);
        loop {
            pump();
            let Next::Wait(until) = self.state.step() else {
                return;
            };
            if self.state.events.borrow().is_empty() {
                self.wait(until);
            }
        }
    }

    fn next_event(&self) -> Option<Event> {
        let event = self.state.events.borrow_mut().pop_front();
        event.or_else(|| self.state.access.next_request().map(Event::Access))
    }

    fn is_ready(&self) -> bool {
        let state = &self.state;
        if state.is_minimized.get() {
            return false;
        }
        let is_ready = Instant::now() >= state.next_frame.get();
        state.waits_for_frame.set(!is_ready);
        is_ready
    }

    fn show(&self, canvas: &Canvas, changed: &[Area]) {
        let state = &self.state;
        let window = state.window.get();
        let is_first = state.shown.borrow().pixels.is_empty();
        let mut shown = state.shown.borrow_mut();
        let areas = if (shown.width, shown.height) == (canvas.width, canvas.height) {
            changed.iter().map(|area| shown.clamped(*area)).collect()
        } else {
            *shown = Shown {
                width: canvas.width,
                height: canvas.height,
                pixels: vec![0; canvas.pixels.len()],
            };
            vec![Rect {
                left: 0,
                top: 0,
                right: canvas.width as i32,
                bottom: canvas.height as i32,
            }]
        };
        for area in &areas {
            shown.update(canvas, *area);
        }
        drop(shown);
        if is_first {
            // Now that there is something to see. This calls the window's
            // procedure.
            // SAFETY: the window is ours.
            unsafe { sys::ShowWindow(window, sys::SW_SHOW) };
        }
        // SAFETY: the window is ours, and what `GetDC` gives goes back.
        unsafe {
            let dc = sys::GetDC(window);
            let shown = state.shown.borrow();
            for area in areas {
                shown.paint(dc, area);
            }
            sys::ReleaseDC(window, dc);
        }
        let now = Instant::now();
        let next = state.next_frame.get() + state.interval.get();
        let is_late = next <= now;
        state.next_frame.set(if is_late {
            now + state.interval.get()
        } else {
            next
        });
        // Drawing may have asked for another frame, which `step` only finds out
        // when it is called again.
        state.waits_for_frame.set(true);
    }

    fn point(&self, has_pointer: bool) {
        let state = &self.state;
        let was = state.has_pointer.replace(has_pointer);
        if was != has_pointer && state.mouse.get().is_some() {
            state.set_cursor();
        }
    }

    fn describe(&self, what: impl FnOnce() -> Description) {
        self.state.access.describe(what);
    }

    fn activate(&self) {
        // The first frame shows the window in front of the others.
        if self.state.shown.borrow().pixels.is_empty() {
            return;
        }
        let window = self.state.window.get();
        // SAFETY: the window is ours.
        unsafe {
            if sys::IsIconic(window) != 0 {
                sys::ShowWindow(window, sys::SW_RESTORE);
            }
            sys::SetForegroundWindow(window);
        }
    }

    fn size(&self) -> (usize, usize) {
        self.state.size.get()
    }

    fn scale(&self) -> f32 {
        self.state.scale()
    }

    fn is_bgr(&self) -> bool {
        self.state.is_bgr.get()
    }

    fn ask_for_paths(&self, options: &PathOptions, asked: Asked) {
        self.dialogs.ask(self.state.window.get(), options, asked);
    }
}

impl Native {
    fn wait(&self, until: Option<Instant>) {
        let state = &self.state;
        let now = Instant::now();
        let frame = state.waits_for_frame.get().then(|| state.next_frame.get());
        // What is overdue waits for the next frame, or for the window to be back.
        let cannot_draw = frame.is_some() || state.is_minimized.get();
        let until = until.filter(|until| *until > now || !cannot_draw);
        let next = until.into_iter().chain(frame).min();
        let left = next.map(|next| next.saturating_duration_since(now));
        if left != Some(Duration::ZERO) {
            self.timer.wait(left);
        }
        if frame.is_some_and(|frame| frame <= Instant::now()) {
            state.waits_for_frame.set(false);
        }
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        self.dialogs.close();
        self.waker.set(None);
        // SAFETY: the window is ours and nothing uses it after this. Its
        // procedure needs `state`, which is still there.
        unsafe { sys::DestroyWindow(self.state.window.get()) };
    }
}

impl State {
    /// Makes the window in the middle of `work`. It is shown once there is
    /// something to see.
    fn create(&self, options: &Options, work: Rect) -> Result<Handle> {
        let (width, height) = self.with_frame(options.size);
        // A window that is too high still has its title bar on the display.
        let x = (work.left + (work.width() - width) / 2).max(work.left);
        let y = (work.top + (work.height() - height) / 2).max(work.top);
        let (class, title) = (sys::wide(CLASS), sys::wide(&options.title));
        // SAFETY: both strings end with a zero and outlive the call. `Native`
        // keeps this for longer than the window, whose procedure gets it.
        let window = unsafe {
            sys::CreateWindowExW(
                EX_STYLE,
                class.as_ptr(),
                title.as_ptr(),
                self.style,
                x,
                y,
                width,
                height,
                ptr::null_mut(),
                ptr::null_mut(),
                sys::GetModuleHandleW(ptr::null()),
                ptr::from_ref(self).cast(),
            )
        };
        if window.is_null() {
            return Err(io::Error::last_os_error()).context("Can't open a window");
        }
        self.window.set(window);
        self.access.set_window(window);
        let mut client = Rect::default();
        // SAFETY: the window is ours. Without an input method the keys of a
        // window that takes no text arrive as they are.
        unsafe {
            self.dpi.set(sys::GetDpiForWindow(window));
            sys::GetClientRect(window, &mut client);
            sys::ImmAssociateContextEx(window, ptr::null_mut(), 0);
        }
        self.size
            .set((client.width() as usize, client.height() as usize));
        self.set_theme();
        Ok(window)
    }

    fn scale(&self) -> f32 {
        self.dpi.get() as f32 / USUAL_DPI
    }

    /// How large the window is around content of `size`.
    fn with_frame(&self, size: (f32, f32)) -> (i32, i32) {
        let mut area = Rect {
            left: 0,
            top: 0,
            right: (size.0 * self.scale()).round() as i32,
            bottom: (size.1 * self.scale()).round() as i32,
        };
        // SAFETY: `area` is there for it to change.
        unsafe {
            sys::AdjustWindowRectExForDpi(&mut area, self.style, 0, EX_STYLE, self.dpi.get());
        }
        (area.width(), area.height())
    }

    /// Lets the program do what there is to do, unless it is doing that and
    /// Windows calls the window's procedure from there.
    fn step(&self) -> Next {
        let Some(step) = self.step.get().filter(|_| !self.is_stepping.get()) else {
            return Next::Wait(None);
        };
        self.is_stepping.set(true);
        let next = step();
        self.is_stepping.set(false);
        next
    }

    /// Lets the program draw without waiting for the display.
    fn redraw(&self) {
        self.push(Event::Changed);
        self.next_frame.set(Instant::now());
        self.step();
    }

    fn push(&self, event: Event) {
        self.events.borrow_mut().push_back(event);
    }

    /// Returns what the window's procedure should, or `None` for what Windows
    /// does by itself.
    fn handle(&self, message: u32, wparam: usize, lparam: isize) -> Option<isize> {
        let window = self.window.get();
        match message {
            sys::WM_CLOSE => self.push(Event::Close),
            sys::WM_DESTROY => self.access.close(),
            // The next frame covers all of it.
            sys::WM_ERASEBKGND => return Some(1),
            sys::WM_PAINT => self.paint(),
            sys::WM_PRINTCLIENT => {
                let shown = self.shown.borrow();
                let all = Area::new(0., 0., shown.width as f32, shown.height as f32);
                shown.paint(wparam as Handle, shown.clamped(all));
            }
            sys::WM_SIZE => self.resized(wparam, lparam),
            sys::WM_GETMINMAXINFO => {
                let (x, y) = self.with_frame(self.least?);
                // SAFETY: the message comes with one of these to change.
                unsafe { (*(lparam as *mut sys::MinMaxInfo)).least = Point { x, y } };
            }
            sys::WM_DPICHANGED => self.rescaled(wparam, lparam),
            sys::WM_DISPLAYCHANGE => self.look_at_monitor(),
            sys::WM_SETTINGCHANGE => {
                let reduces = reduces_motion();
                if self.reduces_motion.replace(reduces) != reduces {
                    self.push(Event::ReduceMotion(reduces));
                }
                self.set_theme();
            }
            sys::WM_ENTERSIZEMOVE | sys::WM_ENTERMENULOOP => {
                // SAFETY: the window is ours, and it gets a message for this.
                unsafe { sys::SetTimer(window, TICK, 16, ptr::null()) };
            }
            sys::WM_EXITSIZEMOVE | sys::WM_EXITMENULOOP => {
                // SAFETY: the window is ours.
                unsafe { sys::KillTimer(window, TICK) };
                self.look_at_monitor();
            }
            sys::WM_TIMER if wparam == TICK => {
                self.step();
            }
            sys::WM_MOUSEMOVE => self.move_mouse(pair(lparam)),
            sys::WM_MOUSELEAVE => {
                self.mouse.set(None);
                self.push(Event::Pointer(None));
            }
            sys::WM_LBUTTONDOWN => {
                self.move_mouse(pair(lparam));
                self.is_pressed.set(true);
                self.push(Event::Press);
                // SAFETY: the window is ours. It hears of the button being let
                // go of elsewhere then.
                unsafe { sys::SetCapture(window) };
            }
            sys::WM_LBUTTONUP => {
                self.move_mouse(pair(lparam));
                if self.is_pressed.replace(false) {
                    self.push(Event::Release);
                    // SAFETY: takes no pointer.
                    unsafe { sys::ReleaseCapture() };
                }
            }
            sys::WM_CAPTURECHANGED => {
                // Something else took the mouse, so this wasn't a click.
                if self.is_pressed.replace(false) {
                    self.mouse.set(None);
                    self.push(Event::Pointer(None));
                    self.push(Event::Release);
                }
            }
            sys::WM_MOUSEWHEEL => self.scroll(wparam, lparam),
            sys::WM_KEYDOWN | sys::WM_SYSKEYDOWN => {
                self.push(Event::KeyDown(keystroke(wparam as u16)?));
                // Alt and F4 close the window, for one.
                return (message == sys::WM_KEYDOWN).then_some(0);
            }
            sys::WM_KEYUP | sys::WM_SYSKEYUP => {
                self.push(Event::KeyUp(keystroke(wparam as u16)?));
                return (message == sys::WM_KEYUP).then_some(0);
            }
            sys::WM_SETCURSOR if lparam as u16 == sys::HTCLIENT => {
                self.set_cursor();
                return Some(1);
            }
            sys::WM_SETFOCUS => self.access.came_to_front(),
            sys::WM_GETOBJECT => {
                if self.access.is_wanted_first(lparam) {
                    // It asks for what is in the window right after this.
                    self.redraw();
                }
                return self.access.root(wparam, lparam);
            }
            _ => return None,
        }
        Some(0)
    }

    fn paint(&self) {
        let window = self.window.get();
        let mut paint = sys::PaintStruct {
            dc: ptr::null_mut(),
            erases: 0,
            area: Rect::default(),
            reserved: [0; 10],
        };
        // SAFETY: the window is ours, and the two calls belong together.
        unsafe {
            let dc = sys::BeginPaint(window, &mut paint);
            self.shown.borrow().paint(dc, paint.area);
            sys::EndPaint(window, &paint);
        }
    }

    fn resized(&self, wparam: usize, lparam: isize) {
        let is_minimized = wparam == sys::SIZE_MINIMIZED;
        self.is_minimized.set(is_minimized);
        let size = (lparam as u16 as usize, (lparam >> 16) as u16 as usize);
        if !is_minimized && self.size.replace(size) != size {
            // Before this returns, or the window flashes in its new size.
            self.redraw();
        }
    }

    fn rescaled(&self, wparam: usize, lparam: isize) {
        self.dpi.set(wparam as u16 as u32);
        self.push(Event::Changed);
        // SAFETY: the message comes with where the window should be now.
        let area = unsafe { *(lparam as *const Rect) };
        // SAFETY: the window is ours. This calls its procedure.
        unsafe {
            sys::SetWindowPos(
                self.window.get(),
                ptr::null_mut(),
                area.left,
                area.top,
                area.width(),
                area.height(),
                sys::SWP_NOZORDER | sys::SWP_NOACTIVATE,
            );
        }
        self.look_at_monitor();
    }

    /// Finds out about the display that the window is on now.
    fn look_at_monitor(&self) {
        // SAFETY: the window is ours.
        let monitor =
            unsafe { sys::MonitorFromWindow(self.window.get(), sys::MONITOR_DEFAULTTONEAREST) };
        self.interval.set(frame_interval(monitor));
        let is_bgr = text::is_bgr(monitor);
        if self.is_bgr.replace(is_bgr) != is_bgr {
            self.push(Event::Changed);
        }
    }

    fn set_theme(&self) {
        const USE_IMMERSIVE_DARK_MODE: u32 = 20;
        let is_dark = sys::Bool::from(is_dark());
        // SAFETY: the window is ours, and the attribute is four bytes that
        // outlive the call.
        unsafe {
            sys::DwmSetWindowAttribute(
                self.window.get(),
                USE_IMMERSIVE_DARK_MODE,
                (&raw const is_dark).cast(),
                size_of_val(&is_dark) as u32,
            );
        }
    }

    fn set_cursor(&self) {
        let cursor = if self.has_pointer.get() {
            self.hand
        } else {
            self.arrow
        };
        // SAFETY: the system's own cursors are always there.
        unsafe { sys::SetCursor(cursor) };
    }

    fn move_mouse(&self, at: (i16, i16)) {
        let before = self.mouse.replace(Some(at));
        // Windows also says this when the window changed below the mouse.
        if before == Some(at) {
            return;
        }
        if before.is_none() {
            let mut track = sys::TrackMouse {
                size: size_of::<sys::TrackMouse>() as u32,
                flags: sys::TME_LEAVE,
                window: self.window.get(),
                hover_time: 0,
            };
            // SAFETY: `track` outlives the call, and the window is ours.
            unsafe { sys::TrackMouseEvent(&mut track) };
        }
        let scale = self.scale();
        let at = (f32::from(at.0) / scale, f32::from(at.1) / scale);
        self.push(Event::Pointer(Some(at)));
    }

    fn scroll(&self, wparam: usize, lparam: isize) {
        let (x, y) = pair(lparam);
        let mut at = Point {
            x: x.into(),
            y: y.into(),
        };
        // SAFETY: the window is ours, and `at` is there to change.
        unsafe { sys::ScreenToClient(self.window.get(), &mut at) };
        self.move_mouse((at.x as i16, at.y as i16));
        let height = self.size.get().1 as f32 / self.scale();
        let lines = sys::setting(sys::SPI_GETWHEELSCROLLLINES, 3);
        self.push(Event::Scroll(distance(
            (wparam >> 16) as i16,
            lines,
            height,
        )));
    }
}

/// How far turning the wheel by `turned` scrolls a window of that `height`.
fn distance(turned: i16, lines: u32, height: f32) -> f32 {
    /// Between two steps of a mouse wheel. Touchpads turn it by less.
    const STEP: f32 = 120.;
    const A_PAGE: u32 = u32::MAX;
    let step = match lines {
        A_PAGE => height,
        lines => lines as f32 / 3. * WHEEL_STEP,
    };
    f32::from(turned) / STEP * step
}

/// The two halves that messages have a place in.
fn pair(lparam: isize) -> (i16, i16) {
    (lparam as i16, (lparam >> 16) as i16)
}

fn keystroke(key: u16) -> Option<Keystroke> {
    let key = match key {
        sys::VK_TAB => "tab",
        sys::VK_RETURN => "enter",
        sys::VK_SPACE => "space",
        sys::VK_ESCAPE => "escape",
        // These do nothing alone, and the last is text from another program.
        sys::VK_SHIFT
        | sys::VK_CONTROL
        | sys::VK_MENU
        | sys::VK_LWIN
        | sys::VK_RWIN
        | sys::VK_CAPITAL
        | sys::VK_NUMLOCK
        | sys::VK_SCROLL
        | sys::VK_PACKET => return None,
        _ => "",
    };
    // SAFETY: takes no pointer.
    let is_held = |key: u16| unsafe { sys::GetKeyState(key.into()) } < 0;
    let others = [sys::VK_CONTROL, sys::VK_MENU, sys::VK_LWIN, sys::VK_RWIN];
    let modifiers = Modifiers {
        shift: is_held(sys::VK_SHIFT),
        other: others.into_iter().any(is_held),
    };
    Some(Keystroke { key, modifiers })
}

unsafe extern "system" fn procedure(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    // SAFETY: the first thing a window gets is `WM_NCCREATE`, whose structure
    // starts with what `State::create` passed. That outlives the window.
    let state = unsafe {
        if message == sys::WM_NCCREATE {
            let state = *(lparam as *const isize);
            sys::SetWindowLongPtrW(window, sys::GWLP_USERDATA, state);
        }
        (sys::GetWindowLongPtrW(window, sys::GWLP_USERDATA) as *const State).as_ref()
    };
    // Until the window is there, Windows does everything.
    let state = state.filter(|state| !state.window.get().is_null());
    let handled = state.and_then(|state| state.handle(message, wparam, lparam));
    handled.unwrap_or_else(|| {
        // SAFETY: passes on what Windows passed.
        unsafe { sys::DefWindowProcW(window, message, wparam, lparam) }
    })
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        /// What `veyveytool-windows-resource` gives the icon.
        const ICON: usize = 1;
        let name = sys::wide(CLASS);
        // SAFETY: `name` outlives the calls. If this fails, so does opening the
        // window, which says why.
        unsafe {
            let instance = sys::GetModuleHandleW(ptr::null());
            sys::RegisterClassW(&sys::WindowClass {
                style: 0,
                procedure,
                class_extra: 0,
                window_extra: 0,
                instance,
                icon: shared_image(instance, sys::IMAGE_ICON, ICON),
                cursor: ptr::null_mut(),
                background: ptr::null_mut(),
                menu: ptr::null(),
                name: name.as_ptr(),
            });
        }
    });
}

fn cursor(id: usize) -> Handle {
    shared_image(ptr::null_mut(), sys::IMAGE_CURSOR, id)
}

/// A picture that Windows keeps until the program ends.
fn shared_image(instance: Handle, kind: u32, id: usize) -> Handle {
    let name = ptr::without_provenance(id);
    // SAFETY: a name this small is a number rather than a pointer.
    unsafe {
        sys::LoadImageW(
            instance,
            name,
            kind,
            0,
            0,
            sys::LR_DEFAULTSIZE | sys::LR_SHARED,
        )
    }
}

fn monitor_dpi(monitor: Handle) -> u32 {
    const EFFECTIVE: u32 = 0;
    let (mut x, mut y) = (USUAL_DPI as u32, 0);
    // SAFETY: both numbers are there to be written to. They stay as they are if
    // it fails.
    unsafe { sys::GetDpiForMonitor(monitor, EFFECTIVE, &mut x, &mut y) };
    x
}

fn monitor_info(monitor: Handle) -> sys::MonitorInfo {
    let mut info = sys::MonitorInfo {
        size: size_of::<sys::MonitorInfo>() as u32,
        monitor: Rect::default(),
        work: Rect::default(),
        flags: 0,
        device: [0; 32],
    };
    // SAFETY: `info` says how large it is. It stays empty if this fails.
    unsafe { sys::GetMonitorInfoW(monitor, &mut info) };
    info
}

fn frame_interval(monitor: Handle) -> Duration {
    let info = monitor_info(monitor);
    let mut mode = sys::DisplayMode {
        device: [0; 32],
        versions: [0; 2],
        size: size_of::<sys::DisplayMode>() as u16,
        extra: 0,
        before: [0; 112],
        frequency: 0,
        after: [0; 8],
    };
    // SAFETY: the name ends with a zero, and `mode` says how large it is.
    unsafe {
        sys::EnumDisplaySettingsW(info.device.as_ptr(), sys::ENUM_CURRENT_SETTINGS, &mut mode);
    }
    let frequency = if mode.frequency > 1 {
        mode.frequency
    } else {
        60
    };
    Duration::from_secs(1) / frequency
}

fn reduces_motion() -> bool {
    sys::setting(sys::SPI_GETCLIENTAREAANIMATION, 1) == 0
}

/// Whether programs should be dark.
fn is_dark() -> bool {
    const CURRENT_USER: isize = 0x8000_0001_u32.cast_signed() as isize;
    const IS_NUMBER: u32 = 0x10;
    let path = sys::wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = sys::wide("AppsUseLightTheme");
    let mut is_light = 1_u32;
    let mut size = size_of_val(&is_light) as u32;
    // SAFETY: both strings end with a zero and outlive the call, and `size` is
    // that of `is_light`, which stays as it is without the value.
    unsafe {
        sys::RegGetValueW(
            CURRENT_USER,
            path.as_ptr(),
            name.as_ptr(),
            IS_NUMBER,
            ptr::null_mut(),
            (&raw mut is_light).cast(),
            &mut size,
        );
    }
    is_light == 0
}

#[cfg(test)]
mod tests;
