//! From shapes to pixels, without a graphics card.
//!
//! [`Canvas::draw`] gets all shapes of a frame, finds out where they differ from
//! the last one and paints only that. Everything is worked out like in GPUI's
//! shaders, so that a window looks the same as with GPUI.
//!
//! Lengths are in pixels before the display's scale where they are [`Pixels`],
//! and in pixels of the display everywhere else.
mod color;
mod geometry;
mod image;
mod path;
mod picture;

pub use color::{
    Background, Hsla, LinearColorStop, Rgba, hsla, linear_color_stop, linear_gradient, rgb,
    transparent_black,
};
pub use geometry::{Bounds, Display, Pixels, Point, Rect, Size, point, px, size, snap};
pub use image::{Image, ImageFormat};
pub use path::{Edge, EmptyPath, Path, PathBuilder};
pub use picture::{Blurred, Canvas, Item, Mask, Shape};
