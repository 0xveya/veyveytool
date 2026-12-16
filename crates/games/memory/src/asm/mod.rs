//! Assembled code templates: the `asm_folder!` macro assembles a folder of
//! `.s` files at compile time; patch their relocations and write them into a
//! code cave.
mod folder;
mod patch;

pub use {folder::*, patch::*};
