//! What a save made right now is about: the boss it's in front of, the weapon,
//! the level, and which bosses are dead.
//!
//! Read once when it's asked for, as some of it runs code in the game. What
//! can't be read is left out instead of guessed.
use crate::{
    maps::{
        GameEdition, ProgressState,
        tracking::{self, ObservationState, PlayerPosition},
        warp::{Destination, DestinationKind, destinations},
    },
    target::Target,
};
use serde::Serialize;
use std::collections::BTreeMap;
use veyveytool_games::{Game, darksouls1, eldenring};

/// How far from its place a boss still is the one that's practiced.
const NEAR: f64 = 40.;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Facts {
    /// `boss`, `weapon` and `level`, as far as they're known.
    pub fields: BTreeMap<String, String>,
    /// The dead bosses, or `None` if the game's flags can't be read.
    pub killed: Option<Vec<String>>,
    /// The bosses known to be alive.
    pub alive: Vec<String>,
}

pub(crate) fn bosses(game: Game) -> impl Iterator<Item = Destination> {
    (destinations(game.into()).into_iter())
        .filter(|place| place.kind == DestinationKind::Boss)
        .map(|mut boss| {
            // The travel list keeps SilkySouls' names as they are.
            match boss.name.as_str() {
                "Quelagg" => boss.name = "Quelaag".into(),
                "Pricilla" => boss.name = "Priscilla".into(),
                _ => {}
            }
            boss
        })
}

/// Every name `boss` can have, without repeats.
pub fn boss_names(game: Game) -> Vec<String> {
    let mut names = Vec::new();
    for boss in bosses(game) {
        if !names.contains(&boss.name) {
            names.push(boss.name);
        }
    }
    names
}

pub(crate) fn read(game: Game, player: Option<&PlayerPosition>, target: Option<&Target>) -> Facts {
    let edition = GameEdition::from(game);
    let bosses: Vec<_> = bosses(game)
        .map(|boss| {
            let state = (boss.automatic.as_ref()).map(|binding| {
                ObservationState::from_read(tracking::read(edition, binding)).effective(None)
            });
            (boss, state.flatten())
        })
        .collect();
    let mut facts = of_bosses(&bosses, player, target.map(|target| target.name.as_str()));
    let level = match game {
        Game::DarkSouls1 => darksouls1::player::soul_level().ok(),
        Game::EldenRing => eldenring::player::player_game_data()
            .ok()
            .map(|data| data.level),
        _ => None,
    };
    let weapon = match game {
        Game::DarkSouls1 => {
            use darksouls1::player::{WeaponSlot, equipped};
            // The second slot counts when the first one is bare hands.
            [WeaponSlot::RightHand1, WeaponSlot::RightHand2]
                .into_iter()
                .find_map(|slot| darksouls1::item::weapon_name(equipped(slot).ok()?))
        }
        _ => None,
    };
    let level = level.map(|level| level.to_string());
    for (key, value) in [("level", level), ("weapon", weapon)] {
        if let Some(value) = value {
            facts.fields.insert(key.into(), value);
        }
    }
    facts
}

/// What the bosses' states say, with the locked target's name.
fn of_bosses(
    bosses: &[(Destination, Option<ProgressState>)],
    player: Option<&PlayerPosition>,
    target: Option<&str>,
) -> Facts {
    let mut facts = Facts::default();
    for (boss, state) in bosses {
        let list = match state {
            Some(ProgressState::Dead) => facts.killed.get_or_insert_default(),
            Some(ProgressState::Alive) => {
                facts.killed.get_or_insert_default();
                &mut facts.alive
            }
            _ => continue,
        };
        // Some bosses are met more than once.
        if !list.contains(&boss.name) {
            list.push(boss.name.clone());
        }
    }
    let locked = target.and_then(|target| {
        (bosses.iter())
            .map(|(boss, _)| &boss.name)
            .find(|name| name.eq_ignore_ascii_case(target))
    });
    let near = || {
        let player = player?;
        (bosses.iter())
            .filter(|(boss, state)| {
                boss.map == Some(player.map) && *state != Some(ProgressState::Dead)
            })
            .filter_map(|(boss, _)| {
                let squared: f64 = (boss.coordinates?.iter().zip(player.coords))
                    .map(|(a, b)| (a - f64::from(b)).powi(2))
                    .sum();
                Some((&boss.name, squared.sqrt()))
            })
            .filter(|(_, distance)| *distance < NEAR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(name, _)| name)
    };
    if let Some(boss) = locked.or_else(near) {
        facts.fields.insert("boss".into(), boss.clone());
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bosses(dead: &[&str]) -> Vec<(Destination, Option<ProgressState>)> {
        super::bosses(Game::DarkSouls1)
            .map(|boss| {
                let state = if dead.contains(&boss.name.as_str()) {
                    ProgressState::Dead
                } else {
                    ProgressState::Alive
                };
                (boss, Some(state))
            })
            .collect()
    }

    fn beside(name: &str, off: f32) -> PlayerPosition {
        let all = bosses(&[]);
        let (boss, _) = all.iter().find(|(boss, _)| boss.name == name).unwrap();
        let mut coords = boss.coordinates.unwrap().map(|at| at as f32);
        coords[1] += off;
        PlayerPosition {
            coords,
            map: boss.map.unwrap(),
        }
    }

    #[test]
    fn the_boss_is_the_nearest_one_thats_alive() {
        let boss = |dead: &[&str], player: &PlayerPosition, target: Option<&str>| {
            (of_bosses(&bosses(dead), Some(player), target).fields).remove("boss")
        };
        let gate = beside("Taurus Demon", 3.);
        assert_eq!(boss(&[], &gate, None).as_deref(), Some("Taurus Demon"));
        assert_eq!(boss(&["Taurus Demon"], &gate, None), None);
        assert_eq!(boss(&[], &beside("Taurus Demon", 41.), None), None);
        // Who's locked on says more than where the player is.
        assert_eq!(
            boss(&[], &gate, Some("bell gargoyles")).as_deref(),
            Some("Bell Gargoyles")
        );
        assert_eq!(
            boss(&[], &gate, Some("Locked target")).as_deref(),
            Some("Taurus Demon")
        );
        // The same spot in another map is somewhere else.
        let elsewhere = PlayerPosition {
            map: [18, 1, 0, 0],
            ..gate
        };
        assert_eq!(boss(&[], &elsewhere, None), None);
    }

    #[test]
    fn unreadable_flags_say_nothing_about_bosses() {
        let facts = of_bosses(&bosses(&["Sif"]), None, None);
        assert_eq!(facts.killed, Some(vec!["Sif".to_owned()]));
        assert!(!facts.alive.contains(&"Sif".to_owned()));
        let mut unknown = bosses(&[]);
        for (_, state) in &mut unknown {
            *state = None;
        }
        let gate = beside("Sif", 0.);
        let facts = of_bosses(&unknown, Some(&gate), None);
        assert_eq!((facts.killed, facts.alive.len()), (None, 0));
        assert_eq!(facts.fields["boss"], "Sif");
    }

    #[test]
    fn bosses_are_spelled_right() {
        let names = boss_names(Game::DarkSouls1);
        for name in ["Quelaag", "Priscilla"] {
            assert!(names.contains(&name.to_owned()), "{name}");
        }
        assert_eq!(names.len(), 26);
    }
}
