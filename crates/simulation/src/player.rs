//! The way a player goes, from what they do and how they hold the stick.
use crate::moving::{During, Moves, Playing, Stand, Step, wrapped};
use glam::{Quat, Vec3};
use std::sync::Arc;

/// The numbers of animations are the same for every weapon and weight, below this.
const IN_A_SET: u32 = 1_000_000;

/// What an animation of the player is, as far as it decides how they move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Standing still, also right after walking.
    Stands,
    Walks,
    Sprints,
    /// Crouching without going anywhere, and changing to it and back.
    Crouches,
    Rolls,
    /// Rolling up from the ground.
    GetsUp,
    Backsteps,
    Jumps,
    Falls,
    Lands,
    JumpAttacks,
    /// Was hit.
    Reels,
    /// Attacks, items and everything else.
    Acts,
}

impl Kind {
    pub fn of(animation: u32) -> Self {
        match animation % IN_A_SET {
            0..20 | 22_100..22_300 => Self::Stands,
            20_200 => Self::Sprints,
            20_000..20_200 | 320_000..320_200 => Self::Walks,
            327_100 | 390_000..391_000 => Self::Crouches,
            27_000..27_100 => Self::Backsteps,
            27_100..27_500 => Self::Rolls,
            27_500..28_000 => Self::GetsUp,
            31_000..31_300 | 33_000..33_300 => Self::JumpAttacks,
            202_040 => Self::Falls,
            202_000..202_100 => Self::Jumps,
            202_100..=202_200 => Self::Lands,
            5_000..6_000 => Self::Reels,
            _ => Self::Acts,
        }
    }

    /// Whether the stick alone decides what they do.
    pub fn is_on_foot(self) -> bool {
        matches!(
            self,
            Self::Stands | Self::Walks | Self::Sprints | Self::Crouches
        )
    }

    pub fn is_in_the_air(self) -> bool {
        matches!(self, Self::Jumps | Self::Falls | Self::JumpAttacks)
    }

    /// Whether an animation starts over at its end.
    pub fn repeats(self) -> bool {
        matches!(self, Self::Walks | Self::Sprints | Self::Crouches)
    }

    /// Whether walking on fades in after it, while it starts at once after anything else.
    fn is_evasion(self) -> bool {
        matches!(
            self,
            Self::Rolls
                | Self::GetsUp
                | Self::Backsteps
                | Self::Jumps
                | Self::Lands
                | Self::JumpAttacks
        )
    }

    /// Whether it begins in the way that the stick points, also while locked on.
    fn goes_with_the_stick(self) -> bool {
        matches!(
            self,
            Self::Rolls | Self::GetsUp | Self::Backsteps | Self::Jumps
        )
    }
}

/// How fast an event lets the player turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turns {
    /// Degrees per second.
    pub speed: f32,
    pub only_locked_on: bool,
    /// The highest one counts.
    pub priority: i8,
}

/// An animation of the player.
#[derive(Clone, Debug, Default)]
pub struct Clip {
    pub animation: u32,
    pub moves: Arc<Moves>,
    pub turns: Vec<During<Turns>>,
    /// They don't turn to a target that is closer to straight ahead, in degrees.
    pub ignores: Vec<During<f32>>,
    /// Nothing turns them.
    pub holds: Vec<During<()>>,
    /// The stick doesn't turn them.
    pub leaves_stick: Vec<During<()>>,
    /// When walking on can end it, and when it can do so early.
    pub walks: Vec<During<()>>,
    pub walks_early: Vec<During<()>>,
    /// While these last, a hit of the player pushes them back, for so many seconds.
    pub recoils: Vec<During<f32>>,
    /// How much of a push takes effect.
    pub shares: Vec<During<f32>>,
}

fn is_on<T>(events: &[During<T>], time: f32) -> bool {
    /// Times aren't exact.
    const EDGE: f32 = 1e-3;
    let mut events = events.iter();
    events.any(|event| event.from - EDGE <= time && time < event.until - EDGE)
}

impl Clip {
    pub fn kind(&self) -> Kind {
        Kind::of(self.animation)
    }

    /// Until when the player can turn at once as it begins.
    pub(crate) fn starts_until(&self) -> f32 {
        let holds = self.holds.iter().map(|event| event.from);
        if self.kind() == Kind::Jumps {
            // Until it leaves the ground. It may also hold them for a moment before.
            let holds = holds.filter(|from| *from > 0.08);
            return holds.reduce(f32::min).unwrap_or(0.);
        }
        holds.reduce(f32::min).unwrap_or(0.15).clamp(1. / 30., 0.15)
    }

    fn turns_at(&self, time: f32, is_locked_on: bool) -> Option<f32> {
        let events = self.turns.iter().filter(|event| {
            let may = is_locked_on || !event.does.only_locked_on;
            may && event.from <= time && time < event.until
        });
        let highest = events.max_by_key(|event| event.does.priority);
        highest.map(|event| event.does.speed)
    }

    /// Whether walking on fades in when it ends the animation at some time.
    fn fades_into_walking(&self, time: f32) -> bool {
        let first = self.walks.iter().map(|event| event.from).reduce(f32::min);
        let mut early = self.walks_early.iter();
        self.kind().is_evasion()
            || early.any(|event| event.from <= time + 0.05 && time < event.until)
            || first.is_some_and(|first| time < first - 0.06)
    }

    /// How fast the motion of its last frames goes, in metres per second.
    fn last_speed(&self) -> Vec3 {
        const FRAME: f32 = 1. / 60.;
        let Some(motion) = &self.moves.motion else {
            return Vec3::ZERO;
        };
        let end = motion.duration - FRAME;
        self.moves.step(end - 2. * FRAME, end - FRAME).way / FRAME
    }
}

/// What the player's hands do in a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hands {
    /// The way that the stick points, as the facing of someone who looks there. `None` while
    /// it isn't touched.
    pub stick: Option<f32>,
    /// How long the steps are that they walk with, as a share of those of the animation. The
    /// stick has to be pushed all the way for whole ones.
    pub stride: f32,
    /// Where the camera is locked on to.
    pub target: Option<Vec3>,
}

/// Walking or sprinting whose speed still changes from this one.
#[derive(Clone, Copy, Debug)]
struct Pace {
    from: f32,
    since: f32,
}

/// A player on their way.
#[derive(Clone, Debug)]
pub struct Player {
    pub at: Stand,
    clip: Arc<Clip>,
    playing: Playing,
    /// Seconds into the animation a frame ago.
    before: f32,
    /// The way to the target a frame ago.
    aim: Option<Vec3>,
    pace: Option<Pace>,
    /// The way they went in the last frame, in metres per second.
    speed: Vec3,
    /// How fast they went as they began to fall, and for how long they have.
    falling: Option<(Vec3, f32)>,
}

impl Player {
    pub fn new(at: Stand, clip: Arc<Clip>, time: f32) -> Self {
        Self {
            at,
            playing: Playing::new(Arc::clone(&clip.moves), time),
            clip,
            before: time,
            aim: None,
            pace: None,
            speed: Vec3::ZERO,
            falling: None,
        }
    }

    pub fn animation(&self) -> u32 {
        self.clip.animation
    }

    pub fn kind(&self) -> Kind {
        self.clip.kind()
    }

    /// Goes on for some seconds and then goes over to `next`, if there is one, at some time
    /// of it. Returns the step they want to take.
    ///
    /// The step still belongs to what they did before. Only what they do on foot begins at
    /// once, unless it fades in.
    pub fn go(&mut self, seconds: f32, hands: Hands, next: Option<(Arc<Clip>, f32)>) -> Vec3 {
        let is_at_once = (next.as_ref())
            .is_some_and(|(next, _)| self.fade(next) == 0. && next.kind().is_on_foot());
        match next {
            Some((next, time)) if is_at_once => {
                self.play(next, (time - seconds).max(0.));
                self.step(seconds, hands)
            }
            next => {
                let way = self.step(seconds, hands);
                if let Some((next, time)) = next {
                    self.play(next, time);
                }
                way
            }
        }
    }

    fn step(&mut self, seconds: f32, hands: Hands) -> Vec3 {
        let seconds = seconds.max(0.);
        let turned = self.turned(seconds, hands);
        let way = self.way(seconds, hands);
        self.before = self.playing.time - seconds;
        self.aim = hands.target.map(|target| target - self.at.place);
        self.at.facing = turned;
        if seconds > 0. {
            self.speed = way / seconds;
        }
        way
    }

    fn way(&mut self, seconds: f32, hands: Hands) -> Vec3 {
        /// How much of the motion in the files walking and sprinting has. Why isn't known.
        const GAIT: f32 = 0.981;
        const FALLS: f32 = 10.;
        if let Some((speed, since)) = &mut self.falling {
            *since += seconds;
            return (*speed + Vec3::NEG_Y * FALLS * *since) * seconds;
        }
        let kind = self.clip.kind();
        if !matches!(kind, Kind::Walks | Kind::Sprints) {
            let own = self.own_step(seconds);
            let step = self.playing.over(own, seconds);
            return self.at.turned(step.way);
        }
        let own = self.playing.go_alone(seconds).way * GAIT * hands.stride;
        let own = match hands {
            Hands { stick: None, .. } => Vec3::ZERO,
            Hands {
                stick: Some(stick),
                target: Some(_),
                ..
            } if kind == Kind::Walks => {
                Quat::from_rotation_y(stick - self.at.facing) * Vec3::NEG_Z * own.length()
            }
            _ => own,
        };
        let step = self.playing.over(Step { way: own, turn: 0. }, seconds);
        let way = self.at.turned(step.way);
        self.paced(way, seconds)
    }

    /// Between walking and sprinting the speed changes evenly, and the way at once.
    fn paced(&mut self, way: Vec3, seconds: f32) -> Vec3 {
        const LASTS: f32 = 0.25;
        let Some(pace) = &mut self.pace else {
            return way;
        };
        pace.since += seconds;
        let (part, length) = (pace.since / LASTS, way.length());
        if part >= 1. {
            self.pace = None;
            return way;
        }
        let from = pace.from * seconds;
        way.normalize_or_zero() * (from + (length - from) * part)
    }

    /// The motion of an animation that isn't walking.
    fn own_step(&mut self, seconds: f32) -> Step {
        let from = self.playing.time;
        let own = self.playing.go_alone(seconds);
        let motion = self.clip.moves.motion.as_ref();
        let Some(motion) = motion.filter(|_| self.clip.kind() == Kind::Jumps) else {
            return own;
        };
        // Once its motion is over, a jump goes on as fast as it went.
        let end = motion.duration - 1. / 60.;
        if self.playing.time <= end {
            return own;
        }
        let rest = self.playing.time - from.max(end);
        let own = self.clip.moves.step(from.min(end), end);
        Step {
            way: own.way + self.clip.last_speed() * rest,
            ..own
        }
    }

    /// The way they look after a frame.
    fn turned(&self, seconds: f32, hands: Hands) -> f32 {
        /// How fast they turn when no event says it, in degrees per second.
        const TO_THE_TARGET: f32 = 720.;
        const WITHOUT_THE_STICK: f32 = 200.;
        let clip = &*self.clip;
        let (kind, now, time) = (clip.kind(), self.at.facing, self.playing.time);
        // A turn is decided one frame and made in the next, so both have to allow it.
        let lasts = |events: &[During<()>]| is_on(events, time) || is_on(events, self.before);
        let holds = lasts(&clip.holds);
        let target = hands.target.filter(|_| kind != Kind::Sprints);
        let begins = !kind.is_on_foot() && time < clip.starts_until() + 1e-3;
        let towards = |wanted: f32, speed: Option<f32>| {
            let left = wrapped(wanted - now);
            let most = speed.map_or(f32::INFINITY, |speed| speed.to_radians() * seconds);
            wrapped(now + left.clamp(-most, most))
        };
        if begins
            && !(kind == Kind::Jumps && holds)
            && (target.is_none() || kind.goes_with_the_stick())
        {
            return hands.stick.unwrap_or(now);
        }
        if holds {
            return now;
        }
        let leaves_stick = lasts(&clip.leaves_stick);
        let speed = clip.turns_at(time, target.is_some());
        match (target, hands.stick) {
            (Some(target), _) if !leaves_stick && kind != Kind::Jumps => {
                let to = self.aim.unwrap_or(target - self.at.place);
                let wanted = to.x.atan2(to.z);
                let near = clip.ignores.iter().rfind(|event| {
                    let left = wrapped(wanted - now).abs().to_degrees();
                    event.from <= time && time < event.until && left <= event.does
                });
                match near {
                    Some(_) => now,
                    None => towards(wanted, speed.or(Some(TO_THE_TARGET))),
                }
            }
            (_, Some(stick)) => {
                let own = leaves_stick.then_some(WITHOUT_THE_STICK);
                towards(stick, speed.or(own))
            }
            _ => now,
        }
    }

    /// How many seconds this takes to fade into the next animation.
    fn fade(&self, next: &Clip) -> f32 {
        /// Walking on after something that avoids attacks.
        const INTO_WALKING: f32 = 0.2667;
        let (from, to) = (self.clip.kind(), next.kind());
        match (from.is_on_foot(), to.is_on_foot()) {
            (true, true) if to != Kind::Crouches || from == Kind::Stands => 0.,
            (false, true) if self.clip.fades_into_walking(self.playing.time) => INTO_WALKING,
            (false, true) => 0.,
            _ => match (from, to) {
                // The game's behaviour files have own times for these.
                (Kind::Rolls, Kind::Rolls) => 0.1,
                (_, Kind::GetsUp) => 1. / 6.,
                // Falling has no motion of its own that could.
                (_, Kind::Falls) => 0.,
                _ => next.moves.fades_in,
            },
        }
    }

    fn play(&mut self, next: Arc<Clip>, time: f32) {
        let (from, to) = (self.clip.kind(), next.kind());
        let fades_in = self.fade(&next);
        self.falling = (to == Kind::Falls).then(|| {
            let speed = match from {
                Kind::Jumps => self.at.turned(self.clip.last_speed()),
                _ => self.speed,
            };
            (speed, 0.)
        });
        let paces = [from, to].map(|kind| matches!(kind, Kind::Walks | Kind::Sprints));
        self.pace = (paces == [true; 2] && from != to).then(|| Pace {
            from: self.speed.length(),
            since: 0.,
        });
        let moves = Arc::clone(&next.moves);
        self.playing = match fades_in > 0. {
            true => self.under(&next).fading(moves, time, fades_in),
            false => Playing::new(moves, time),
        };
        self.before = time;
        self.clip = next;
    }

    /// What fades out under the next animation.
    fn under(&self, next: &Clip) -> Playing {
        let walked = matches!(self.clip.kind(), Kind::Walks | Kind::Sprints);
        if !walked || next.kind().is_on_foot() {
            return self.playing.clone();
        }
        let still = || Playing::new(Arc::default(), 0.);
        if self.speed.length() < 0.3 {
            // Standing in front of something can look like walking.
            return still();
        }
        if next.kind() != Kind::Rolls {
            return self.playing.clone();
        }
        // The walk turns into the way of the roll.
        let way = next.moves.step(0., 0.2).way.with_y(0.).normalize_or_zero();
        let speed = way * self.speed.length();
        Playing::new(Arc::new(Moves::even(speed)), 0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec4;
    use veyveytool_havok::RootMotion;

    const FRAME: f32 = 1. / 60.;
    const RUNS: u32 = 20_100;
    const ROLLS: u32 = 27_100;
    const ATTACKS: u32 = 30_000;
    const JUMPS: u32 = 202_020;

    /// An animation that goes straight ahead for a second.
    fn clip(animation: u32, speed: f32) -> Clip {
        Clip {
            animation,
            moves: Arc::new(Moves {
                motion: Some(RootMotion {
                    duration: 1.,
                    samples: vec![Vec4::ZERO, Vec4::new(0., 0., -speed, 0.)],
                }),
                repeats: Kind::of(animation).repeats(),
                ..Moves::default()
            }),
            ..Clip::default()
        }
    }

    fn during<T>(from: f32, until: f32, does: T) -> During<T> {
        During { from, until, does }
    }

    /// Someone at 0 who looks along `z`.
    fn player(clip: Clip, time: f32) -> Player {
        Player::new(Stand::default(), Arc::new(clip), time)
    }

    /// Points along `x` with the stick.
    const ASIDE: Hands = Hands {
        stick: Some(std::f32::consts::FRAC_PI_2),
        stride: 1.,
        target: None,
    };

    /// Where someone looks after each of some frames, in degrees.
    fn looks(mut player: Player, hands: Hands, frames: usize) -> Vec<f32> {
        let frames = (0..frames).map(|_| {
            player.go(FRAME, hands, None);
            player.at.facing.to_degrees()
        });
        frames.collect()
    }

    fn near(found: &[f32], expected: &[f32]) {
        let is_near = found.len() == expected.len()
            && (found.iter().zip(expected)).all(|(found, expected)| (found - expected).abs() < 0.1);
        assert!(is_near, "{found:?} isn't {expected:?}");
    }

    #[test]
    fn a_roll_goes_with_the_stick_and_stays() {
        let locked_on = Hands {
            target: Some(Vec3::NEG_Z * 5.),
            ..ASIDE
        };
        let holds = Clip {
            holds: vec![during(0.05, 1., ())],
            ..clip(ROLLS, 5.)
        };
        near(&looks(player(holds.clone(), 0.), locked_on, 1), &[90.]);
        near(&looks(player(holds, 0.5), locked_on, 2), &[0., 0.]);
    }

    #[test]
    fn an_attack_turns_to_the_target_as_fast_as_it_may() {
        let locked_on = Hands {
            target: Some(Vec3::X * 5.),
            ..ASIDE
        };
        let slowly = Turns {
            speed: 60.,
            only_locked_on: true,
            priority: 0,
        };
        let attacks = Clip {
            turns: vec![during(0.5, 0.51, slowly)],
            holds: vec![during(0.55, 0.56, ())],
            ..clip(ATTACKS, 0.)
        };
        // 1° in the frame of the event and 12° in the others. A turn is made a frame after it
        // was decided, so none is made in two frames around the time that holds them.
        let found = looks(player(attacks, 0.5), locked_on, 6);
        near(&found, &[1., 13., 25., 25., 25., 37.]);
    }

    /// How far someone goes in each of some frames, in metres per second.
    fn speeds(player: &mut Player, frames: usize) -> Vec<f32> {
        let ahead = Hands {
            stick: Some(0.),
            ..ASIDE
        };
        let frames = (0..frames).map(|_| player.go(FRAME, ahead, None).z / FRAME);
        frames.collect()
    }

    #[test]
    fn walking_begins_at_once_after_an_attack_and_slowly_after_a_roll() {
        let after = |animation| {
            let mut player = player(clip(animation, 0.), 0.5);
            let ahead = Hands {
                stick: Some(0.),
                ..ASIDE
            };
            let runs = Some((Arc::new(clip(RUNS, 4.)), 0.));
            let first = player.go(FRAME, ahead, runs).z / FRAME;
            let next = speeds(&mut player, 16);
            [first, next[7], next[15]]
        };
        // Everyone goes at 0.981 times the speed of the files.
        near(&after(ATTACKS), &[3.924; 3]);
        // It takes 16 frames, half way in half of the speed.
        near(&after(ROLLS), &[0., 1.962, 3.924]);
    }

    #[test]
    fn a_short_step_is_slower() {
        let slowly = Hands {
            stick: Some(0.),
            stride: 0.5,
            target: None,
        };
        let mut player = player(clip(RUNS, 4.), 0.);
        near(&[player.go(FRAME, slowly, None).z / FRAME], &[1.962]);
    }

    #[test]
    fn a_jump_goes_on_at_its_last_speed() {
        let mut player = player(clip(JUMPS, 5.), 0.9);
        near(&speeds(&mut player, 30), &[5.; 30]);
    }
}
