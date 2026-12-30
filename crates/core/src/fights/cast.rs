//! Tells from what was recorded who belonged to a boss, and when its phases began.
use std::collections::{HashMap, HashSet};
use veyveytool_fights::{
    Ticks,
    record::{Event, Kind, Timed, Value},
};
use veyveytool_games::{
    Game,
    eldenring::casts::{self, Cast},
};

/// Who can belong to a boss, by its key.
pub fn of(game: &str, boss: &str) -> Cast {
    if game == crate::route::game_id(Game::EldenRing) {
        casts::cast(boss)
    } else {
        Cast::default()
    }
}

/// Makes everyone in `events` a boss who belongs to it. They are only recorded as one
/// when they have a health bar.
pub fn join(cast: &Cast, events: &mut [Timed]) {
    for timed in events {
        if let Event::Thing(thing) = &mut timed.event
            && thing.kind == Kind::Other
            && cast.has(thing.param)
        {
            thing.kind = Kind::Boss;
        }
    }
}

/// When each phase was first noticed, by its place in [`Cast::phases`]. A body can be
/// there long before its phase, with a health bar or without one, so it says nothing
/// until it does something.
pub fn begins(cast: &Cast, events: &[Timed]) -> Vec<(usize, Ticks)> {
    #[derive(Default)]
    struct Body {
        param: u32,
        acts: bool,
        health: i64,
        most: i64,
        effects: HashSet<u32>,
    }
    let signs = cast.effects();
    let mut bodies: HashMap<u32, Body> = HashMap::new();
    let mut begins: Vec<(usize, Ticks)> = Vec::new();
    for Timed { at, event } in events {
        let number = match event {
            Event::Thing(thing) => {
                if cast.is_body(thing.param) {
                    bodies.entry(thing.number).or_default().param = thing.param;
                }
                continue;
            }
            Event::Act { thing, .. } | Event::Changed { thing, .. } => thing,
            _ => continue,
        };
        let Some(body) = bodies.get_mut(number) else {
            continue;
        };
        match *event {
            Event::Act { .. } if !body.acts => body.acts = true,
            Event::Changed {
                value, detail, now, ..
            } => match value {
                Value::Hp => body.health = now,
                Value::MaxHp => body.most = now,
                Value::Effect => {
                    let sign = u32::try_from(detail).ok();
                    let Some(sign) = sign.filter(|sign| signs.contains(sign)) else {
                        continue;
                    };
                    if now == 0 {
                        body.effects.remove(&sign);
                    } else {
                        body.effects.insert(sign);
                    }
                }
                _ => continue,
            },
            _ => continue,
        }
        if !body.acts {
            continue;
        }
        let health = match body.most {
            ..=0 => 1.,
            most => body.health as f32 / most as f32,
        };
        let effects = body.effects.iter().copied().collect();
        let Some(phase) = cast.phase(body.param, health, effects) else {
            continue;
        };
        if begins.last().is_none_or(|(last, _)| phase > *last) {
            begins.push((phase, *at));
        }
    }
    begins
}
