//! Runs to start from: every boss of a game in the order most meet them, or
//! only those that have to die (Any%). Names and flags are those of the travel
//! tables.
use crate::{custom::GAMES, maps::tracking::StatusBinding, route::game_id};
use veyveytool_games::{Game, darksouls3, eldenring};
use veyveytool_runs::{Run, Split};

/// The areas of Elden Ring in the order they can be gone through, those of the
/// DLC last.
const ELDEN_RING: [&str; 32] = [
    "Limgrave",
    "Weeping Peninsula",
    "Liurnia of the Lakes",
    "Caelid",
    "Greyoll's Dragonbarrow",
    "Siofra River",
    "Nokron, Eternal City",
    "Ainsel River",
    "Lake of Rot",
    "Deeproot Depths",
    "Altus Plateau",
    "Mt. Gelmir",
    "Volcano Manor",
    "Capital Outskirts",
    "Leyndell, Royal Capital",
    "Subterranean Shunning-Grounds",
    "Forbidden Lands",
    "Mountaintops of the Giants",
    "Consecrated Snowfield",
    "Mohgwyn Palace",
    "Miquella's Haligtree",
    "Crumbling Farum Azula",
    "Leyndell, Ashen Capital",
    "Gravesite Plain",
    "Cerulean Coast",
    "Charo's Hidden Grave",
    "Jagged Peak",
    "Scadu Altus",
    "Abyssal Woods",
    "Rauh Base",
    "Scaduview",
    "Enir-Ilim",
];

struct Boss {
    name: String,
    /// Only known where two bosses share a name.
    area: &'static str,
    flag: Option<u32>,
    is_dlc: bool,
}

fn bosses(game: Game) -> Vec<Boss> {
    match game {
        Game::EldenRing => (eldenring::resources::bosses::BOSSES.iter())
            .map(|boss| Boss {
                name: boss.name.into(),
                area: boss.main_area,
                flag: boss.flags.first().map(|(flag, _)| *flag),
                is_dlc: boss.dlc,
            })
            .collect(),
        Game::DarkSouls3 => (darksouls3::resources::bosses::BOSSES.iter())
            .map(|boss| Boss {
                name: boss.name.into(),
                area: "",
                flag: Some(boss.death_flag),
                is_dlc: boss.dlc > 0,
            })
            .collect(),
        _ => crate::facts::bosses(game)
            .map(|boss| Boss {
                name: boss.name,
                area: "",
                flag: match boss.automatic {
                    Some(StatusBinding::EventFlag { flag_id, .. }) => Some(flag_id),
                    _ => None,
                },
                is_dlc: false,
            })
            .collect(),
    }
}

/// The bosses whose death the game tells by an event flag: their name, area and
/// that flag.
pub fn boss_flags(game: Game) -> impl Iterator<Item = (String, &'static str, u32)> {
    (bosses(game).into_iter()).filter_map(|boss| Some((boss.name, boss.area, boss.flag?)))
}

fn lists(game: Game) -> &'static str {
    match game {
        Game::DarkSouls1 => include_str!("ready/ds1.txt"),
        Game::DarkSouls2 => include_str!("ready/ds2.txt"),
        Game::DarkSouls3 => include_str!("ready/ds3.txt"),
        Game::Bloodborne => include_str!("ready/bb.txt"),
        Game::EldenRing => include_str!("ready/er.txt"),
    }
}

fn split(boss: &Boss, name: &str, group: &str) -> Split {
    Split {
        group: group.into(),
        flag: boss.flag,
        ..Split::new(name)
    }
}

/// The runs in a list: `= Run`, `# Area`, and a boss per line. `Boss = Name`
/// calls it something else, `Boss @ Area` is the one there, and `+ Run` stands
/// for all of an earlier one.
fn read(text: &str, bosses: &[Boss]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut group = "";
    for line in text.lines().filter(|line| !line.is_empty()) {
        if let Some(name) = line.strip_prefix("= ") {
            runs.push(Run::with(name, Vec::new()));
            group = "";
        } else if let Some(name) = line.strip_prefix("# ") {
            group = name;
        } else if let Some(name) = line.strip_prefix("+ ") {
            let other = (runs.iter()).find(|run| run.name == name);
            let splits = other.map(|run| run.copy("").splits).unwrap_or_default();
            if let Some(run) = runs.last_mut() {
                run.splits.extend(splits);
            }
        } else {
            let (boss, shown) = line.split_once(" = ").unwrap_or((line, line));
            let (boss, area) = boss.split_once(" @ ").unwrap_or((boss, ""));
            let found =
                (bosses.iter()).find(|b| b.name == boss && (area.is_empty() || b.area == area));
            debug_assert!(found.is_some(), "there's no {line}");
            if let (Some(found), Some(run)) = (found, runs.last_mut()) {
                let shown = shown.split(" @ ").next().unwrap_or(shown);
                run.splits.push(split(found, shown, group));
            }
        }
    }
    runs
}

/// Every boss under its area.
fn by_area<'a>(bosses: &'a [Boss], areas: &'a [&'static str]) -> impl Iterator<Item = Split> + 'a {
    areas.iter().flat_map(move |area| {
        (bosses.iter())
            .filter(move |boss| boss.area == *area)
            .map(move |boss| split(boss, &boss.name, area))
    })
}

/// The ready-made runs of a game, the longest first.
pub fn runs(game: Game) -> Vec<Run> {
    let bosses = bosses(game);
    let mut runs = read(lists(game), &bosses);
    if game == Game::EldenRing {
        let (dlc, base): (Vec<_>, Vec<_>) = bosses.into_iter().partition(|boss| boss.is_dlc);
        let splits: Vec<_> = by_area(&base, &ELDEN_RING).collect();
        let more: Vec<_> = by_area(&dlc, &ELDEN_RING).collect();
        runs.push(Run::with("All bosses", splits));
        runs.push(Run::with("All bosses of the DLC", more));
    }
    for run in &mut runs {
        game_id(game).clone_into(&mut run.game);
    }
    runs.sort_by_key(|run| std::cmp::Reverse(run.splits.len()));
    runs
}

/// What Any% was called before 0.6.6.
const OLD_ANY: &str = "Story";
const ANY: &str = "Any%";

/// Gives the runs that were started from Any% under its old name the new one.
/// Those with other splits by now keep theirs.
pub fn rename_old(runs: &mut [Run]) {
    let flags = |run: &Run| -> Vec<_> { run.splits.iter().map(|split| split.flag).collect() };
    for run in runs.iter_mut().filter(|run| run.name == OLD_ANY) {
        let game = GAMES.into_iter().find(|game| game_id(*game) == run.game);
        let Some(game) = game else { continue };
        let ready = self::runs(game).into_iter().find(|ready| ready.name == ANY);
        if ready.is_some_and(|ready| flags(&ready) == flags(run)) {
            ANY.clone_into(&mut run.name);
        }
    }
}

/// Several runs in a row as one, each with its own game.
pub fn in_a_row(name: &str, runs: &[Run]) -> Run {
    if let [run] = runs {
        return run.copy(name);
    }
    let splits = runs.iter().flat_map(|run| {
        let copy = run.copy("");
        copy.splits.into_iter().map(|split| Split {
            game: if split.game.is_empty() {
                run.game.clone()
            } else {
                split.game.clone()
            },
            ..split
        })
    });
    Run::with(name, splits.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_boss_is_in_its_games_list_once_with_a_flag() {
        for game in GAMES {
            let runs = runs(game);
            assert!(runs.len() >= 2, "{game:?}");
            let all: Vec<_> = (runs.iter())
                .filter(|run| run.name.starts_with("All bosses"))
                .flat_map(|run| &run.splits)
                .collect();
            let flags: BTreeSet<_> = all.iter().filter_map(|split| split.flag).collect();
            assert_eq!(flags.len(), all.len(), "{game:?}");
            let known: BTreeSet<_> = bosses(game).iter().filter_map(|boss| boss.flag).collect();
            assert_eq!(flags, known, "{game:?}");
            for run in &runs {
                assert!(run.splits.iter().all(|split| split.flag.is_some()));
                assert_eq!(run.game, game_id(game));
            }
        }
    }

    #[test]
    fn every_line_of_the_lists_is_a_boss() {
        for game in GAMES {
            let lines = (lists(game).lines())
                .filter(|line| !line.is_empty() && !line.starts_with(['=', '#', '+']));
            let read = read(lists(game), &bosses(game));
            let added = read.iter().find(|run| run.name == "Remembrances");
            let added = added.map_or(0, |run| run.splits.len());
            let splits: usize = read.iter().map(|run| run.splits.len()).sum();
            assert_eq!(splits, lines.count() + added, "{game:?}");
        }
    }

    #[test]
    fn any_percent_loses_its_old_name_only_while_it_is_the_same() {
        for game in GAMES {
            let ready = runs(game).into_iter().find(|run| run.name == ANY).unwrap();
            let mut other = ready.copy(OLD_ANY);
            other.splits.pop();
            let mut own = [ready.copy(OLD_ANY), other, Run::new(OLD_ANY, [])];
            own[1].game.clone_from(&ready.game);
            rename_old(&mut own);
            assert_eq!(own.map(|run| run.name), [ANY, OLD_ANY, OLD_ANY], "{game:?}");
        }
    }

    #[test]
    fn runs_in_a_row_keep_their_games() {
        let runs: Vec<_> = [Game::DarkSouls3, Game::EldenRing]
            .into_iter()
            .map(|game| runs(game).pop().unwrap())
            .collect();
        let run = in_a_row("Both", &runs);
        assert_eq!(run.games(), ["dark-souls-3", "elden-ring"]);
        assert_eq!(
            run.splits.len(),
            runs[0].splits.len() + runs[1].splits.len()
        );
        assert!(run.starts_game(runs[0].splits.len()));
        assert_eq!(in_a_row("One", &runs[..1]).game, "dark-souls-3");
    }
}
