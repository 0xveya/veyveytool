//! Shapes made of straight lines.
use crate::geometry::{Pixels, Point, Rect};

/// What a line that is drawn turns into at a sharp corner: a point, unless that
/// sticks out more than this many times half its width.
const MITER_LIMIT: f32 = 4.;

pub struct PathBuilder {
    /// How wide the line is, or `None` for a filled shape.
    stroke: Option<f32>,
    parts: Vec<Vec<(f32, f32)>>,
}

/// There was nothing to draw.
#[derive(Debug)]
pub struct EmptyPath;

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    parts: Vec<Vec<(f32, f32)>>,
}

impl PathBuilder {
    pub fn fill() -> Self {
        let parts = Vec::new();
        Self {
            stroke: None,
            parts,
        }
    }

    pub fn stroke(width: Pixels) -> Self {
        Self {
            stroke: Some(width.0),
            ..Self::fill()
        }
    }

    pub fn move_to(&mut self, to: Point<Pixels>) {
        self.parts.push(vec![(to.x.0, to.y.0)]);
    }

    pub fn line_to(&mut self, to: Point<Pixels>) {
        if let Some(part) = self.parts.last_mut() {
            part.push((to.x.0, to.y.0));
        }
    }

    /// Filled shapes are closed anyway, and no line here goes around.
    pub fn close(&mut self) {}

    pub fn build(self) -> Result<Path, EmptyPath> {
        let parts = self.parts.into_iter().filter(|part| part.len() > 1);
        let parts: Vec<_> = match self.stroke {
            None => parts.collect(),
            Some(width) => parts.map(|part| outline(&part, width / 2.)).collect(),
        };
        if parts.is_empty() {
            return Err(EmptyPath);
        }
        Ok(Path { parts })
    }
}

/// Goes along one side of a line and back along the other.
fn outline(line: &[(f32, f32)], half: f32) -> Vec<(f32, f32)> {
    let normals: Vec<_> = (line.windows(2))
        .map(|ends| {
            let (x, y) = (ends[1].0 - ends[0].0, ends[1].1 - ends[0].1);
            let length = x.hypot(y).max(f32::MIN_POSITIVE);
            (-y / length, x / length)
        })
        .collect();
    let mut sides = [Vec::new(), Vec::new()];
    for (side, half) in sides.iter_mut().zip([half, -half]) {
        for (index, (x, y)) in line.iter().enumerate() {
            let after = normals.get(index);
            let before = index.checked_sub(1).map(|before| normals[before]);
            let (Some(a), Some(&b)) = (before, after) else {
                let (nx, ny) = before.or(after.copied()).unwrap_or_default();
                side.push((x + nx * half, y + ny * half));
                continue;
            };
            let bend = 1. + a.0 * b.0 + a.1 * b.1;
            if 2. / bend.max(f32::MIN_POSITIVE) > MITER_LIMIT * MITER_LIMIT {
                side.push((x + a.0 * half, y + a.1 * half));
                side.push((x + b.0 * half, y + b.1 * half));
            } else {
                let by = half / bend;
                side.push((x + (a.0 + b.0) * by, y + (a.1 + b.1) * by));
            }
        }
    }
    let [mut there, back] = sides;
    there.extend(back.into_iter().rev());
    there
}

/// A side of a shape, from top to bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    top: (f32, f32),
    bottom: (f32, f32),
    /// 1, or -1 if the shape goes up along it.
    way: f32,
}

impl Path {
    /// In pixels of the display.
    pub fn edges(&self, scale: f32) -> Vec<Edge> {
        let mut edges = Vec::new();
        for part in &self.parts {
            let mut from = part[part.len() - 1];
            for &to in part {
                let at = |(x, y): (f32, f32)| (x * scale, y * scale);
                let (top, bottom, way) = if from.1 <= to.1 {
                    (at(from), at(to), 1.)
                } else {
                    (at(to), at(from), -1.)
                };
                edges.push(Edge { top, bottom, way });
                from = to;
            }
        }
        edges
    }
}

/// The pixels a shape touches.
pub(crate) fn area(edges: &[Edge]) -> Rect {
    let far = Rect::new(f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let area = edges.iter().fold(far, |area, edge| {
        Rect::new(
            area.left.min(edge.top.0).min(edge.bottom.0),
            area.top.min(edge.top.1),
            area.right.max(edge.top.0).max(edge.bottom.0),
            area.bottom.max(edge.bottom.1),
        )
    });
    area.covered()
}

/// How much of the pixel around `(x, y)` is inside. Looks along two lines, to
/// the left and up, and trusts the one that crosses an edge closer by. That is
/// how GPUI does it, after Eric Lengyel's Slug, and fine corners look the same.
pub(crate) fn coverage(edges: &[Edge], (x, y): (f32, f32)) -> f32 {
    let mut left = (0f32, 0f32);
    let mut up = (0f32, 0f32);
    let cross = |line: &mut (f32, f32), way: f32, distance: f32| {
        line.0 += way * (distance + 0.5).clamp(0., 1.);
        line.1 = line.1.max((1. - 2. * distance.abs()).clamp(0., 1.));
    };
    for Edge { top, bottom, way } in edges {
        let (dx, dy) = (bottom.0 - top.0, bottom.1 - top.1);
        if top.1 <= y && y < bottom.1 {
            cross(&mut left, *way, x - (top.0 + dx * (y - top.1) / dy));
        }
        if top.0.min(bottom.0) <= x && x < top.0.max(bottom.0) {
            let way = -way * dx.signum();
            cross(&mut up, way, y - (top.1 + dy * (x - top.0) / dx));
        }
    }
    let near = (left.0 * left.1 + up.0 * up.1).abs() / (left.1 + up.1).max(1. / 65536.);
    near.max(left.0.abs().min(up.0.abs())).min(1.)
}

#[cfg(test)]
mod tests {
    use super::{Path, PathBuilder, area, coverage};
    use crate::geometry::{Rect, point, px};

    fn path(mut builder: PathBuilder, points: &[(f32, f32)]) -> Path {
        for (index, (x, y)) in points.iter().enumerate() {
            let at = point(px(*x), px(*y));
            match index {
                0 => builder.move_to(at),
                _ => builder.line_to(at),
            }
        }
        builder.build().unwrap()
    }

    #[test]
    fn a_square_covers_its_pixels() {
        let square = [(1., 1.), (3.5, 1.), (3.5, 3.), (1., 3.)];
        let edges = path(PathBuilder::fill(), &square).edges(1.);
        assert_eq!(area(&edges), Rect::new(1., 1., 4., 3.));
        let at = |x, y| coverage(&edges, (x, y));
        assert_eq!(at(2.5, 2.5), 1.);
        assert_eq!(at(3.5, 1.5), 0.5);
        assert_eq!(at(0.5, 1.5), 0.);
        assert_eq!(at(2.5, 3.5), 0.);
    }

    #[test]
    fn a_line_is_as_wide_as_asked() {
        let edges = path(PathBuilder::stroke(px(2.)), &[(0., 5.), (10., 5.)]).edges(2.);
        assert_eq!(area(&edges), Rect::new(0., 8., 20., 12.));
        assert_eq!(coverage(&edges, (10.5, 9.5)), 1.);
        assert_eq!(coverage(&edges, (10.5, 12.5)), 0.);
    }

    #[test]
    fn corners_are_pointed() {
        let hook = path(PathBuilder::stroke(px(2.)), &[(0., 0.), (4., 4.), (8., 0.)]);
        let lowest = area(&hook.edges(100.)).bottom;
        assert!((lowest / 100. - 4. - 2f32.sqrt()).abs() < 0.02, "{lowest}");
        assert!(PathBuilder::fill().build().is_err());
    }
}
