//! How a boss turns its upper body towards the player while it attacks, on top of its
//! animation.
//!
//! The behaviour file of a character has modifiers that each turn some chains of bones.
//! Events of an animation switch them on. Angles are in degrees, up and to the right from
//! straight ahead.
use glam::Vec3;

/// The limits of the angles: up, down, right and left.
pub type Limits = [f32; 4];

/// Some bones that follow each other, which share the angle equally.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chain {
    /// Bones of the skeleton.
    pub first: usize,
    pub last: usize,
    /// How much of the angle to the player they turn.
    pub share: f32,
    /// How much of what is left they turn in a thirtieth of a second: once they reached
    /// the player, until then, and on the way back.
    pub gains: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Modifier {
    pub id: i32,
    /// Whether it turns to the side before it turns up.
    pub is_sideways_first: bool,
    pub most: Limits,
    /// It stays off when the player is closer to straight ahead than that.
    pub least: Limits,
    /// It stays off when the player is further away from straight ahead than that.
    pub senses: f32,
    pub chains: Vec<Chain>,
}

/// An event that does something to the turning while it lasts.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Seconds into the animation.
    pub from: f32,
    pub until: f32,
    pub does: Does,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    /// Only those with the lowest priority count at a time.
    SwitchesOn {
        modifier: i32,
        priority: u8,
        /// Instead of those of the modifier.
        most: [Option<f32>; 4],
        least: [Option<f32>; 4],
    },
    /// Nothing turns.
    Holds,
}

/// How far some bones are turned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub first: usize,
    pub last: usize,
    /// In the space of the model.
    pub axis: Vec3,
    pub angle: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Way {
    Following,
    Reaching,
    #[default]
    Returning,
}

/// The angle of a chain around one axis.
#[derive(Clone, Copy, Debug, Default)]
struct Angle {
    now: f32,
    way: Way,
}

impl Angle {
    /// `wanted` is `None` while nothing switches it on.
    fn step(&mut self, seconds: f32, wanted: Option<f32>, gains: [f32; 3], holds: bool) {
        /// Closer than this is there, and no step is smaller.
        const CLOSE: f32 = 0.5;
        const AROUND: f32 = 180.;
        const FRAMES: f32 = 30.;
        let left = wanted.unwrap_or(0.) - self.now;
        self.way = match (wanted, self.way) {
            (None, _) => Way::Returning,
            (Some(_), Way::Returning) => Way::Reaching,
            (Some(_), Way::Reaching) if left.abs() < CLOSE => Way::Following,
            (Some(_), Way::Following) if left.abs() >= AROUND => Way::Reaching,
            (Some(_), way) => way,
        };
        if holds {
            return;
        }
        let gain = match self.way {
            Way::Following => gains[0],
            Way::Reaching => gains[1],
            Way::Returning => gains[2],
        };
        // One that turns all at once does so in a frame of any length.
        let part = if gain < 0.99 {
            (seconds * FRAMES).min(1.)
        } else {
            1.
        };
        self.now += match left.abs() < CLOSE {
            true => left,
            false => left.signum() * (left.abs() * gain).max(CLOSE) * part,
        };
    }
}

/// The turning of one boss over time.
#[derive(Clone, Debug, Default)]
pub struct Turning {
    /// With the angles of each chain, up and to the right.
    modifiers: Vec<(Modifier, Vec<[Angle; 2]>)>,
}

impl Turning {
    pub fn new(modifiers: impl IntoIterator<Item = Modifier>) -> Self {
        let modifiers = modifiers.into_iter();
        let modifiers = modifiers.map(|modifier| {
            let angles = vec![Default::default(); modifier.chains.len()];
            (modifier, angles)
        });
        Self {
            modifiers: modifiers.collect(),
        }
    }

    /// Goes on by some seconds, with the player `up` and to the `right`, at a `time` of an
    /// animation with these events.
    pub fn step(&mut self, seconds: f32, [up, right]: [f32; 2], events: &[Event], time: f32) {
        let running = || {
            let running = events
                .iter()
                .filter(|one| one.from <= time && time < one.until);
            running.map(|event| &event.does)
        };
        let holds = running().any(|does| *does == Does::Holds);
        let priorities = running().filter_map(|does| match does {
            Does::SwitchesOn { priority, .. } => Some(*priority),
            Does::Holds => None,
        });
        let first = priorities.min();
        for (modifier, angles) in &mut self.modifiers {
            let on = running().find_map(|does| match does {
                Does::SwitchesOn {
                    modifier: id,
                    priority,
                    most,
                    least,
                } if *id == modifier.id && Some(*priority) == first => Some((most, least)),
                _ => None,
            });
            let limits = on.map(|(most, least)| {
                let own = |event: &[Option<f32>; 4], own: Limits| -> Limits {
                    std::array::from_fn(|side| event[side].unwrap_or(own[side]))
                };
                (own(most, modifier.most), own(least, modifier.least))
            });
            let senses = |angle: f32, [plus, minus]: [f32; 2]| {
                angle.abs() <= modifier.senses && (angle >= plus || angle <= -minus)
            };
            let limits = limits.filter(|(_, [above, below, to_right, to_left])| {
                senses(up, [*above, *below]) && senses(right, [*to_right, *to_left])
            });
            for (chain, [upwards, sideways]) in modifier.chains.iter().zip(angles) {
                let wanted = limits.map(|([above, below, to_right, to_left], _)| {
                    let up = up.max(-below).min(above);
                    let right = right.max(-to_left).min(to_right);
                    [up, right].map(|angle| angle * chain.share)
                });
                upwards.step(seconds, wanted.map(|[up, _]| up), chain.gains, holds);
                sideways.step(seconds, wanted.map(|[_, right]| right), chain.gains, holds);
            }
        }
    }

    /// How everything is turned now, in the order in which it is.
    pub fn turns(&self) -> Vec<Turn> {
        let mut turns = Vec::new();
        for (modifier, angles) in &self.modifiers {
            for (chain, [up, right]) in modifier.chains.iter().zip(angles) {
                let turn = |axis, angle: &Angle| Turn {
                    first: chain.first,
                    last: chain.last,
                    axis,
                    angle: angle.now,
                };
                let (up, right) = (turn(Vec3::X, up), turn(Vec3::Y, right));
                turns.extend(match modifier.is_sideways_first {
                    true => [right, up],
                    false => [up, right],
                });
            }
        }
        turns.retain(|turn| turn.angle != 0.);
        turns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1. / 30.;

    /// Turns a spine by half of what is left in each frame, at most 40° up or down and 60°
    /// to a side.
    fn turning(least: Limits) -> Turning {
        Turning::new([Modifier {
            id: 7,
            is_sideways_first: false,
            most: [40., 40., 60., 60.],
            least,
            senses: 120.,
            chains: vec![Chain {
                first: 1,
                last: 3,
                share: 1.,
                gains: [1., 0.5, 0.25],
            }],
        }])
    }

    fn on(from: f32, until: f32, priority: u8, right: Option<f32>) -> Event {
        Event {
            from,
            until,
            does: Does::SwitchesOn {
                modifier: 7,
                priority,
                most: [None, None, right, None],
                least: [None; 4],
            },
        }
    }

    /// The angle to the right.
    fn right(turning: &Turning) -> f32 {
        let turns = turning.turns();
        let right = turns.iter().find(|turn| turn.axis == Vec3::Y);
        right.map_or(0., |turn| turn.angle)
    }

    #[test]
    fn it_turns_to_the_player_while_an_event_lasts_and_back_afterwards() {
        let mut turning = turning([0.; 4]);
        let events = [on(0., 1., 0, None)];
        let mut angles = Vec::new();
        for (to, time) in [(80., 0.1), (80., 0.2), (-20., 0.3), (-20., 1.), (-20., 1.1)] {
            turning.step(FRAME, [0., to], &events, time);
            angles.push(right(&turning));
        }
        // No further than 60°, half of it each time, then halfway to the other side. The
        // event is over at 1 s, and then a quarter of the way back.
        assert_eq!(angles, [30., 45., 12.5, 9.375, 7.03125]);
    }

    #[test]
    fn a_short_frame_turns_less() {
        let mut turning = turning([0.; 4]);
        turning.step(FRAME / 2., [0., 40.], &[on(0., 1., 0, None)], 0.1);
        assert_eq!(right(&turning), 10.);
    }

    #[test]
    fn nothing_turns_while_it_is_held() {
        let mut turning = turning([0.; 4]);
        let holds = Event {
            from: 0.2,
            until: 0.3,
            does: Does::Holds,
        };
        let events = [on(0., 1., 0, None), holds];
        turning.step(FRAME, [0., 40.], &events, 0.1);
        turning.step(FRAME, [0., -40.], &events, 0.2);
        assert_eq!(right(&turning), 20.);
    }

    #[test]
    fn it_only_follows_who_is_where_it_looks() {
        let angle = |least, to| {
            let mut turning = turning(least);
            turning.step(FRAME, [0., to], &[on(0., 1., 0, None)], 0.1);
            right(&turning)
        };
        assert_eq!(angle([0.; 4], 130.), 0.);
        // From 10° to the right and 30° to the left on.
        let least = [0., 0., 10., 30.];
        assert_eq!(angle(least, 20.), 10.);
        assert_eq!(angle(least, -20.), 0.);
        assert_eq!(angle(least, -40.), -20.);
    }

    #[test]
    fn the_event_with_the_lowest_priority_has_its_own_limits() {
        let mut turning = turning([0.; 4]);
        let events = [on(0., 1., 5, Some(50.)), on(0., 1., 2, Some(10.))];
        turning.step(FRAME, [0., 90.], &events, 0.1);
        assert_eq!(right(&turning), 5.);
    }
}
