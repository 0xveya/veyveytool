//! Where windows and pieces are, for pictures of any size.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How large something can be made.
pub const SCALES: [f32; 2] = [0.7, 2.];
/// How far everything stays from the edges when it snaps to them.
pub const MARGIN: f32 = 16.;
/// Between two that snap to each other.
pub const GAP: f32 = 8.;
/// From how far away it snaps.
const REACH: f32 = 10.;

/// Sizes and places are for a game that is 1080 pixels high.
pub(crate) fn unit(display: [f32; 2]) -> f32 {
    // Small windows still get text that can be read.
    (display[1] / 1080.).max(0.75)
}

/// What an offset counts from, so that it stays there when the picture or the
/// content gets another size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    #[default]
    Start,
    Middle,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Along {
    pub side: Side,
    pub by: f32,
}

impl Along {
    pub const fn start(by: f32) -> Self {
        let side = Side::Start;
        Self { side, by }
    }

    pub const fn end(by: f32) -> Self {
        let side = Side::End;
        Self { side, by }
    }

    /// Where something of this size starts. Never outside.
    fn at(self, size: f32, room: f32, unit: f32) -> f32 {
        let by = if self.by.is_finite() { self.by } else { 0. } * unit;
        let at = match self.side {
            Side::Start => by,
            Side::Middle => (room - size) / 2. + by,
            Side::End => room - size - by,
        };
        at.clamp(0., (room - size).max(0.))
    }

    /// The other way round: from the side it's nearest to.
    fn of(at: f32, size: f32, room: f32, unit: f32) -> Self {
        let at = at.clamp(0., (room - size).max(0.));
        let (before, after) = (at, room - size - at);
        let off = at - (room - size) / 2.;
        let (side, by) = if off.abs() < before.min(after) {
            (Side::Middle, off)
        } else if before <= after {
            (Side::Start, before)
        } else {
            (Side::End, after)
        };
        // Whole numbers, so that a file with them can be read.
        let by = (by / unit).round();
        Self { side, by }
    }
}

fn one() -> f32 {
    1.
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Place {
    #[serde(default)]
    pub x: Along,
    #[serde(default)]
    pub y: Along,
    #[serde(default = "one")]
    pub scale: f32,
    /// A window that only shows its title.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_folded: bool,
}

impl Place {
    pub const fn new(x: Along, y: Along) -> Self {
        Self {
            x,
            y,
            scale: 1.,
            is_folded: false,
        }
    }

    pub(crate) fn at(&self, size: [f32; 2], display: [f32; 2]) -> [f32; 2] {
        let unit = unit(display);
        [
            self.x.at(size[0], display[0], unit),
            self.y.at(size[1], display[1], unit),
        ]
    }

    pub(crate) fn put(&mut self, at: [f32; 2], size: [f32; 2], display: [f32; 2]) {
        let unit = unit(display);
        self.x = Along::of(at[0], size[0], display[0], unit);
        self.y = Along::of(at[1], size[1], display[1], unit);
    }

    /// Its scale, whatever a file says.
    pub(crate) fn scale(&self) -> f32 {
        if self.scale.is_finite() {
            self.scale.clamp(SCALES[0], SCALES[1])
        } else {
            1.
        }
    }
}

/// Everything that isn't where it is by default, by name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Arrangement {
    pub windows: BTreeMap<String, Place>,
    pub pieces: BTreeMap<String, Place>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Area {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Area {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            min: [x, y],
            max: [x + width, y + height],
        }
    }

    /// With its edges between two pixels, where they're sharp.
    pub fn sharp(self) -> Self {
        Self {
            min: self.min.map(f32::round),
            max: self.max.map(f32::round),
        }
    }

    pub fn size(&self) -> [f32; 2] {
        [0, 1].map(|axis| self.max[axis] - self.min[axis])
    }

    pub fn has(&self, at: [f32; 2]) -> bool {
        (0..2).all(|axis| (self.min[axis]..self.max[axis]).contains(&at[axis]))
    }

    /// Where text of this size starts so that it's in the middle from top to
    /// bottom.
    pub fn line(&self, size: f32) -> f32 {
        (self.min[1] + self.max[1] - size) / 2.
    }

    pub fn middle(&self) -> [f32; 2] {
        [0, 1].map(|axis| (self.min[axis] + self.max[axis]) / 2.)
    }
}

/// Where something that is moved to `at` ends up: at an edge or the middle of
/// the picture, or in line with something else or beside it, if one of them
/// is near.
pub(crate) fn snap(at: [f32; 2], size: [f32; 2], others: &[Area], display: [f32; 2]) -> [f32; 2] {
    let unit = unit(display);
    let (margin, gap, reach) = (MARGIN * unit, GAP * unit, REACH * unit);
    [0, 1].map(|axis| {
        let (at, size, room) = (at[axis], size[axis], display[axis]);
        let edges = [margin, (room - size) / 2., room - size - margin];
        let beside = others.iter().flat_map(|other| {
            let (min, max) = (other.min[axis], other.max[axis]);
            [min, max - size, max + gap, min - gap - size]
        });
        (edges.into_iter().chain(beside))
            .filter(|to| (to - at).abs() <= reach)
            .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
            .unwrap_or(at)
            .clamp(0., (room - size).max(0.))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: [f32; 2] = [1920., 1080.];

    #[test]
    fn a_place_stays_at_its_side_in_a_picture_of_another_size() {
        let mut place = Place::new(Along::default(), Along::default());
        place.put([1920. - 300. - 20., 30.], [300., 100.], HD);
        assert_eq!((place.x, place.y), (Along::end(20.), Along::start(30.)));
        let at = place.at([600., 200.], [3840., 2160.]);
        assert_eq!(at, [3840. - 600. - 40., 60.]);
        place.put([810., 500.], [300., 100.], HD);
        assert_eq!((place.x.side, place.x.by), (Side::Middle, 0.));
    }

    #[test]
    fn nothing_gets_out_of_the_picture() {
        for by in [-1e9, 5000., f32::NAN, f32::INFINITY] {
            for side in [Side::Start, Side::Middle, Side::End] {
                let along = Along { side, by };
                let place = Place::new(along, along);
                for (size, display) in [([300., 100.], HD), ([900., 500.], [640., 360.])] {
                    let at = place.at(size, display);
                    for axis in 0..2 {
                        let most = (display[axis] - size[axis]).max(0.);
                        assert!((0. ..=most).contains(&at[axis]), "{along:?}");
                    }
                }
            }
        }
        let place = Place {
            scale: f32::NAN,
            ..Place::new(Along::default(), Along::default())
        };
        assert_eq!(place.scale(), 1.);
    }

    #[test]
    fn it_snaps_to_edges_and_to_others() {
        let other = Area::new(500., 200., 300., 100.);
        let snap = |at| super::snap(at, [200., 50.], &[other], HD);
        assert_eq!(snap([10., 1012.]), [16., 1014.]);
        assert_eq!(snap([865., 700.]), [860., 700.]);
        // In line with its left edge, below it.
        assert_eq!(snap([506., 303.]), [500., 308.]);
        // Beside it, and in line with its lower edge.
        assert_eq!(snap([800., 255.]), [808., 250.]);
        assert_eq!(snap([1000., 700.]), [1000., 700.]);
    }
}
