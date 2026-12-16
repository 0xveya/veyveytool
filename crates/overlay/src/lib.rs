//! Drawing inside games: the protocol between veyveytool and its overlay DLL.
//!
//! The DLL (`veyveytool-overlay-dll`) owns a fixed buffer in the game
//! process, exported as [`protocol::EXPORT_NAME`]. The app builds a [`Frame`]
//! of screen- and world-space primitives and publishes it into that buffer
//! through [`RemoteMemory`]; the DLL redraws the newest valid frame every
//! present, projecting world primitives with the frame's [`Projection`]. In
//! the other direction the DLL writes an [`InputState`] each present.
//!
//! Nothing here touches the OS, so the same code validates and renders frames
//! in the DLL (through a [`Painter`]) and in tests.
pub mod frame;
pub mod input;
pub mod math;
pub mod protocol;
pub mod publish;
pub mod render;

pub use frame::{Color, Frame, Projection, RemoteCamera};
pub use input::{InputState, Pad};
pub use math::{Camera, Mat4, Vec2, Vec3};
pub use publish::{Overlay, RemoteMemory, Status};
pub use render::{Painter, Poll, Reader};

#[cfg(test)]
mod tests;
