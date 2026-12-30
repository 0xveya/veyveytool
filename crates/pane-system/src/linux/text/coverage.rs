//! Fills outlines, exactly weighing the part of each pixel they cover.

/// An outline being filled. Adds up how much more or less is covered from one
/// pixel to the next, so that every line only costs what it touches.
pub(super) struct Coverage {
    pub width: usize,
    height: usize,
    changes: Vec<f32>,
}

impl Coverage {
    pub fn new(width: usize, height: usize) -> Self {
        let changes = vec![0.; width * height + 2];
        Self {
            width,
            height,
            changes,
        }
    }

    /// Y goes down.
    pub fn line(&mut self, from: (f32, f32), to: (f32, f32)) {
        if from.1 == to.1 {
            return;
        }
        let (way, top, bottom) = if from.1 < to.1 {
            (1., from, to)
        } else {
            (-1., to, from)
        };
        let slope = (bottom.0 - top.0) / (bottom.1 - top.1);
        let mut x = top.0;
        if top.1 < 0. {
            x -= top.1 * slope;
        }
        let first = top.1.max(0.) as usize;
        for row in first..self.height.min(bottom.1.ceil().max(0.) as usize) {
            let y = row as f32;
            let part = (y + 1.).min(bottom.1) - y.max(top.1);
            let next = x + slope * part;
            let covered = way * part;
            let (left, right) = if x < next { (x, next) } else { (next, x) };
            let first = left.floor();
            let column = row * self.width + first.max(0.) as usize;
            let end = right.ceil();
            if end <= first + 1. {
                let middle = (x + next) / 2. - first;
                self.changes[column] += covered * (1. - middle);
                self.changes[column + 1] += covered * middle;
            } else {
                let per_pixel = (right - left).recip();
                let start = left - first;
                let before = 0.5 * per_pixel * (1. - start).powi(2);
                let rest = right - end + 1.;
                let after = 0.5 * per_pixel * rest * rest;
                self.changes[column] += covered * before;
                let whole = (end - first) as usize;
                if whole == 2 {
                    self.changes[column + 1] += covered * (1. - before - after);
                } else {
                    let second = per_pixel * (1.5 - start);
                    self.changes[column + 1] += covered * (second - before);
                    for offset in 2..whole - 1 {
                        self.changes[column + offset] += covered * per_pixel;
                    }
                    let until = second + (whole - 3) as f32 * per_pixel;
                    self.changes[column + whole - 1] += covered * (1. - until - after);
                }
                self.changes[column + whole] += covered * after;
            }
            x = next;
        }
    }

    /// From 0 to 255 for every pixel, row by row.
    pub fn values(&self) -> impl Iterator<Item = u8> {
        let mut covered = 0f32;
        let changes = &self.changes[..self.width * self.height];
        changes.iter().map(move |change| {
            covered += change;
            (covered.abs().min(1.) * 255. + 0.5) as u8
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Coverage;

    fn fill(points: &[(f32, f32)]) -> Vec<u8> {
        let mut coverage = Coverage::new(6, 4);
        for (index, point) in points.iter().enumerate() {
            coverage.line(*point, points[(index + 1) % points.len()]);
        }
        coverage.values().collect()
    }

    #[test]
    fn a_box_between_pixels_covers_them_in_part() {
        let values = fill(&[(1., 1.), (3.5, 1.), (3.5, 2.5), (1., 2.5)]);
        assert_eq!(values[6..12], [0, 255, 255, 128, 0, 0]);
        assert_eq!(values[12..18], [0, 128, 128, 64, 0, 0]);
        assert_eq!(values[18..], [0; 6]);
    }

    #[test]
    fn slanted_lines_add_up_to_the_whole_area() {
        let values = fill(&[(0.3, 0.2), (5.1, 1.7), (2.2, 3.6)]);
        let sum: f32 = values.iter().map(|value| f32::from(*value) / 255.).sum();
        let area = ((5.1 - 0.3) * (3.6 - 0.2) - (2.2 - 0.3) * (1.7 - 0.2)) / 2.;
        assert!((sum - area).abs() < 0.05, "{sum} {area}");
    }
}
