//! How far the player was from everyone else.
use crate::{
    Ticks,
    record::{Event, Timed, Value},
    recorder::OFTEN,
};
use std::collections::HashMap;

/// The distance between the player and each character, by its number, in metres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Distances(HashMap<u32, Vec<(Ticks, f32)>>);

impl Distances {
    pub fn new(events: &[Timed]) -> Self {
        let mut seen: HashMap<u32, Vec<(Ticks, f32)>> = HashMap::new();
        for timed in events {
            if let Event::Changed {
                thing,
                value: Value::Distance,
                now,
                ..
            } = timed.event
            {
                let metres = now as f32 / 100.;
                seen.entry(thing).or_default().push((timed.at, metres));
            }
        }
        Self(seen)
    }

    /// `None` when it was never seen.
    pub fn at(&self, thing: u32, at: Ticks) -> Option<f32> {
        let seen = self.0.get(&thing)?;
        let after = seen.partition_point(|(time, _)| *time <= at);
        let (before, metres) = *seen[..after].last().or(seen.first())?;
        let Some(&(next, then)) = seen
            .get(after)
            .filter(|(next, _)| at >= before && *next > at)
        else {
            return Some(metres);
        };
        // It is only noted when it changes, so before the last look it was still
        // the same.
        let changing = next.saturating_sub(before.max(next.saturating_sub(2 * OFTEN)));
        let part = 1. - (next - at) as f32 / changing.max(1) as f32;
        Some(metres + (then - metres) * part.max(0.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_who_moves_is_between_where_they_were_seen() {
        let seen = |at: Ticks, now| Timed {
            at: at * OFTEN,
            event: Event::Changed {
                thing: 1,
                value: Value::Distance,
                detail: 0,
                now,
            },
        };
        let distances = Distances::new(&[seen(10, 400), seen(11, 300), seen(30, 500)]);
        let at = |tenths: f64| distances.at(1, (tenths * OFTEN as f64) as Ticks).unwrap();
        assert_eq!(at(5.), 4.);
        assert!((at(10.5) - 3.5).abs() < 0.01);
        // They stood still for a while before they moved again.
        assert_eq!(at(20.), 3.);
        assert_eq!([at(30.), at(40.)], [5., 5.]);
        assert_eq!(distances.at(2, 0), None);
    }
}
