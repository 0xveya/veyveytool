//! What carries, stops or throws the player besides what they do themselves.
use crate::{
    capsule::{Capsule, closest_shares},
    moving::Stand,
};
use glam::Vec3;

/// A part of a boss's body, in the space of its model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limb {
    pub shape: Capsule,
    /// Whether the player can't go through it.
    pub blocks: bool,
}

/// A limb that blocks, a frame ago and now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub before: Capsule,
    pub now: Capsule,
}

impl Moved {
    /// From the space of the model to the world.
    pub fn placed(&self, before: &Stand, now: &Stand) -> Self {
        let placed = |shape: Capsule, at: &Stand| Capsule {
            ends: shape.ends.map(|end| at.place + at.turned(end)),
            ..shape
        };
        Self {
            before: placed(self.before, before),
            now: placed(self.now, now),
        }
    }
}

/// The step of a player among the limbs of a boss. A limb stops whoever goes into it, and
/// takes them along when it moves towards them. `lasts` is how much longer the step takes
/// than the limbs took to move.
pub fn carried(place: Vec3, way: Vec3, limbs: impl Iterator<Item = Moved>, lasts: f32) -> Vec3 {
    /// The player's body as a capsule, measured in recorded fights.
    const LOW: f32 = 0.45;
    const HIGH: f32 = 1.3;
    const RADIUS: f32 = 0.45;
    /// Limbs further away can't be reached in a frame.
    const NEAR: f32 = 1.2;
    /// A limb that is this straight above or below doesn't stop anyone.
    const LEVEL: f32 = 0.05;
    /// How much of a gap counts when a limb is almost above, at least.
    const SLANT: f32 = 0.2;
    /// Going around one limb can lead into another.
    const PASSES: usize = 4;
    let body = [LOW, HIGH].map(|height| place + Vec3::Y * height);
    // The way out of each limb, and how far the player has to go there at least.
    let limbs = limbs.filter_map(|Moved { before, now }| {
        let [on_body, on_limb] = closest_shares(body, now.ends);
        let at = |shape: &Capsule| shape.ends[0].lerp(shape.ends[1], on_limb);
        let apart = body[0].lerp(body[1], on_body) - at(&now);
        let gap = apart.length() - now.radius - RADIUS;
        let out = apart.normalize_or_zero().with_y(0.);
        let level = out.length();
        if gap >= NEAR || level <= LEVEL {
            return None;
        }
        let out = out / level;
        let moved = (at(&now) - at(&before)).dot(out) * lasts;
        Some((out, moved.max(0.) - gap.max(0.) / level.max(SLANT)))
    });
    let limbs: Vec<(Vec3, f32)> = limbs.collect();
    let mut way = way;
    for _ in 0..PASSES {
        let before = way;
        for (out, least) in &limbs {
            way += *out * (least - way.dot(*out)).max(0.);
        }
        if way.distance_squared(before) < 1e-12 {
            break;
        }
    }
    way
}

/// How far a hit throws someone, and for how many seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Throw {
    /// In metres, when the attacker looks straight at the other.
    pub distance: f32,
    /// They go at an even speed for so long, and then slow down until they stand.
    pub holds: f32,
    pub slows: f32,
}

/// Someone who is being thrown by a hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    /// In metres per second, as long as it is even.
    speed: Vec3,
    throw: Throw,
    /// How many seconds pass until it begins, and since then.
    waits: f32,
    since: f32,
}

impl Push {
    /// Throws who is at `hit` away from the attacker, after some seconds.
    pub fn away(throw: Throw, attacker: Stand, hit: Vec3, waits: f32) -> Self {
        /// It goes at least this share of the distance.
        const LEAST: f32 = 0.4;
        let away = (hit - attacker.place).normalize_or_zero();
        let ahead = away.x * attacker.facing.sin() + away.z * attacker.facing.cos();
        let distance = throw.distance * ahead.max(LEAST);
        let speed = distance / (throw.holds + throw.slows / 2.);
        Self {
            speed: away.with_y(0.).normalize_or_zero() * speed,
            throw,
            waits,
            since: 0.,
        }
    }

    /// Throws the attacker back instead.
    pub fn back(self) -> Self {
        Self {
            speed: -self.speed,
            ..self
        }
    }

    /// The part of it that falls into the next seconds.
    pub fn step(&mut self, seconds: f32) -> Vec3 {
        /// Times aren't exact.
        const EDGE: f32 = 1e-6;
        self.waits -= seconds;
        if self.waits > EDGE {
            return Vec3::ZERO;
        }
        let from = self.since;
        self.since += seconds;
        let Throw { holds, slows, .. } = self.throw;
        if slows <= 0. {
            // It ends with a whole frame.
            return match from < holds - EDGE {
                true => self.speed * seconds,
                false => Vec3::ZERO,
            };
        }
        let gone = |since: f32| {
            let slower = (since - holds).clamp(0., slows);
            since.min(holds) + slower - slower * slower / (2. * slows)
        };
        self.speed * (gone(self.since) - gone(from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A limb that stands upright beside the player, 0.5 m thick, and moved to there.
    fn limb(from: f32, to: f32) -> Moved {
        let at = |x| Capsule {
            ends: [Vec3::new(x, 0., 0.), Vec3::new(x, 2., 0.)],
            radius: 0.5,
        };
        Moved {
            before: at(from),
            now: at(to),
        }
    }

    fn near(found: Vec3, expected: Vec3) {
        assert!(found.distance(expected) < 1e-4, "{found} isn't {expected}");
    }

    #[test]
    fn a_limb_stops_or_carries_the_player() {
        let step = |way, limb| carried(Vec3::ZERO, way, [limb].into_iter(), 1.);
        // Both are 0.95 m thick together, so 0.05 m are left. The rest of the step goes along
        // the limb.
        let way = Vec3::new(0.2, 0., 0.1);
        near(step(way, limb(1., 1.)), Vec3::new(0.05, 0., 0.1));
        // It came 0.3 m closer, of which the gap takes 0.05 m.
        near(step(Vec3::ZERO, limb(1.3, 1.)), Vec3::new(-0.25, 0., 0.));
        // One that goes away takes nobody with it, and one far away does nothing.
        near(step(Vec3::ZERO, limb(0.7, 1.)), Vec3::ZERO);
        near(step(way, limb(9., 5.)), way);
        // A step that lasts twice as long takes them twice as far.
        let longer = carried(Vec3::ZERO, Vec3::ZERO, [limb(1.3, 1.)].into_iter(), 2.);
        near(longer, Vec3::new(-0.55, 0., 0.));
    }

    #[test]
    fn a_limb_above_the_player_stops_nobody() {
        let mut above = limb(0., 0.);
        for shape in [&mut above.before, &mut above.now] {
            shape.ends = [Vec3::Y * 2., Vec3::Y * 3.];
        }
        let way = Vec3::new(0.2, 0., 0.);
        near(carried(Vec3::ZERO, way, [above].into_iter(), 1.), way);
    }

    /// How far a push goes in each tenth of a second.
    fn goes(mut push: Push) -> [Vec3; 5] {
        [(); 5].map(|()| push.step(0.1))
    }

    #[test]
    fn a_hit_throws_evenly_and_then_slows_down() {
        let throw = Throw {
            distance: 2.,
            holds: 0.1,
            slows: 0.2,
        };
        let attacker = Stand::default();
        // The attacker looks along `z`, straight at them. 2 m in 0.1 s and half of 0.2 s are
        // 10 m/s, of which three and one quarters of 0.1 s are left while they slow down.
        let ahead = goes(Push::away(throw, attacker, Vec3::Z * 3., 0.));
        for (found, expected) in ahead.into_iter().zip([1., 0.75, 0.25, 0., 0.]) {
            near(found, Vec3::Z * expected);
        }
        // Behind the attacker they still go 0.4 times as far, and here a tenth later.
        let behind = goes(Push::away(throw, attacker, Vec3::Z * -3., 0.15));
        for (found, expected) in behind.into_iter().zip([0., 0.4, 0.3, 0.1, 0.]) {
            near(found, Vec3::Z * -expected);
        }
    }

    #[test]
    fn a_hit_of_the_player_pushes_them_back_in_whole_frames() {
        let throw = Throw {
            distance: 0.9,
            holds: 0.15,
            slows: 0.,
        };
        let back = Push::away(throw, Stand::default(), Vec3::Z, 0.).back();
        // 6 m/s for the two frames that it touches.
        for (found, expected) in goes(back).into_iter().zip([0.6, 0.6, 0., 0., 0.]) {
            near(found, Vec3::Z * -expected);
        }
    }
}
