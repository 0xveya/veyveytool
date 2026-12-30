//! How the animations of an enemy let it go after its target.
use crate::{Catalog, EnemyData, Event};

/// How an animation lets an enemy go after its target, on top of how it moves by itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chase {
    /// How many degrees it can turn in a second, each from this moment on until the next one.
    pub turns: Vec<(f32, f32)>,
    /// When it lunges, and how many metres far at most.
    pub lunges: Vec<(f32, f32)>,
}

impl Chase {
    /// `turns` is how fast the enemy turns while nothing says anything else.
    fn new(events: &[Event], turns: f32) -> Self {
        const TURNS: i32 = 224;
        let of = |kind: i32, value: usize| {
            let events = events.iter().filter(move |event| event.kind == kind);
            events.filter_map(move |event| Some((event, event.param_f32(value)?)))
        };
        let speeds: Vec<(&Event, f32)> = of(TURNS, 0).collect();
        let mut times: Vec<f32> = vec![0.];
        times.extend(
            speeds
                .iter()
                .flat_map(|(event, _)| [event.start, event.end]),
        );
        times.sort_by(f32::total_cmp);
        times.dedup();
        let at = |time: f32| {
            let events = speeds.iter();
            let now = events.filter(|(event, _)| event.start <= time && time < event.end);
            // The game goes by the later one in the file.
            let speed = now.max_by_key(|(event, _)| event.place);
            (time, speed.map_or(turns, |(_, speed)| *speed))
        };
        let lunges = of(veyveytool_tae::LUNGE, 3).map(|(event, most)| (event.start, most));
        Self {
            turns: times.into_iter().map(at).collect(),
            lunges: lunges.collect(),
        }
    }
}

impl Catalog {
    /// How each animation of an enemy lets it go after its target.
    pub fn chases(&self, data: &EnemyData) -> Vec<(u64, Chase)> {
        let params = self.params();
        let stature = params.and_then(|params| params.stature(data.enemy.npc_param?));
        let turns = stature.map_or(0., |stature| stature.turns);
        let animations = data.tae.iter().flat_map(|tae| &tae.animations);
        let chases = animations.map(|one| (one.id, Chase::new(&one.events, turns)));
        chases.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_later_event_in_the_file_says_how_fast_it_turns() {
        let event = |place, (start, end), speed: f32| Event {
            kind: 224,
            start,
            end,
            params: speed.to_le_bytes().into_iter().collect(),
            place,
        };
        let events = [event(1, (0.5, 2.), 40.), event(0, (0., 1.), 200.)];
        let chase = Chase::new(&events, 90.);
        assert_eq!(chase.turns, [(0., 200.), (0.5, 40.), (1., 40.), (2., 90.)]);
    }
}
