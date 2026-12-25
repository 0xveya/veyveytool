//! From the planes a decoder gives to pixels at the size they're shown, in
//! one step.
use anyhow::{Result, bail, ensure};
use rav1d::{Picture, PixelLayout, PlanarImageComponent as Plane, pixel::YUVRange};

/// What the numbers of a picture mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Colors {
    /// As in ISO/IEC 23091-2.
    pub(crate) matrix: u16,
    /// From 0 to 255, and not from 16 to 235.
    pub(crate) is_full: bool,
}

const RGB: u16 = 0;

/// How to get red, green and blue, as 1/65536ths.
#[derive(Clone, Copy)]
struct Matrix {
    black: i32,
    y: i32,
    red_v: i32,
    green_u: i32,
    green_v: i32,
    blue_u: i32,
}

impl Colors {
    pub(crate) fn of(picture: &Picture) -> Self {
        Self {
            matrix: picture.matrix_coefficients() as u16,
            is_full: matches!(picture.color_range(), YUVRange::Full),
        }
    }

    fn to_rgb(self) -> Result<Matrix> {
        // The shares red and blue have in the brightness.
        let (red, blue) = match self.matrix {
            1 => (0.2126, 0.0722),
            // Most often nobody said it, and then it's this one.
            2 | 5 | 6 => (0.299, 0.114),
            9 => (0.2627, 0.0593),
            _ => bail!("Its colors aren't supported"),
        };
        let green = 1. - red - blue;
        let (y, c) = if self.is_full {
            (1., 1.)
        } else {
            (255. / 219., 255. / 224.)
        };
        let whole = |share: f64| (share * 65536.).round() as i32;
        Ok(Matrix {
            black: if self.is_full { 0 } else { 16 },
            y: whole(y),
            red_v: whole(2. * (1. - red) * c),
            green_u: whole(-2. * (1. - blue) * blue / green * c),
            green_v: whole(-2. * (1. - red) * red / green * c),
            blue_u: whole(2. * (1. - blue) * c),
        })
    }
}

/// Which pixels on one side of the picture go into each one that's shown, with
/// shares that add up to 256.
struct Spans(Vec<(usize, Vec<u32>)>);

impl Spans {
    fn new(from: usize, to: usize) -> Self {
        let spans = (0..to).map(|at| {
            // In units of 1/to of a pixel, so everything stays whole.
            let (start, end) = (at * from, (at + 1) * from);
            let first = start / to;
            let mut shares: Vec<u32> = (first..end.div_ceil(to))
                .map(|pixel| {
                    let covered = end.min((pixel + 1) * to) - start.max(pixel * to);
                    (covered * 256 / from) as u32
                })
                .collect();
            // What rounding took goes to the one in the middle.
            let middle = shares.len() / 2;
            shares[middle] += 256 - shares.iter().sum::<u32>();
            (first, shares)
        });
        Self(spans.collect())
    }
}

/// Turns pictures of one size into pixels of another, or the same.
pub(crate) struct Scaler {
    from: (usize, usize),
    pub(crate) to: (usize, usize),
    across: Spans,
    down: Spans,
}

/// A plane with its rows.
struct Rows<'a> {
    pixels: &'a [u8],
    stride: usize,
    /// How often a pixel is used, as a shift.
    shift: (usize, usize),
}

impl<'a> Rows<'a> {
    fn new(picture: &'a Picture, plane: Plane, shift: (usize, usize)) -> Self {
        Self {
            pixels: picture.plane(plane),
            stride: picture.stride(plane) as usize,
            shift,
        }
    }

    /// The row at `y` of the full picture, `width` of its pixels long.
    fn row(&self, y: usize, width: usize) -> &'a [u8] {
        let start = (y >> self.shift.1) * self.stride;
        &self.pixels[start..start + width.div_ceil(1 << self.shift.0)]
    }
}

fn size_of(picture: &Picture) -> (usize, usize) {
    (picture.width() as usize, picture.height() as usize)
}

impl Scaler {
    /// For pictures like this one, no higher than `height`.
    pub(crate) fn new(picture: &Picture, height: u32) -> Result<Self> {
        let from = size_of(picture);
        ensure!(from.0 > 0 && from.1 > 0, "It has no pixels");
        let height = from.1.min(height.max(1) as usize);
        let to = ((from.0 * height).div_ceil(from.1), height);
        Ok(Self {
            from,
            to,
            across: Spans::new(from.0, to.0),
            down: Spans::new(from.1, to.1),
        })
    }

    /// The pixels in BGRA, as the GPU takes them.
    pub(crate) fn pixels(
        &self,
        picture: &Picture,
        alpha: Option<&Picture>,
        colors: Colors,
    ) -> Result<Vec<u8>> {
        let fits = |picture: &Picture| size_of(picture) == self.from;
        ensure!(
            fits(picture) && alpha.is_none_or(fits),
            "Its frames differ in size"
        );
        let alpha = alpha.map(|alpha| Rows::new(alpha, Plane::Y, (0, 0)));
        let y = Rows::new(picture, Plane::Y, (0, 0));
        let chroma = match picture.pixel_layout() {
            PixelLayout::I400 => None,
            PixelLayout::I420 => Some((1, 1)),
            PixelLayout::I422 => Some((1, 0)),
            PixelLayout::I444 => Some((0, 0)),
        };
        let chroma = chroma.map(|shift| {
            let plane = |plane| Rows::new(picture, plane, shift);
            (plane(Plane::U), plane(Plane::V), shift.0)
        });
        // Red, green and blue can be stored as they are.
        let matrix = if colors.matrix == RGB {
            None
        } else {
            Some(colors.to_rgb()?)
        };

        let width = self.from.0;
        let (opaque, gray) = (vec![255; width], vec![128; width]);
        let mut pixels = Vec::with_capacity(self.to.0 * self.to.1 * 4);
        // The sums per pixel of the row: alpha, then Y, U and V times alpha.
        // With shares of 256 × 256 and values of 255 × 255 they just fit.
        let mut sums = vec![[0u32; 4]; self.to.0];
        for (first, shares) in &self.down.0 {
            sums.fill([0; 4]);
            for (row, down) in (*first..).zip(shares) {
                let y = y.row(row, width);
                let alpha = alpha.as_ref().map_or(&opaque[..], |a| a.row(row, width));
                let (u, v, shift) = match &chroma {
                    Some((u, v, shift)) => (u.row(row, width), v.row(row, width), *shift),
                    None => (&gray[..], &gray[..], 0),
                };
                for ((first, shares), sum) in self.across.0.iter().zip(&mut sums) {
                    for (at, across) in (*first..).zip(shares) {
                        let share = down * across * u32::from(alpha[at]);
                        sum[0] += share;
                        sum[1] += share * u32::from(y[at]);
                        sum[2] += share * u32::from(u[at >> shift]);
                        sum[3] += share * u32::from(v[at >> shift]);
                    }
                }
            }
            for [alpha, y, u, v] in &sums {
                let value = |sum: &u32| (sum / (*alpha).max(1)) as i32;
                let (y, u, v) = (value(y), value(u), value(v));
                let [blue, green, red] = match &matrix {
                    None => [u, y, v].map(|value| value as u8),
                    Some(matrix) => {
                        let (y, u, v) = (matrix.y * (y - matrix.black), u - 128, v - 128);
                        [
                            y + matrix.blue_u * u,
                            y + matrix.green_u * u + matrix.green_v * v,
                            y + matrix.red_v * v,
                        ]
                        .map(|color| ((color + (1 << 15)) >> 16).clamp(0, 255) as u8)
                    }
                };
                let alpha = ((alpha + (1 << 15)) >> 16) as u8;
                pixels.extend([blue, green, red, alpha]);
            }
        }
        Ok(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pixel_is_shown_by_as_much_as_it_covers() {
        for (from, to) in [(64, 64), (64, 44), (3, 2), (1024, 1), (7, 5), (1, 1)] {
            let spans = Spans::new(from, to).0;
            assert_eq!(spans.len(), to);
            for (first, shares) in &spans {
                assert_eq!(shares.iter().sum::<u32>(), 256);
                assert!(first + shares.len() <= from);
            }
        }
        assert_eq!(Spans::new(3, 2).0[0], (0, vec![170, 86]));
    }
}
