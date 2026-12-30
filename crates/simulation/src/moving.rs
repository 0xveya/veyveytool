//! How animations move whoever plays them.
use glam::{Mat4, Quat, Vec3, Vec4};
use std::{f32::consts::PI, sync::Arc};
use veyveytool_havok::RootMotion;

/// Someone's place and the way they look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stand {
    pub place: Vec3,
    /// In radians, where 0 looks along `z`.
    pub facing: f32,
}

impl Stand {
    /// From the space of the model to the world.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_translation(self.place) * Mat4::from_rotation_y(self.facing - PI)
    }

    /// Some part of the way to `other`, turned as little as that takes.
    pub fn between(self, other: Self, part: f32) -> Self {
        Self {
            place: self.place.lerp(other.place, part),
            facing: self.facing + wrapped(other.facing - self.facing) * part,
        }
    }

    /// A way from the space of the model to the world.
    pub fn turned(&self, way: Vec3) -> Vec3 {
        Quat::from_rotation_y(self.facing - PI) * way
    }

    /// The way they have to look to see `other`.
    pub fn facing_to(&self, other: Vec3) -> f32 {
        let to = other - self.place;
        to.x.atan2(to.z)
    }
}

/// The same angle, at most half a turn to either side.
pub fn wrapped(angle: f32) -> f32 {
    (angle + PI).rem_euclid(2. * PI) - PI
}

/// What an event of an animation does while it lasts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct During<T> {
    /// Seconds into the animation.
    pub from: f32,
    pub until: f32,
    pub does: T,
}

/// Where the event stands that counts in a frame that lasted from `from` to `until`. The
/// events are in the order of the file, and the game goes by the last one that touches the
/// frame.
pub fn counting<T>(events: &[During<T>], from: f32, until: f32) -> Option<usize> {
    /// Events that only meet a frame at its edge don't touch it, but times aren't exact.
    const EDGE: f32 = 1e-4;
    events
        .iter()
        .rposition(|event| event.from < until - EDGE && event.until > from - EDGE)
}

/// Makes the way of an animation longer or shorter, so that it ends near the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lunge {
    /// How far the animation goes by itself, in metres.
    pub usual: f32,
    pub least: f32,
    pub most: f32,
    /// How far from the target it should end, and on which side of it, in degrees. 0 is the
    /// side it comes from.
    pub short_of: f32,
    pub side: f32,
}

impl Lunge {
    /// How many times its usual way the animation goes, on the ground.
    pub fn factor(&self, from: Vec3, target: Vec3) -> f32 {
        if self.usual.abs() < 1e-30 {
            return 1.;
        }
        let flat = |place: Vec3| Vec3::new(place.x, 0., place.z);
        let (from, target) = (flat(from), flat(target));
        let away = from - target;
        if away.length() < self.short_of {
            return self.least / self.usual;
        }
        let side = Quat::from_rotation_y(self.side.to_radians()) * away.normalize_or_zero();
        let left = from.distance(target + side * self.short_of);
        // The least can be above the most, and then the least counts.
        left.min(self.most).max(self.least) / self.usual
    }
}

/// How an animation moves and turns whoever plays it.
#[derive(Clone, Debug, Default)]
pub struct Moves {
    pub motion: Option<RootMotion>,
    /// How many seconds the animation before takes to fade into it.
    pub fades_in: f32,
    /// Whether it starts over at its end, like walking.
    pub repeats: bool,
    /// How fast they turn towards the target, in degrees per second. All of these are in the
    /// order of the file.
    pub turns: Vec<During<f32>>,
    /// How far beside the target they look, in degrees.
    pub aims: Vec<During<f32>>,
    pub lunges: Vec<During<Lunge>>,
    /// When they go through others instead of being stopped.
    pub passes: Vec<During<()>>,
}

impl Moves {
    /// Goes on and on at the same speed, in metres per second.
    pub fn even(speed: Vec3) -> Self {
        Self {
            motion: Some(RootMotion {
                duration: 1.,
                samples: vec![Vec4::ZERO, speed.extend(0.)],
            }),
            repeats: true,
            ..Self::default()
        }
    }

    /// What a part of it does, without what fades out under it.
    pub fn step(&self, from: f32, until: f32) -> Step {
        let Some(motion) = &self.motion else {
            return Step::default();
        };
        let (start, end) = (motion.at(from), motion.at(until));
        let way = (end - start).truncate();
        Step {
            way: Quat::from_rotation_y(-start.w) * way,
            turn: end.w - start.w,
        }
    }
}

/// What a frame of an animation does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    /// In the space of the model.
    pub way: Vec3,
    /// In radians.
    pub turn: f32,
}

/// From 0 to 1, slow at both ends.
pub(crate) fn eased(part: f32) -> f32 {
    let part = part.clamp(0., 1.);
    part * part * (3. - 2. * part)
}

/// An animation that is being played, and what still fades out under it.
#[derive(Clone, Debug)]
pub struct Playing {
    pub moves: Arc<Moves>,
    /// Seconds into it.
    pub time: f32,
    /// How many seconds it takes to fade in, and how many of them have passed.
    fades_in: f32,
    since: f32,
    under: Option<Box<Playing>>,
}

impl Playing {
    pub fn new(moves: Arc<Moves>, time: f32) -> Self {
        Self {
            fades_in: moves.fades_in,
            moves,
            time,
            since: time,
            under: None,
        }
    }

    /// Goes over to another animation.
    pub fn then(self, moves: Arc<Moves>, time: f32) -> Self {
        let fades_in = moves.fades_in;
        self.fading(moves, time, fades_in)
    }

    /// Goes over to another animation that takes so many seconds to fade in.
    pub fn fading(self, moves: Arc<Moves>, time: f32, fades_in: f32) -> Self {
        Self {
            fades_in,
            under: Some(Box::new(self)),
            ..Self::new(moves, time)
        }
    }

    /// How much of the motion is its own.
    fn share(&self) -> f32 {
        if self.fades_in <= 0. {
            return 1.;
        }
        eased(self.since / self.fades_in)
    }

    /// Goes on until some time of the animation.
    pub fn step(&mut self, until: f32) -> Step {
        let step = self.go(until - self.time);
        self.time = until;
        step
    }

    /// Goes on for some seconds.
    pub fn go(&mut self, seconds: f32) -> Step {
        let own = self.go_alone(seconds);
        self.over(own, seconds)
    }

    /// Goes on for some seconds, in which this is its own part of the motion.
    pub fn over(&mut self, own: Step, seconds: f32) -> Step {
        self.since += seconds;
        let share = self.share();
        let Some(under) = self.under.as_deref_mut().filter(|_| share < 1.) else {
            self.under = None;
            return own;
        };
        let other = under.go(seconds);
        Step {
            way: other.way.lerp(own.way, share),
            turn: other.turn + (own.turn - other.turn) * share,
        }
    }

    /// Its own motion of the next seconds, without what fades out.
    pub fn go_alone(&mut self, seconds: f32) -> Step {
        let from = self.time;
        self.time += seconds;
        let length = self.moves.motion.as_ref().map(|motion| motion.duration);
        match length.filter(|length| self.moves.repeats && *length > 0. && self.time > *length) {
            Some(length) => {
                self.time = (self.time - length) % length;
                let (end, start) = (
                    self.moves.step(from, length),
                    self.moves.step(0., self.time),
                );
                Step {
                    way: end.way + start.way,
                    turn: end.turn + start.turn,
                }
            }
            None => self.moves.step(from, self.time),
        }
    }
}

/// The room that someone takes up among others: a capsule that stands on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub radius: f32,
    pub height: f32,
}

/// That of the player, measured in recorded fights.
pub const PLAYER: Room = Room {
    radius: 0.45,
    height: 1.27,
};

impl Room {
    /// The part of a step that `other` lets them take. Whoever is stopped slides along, and
    /// nobody is pushed out of the other.
    pub fn stopped(&self, place: Vec3, way: Vec3, other: Room, other_place: Vec3) -> Vec3 {
        // The capsules are as far from each other as the lines in their middle.
        let low = |room: &Self, place: Vec3| place.y + room.radius;
        let high = |room: &Self, place: Vec3| place.y + room.height - room.radius;
        let above = low(self, place) - high(&other, other_place);
        let below = low(&other, other_place) - high(self, place);
        let apart = above.max(below).max(0.);
        let reach = self.radius + other.radius;
        if apart >= reach {
            return way;
        }
        let reach = (reach * reach - apart * apart).sqrt();
        let to = other_place - place;
        let to = Vec3::new(to.x, 0., to.z);
        let distance = to.length();
        if distance < 1e-6 {
            return way;
        }
        let towards = to / distance;
        let too_far = way.dot(towards) - (distance - reach).max(0.);
        way - towards * too_far.max(0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lasts<T>(from: f32, until: f32, does: T) -> During<T> {
        During { from, until, does }
    }

    /// Goes straight ahead at an even speed for a second.
    pub(crate) fn straight(speed: f32) -> Moves {
        Moves {
            motion: Some(RootMotion {
                duration: 1.,
                samples: vec![Vec4::ZERO, Vec4::new(0., 0., -speed, 0.)],
            }),
            ..Moves::default()
        }
    }

    #[test]
    fn the_last_event_of_the_file_counts() {
        // The first one began last, but the second one stands later in the file.
        let events = [lasts(0.5, 2., ()), lasts(0., 1., ())];
        assert_eq!(counting(&events, 0.6, 0.7), Some(1));
        assert_eq!(counting(&events, 1.1, 1.2), Some(0));
        // One that ends as the frame begins still counts, one that begins as it ends doesn't.
        assert_eq!(counting(&events, 2., 2.1), Some(0));
        assert_eq!(counting(&events[..1], 0.4, 0.5), None);
    }

    #[test]
    fn a_lunge_ends_short_of_the_target() {
        let lunge = Lunge {
            usual: 2.,
            least: 1.,
            most: 8.,
            short_of: 3.,
            side: 0.,
        };
        let from = |z| lunge.factor(Vec3::new(0., 5., z), Vec3::ZERO);
        // 10 m away it has 7 m to go, and 30 m away it can't go more than 8 m.
        assert_eq!([from(10.), from(30.), from(2.)], [3.5, 4., 0.5]);
        // The point beside the target is 3 m to the side of it: a triangle of 3, 4 and 5.
        let aside = Lunge { side: 90., ..lunge };
        let factor = aside.factor(Vec3::new(0., 0., 4.), Vec3::ZERO);
        assert!((factor - 2.5).abs() < 1e-5, "{factor}");
    }

    #[test]
    fn an_animation_fades_into_the_next() {
        // It walks 1 m a second to its end and starts over, while 3 m a second fade in.
        let walks = Moves {
            repeats: true,
            ..straight(1.)
        };
        let runs = Moves {
            fades_in: 0.4,
            ..straight(3.)
        };
        let mut playing = Playing::new(Arc::new(walks), 1.).then(Arc::new(runs), 0.);
        let mut way = |until| -playing.step(until).way.z;
        // Half way in, half of each: (1 + 3) / 2 over 0.2 s.
        assert!((way(0.2) - 0.4).abs() < 1e-5);
        assert!((way(0.4) - 0.6).abs() < 1e-5);
    }

    #[test]
    fn a_step_goes_the_way_the_animation_has_turned() {
        // It turned a quarter to the left before it went along `x` of the space it began in.
        let quarter = PI / 2.;
        let turned = Moves {
            motion: Some(RootMotion {
                duration: 1.,
                samples: vec![Vec4::new(0., 0., 0., quarter), Vec4::new(-1., 0., 0., PI)],
            }),
            ..Moves::default()
        };
        let step = Playing::new(Arc::new(turned), 0.).step(1.);
        assert!(step.way.distance(Vec3::NEG_Z) < 1e-5, "{}", step.way);
        assert!((step.turn - quarter).abs() < 1e-5);
    }

    #[test]
    fn a_body_stops_only_what_goes_into_it() {
        let boss = Room {
            radius: 0.55,
            height: 3.,
        };
        let stopped = |place, way| PLAYER.stopped(place, way, boss, Vec3::ZERO);
        // They touch 1 m apart. Of a step into it only the part along it is left.
        let way = Vec3::new(0.3, 0., -0.5);
        let left = stopped(Vec3::new(0., 0., 1.2), way);
        assert!(left.distance(Vec3::new(0.3, 0., -0.2)) < 1e-5, "{left}");
        // Whoever is inside already can leave, and isn't pushed.
        let inside = Vec3::new(0., 0., 0.5);
        assert_eq!(stopped(inside, Vec3::Z), Vec3::Z);
        assert_eq!(stopped(inside, Vec3::NEG_Z), Vec3::ZERO);
        // High enough above it there is nothing in the way.
        let over = Vec3::new(0., 3.1, 0.5);
        assert_eq!(stopped(over, Vec3::NEG_Z), Vec3::NEG_Z);
    }
}
