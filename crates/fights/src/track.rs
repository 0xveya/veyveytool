//! Values that are looked at every now and then in a fight.
use crate::{
    Ticks,
    record::{Event, Timed, Value},
    recorder::OFTEN,
};
use std::{collections::HashMap, f32::consts::TAU};

/// One value of each character, by their number, such as how far they are from the player
/// in metres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track(HashMap<u32, Vec<(Ticks, f32)>>);

impl Track {
    /// Of a value that is recorded in hundredths.
    pub fn new(events: &[Timed], wanted: Value) -> Self {
        Self::of(events, wanted, 100.)
    }

    /// Where the player is, in radians from where each character faces, positive to their
    /// right. A whole turn more or less is the same direction.
    pub fn angles(events: &[Timed]) -> Self {
        let mut track = Self::of(events, Value::Angle, 1000.);
        for seen in track.0.values_mut() {
            // Behind them it jumps by a turn, and nothing in between was ever the case.
            for place in 1..seen.len() {
                let step = seen[place].1 - seen[place - 1].1;
                seen[place].1 -= (step / TAU).round() * TAU;
            }
        }
        track
    }

    fn of(events: &[Timed], wanted: Value, scale: f32) -> Self {
        let mut seen: HashMap<u32, Vec<(Ticks, f32)>> = HashMap::new();
        for timed in events {
            if let Event::Changed {
                thing, value, now, ..
            } = timed.event
                && value == wanted
            {
                let now = now as f32 / scale;
                seen.entry(thing).or_default().push((timed.at, now));
            }
        }
        Self(seen)
    }

    /// `None` when it was never seen.
    pub fn at(&self, thing: u32, at: Ticks) -> Option<f32> {
        let seen = self.0.get(&thing)?;
        let after = seen.partition_point(|(time, _)| *time <= at);
        let (before, now) = *seen[..after].last().or(seen.first())?;
        let Some(&(next, then)) = seen
            .get(after)
            .filter(|(next, _)| at >= before && *next > at)
        else {
            return Some(now);
        };
        // It is only noted when it changes, so before the last look it was still
        // the same.
        let changing = next.saturating_sub(before.max(next.saturating_sub(2 * OFTEN)));
        let part = 1. - (next - at) as f32 / changing.max(1) as f32;
        Some(now + (then - now) * part.max(0.))
    }

    /// When it was over `most` for the last time until `at`, and for the first time after
    /// that.
    pub fn over(&self, thing: u32, most: f32, at: Ticks) -> (Option<Ticks>, Option<Ticks>) {
        let seen = self.0.get(&thing).map_or(&[][..], |seen| seen);
        let (before, after) = seen.split_at(seen.partition_point(|(time, _)| *time <= at));
        let is_over = |(_, value): &&(Ticks, f32)| *value > most;
        let last = before.iter().rfind(is_over).map(|(time, _)| *time);
        (last, after.iter().find(is_over).map(|(time, _)| *time))
    }

    /// How much it went down between two moments, leaving out how much it went up.
    pub fn lost(&self, thing: u32, from: Ticks, until: Ticks) -> f32 {
        let Some(seen) = self.0.get(&thing) else {
            return 0.;
        };
        let first = seen.partition_point(|(at, _)| *at <= from);
        let last = seen.partition_point(|(at, _)| *at <= until);
        let steps = seen[first.saturating_sub(1)..last.max(first)].windows(2);
        steps.map(|pair| (pair[0].1 - pair[1].1).max(0.)).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(seen: &[(Ticks, i64)]) -> Track {
        let seen = seen.iter().map(|&(at, now)| Timed {
            at: at * OFTEN,
            event: Event::Changed {
                thing: 1,
                value: Value::Distance,
                detail: 0,
                now,
            },
        });
        Track::new(&seen.collect::<Vec<_>>(), Value::Distance)
    }

    #[test]
    fn someone_who_moves_is_between_where_they_were_seen() {
        let distances = track(&[(10, 400), (11, 300), (30, 500)]);
        let at = |tenths: f64| distances.at(1, (tenths * OFTEN as f64) as Ticks).unwrap();
        assert_eq!(at(5.), 4.);
        assert!((at(10.5) - 3.5).abs() < 0.01);
        // They stood still for a while before they moved again.
        assert_eq!(at(20.), 3.);
        assert_eq!([at(30.), at(40.)], [5., 5.]);
        assert_eq!(distances.at(2, 0), None);
    }

    #[test]
    fn what_comes_back_does_not_make_up_for_what_was_lost() {
        let stance = track(&[(0, 8000), (10, 6000), (12, 6500), (20, 6000), (30, 1000)]);
        assert_eq!(stance.lost(1, 5 * OFTEN, 25 * OFTEN), 25.);
        assert_eq!(stance.lost(1, 11 * OFTEN, 13 * OFTEN), 0.);
        assert_eq!(stance.lost(2, 0, 100 * OFTEN), 0.);
    }

    #[test]
    fn a_direction_changes_the_short_way() {
        // From behind on the right to behind on the left.
        let looks = [(0, 3000), (2 * OFTEN, -3000)];
        let events = looks.map(|(at, now)| Timed {
            at,
            event: Event::Changed {
                thing: 1,
                value: Value::Angle,
                detail: 0,
                now,
            },
        });
        let angle = Track::angles(&events).at(1, OFTEN).unwrap();
        assert!((angle.abs() - std::f32::consts::PI).abs() < 0.01, "{angle}");
    }
}
