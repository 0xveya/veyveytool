//! The app icon as a [`Picture`].
use gpui_kit::*;
use std::sync::Arc;

#[cfg(windows)]
pub type Icon = Arc<RenderImage>;
#[cfg(not(windows))]
pub type Icon = Arc<Image>;

#[cfg(not(windows))]
pub fn load() -> Icon {
    let bytes = veyveytool_installer::icon_png();
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
}

/// Setup draws one PNG. Going through GPUI's image loader would also link
/// the decoders for animated images, SVG and the other formats the app opens.
#[cfg(windows)]
pub fn load() -> Icon {
    use image::{DynamicImage, Frame, codecs::png::PngDecoder};
    let bytes = veyveytool_installer::icon_png();
    let decoder = PngDecoder::new(std::io::Cursor::new(bytes)).expect("embedded icon");
    let mut image = DynamicImage::from_decoder(decoder)
        .expect("embedded icon")
        .into_rgba8();
    // GPUI takes BGRA.
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([Frame::new(image)]))
}

#[cfg(windows)]
impl super::mascot::Picture for Icon {
    fn picture(&self, radius: Pixels, grayscale: bool) -> impl Styled + prelude::IntoElement {
        let icon = self.clone();
        let image = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let _ = window.paint_image(bounds, bounds, radius.into(), icon, 0, grayscale);
            },
        );
        // A canvas doesn't apply opacity itself.
        div().child(image.size_full())
    }
}
