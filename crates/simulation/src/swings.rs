//! How close every swing of a boss came to the player.
use crate::{
    body::{PARTS, Protection},
    capsule::Capsule,
    turning::{self, Turn, Turning},
};
use glam::{Mat4, Quat, Vec2, Vec3};
use std::collections::HashMap;
use veyveytool_fights::Ticks;

/// Someone in one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Figure {
    pub place: Vec3,
    /// In radians, where 0 looks along `z`.
    pub facing: f32,
    pub animation: u32,
    /// Seconds into the animation.
    pub time: f32,
}

impl Figure {
    /// From the space of the model to the world.
    pub fn matrix(&self) -> Mat4 {
        self.stand().matrix()
    }

    /// The same for a boss that fights `player`.
    pub(crate) fn placed(&self, files: &impl Files, player: &Self) -> Mat4 {
        match files.leans() {
            true => self.matrix_towards(player.place),
            false => self.matrix(),
        }
    }

    /// The same for someone who leans with the slope between their feet and those of `other`.
    fn matrix_towards(&self, other: Vec3) -> Mat4 {
        /// Closer than this, a step under the feet would count as a slope.
        const FAR: f32 = 2.;
        let place = self.matrix();
        let to = place.inverse().transform_point3(other);
        let along = Vec3::new(to.x, 0., to.z);
        if along.length() <= FAR {
            return place;
        }
        let lean = Quat::from_rotation_arc(along.normalize(), to.normalize());
        place * Mat4::from_quat(lean)
    }

    /// The parts of the player's body in the world.
    pub(crate) fn body(&self, files: &impl Files) -> [Capsule; PARTS.len()] {
        let body = files.body(self.animation, self.time);
        body.map(|part| part.placed(&self.matrix()))
    }

    /// Where `other` is on the ground when this one looks straight ahead: how far to the
    /// right and how far ahead, in metres.
    pub fn sees(&self, other: Vec3) -> Vec2 {
        seen(&self.matrix().inverse(), other)
    }

    /// How far `other` is up and to the right of straight ahead, in degrees.
    fn angles_to(&self, other: Vec3) -> [f32; 2] {
        let to = self.matrix().inverse().transform_point3(other);
        let up = to.y.atan2(to.x.hypot(to.z));
        [up, (-to.x).atan2(-to.z)].map(f32::to_degrees)
    }
}

/// How far to the right and how far ahead of someone a place is. `inside` goes from the
/// world to the space of their model.
pub fn seen(inside: &Mat4, place: Vec3) -> Vec2 {
    let place = inside.transform_point3(place);
    Vec2::new(-place.x, -place.z)
}

/// The place on the ground in the space of someone's model that is this far to the right and
/// ahead of them.
pub(crate) fn unseen(place: Vec2) -> Vec3 {
    Vec3::new(-place.x, 0., -place.y)
}

/// A boss and the player at the same time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub at: Ticks,
    pub boss: Figure,
    pub player: Figure,
    pub protection: Protection,
    /// During a dodge, how the player was right before it began.
    pub undodged: Option<Figure>,
}

/// An event of an animation with which a boss can hit someone.
#[derive(Clone, Debug, PartialEq)]
pub struct Strike {
    /// Seconds into the animation.
    pub from: f32,
    pub until: f32,
    /// Of the strikes that want the same slot, only the first one happens.
    pub slot: Option<i32>,
    /// The state that the boss has to be in for it, or 0.
    pub state: u16,
    /// The number of its attack.
    pub attack: u32,
    pub ignores_dodges: bool,
    /// Whether it goes through whoever is in the air.
    pub spares_jumps: bool,
}

/// What the game's files have about a boss and the player.
pub trait Files {
    fn strikes(&self, animation: u32) -> &[Strike];

    /// The events that turn the boss.
    fn turning(&self, animation: u32) -> &[turning::Event];

    /// Whether the boss leans with the slope of the ground.
    fn leans(&self) -> bool {
        false
    }

    /// The hitboxes of one of the strikes at some time of the animation, in the space of the
    /// boss's model, which is turned like that. Always in the same order.
    fn hitboxes(&self, animation: u32, strike: usize, time: f32, turns: &[Turn]) -> Vec<Capsule>;

    /// The parts of the player's body in the space of their model.
    fn body(&self, animation: u32, time: f32) -> [Capsule; PARTS.len()];
}

/// One strike, from when it began until it was over.
#[derive(Clone, Debug, PartialEq)]
pub struct Swing {
    pub from: Ticks,
    pub until: Ticks,
    pub animation: u32,
    /// The place of the strike in the animation.
    pub strike: usize,
    pub attack: u32,
    /// The room between it and what it could have hit, in metres, where they were closest.
    /// Below 0 it hit. `None` when nothing could be hit all the time.
    pub gap: Option<f32>,
    /// The same for the whole body, also while nothing could hit it.
    pub gap_to_all: f32,
    /// The same if the player hadn't dodged, but stayed as they were.
    pub gap_undodged: f32,
    /// Where the player was when it began, in radians from where the boss faces, positive to
    /// its right.
    pub angle: f32,
}

/// Frames that are further apart don't follow each other: 0.1 s.
const TOGETHER: Ticks = 1_000_000;
/// A swing is over when it wasn't there for that long: 0.05 s.
const OVER: Ticks = 500_000;

/// Turns the boss for a frame, in which it looks at where the player was in the one `before`.
pub(crate) fn turn_on(
    turning: &mut Turning,
    files: &impl Files,
    before: Option<(Ticks, [Figure; 2])>,
    now: (Ticks, [Figure; 2]),
) {
    let (at, [boss, _]) = now;
    let (last, [seen_from, player]) = before.unwrap_or(now);
    turning.step(
        (at.saturating_sub(last) as f32 / 1e7).min(0.2),
        seen_from.angles_to(player.place),
        files.turning(boss.animation),
        boss.time,
    );
}

/// Which strikes happen at `time`, by their places, when the frame before was at `before`.
pub(crate) fn striking(strikes: &[Strike], before: f32, time: f32) -> Vec<usize> {
    let mut slots: Vec<(i32, u16)> = Vec::new();
    let mut found = Vec::new();
    for (place, strike) in strikes.iter().enumerate() {
        // It goes on for one frame after its end.
        if strike.from > time || strike.until <= before {
            continue;
        }
        if let Some(slot) = strike.slot {
            // One for another state can be the one that didn't happen.
            let takes = |state: u16| state == 0 || state == strike.state;
            if slots
                .iter()
                .any(|(other, state)| *other == slot && takes(*state))
            {
                continue;
            }
            slots.push((slot, strike.state));
        }
        found.push(place);
    }
    found
}

/// Every swing in some frames of one fight, in the order in which they began.
pub fn swings(frames: &[Frame], files: &impl Files, mut turning: Turning) -> Vec<Swing> {
    let mut swings: Vec<Swing> = Vec::new();
    // Those that go on, by their places.
    let mut open: Vec<usize> = Vec::new();
    // The hitboxes of the frame before, by the slot or the place of a strike, and its attack.
    let mut earlier: HashMap<(bool, i32, u32), Vec<Capsule>> = HashMap::new();
    let mut last: Option<&Frame> = None;
    for frame in frames {
        let boss = frame.boss;
        let follows = last.filter(|last| frame.at.saturating_sub(last.at) < TOGETHER);
        let same = follows.map(|last| last.boss);
        let same = same.filter(|last| last.animation == boss.animation && last.time <= boss.time);
        let before = same.map_or(boss.time, |last| last.time);
        let both = |frame: &Frame| (frame.at, [frame.boss, frame.player]);
        turn_on(&mut turning, files, last.map(both), both(frame));
        let strikes = files.strikes(boss.animation);
        let striking = striking(strikes, before, boss.time);
        let mut now = HashMap::new();
        if !striking.is_empty() {
            let turns = turning.turns();
            let place = boss.placed(files, &frame.player);
            let body = |player: Figure| player.body(files);
            let undodged = frame.undodged.map(body);
            let body = body(frame.player);
            for nth in striking {
                let strike = &strikes[nth];
                let hitboxes = files.hitboxes(boss.animation, nth, boss.time, &turns);
                let hitboxes: Vec<Capsule> =
                    hitboxes.into_iter().map(|one| one.placed(&place)).collect();
                let key = match strike.slot {
                    Some(slot) => (true, slot, strike.attack),
                    None => (false, nth as i32, strike.attack),
                };
                let from = earlier
                    .get(&key)
                    .filter(|from| follows.is_some() && from.len() == hitboxes.len());
                let goes_on = |swing: &&usize| {
                    let swing = &swings[**swing];
                    (swing.animation, swing.strike) == (boss.animation, nth)
                };
                let swing = open.iter().find(goes_on).copied().unwrap_or_else(|| {
                    swings.push(Swing {
                        from: frame.at,
                        until: frame.at,
                        animation: boss.animation,
                        strike: nth,
                        attack: strike.attack,
                        gap: None,
                        gap_to_all: f32::INFINITY,
                        gap_undodged: f32::INFINITY,
                        angle: boss.angles_to(frame.player.place)[1].to_radians(),
                    });
                    open.push(swings.len() - 1);
                    swings.len() - 1
                });
                let swing = &mut swings[swing];
                swing.until = frame.at;
                let protection = frame.protection;
                let is_safe = protection.is_whole(strike.ignores_dodges, strike.spares_jumps);
                let gap_to = |capsule: &Capsule| {
                    let gaps = hitboxes.iter().enumerate().map(|(which, hitbox)| {
                        let from = from.map_or(hitbox, |from| &from[which]);
                        from.gap_on_the_way(hitbox, capsule)
                    });
                    gaps.fold(f32::INFINITY, f32::min)
                };
                let undodged = undodged.as_ref().unwrap_or(&body);
                let gaps = undodged.iter().map(gap_to);
                swing.gap_undodged = gaps.fold(swing.gap_undodged, f32::min);
                for (part, capsule) in PARTS.iter().zip(&body) {
                    let gap = gap_to(capsule);
                    swing.gap_to_all = swing.gap_to_all.min(gap);
                    if !is_safe && !(part.is_low && protection.is_low()) && gap.is_finite() {
                        swing.gap = Some(swing.gap.map_or(gap, |least| least.min(gap)));
                    }
                }
                now.insert(key, hitboxes);
            }
        }
        earlier = now;
        open.retain(|swing| frame.at - swings[*swing].until <= OVER);
        last = Some(frame);
    }
    // Without a hitbox nothing is known.
    swings.retain(|swing| swing.gap_to_all.is_finite());
    swings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turning::{Chain, Does, Event, Modifier};
    use std::f32::consts::{FRAC_PI_2, PI};

    const FRAME: Ticks = 300_000;

    /// A boss that hits with a ball of 0.5 m, 2 m in front of it, and a player who is a
    /// ball of 0.5 m around the place where they stand.
    #[derive(Default)]
    struct Balls {
        strikes: Vec<Strike>,
        /// How fast the ball moves on.
        speed: f32,
    }

    fn ball(at: Vec3) -> Capsule {
        Capsule {
            ends: [at; 2],
            radius: 0.5,
        }
    }

    impl Files for Balls {
        fn strikes(&self, _: u32) -> &[Strike] {
            &self.strikes
        }
        fn turning(&self, _: u32) -> &[turning::Event] {
            &[]
        }
        fn hitboxes(&self, _: u32, _: usize, time: f32, _: &[Turn]) -> Vec<Capsule> {
            vec![ball(Vec3::NEG_Z * (2. + self.speed * time))]
        }
        fn body(&self, _: u32, _: f32) -> [Capsule; PARTS.len()] {
            // What is low is at the feet, and the rest a metre above.
            PARTS
                .each_ref()
                .map(|part| ball(Vec3::Y * if part.is_low { 0. } else { 1. }))
        }
    }

    fn strike(from: f32, until: f32) -> Strike {
        Strike {
            from,
            until,
            slot: None,
            state: 0,
            attack: 1,
            ignores_dodges: false,
            spares_jumps: false,
        }
    }

    /// The boss stands still and looks along `x`, with the player at some places, 0.03 s
    /// apart.
    fn fight(places: &[[f32; 2]], flags: u32) -> Vec<Frame> {
        let frames = places.iter().enumerate();
        let frames = frames.map(|(nth, [x, z])| Frame {
            at: nth as Ticks * FRAME,
            boss: Figure {
                facing: FRAC_PI_2,
                animation: 3000,
                time: nth as f32 * 0.03,
                ..Figure::default()
            },
            player: Figure {
                place: Vec3::new(*x, 0., *z),
                ..Figure::default()
            },
            protection: Protection(flags),
            undodged: None,
        });
        frames.collect()
    }

    fn found(strikes: &[Strike], speed: f32, frames: &[Frame]) -> Vec<Swing> {
        let files = Balls {
            strikes: strikes.to_vec(),
            speed,
        };
        swings(frames, &files, Turning::default())
    }

    fn near(found: Option<f32>, expected: f32) {
        let found = found.unwrap();
        assert!((found - expected).abs() < 1e-3, "{found} isn't {expected}");
    }

    #[test]
    fn a_swing_has_the_least_room_there_was() {
        // The ball is 2 m along `x`, and the player walks by 3, 1.5 and 2 m beside it.
        let frames = fight(&[[2., 3.], [2., 1.5], [2., 2.]], 0);
        let found = found(&[strike(0., 1.)], 0., &frames);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].from, found[0].until), (0, 2 * FRAME));
        near(found[0].gap, 0.5);
        // 3 m to the left and 2 m ahead when it began.
        near(Some(found[0].angle), -1.5f32.atan());
    }

    #[test]
    fn a_swing_goes_on_for_a_frame_after_its_event() {
        // The event is over between the second and the third frame, so it is still tested in
        // the third one, but not in the fourth.
        let frames = fight(&[[2., 5.], [2., 4.], [2., 3.], [2., 0.]], 0);
        near(found(&[strike(0., 0.05)], 0., &frames)[0].gap, 2.);
        // It hits everything between where it was and where it is.
        let frames = fight(&[[4., 9.], [4., 0.]], 0);
        near(found(&[strike(0., 1.)], 100., &frames)[0].gap, -1.);
        // Nothing is between frames that don't follow each other.
        let mut apart = frames;
        apart[1].at = 50 * FRAME;
        near(
            found(&[strike(0., 1.)], 100., &apart).last().unwrap().gap,
            0.,
        );
    }

    #[test]
    fn only_the_first_strike_in_a_slot_happens() {
        let with = |slot, state, attack| Strike {
            slot,
            state,
            attack,
            ..strike(0., 1.)
        };
        let attacks = |strikes: &[Strike]| {
            let found = found(strikes, 0., &fight(&[[2., 3.]], 0));
            found.iter().map(|swing| swing.attack).collect::<Vec<_>>()
        };
        let three = [
            with(Some(4), 0, 1),
            with(Some(4), 0, 2),
            with(Some(5), 0, 3),
        ];
        assert_eq!(attacks(&three), [1, 3]);
        // Those without one don't get in each other's way, and nobody knows which of two
        // states the boss is in.
        assert_eq!(attacks(&[with(None, 0, 1), with(None, 0, 2)]), [1, 2]);
        assert_eq!(attacks(&[with(Some(4), 8, 1), with(Some(4), 9, 2)]), [1, 2]);
    }

    #[test]
    fn what_protects_the_player_leaves_them_out_of_the_gap() {
        let gaps = |flags, change: fn(&mut Strike)| {
            let mut strike = strike(0., 1.);
            change(&mut strike);
            let found = found(&[strike], 0., &fight(&[[2., 0.]], flags)).remove(0);
            near(Some(found.gap_to_all), -1.);
            found.gap
        };
        let (rolling, jumping, invincible) = (1 << 1, 1 << 4, 1);
        assert_eq!(gaps(rolling, |_| {}), None);
        near(gaps(rolling, |strike| strike.ignores_dodges = true), -1.);
        assert_eq!(
            gaps(invincible, |strike| strike.ignores_dodges = true),
            None
        );
        // Only what is a metre above the feet can be hit in a jump, or nothing.
        near(gaps(jumping, |_| {}), 0.);
        assert_eq!(gaps(jumping, |strike| strike.spares_jumps = true), None);
    }

    #[test]
    fn a_dodge_is_measured_from_where_it_began() {
        // The ball is 2 m along `x`. The player stands 1.5 m beside it and then rolls away.
        let mut frames = fight(&[[2., 1.5], [2., 3.], [2., 5.]], 0);
        frames[0].player.place.z = 6.;
        let before = Figure {
            place: Vec3::new(2., 0., 1.5),
            ..Figure::default()
        };
        for frame in &mut frames[1..] {
            frame.undodged = Some(before);
        }
        let swing = &found(&[strike(0., 1.)], 0., &frames)[0];
        near(Some(swing.gap_to_all), 2.);
        near(Some(swing.gap_undodged), 0.5);
        // Without a dodge it is where they really were.
        let swing = &found(&[strike(0., 0.02)], 0., &frames[..1])[0];
        near(Some(swing.gap_undodged), 5.);
    }

    #[test]
    fn a_boss_can_lean_with_the_slope() {
        // Straight ahead along `x`, and as far up as away.
        let boss = Figure {
            facing: FRAC_PI_2,
            ..Figure::default()
        };
        let ahead = |other| {
            let place = boss.matrix_towards(other);
            place.transform_point3(Vec3::NEG_Z * 2.)
        };
        let half = 2f32.sqrt();
        let leaning = ahead(Vec3::new(3., 3., 0.));
        assert!(
            leaning.distance(Vec3::new(half, half, 0.)) < 1e-3,
            "{leaning}"
        );
        let close = ahead(Vec3::new(1.5, 1.5, 0.));
        assert!(close.distance(Vec3::X * 2.) < 1e-3, "{close}");
    }

    #[test]
    fn a_boss_sees_the_player_from_its_own_side() {
        // It looks along `x`, so a player further along `z` is to its left.
        let boss = Figure {
            place: Vec3::new(1., 0., 1.),
            facing: FRAC_PI_2,
            ..Figure::default()
        };
        let [up, right] = boss.angles_to(Vec3::new(2., 0., 2.));
        assert!(
            (right + 45.).abs() < 1e-3 && up.abs() < 1e-3,
            "{up} {right}"
        );
        let [up, right] = boss.angles_to(Vec3::new(2., 1., 1.));
        assert!(
            (up - 45.).abs() < 1e-3 && right.abs() < 1e-3,
            "{up} {right}"
        );
        let behind = Figure { facing: PI, ..boss }.angles_to(Vec3::new(1., 0., 5.));
        assert!((behind[1].abs() - 180.).abs() < 1e-3, "{behind:?}");
    }

    #[test]
    fn a_boss_turns_towards_the_player() {
        // It looks along `x`, with the player 45° to its right.
        let boss = Figure {
            facing: FRAC_PI_2,
            ..Figure::default()
        };
        let player = Vec3::new(2., 0., -2.);
        let mut turning = Turning::new([Modifier {
            id: 1,
            is_sideways_first: false,
            most: [90.; 4],
            least: [0.; 4],
            senses: 180.,
            chains: vec![Chain {
                first: 0,
                last: 0,
                share: 1.,
                gains: [1.; 3],
            }],
        }]);
        let switches_on = Event {
            from: 0.,
            until: 1.,
            does: Does::SwitchesOn {
                modifier: 1,
                priority: 0,
                most: [None; 4],
                least: [None; 4],
            },
        };
        turning.step(0.1, boss.angles_to(player), &[switches_on], 0.5);
        let turn = turning.turns()[0];
        let turned = Quat::from_axis_angle(turn.axis, turn.angle.to_radians()) * Vec3::NEG_Z;
        let ahead = boss.matrix().transform_vector3(turned);
        assert!(ahead.distance(player.normalize()) < 1e-3, "{ahead}");
    }
}
