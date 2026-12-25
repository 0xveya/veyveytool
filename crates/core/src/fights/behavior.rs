//! What a boss does after an attack, and from where it picks one.
use super::attacks::{Attack, Attacks, Which};
use std::{cmp::Reverse, collections::BTreeMap, f32::consts::FRAC_PI_4};
use veyveytool_fights::share::Share;

/// Where a ring around the boss ends and the next one begins, in metres.
pub const RINGS: [f32; 2] = [3., 6.];

/// What makes an act more likely is only worth knowing when the boss then uses it
/// this often.
const OFTEN: f32 = 0.3;

/// A quarter of the ground around a boss, by where it faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Front,
    Right,
    Behind,
    Left,
}

pub const SIDES: [Side; 4] = [Side::Front, Side::Right, Side::Behind, Side::Left];

/// Where the player was when a boss picked an act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub side: Side,
    /// Counts the [`RINGS`] that end closer to the boss.
    pub ring: usize,
}

impl Spot {
    /// `distance` in metres, `angle` in radians from where the boss faces, positive
    /// to its right.
    pub fn new(distance: f32, angle: f32) -> Self {
        let side = match angle.abs() {
            angle if angle <= FRAC_PI_4 => Side::Front,
            angle if angle >= 3. * FRAC_PI_4 => Side::Behind,
            _ if angle > 0. => Side::Right,
            _ => Side::Left,
        };
        Self {
            side,
            ring: RINGS.iter().filter(|ring| distance > **ring).count(),
        }
    }
}

/// The act that a boss picked after another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Next {
    pub act: u8,
    pub spot: Spot,
    /// Whether the player drank from a flask before the boss picked it, and after
    /// the attack before began.
    pub drank: bool,
}

/// What can make an act more likely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Drank,
    Behind,
    /// The player was in this ring, see [`Spot`].
    Ring(usize),
}

const WHYS: [Why; 5] = [
    Why::Drank,
    Why::Behind,
    Why::Ring(0),
    Why::Ring(1),
    Why::Ring(2),
];

impl Why {
    fn has(self, next: &Next) -> bool {
        match self {
            Self::Drank => next.drank,
            Self::Behind => next.spot.side == Side::Behind,
            Self::Ring(ring) => next.spot.ring == ring,
        }
    }
}

/// How often an act came next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Followed {
    pub act: u8,
    pub share: Share,
    /// What makes it more likely than it otherwise is, with how often it came next
    /// then.
    pub why: Option<(Why, Share)>,
}

impl Attack {
    /// What came after the uses in question, the most common act first. Leaves out
    /// what a practice tool made the boss do.
    pub fn followed(&self, which: Which) -> Vec<Followed> {
        let nexts: Vec<Next> = self
            .uses
            .iter()
            .filter(|one| which.has(one))
            .filter_map(|one| one.next)
            .collect();
        let share = |act: u8, which: &dyn Fn(&Next) -> bool| {
            let mut share = Share::default();
            for next in nexts.iter().filter(|next| which(next)) {
                share.add(next.act == act);
            }
            share
        };
        let mut acts: BTreeMap<u8, Share> = BTreeMap::new();
        for next in &nexts {
            acts.entry(next.act)
                .or_insert_with(|| share(next.act, &|_| true));
        }
        let mut followed: Vec<Followed> = acts
            .into_iter()
            .map(|(act, all)| {
                let surely = |why: &(Why, Share)| why.1.likely().map_or(0., |likely| likely.0);
                let often = |why: &(Why, Share)| why.1.share() >= Some(OFTEN);
                // It has to be more likely even if it was lucky and the others weren't.
                let more = |why: &(Why, Share)| {
                    let others = share(act, &|next| !why.0.has(next));
                    others.likely().is_some_and(|others| surely(why) > others.1)
                };
                let why = WHYS
                    .into_iter()
                    .map(|why| (why, share(act, &|next| why.has(next))))
                    .filter(|why| often(why) && more(why))
                    .max_by(|a, b| surely(a).total_cmp(&surely(b)));
                Followed {
                    act,
                    share: all,
                    why,
                }
            })
            .collect();
        followed.sort_by_key(|one| Reverse(one.share.some));
        followed
    }

    /// How often a practice tool made the boss use it.
    pub fn forced(&self) -> usize {
        self.uses.iter().filter(|one| one.forced).count()
    }
}

impl Attacks {
    /// How often the boss picked an act when the player was in each place, out of
    /// everything it picked itself: by [`SIDES`], and then by ring.
    pub fn positions(&self, act: u8) -> [[Share; RINGS.len() + 1]; SIDES.len()] {
        let mut shares = <[[Share; RINGS.len() + 1]; SIDES.len()]>::default();
        for attack in &self.met {
            for one in attack.uses.iter().filter(|one| !one.forced) {
                shares[one.spot.side as usize][one.spot.ring].add(attack.act == act);
            }
        }
        shares
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn the_ground_is_told_apart_by_where_the_boss_faces() {
        let spot = |distance, angle| {
            let spot = Spot::new(distance, angle);
            (spot.side, spot.ring)
        };
        assert_eq!(spot(1., 0.2), (Side::Front, 0));
        assert_eq!(spot(4., PI / 2.), (Side::Right, 1));
        assert_eq!(spot(7., -PI / 2.), (Side::Left, 2));
        // Straight behind is as far to the left as to the right.
        assert_eq!(spot(1., 3.), (Side::Behind, 0));
        assert_eq!(spot(1., -3.), (Side::Behind, 0));
    }
}
