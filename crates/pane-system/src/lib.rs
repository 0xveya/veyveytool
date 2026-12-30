//! What a small window needs from the system: the window with its input, dialogs
//! and screen readers as a [`Native`], and letters as [`Fonts`].
//!
//! Each system has a module of its own, `linux` or `windows`, with a `Native`, a
//! `Fonts` and a [`Waker`]. [`Desktop`] and [`Letters`] say what these do; what
//! is in there otherwise is nobody else's business. Nothing in here knows about
//! elements or layout, that is the `veyveytool-pane` crate.
//!
//! Sizes and places of [`Rect`]s, masks and [`Desktop::size`] are in pixels of the
//! display. Everything else is before its scale: [`Options`], [`Event`]s and
//! [`Line`]s.
use anyhow::Result;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use veyveytool_pane_canvas::{Canvas, Mask, Rect};

#[cfg(not(windows))]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
pub use linux::{Fonts, Native, Waker};
#[cfg(windows)]
pub use windows::{Fonts, Native, Waker};

/// The window. Everything happens on the thread that opened it.
pub trait Desktop: Sized {
    /// Shows a window in front of the others and with the keyboard.
    fn open(options: &Options, waker: Waker) -> Result<Self>;

    /// Calls `step` whenever something happened, was [woken](Waker::wake) or is
    /// due, until it says to quit.
    fn run(&self, step: impl Fn() -> Next);

    /// What happened, the oldest first. `step` asks until there is nothing left.
    fn next_event(&self) -> Option<Event>;

    /// Whether the display can take another picture. If not, `step` is called
    /// again once it can. This is what animations run at the display's pace by.
    fn is_ready(&self) -> bool;

    /// Shows the picture, which differs from the last one inside of `changed`.
    fn show(&self, canvas: &Canvas, changed: &[Rect]);

    /// Shows a hand for the mouse instead of an arrow.
    fn point(&self, has_pointer: bool);

    /// Tells a screen reader what there is. Only calls `what` if one listens.
    fn describe(&self, what: impl FnOnce() -> Description);

    /// Brings the window to the front, if the system allows it.
    fn activate(&self);

    fn size(&self) -> (usize, usize);

    /// How many pixels of the display one of the others is wide.
    fn scale(&self) -> f32;

    /// Whether the parts of a pixel go from blue to red, which letters need to
    /// know.
    fn is_bgr(&self) -> bool;

    /// Shows the system's own dialog for files or folders without waiting for
    /// it, and gives `asked` the answer once there is one, on any thread.
    fn ask_for_paths(&self, options: &PathOptions, asked: Asked);
}

/// The fonts of the system. Which ones it takes, how wide letters are and where
/// they stand has to be the same as with GPUI.
pub trait Letters: Sized {
    fn new() -> Self;

    /// Puts all of `text` on one line, in the order it is read on the display.
    /// It has no line breaks. A letter that the font doesn't have comes from
    /// another one.
    fn shape(&mut self, text: &str, size: f32, weight: f32) -> Line;

    /// Draws a glyph of a [`Line`]. `size` has the display's scale in it, and
    /// `right` is how far right of a whole pixel the glyph stands, below 1.
    fn mask(&mut self, font: u16, glyph: u16, size: f32, right: f32) -> Mask;
}

/// How the window looks before anyone changes it.
#[derive(Clone, Debug)]
pub struct Options {
    pub title: Arc<str>,
    /// What the desktop knows the program by.
    pub app_id: String,
    /// Width and height, without the title bar.
    pub size: (f32, f32),
    /// The least it may be.
    pub least: Option<(f32, f32)>,
}

/// When to look again although nothing happened, or that it is over.
pub enum Next {
    Quit,
    Wait(Option<Instant>),
}

/// What happened to the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// Someone wants to close it. It stays until the [`Native`] is dropped.
    Close,
    /// Its size or scale is different, or the system lost what it showed.
    Changed,
    /// Whether the system is set to move as little as possible. Comes first, and
    /// again when it changes.
    ReduceMotion(bool),
    /// Where the mouse is, or `None` when it left.
    Pointer(Option<(f32, f32)>),
    /// The left mouse button.
    Press,
    Release,
    /// How far the content should go down.
    Scroll(f32),
    /// Also comes again and again while it is held.
    KeyDown(Keystroke),
    KeyUp(Keystroke),
    Access(Access),
}

/// What one step of a mouse wheel scrolls: three lines of text.
pub const WHEEL_STEP: f32 = 78.;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Modifiers {
    pub shift: bool,
    /// Whether another one than shift is held.
    pub other: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Keystroke {
    /// `tab`, `enter`, `space`, `escape`, or empty for all other keys.
    pub key: &'static str,
    pub modifiers: Modifiers,
}

/// What a screen reader does with the [`Widget`] that has this key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Focus(u64),
    Click(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Button,
    Checkbox {
        is_checked: bool,
    },
    /// Only its label is there to read. It never has the keyboard.
    Text,
}

/// An element as a screen reader sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// Stays the same from one frame to the next.
    pub key: u64,
    pub role: Role,
    pub label: Option<Arc<str>>,
    /// Inside of the window.
    pub area: Rect,
    pub is_focused: bool,
}

/// What is in the window, from top to bottom, as the keyboard goes through it.
#[derive(Clone, Debug, PartialEq)]
pub struct Description {
    pub title: Arc<str>,
    pub widgets: Vec<Widget>,
}

/// What to ask for in the system's dialog.
#[derive(Clone, Debug)]
pub struct PathOptions {
    /// Folders rather than files.
    pub directories: bool,
    pub multiple: bool,
    /// What the button says that chooses.
    pub prompt: Option<Arc<str>>,
}

/// Gets the paths someone chose, or `None` if they closed the dialog.
pub type Asked = Box<dyn FnOnce(Result<Option<Vec<PathBuf>>>) + Send>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    /// Where its text starts, in bytes. Glyphs that belong together have the
    /// same.
    pub index: usize,
    /// What [`Fonts`] knows the font by.
    pub font: u16,
    pub id: u16,
    /// From the start of the line and up from where it stands.
    pub x: f32,
    pub y: f32,
}

/// Text on one line, however long.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    /// From left to right.
    pub glyphs: Vec<Glyph>,
    pub width: f32,
    /// How far it reaches up and down from where it stands. Both are positive.
    pub ascent: f32,
    pub descent: f32,
}
