//! The part of GPUI that `veyveytool-setup` uses, as small as it goes.
//!
//! GPUI draws with the graphics card and brings what a large app needs; that is
//! most of the size of a program with one small window. This crate has the same
//! names for one window with buttons, checkboxes, lists, text, pictures and
//! animations. `veyveytool-pane-canvas` draws them and `veyveytool-pane-system`
//! has the window and the fonts. A module written for GPUI builds against it
//! under GPUI's name, which is how setup and the app share theirs.
//!
//! Everything looks and behaves like in GPUI. What isn't in here is missing at
//! compile time rather than different.
mod app;
mod element;
mod frame;
mod layout;
mod style;
mod task;
mod text;

pub use app::{
    App, Application, AsyncWindowContext, Context, Entity, FocusHandle, PathPromptOptions,
    TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions, application, init,
    open_window,
};
pub use element::{
    Animation, AnyElement, AnyView, ClickEvent, Div, ElementId, KeyDownEvent, ObjectFit,
    ScrollHandle, SharedString, canvas, div, img,
};
pub use style::{BoxShadow, FontWeight, Length, StyleRefinement, Styled, relative};
pub use task::{BackgroundExecutor, Task, TaskExt};
pub use veyveytool_pane_canvas::{
    Background, Bounds, EmptyPath, Hsla, Image, ImageFormat, LinearColorStop, Path, PathBuilder,
    Pixels, Point, Rgba, Size, hsla, linear_color_stop, linear_gradient, point, px, rgb, size,
    transparent_black,
};
pub use veyveytool_pane_system::{Keystroke, Modifiers};

/// The controls that know how to be clicked and focused.
pub mod base {
    pub use crate::element::{Button, Checkbox, CheckboxState};
}

pub mod prelude {
    pub use crate::element::{FluentBuilder, IntoElement, ParentElement, Render};
    pub use crate::style::Styled;
}
