//! The ground that an attack goes over, seen from above.
use gpui_kit::RenderImage;
use std::{ops::Range, sync::Arc};
use veyveytool_inspector::model::Vec2;

/// What is higher than this above the ground goes over the player, in metres.
const LOW: f32 = 2.3;
/// How long the ground that something is over counts as where it is now, in seconds.
const NOW: f32 = 0.03;
/// How strong it is there, and where it was before.
const STRONG: u8 = 0xa0;
const FAINT: u8 = 0x48;
/// Into how many cells the longer side is divided.
const CELLS: f32 = 800.;
/// They are at least this large, in metres.
const SMALLEST: f32 = 0.02;
/// The cell was never gone over.
const NEVER: u16 = u16::MAX;
/// After this long without anything something new begins, in seconds.
const APART: f32 = 0.1;

/// What something that hits is over at a moment: everything within `radius` of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Print {
    /// In seconds.
    pub at: f32,
    /// To the right and ahead.
    pub ends: [Vec2; 2],
    pub radius: f32,
}

impl Print {
    /// Of a capsule, whose ends come with their heights above the ground. `None` when all of it
    /// is over the player.
    pub fn new(at: f32, mut ends: [(Vec2, f32); 2], radius: f32) -> Option<Self> {
        ends.sort_by(|a, b| a.1.total_cmp(&b.1));
        let [(low, height), (high, top)] = ends;
        let above = height - LOW;
        if above >= radius {
            return None;
        }
        // How wide it is where it is low enough, if only its bottom is.
        let wide = (radius * radius - above.max(0.).powi(2)).sqrt();
        // It goes on until its bottom is over the player.
        let end = match top - LOW < radius {
            true => high,
            false => {
                let along = (high - low) * (radius - above) / (top - height);
                let long = along.length();
                low + along.normalize_or_zero() * (long - wide).max(0.)
            }
        };
        Some(Self {
            at,
            ends: [low, end],
            radius: wide,
        })
    }

    fn reaches(&self, place: Vec2) -> bool {
        let [from, to] = self.ends;
        let along = to - from;
        let long = along.length_squared();
        let part = match long > 0. {
            true => ((place - from).dot(along) / long).clamp(0., 1.),
            false => 0.,
        };
        place.distance_squared(from + along * part) <= self.radius * self.radius
    }

    /// The corner that is the least to the right and ahead, and the opposite one.
    fn area(&self) -> [Vec2; 2] {
        let [from, to] = self.ends;
        [from.min(to) - self.radius, from.max(to) + self.radius]
    }
}

/// Everything that an attack goes over, with when it does.
pub struct Ground {
    /// In the order of time.
    swings: Vec<Swing>,
    area: [Vec2; 2],
    /// How large a cell is, in metres.
    cell: f32,
    /// How many cells there are to the right and ahead.
    size: [usize; 2],
}

/// What comes without a pause.
struct Swing {
    /// In the order of time.
    prints: Vec<Print>,
    /// The first print in each cell. The first row is the one that is the furthest ahead.
    first: Vec<u16>,
}

/// What is shown at some time.
#[derive(Clone, Debug, PartialEq)]
pub struct Until {
    /// The place of the swing.
    swing: usize,
    /// Those of its prints that are there right then. All before them were.
    now: Range<usize>,
}

impl Ground {
    /// `None` when there is nothing.
    pub fn new(mut prints: Vec<Print>) -> Option<Self> {
        prints.sort_by(|a, b| a.at.total_cmp(&b.at));
        let areas = prints.iter().map(Print::area);
        let [low, high] = areas.reduce(|[low, high], [other_low, other_high]| {
            [low.min(other_low), high.max(other_high)]
        })?;
        let cell = ((high - low).max_element() / CELLS).max(SMALLEST);
        // The outermost cells stay empty, so that there are no hard edges.
        let low = low - 2. * cell;
        let size = ((high - low) / cell).ceil() + 2.;
        let mut ground = Self {
            swings: Vec::new(),
            area: [low, low + size * cell],
            cell,
            size: [size.x as usize, size.y as usize],
        };
        let swings = prints.chunk_by(|one, next| next.at - one.at <= APART);
        let swings = swings.map(|prints| {
            let mut first = vec![NEVER; size.x as usize * size.y as usize];
            for (nth, print) in prints.iter().enumerate().take(usize::from(NEVER)) {
                ground.cells(print, |cell| {
                    if first[cell] == NEVER {
                        first[cell] = nth as u16;
                    }
                });
            }
            let prints = prints.to_vec();
            Swing { prints, first }
        });
        ground.swings = swings.collect();
        Some(ground)
    }

    /// The corner that is the least to the right and ahead, and the opposite one.
    pub fn area(&self) -> [Vec2; 2] {
        self.area
    }

    /// How many cells there are to the right.
    pub fn across(&self) -> usize {
        self.size[0]
    }

    /// Goes through the places of all cells that something is over.
    fn cells(&self, print: &Print, mut each: impl FnMut(usize)) {
        let [low, high] = print.area();
        let [corner, _] = self.area;
        let from = ((low - corner) / self.cell).floor().max(Vec2::ZERO);
        let until = ((high - corner) / self.cell).ceil();
        let [across, deep] = self.size;
        for ahead in from.y as usize..(until.y as usize).min(deep) {
            for right in from.x as usize..(until.x as usize).min(across) {
                let middle = Vec2::new(right as f32 + 0.5, ahead as f32 + 0.5);
                if print.reaches(corner + middle * self.cell) {
                    each((deep - 1 - ahead) * across + right);
                }
            }
        }
    }

    /// What the last swing that began went over until some time. `None` before the first one.
    /// Two times with the same have the same picture.
    pub fn until(&self, time: f32) -> Option<Until> {
        let begun = |swing: &Swing| swing.prints[0].at <= time;
        let swing = self.swings.partition_point(begun).checked_sub(1)?;
        let prints = &self.swings[swing].prints;
        let before = |time: f32| prints.partition_point(|print| print.at <= time);
        let now = before(time - NOW)..before(time);
        Some(Until { swing, now })
    }

    /// When that swing began, in seconds.
    pub fn begun(&self, shown: &Until) -> f32 {
        self.swings[shown.swing].prints[0].at
    }

    /// How strong each cell is.
    fn strengths(&self, shown: &Until) -> Vec<u8> {
        let swing = &self.swings[shown.swing];
        let is_over = |first: &u16| usize::from(*first) < shown.now.end;
        let cells = swing.first.iter();
        let cells = cells.map(|first| if is_over(first) { FAINT } else { 0 });
        let mut cells: Vec<u8> = cells.collect();
        for print in &swing.prints[shown.now.clone()] {
            self.cells(print, |cell| cells[cell] = STRONG);
        }
        cells
    }

    pub fn picture(&self, shown: &Until, color: u32) -> Option<Arc<RenderImage>> {
        let [_, r, g, b] = color.to_be_bytes();
        let cells = self.strengths(shown).into_iter();
        // The order that gpui wants.
        let pixels = cells.flat_map(|strength| [b, g, r, strength]).collect();
        let [across, deep] = self.size.map(|cells| cells as u32);
        let picture = image::RgbaImage::from_raw(across, deep, pixels)?;
        Some(Arc::new(RenderImage::new([image::Frame::new(picture)])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_is_covered_where_and_when_something_was_over_it() {
        let print = |at, right, ahead| {
            let place = (Vec2::new(right, ahead), 1.);
            Print::new(at, [place; 2], 0.5).unwrap()
        };
        // First at the left and near, then at the right and far ahead. Later it hits again.
        let prints = vec![print(1.09, 3., 6.), print(1., -1., 2.), print(2., 0., 0.)];
        let ground = Ground::new(prints).unwrap();
        let [low, high] = ground.area();
        let at = |time, right: f32, ahead: f32| {
            let part = (Vec2::new(right, ahead) - low) / (high - low);
            let [across, deep] = ground.size;
            // The first row of a picture is its top.
            let column = (part.x * across as f32) as usize;
            let line = ((1. - part.y) * deep as f32) as usize;
            ground.strengths(&ground.until(time).unwrap())[line * across + column]
        };
        let all = |time| [at(time, -1., 2.), at(time, 3., 6.), at(time, 0., 0.)];
        assert_eq!(ground.until(0.9), None);
        assert_eq!(all(1.01), [STRONG, 0, 0]);
        assert_eq!(all(1.06), [FAINT, 0, 0]);
        assert_eq!(all(1.09), [FAINT, STRONG, 0]);
        // Within half a metre, and nowhere else.
        assert_eq!([at(1.5, 3.45, 6.), at(1.5, 3.4, 6.4)], [FAINT, 0]);
        assert_eq!([at(1.5, -1., 6.), at(1.5, 3., 2.)], [0, 0]);
        // What was before the pause is over.
        assert_eq!(all(2.5), [0, 0, FAINT]);
    }

    #[test]
    fn what_goes_over_the_player_covers_nothing() {
        let blade = |heights: [f32; 2]| {
            let [near, far] = heights;
            let ends = [(Vec2::ZERO, near), (Vec2::new(0., 4.), far)];
            Print::new(0., ends, 0.5).map(|print| (print.ends[1].y, print.radius))
        };
        // The other end of the line, and how far around it.
        let is = |heights, end: f32, radius: f32| {
            let (seen_end, seen_radius) = blade(heights).unwrap();
            let is_it = (seen_end - end).abs() < 1e-3 && (seen_radius - radius).abs() < 1e-3;
            assert!(is_it, "{heights:?}: {seen_end} {seen_radius}");
        };
        is([1., 2.], 4., 0.5);
        assert_eq!(blade([3., 5.]), None);
        // It goes up from the hand. 3 m ahead even its bottom is over them.
        is([1.3, 3.3], 2.5, 0.5);
        is([2.6, 3.6], 0.4, 0.4);
        // Level above them, all of it touches them with its bottom.
        is([2.6, 2.6], 4., 0.4);
        is([1.8, 2.6], 4., 0.5);
    }
}
