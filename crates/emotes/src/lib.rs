#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
mod api;
mod fetch;
mod shelf;

pub use api::{Emote, Query, lookup, search};
pub use shelf::Shelf;
