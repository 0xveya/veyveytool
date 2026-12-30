//! Linux: a window on Wayland or X11, and D-Bus for everything else.
mod access;
mod cursor;
mod dbus;
mod desktop;
mod keymap;
mod text;
mod wayland;
mod wire;
mod x11;

use crate::{Asked, Description, Desktop, Event, Keystroke, Modifiers, Next, Options, PathOptions};
use anyhow::Result;
use desktop::Services;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::sync::Arc;
use std::time::{Duration, Instant};
use veyveytool_pane_canvas::{Canvas, Rect};

pub use text::Fonts;

type Events = VecDeque<Event>;

/// Gets the loop to look around, from any thread.
#[derive(Clone)]
pub struct Waker(Option<Arc<File>>);

impl Default for Waker {
    fn default() -> Self {
        // SAFETY: eventfd takes no pointers.
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        // SAFETY: the descriptor is new and nobody else has it.
        Self((fd >= 0).then(|| Arc::new(unsafe { File::from_raw_fd(fd) })))
    }
}

impl Waker {
    pub fn wake(&self) {
        if let Some(file) = &self.0 {
            // It only fails if it was woken quite often already.
            let _ = (&**file).write_all(&1_u64.to_ne_bytes());
        }
    }

    fn fd(&self) -> RawFd {
        self.0.as_ref().map_or(-1, |file| file.as_raw_fd())
    }

    fn rest(&self) {
        if let Some(file) = &self.0 {
            let _ = (&**file).read(&mut [0; 8]);
        }
    }
}

/// What the window needs from Wayland or X11.
trait Screen {
    fn fd(&self) -> RawFd;
    /// Sends what was not sent yet.
    fn flush(&mut self) -> Result<()>;
    /// Reads what there is, without waiting.
    fn read(&mut self, events: &mut Events) -> Result<()>;
    /// When to call `tick` even if nothing comes in.
    fn deadline(&self) -> Option<Instant>;
    fn tick(&mut self, events: &mut Events);
    /// Whether it can show another picture. If not, something comes in or `tick`
    /// is due once it can.
    fn is_ready(&mut self) -> bool;
    fn show(&mut self, canvas: &Canvas, changed: &[Rect]);
    /// Shows a hand or an arrow for the mouse.
    fn point(&mut self, has_pointer: bool);
    fn activate(&mut self);
    /// Of the picture, in its own pixels.
    fn size(&self) -> (usize, usize);
    fn scale(&self) -> f32;
    /// Where its top left corner is on the screen, if that is known.
    fn origin(&self) -> (i32, i32) {
        (0, 0)
    }
    /// Whether the parts of a pixel go from blue to red.
    fn is_bgr(&self) -> bool;
    fn has_keyboard(&self) -> bool;
    /// What portals know the window by.
    fn name(&self) -> String;
}

pub struct Native {
    screen: RefCell<Box<dyn Screen>>,
    desktop: RefCell<Services>,
    events: RefCell<Events>,
    waker: Waker,
}

impl Desktop for Native {
    /// Prefers Wayland, as every desktop that has it also has X11.
    fn open(options: &Options, waker: Waker) -> Result<Self> {
        let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        let mut events = Events::new();
        let screen: Box<dyn Screen> = if set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET") {
            Box::new(wayland::Wayland::open(options, &mut events)?)
        } else {
            Box::new(x11::X11::open(options)?)
        };
        Ok(Self {
            screen: RefCell::new(screen),
            desktop: RefCell::new(Services::connect()),
            events: events.into(),
            waker,
        })
    }

    fn run(&self, step: impl Fn() -> Next) {
        loop {
            let Next::Wait(until) = step() else { return };
            if let Err(error) = self.wait(until) {
                eprintln!("The window is gone: {error:#}");
                return;
            }
        }
    }

    fn next_event(&self) -> Option<Event> {
        self.events.borrow_mut().pop_front()
    }

    fn is_ready(&self) -> bool {
        self.screen.borrow_mut().is_ready()
    }

    fn show(&self, canvas: &Canvas, changed: &[Rect]) {
        self.screen.borrow_mut().show(canvas, changed);
    }

    fn point(&self, has_pointer: bool) {
        self.screen.borrow_mut().point(has_pointer);
    }

    fn describe(&self, what: impl FnOnce() -> Description) {
        let size = self.size();
        self.desktop.borrow_mut().describe(size, what);
    }

    fn activate(&self) {
        self.screen.borrow_mut().activate();
    }

    fn size(&self) -> (usize, usize) {
        self.screen.borrow().size()
    }

    fn scale(&self) -> f32 {
        self.screen.borrow().scale()
    }

    fn is_bgr(&self) -> bool {
        self.screen.borrow().is_bgr()
    }

    fn ask_for_paths(&self, options: &PathOptions, asked: Asked) {
        let window = self.screen.borrow().name();
        let mut desktop = self.desktop.borrow_mut();
        desktop.ask_for_paths(&window, options, asked);
    }
}

impl Native {
    /// Waits until something happens or it is `until`.
    fn wait(&self, until: Option<Instant>) -> Result<()> {
        let mut screen = self.screen.borrow_mut();
        let mut desktop = self.desktop.borrow_mut();
        let events = &mut *self.events.borrow_mut();
        screen.flush()?;
        desktop.follow(screen.has_keyboard(), screen.origin());
        if !events.is_empty() {
            return Ok(());
        }
        let deadlines = [until, screen.deadline()];
        let wait = deadlines.iter().flatten().min().map(|deadline| {
            // Not a bit too early, or it goes around for nothing.
            let wait = deadline.saturating_duration_since(Instant::now());
            wait + Duration::from_micros(999)
        });
        let [session, access] = desktop.fds();
        let fds = [self.waker.fd(), screen.fd(), session, access];
        let mut fds = fds.map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        let wait = wait.map_or(-1, |wait| wait.as_millis().min(60_000) as i32);
        // SAFETY: the pointer and length are those of `fds`.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait) };
        let [woken, input, session, access] = fds.map(|fd| fd.revents != 0);
        if woken {
            self.waker.rest();
        }
        if input {
            screen.read(events)?;
        }
        if session {
            desktop.read_session(events);
        }
        if access {
            desktop.read_access(events);
        }
        if screen.deadline().is_some_and(|at| at <= Instant::now()) {
            screen.tick(events);
        }
        Ok(())
    }
}

/// The key with this symbol of X11, or `None` if it only changes others.
fn keystroke(symbol: u32, modifiers: Modifiers) -> Option<Keystroke> {
    let key = match symbol {
        // Shift, Control, Caps Lock, Alt, Super and their like.
        0xffe1..=0xffee | 0xfe01..=0xfe0f | 0xff7e | 0xff7f => return None,
        // The second of each is on the number pad.
        0xff0d | 0xff8d => "enter",
        0x20 | 0xff80 => "space",
        0xff09 | 0xff89 | 0xfe20 => "tab",
        0xff1b => "escape",
        _ => "",
    };
    Some(Keystroke { key, modifiers })
}
