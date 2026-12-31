//! Installs veyveytool for the current user from its newest GitHub release,
//! and removes it again.
//!
//! [`Layout`] says which files belong to an installation and [`listing`] what
//! Windows' list of installed apps shows; both are plain data, the same on
//! every system. [`Setup`] downloads, replaces and removes the files, and has
//! `system` make the app known to the desktop: a Start menu shortcut and the
//! list of apps on Windows, a desktop entry on Linux.
//!
//! Nothing here touches the app's settings or saves; the installed app itself
//! does, when [`import`] asks it to take over what other tools have.
#![allow(
    clippy::disallowed_methods,
    reason = "it installs for the user, never into a folder for trying things"
)]

mod desktop_entry;
pub mod import;
mod layout;
pub mod listing;
mod setup;
#[cfg_attr(windows, path = "system/windows.rs")]
#[cfg_attr(not(windows), path = "system/linux.rs")]
mod system;

pub use layout::Layout;
pub use setup::{Choices, Setup, Step};

/// `owner/name` of the GitHub repository with the releases.
pub const REPOSITORY: &str = "0xveya/veyveytool";

/// The mascot and desktop icon. The Windows shortcut's ICO already ends in
/// this PNG, so use those bytes instead of embedding the picture again.
pub fn icon_png() -> &'static [u8] {
    const PNG: &[u8] = include_bytes!("../../../assets/app-icon-256.png");
    #[cfg(windows)]
    {
        &system::ICON[system::ICON.len() - PNG.len()..]
    }
    #[cfg(not(windows))]
    PNG
}
