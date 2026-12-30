//! Pictures from PNG files.

pub enum ImageFormat {
    Png,
}

/// A picture, or nothing if its file can't be read.
#[derive(Debug, Default)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    /// Red, green, blue and alpha, the latter not multiplied in.
    pub pixels: Vec<[u8; 4]>,
}

impl Image {
    pub fn from_bytes(format: ImageFormat, bytes: Vec<u8>) -> Self {
        let ImageFormat::Png = format;
        decode(&bytes).unwrap_or_default()
    }
}

/// Reads PNG files with 8 bits for each of red, green, blue and maybe alpha,
/// which aren't interlaced: the ones that come with the program.
fn decode(file: &[u8]) -> Option<Image> {
    let mut rest = file.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let (mut width, mut height, mut parts) = (0, 0, 4);
    let mut packed = Vec::new();
    while let Some((length, after)) = rest.split_first_chunk::<4>() {
        let (kind, after) = after.split_first_chunk::<4>()?;
        let (data, after) = after.split_at_checked(u32::from_be_bytes(*length) as usize)?;
        match kind {
            b"IHDR" => {
                let number = |at: usize| {
                    let bytes = data.get(at..at + 4)?.try_into().ok()?;
                    Some(u32::from_be_bytes(bytes) as usize)
                };
                (width, height) = (number(0)?, number(4)?);
                parts = match data.get(8..)? {
                    [8, 2, 0, 0, 0] => 3,
                    [8, 6, 0, 0, 0] => 4,
                    _ => return None,
                };
            }
            b"IDAT" => packed.extend_from_slice(data),
            _ => {}
        }
        // Without the checksum.
        rest = after.get(4..)?;
    }
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&packed).ok()?;
    let row = width * parts;
    if row == 0 || raw.len() != (row + 1) * height {
        return None;
    }
    let mut bytes: Vec<u8> = Vec::with_capacity(row * height);
    for line in raw.chunks_exact(row + 1) {
        let start = bytes.len();
        for (x, value) in line[1..].iter().enumerate() {
            let left = if x < parts {
                0
            } else {
                bytes[start + x - parts]
            };
            let up = start.checked_sub(row).map_or(0, |above| bytes[above + x]);
            let corner = match start.checked_sub(row) {
                Some(above) if x >= parts => bytes[above + x - parts],
                _ => 0,
            };
            let guess = match line[0] {
                0 => 0,
                1 => left,
                2 => up,
                3 => u8::midpoint(left, up),
                4 => closest(left, up, corner),
                _ => return None,
            };
            bytes.push(value.wrapping_add(guess));
        }
    }
    let pixels = bytes.chunks_exact(parts);
    let pixels = pixels.map(|pixel| {
        let alpha = pixel.get(3).copied().unwrap_or(255);
        [pixel[0], pixel[1], pixel[2], alpha]
    });
    let pixels = pixels.collect();
    Some(Image {
        width,
        height,
        pixels,
    })
}

/// The Paeth predictor.
fn closest(left: u8, up: u8, corner: u8) -> u8 {
    let [a, b, c] = [left, up, corner].map(i32::from);
    let guess = a + b - c;
    let (to_a, to_b, to_c) = ((guess - a).abs(), (guess - b).abs(), (guess - c).abs());
    if to_a <= to_b && to_a <= to_c {
        left
    } else if to_b <= to_c {
        up
    } else {
        corner
    }
}

#[cfg(test)]
mod tests {
    use super::{Image, ImageFormat, decode};

    #[test]
    fn the_app_icon_opens() {
        let file = include_bytes!("../../../assets/app-icon-256.png");
        let image = decode(file).unwrap();
        assert_eq!((image.width, image.height), (256, 256));
        assert_eq!(image.pixels.len(), 256 * 256);
        assert!(image.pixels.iter().all(|pixel| pixel[3] == 255));
        // It isn't one color, as with a filter that isn't undone.
        assert_ne!(image.pixels[0], image.pixels[128 * 256 + 128]);
        assert!(decode(&file[..file.len() / 2]).is_none());
        let broken = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
        assert!(broken.pixels.is_empty());
    }
}
