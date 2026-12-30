//! Windows: nothing yet but what it takes to build.
use crate::{Asked, Description, Desktop, Event, Letters, Line, Next, Options, PathOptions};
use anyhow::{Result, bail};
use veyveytool_pane_canvas::{Canvas, Mask, Rect};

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

/// Without any font.
pub struct Fonts(());

impl Letters for Fonts {
    fn new() -> Self {
        Self(())
    }

    fn shape(&mut self, _: &str, _: f32, _: f32) -> Line {
        Line::default()
    }

    fn mask(&mut self, _: u16, _: u16, _: f32, _: f32) -> Mask {
        Mask::default()
    }
}
