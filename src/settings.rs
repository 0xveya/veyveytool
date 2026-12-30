//! The files of settings that only the app has.
#![cfg(feature = "inspector")]
use veyveytool_core::settings::Part;

#[cfg(feature = "inspector")]
pub const INSTALLATIONS: Part =
    Part::of::<veyveytool_inspector::InstallationConfig>("installations.toml");
#[cfg(feature = "viewer3d")]
pub const MAP3D: Part = Part::of::<crate::app::MapNavigation>("map3d.toml");
#[cfg(feature = "viewer3d")]
pub const VIEWER: Part = Part::of::<veyveytool_inspector::model::ViewerSettings>("viewer.toml");
