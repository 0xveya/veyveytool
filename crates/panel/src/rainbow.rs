//! Outlines that go through all colors, as in the clients of other games.
use crate::arrange::Area;
use veyveytool_overlay::{Color, Frame};

/// How often a color comes by again, in rounds per second.
const SPEED: f32 = 0.2;
/// The sides of a corner that's rounded.
const CORNER: u32 = 4;

/// The colors of one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rainbow {
    pub seconds: f32,
    /// Over how many pixels all colors come once.
    pub span: f32,
    /// How much of it is there, from 0 to 1.
    pub part: f32,
}

impl Rainbow {
    fn at(&self, [x, y]: [f32; 2]) -> Color {
        let round = (x + y) / self.span.max(1.) - self.seconds * SPEED;
        let [r, g, b] = [0., 2. / 3., 1. / 3.].map(|off| {
            let away = ((round + off).rem_euclid(1.) * 6. - 3.).abs() - 1.;
            // Not quite down to black, so that it's seen on dark windows.
            (255. * (0.28 + 0.72 * away.clamp(0., 1.))).round() as u8
        });
        Color::rgba(r, g, b, (255. * self.part.clamp(0., 1.)) as u8)
    }

    /// A line in pieces that are short enough to change their color.
    fn line(&self, frame: &mut Frame, from: [f32; 2], to: [f32; 2], thickness: f32) {
        let way = [0, 1].map(|axis| to[axis] - from[axis]);
        let pieces = (way[0].hypot(way[1]) / (self.span / 40.)).ceil().max(1.);
        let at = |piece: f32| [0, 1].map(|axis| from[axis] + way[axis] * piece / pieces);
        for piece in 0..pieces as u32 {
            let piece = piece as f32;
            let color = self.at(at(piece + 0.5));
            frame.line(at(piece), at(piece + 1.), color, thickness);
        }
    }

    /// Around an area, inside of it.
    pub fn around(&self, frame: &mut Frame, area: &Area, rounding: f32, thickness: f32) {
        if self.part <= 0. {
            return;
        }
        let thickness = thickness.round().max(1.);
        let half = thickness / 2.;
        let (min, max) = (area.min.map(|v| v + half), area.max.map(|v| v - half));
        let round =
            (rounding - half).clamp(0., ((max[0] - min[0]).min(max[1] - min[1]) / 2.).max(0.));
        // The middle of each corner, clockwise from the top right one.
        let corners = [
            [max[0] - round, min[1] + round],
            [max[0] - round, max[1] - round],
            [min[0] + round, max[1] - round],
            [min[0] + round, min[1] + round],
        ];
        let point = |corner: usize, step: u32| {
            let quarter = corner as f32 - 1. + step as f32 / CORNER as f32;
            let (sin, cos) = (quarter * std::f32::consts::FRAC_PI_2).sin_cos();
            [
                corners[corner][0] + round * cos,
                corners[corner][1] + round * sin,
            ]
        };
        for corner in 0..4 {
            for step in 0..CORNER {
                let (from, to) = (point(corner, step), point(corner, step + 1));
                frame.line(from, to, self.at(from), thickness);
            }
            let next = point((corner + 1) % 4, 0);
            self.line(frame, point(corner, CORNER), next, thickness);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_through_all_colors_and_comes_back() {
        let at = |seconds| Rainbow {
            seconds,
            span: 900.,
            part: 1.,
        };
        let color = |seconds| at(seconds).at([0., 0.]).to_rgba();
        assert_eq!(color(0.), [255, 71, 71, 255]);
        let third = 1. / 3. / SPEED;
        let brightest = |color: [u8; 4]| (0..3).max_by_key(|at| color[*at]).unwrap();
        let all: Vec<_> = (0..3)
            .map(|at| brightest(color(third * at as f32)))
            .collect();
        assert!([0, 1, 2].iter().all(|at| all.contains(at)), "{all:?}");
        assert_eq!(color(1. / SPEED), color(0.));
    }

    #[test]
    fn all_windows_fit_into_one_picture() {
        let rainbow = Rainbow {
            seconds: 3.,
            span: 950.,
            part: 1.,
        };
        let mut frame = Frame::new();
        for at in 0..8 {
            let area = Area::new(at as f32 * 300., 40., 300., 1000.);
            rainbow.around(&mut frame, &area, 6., 2.);
        }
        assert!(frame.encoded_len() < 64 * 1024, "{}", frame.encoded_len());
    }
}
