//! The app icon as a [`Picture`](super::mascot::Picture).
use gpui_kit::*;
use std::sync::Arc;

pub type Icon = Arc<Image>;

pub fn load() -> Icon {
    let bytes = veyveytool_installer::icon_png();
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
}
