#![doc = include_str!("../README.md")]
#![deny(unsafe_code)]
mod boxes;
mod color;
mod container;
mod frames;
mod reel;
#[cfg(test)]
mod tests;

pub use container::Avif;
pub use frames::{Frame, FrameInfo, Frames};
pub use reel::Reel;

/// The most pixels a picture is wide or high.
pub const MAX_SIDE: u32 = 1024;
/// The most pictures an animation has.
pub const MAX_FRAMES: usize = 1000;
/// The most pixels all pictures have together, so none takes forever.
pub const MAX_PIXELS: u64 = 64_000_000;
/// The most bytes a file has.
pub const MAX_BYTES: usize = 4 << 20;
