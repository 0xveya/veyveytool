//! Windows: letters from DirectWrite, and no window yet.
mod sys;
mod text;

pub use text::Fonts;

use crate::{Asked, Description, Desktop, Event, Next, Options, PathOptions};
use anyhow::{Result, bail};
use veyveytool_pane_canvas::{Canvas, Rect};

/// Gets the loop to look around, from any thread.
#[derive(Clone, Default)]
pub struct Waker(());

impl Waker {
    pub fn wake(&self) {}
}

/// There is none, as [`Desktop::open`] always fails.
pub enum Native {}

impl Desktop for Native {
    fn open(_: &Options, _: Waker) -> Result<Self> {
        bail!("Windows on Windows aren't there yet")
    }

    fn run(&self, _: impl Fn() -> Next) {
        match *self {}
    }

    fn next_event(&self) -> Option<Event> {
        match *self {}
    }

    fn is_ready(&self) -> bool {
        match *self {}
    }

    fn show(&self, _: &Canvas, _: &[Rect]) {
        match *self {}
    }

    fn point(&self, _: bool) {
        match *self {}
    }

    fn describe(&self, _: impl FnOnce() -> Description) {
        match *self {}
    }

    fn activate(&self) {
        match *self {}
    }

    fn size(&self) -> (usize, usize) {
        match *self {}
    }

    fn scale(&self) -> f32 {
        match *self {}
    }

    fn is_bgr(&self) -> bool {
        match *self {}
    }

    fn ask_for_paths(&self, _: &PathOptions, _: Asked) {
        match *self {}
    }
}
