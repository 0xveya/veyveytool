use super::{Action, Entry, Library, Operation};
use crate::maps::warp::entries::ds1_boss_flag;
use anyhow::{Context, Result, bail};
use veyveytool_game::command::UnitCommand;
use veyveytool_games::{Game, bloodborne, darksouls1, darksouls2, darksouls3, eldenring};

pub fn checkpoint_label(game: Game) -> &'static str {
    match game {
        Game::DarkSouls1 => "Locations",
        Game::EldenRing => "Graces",
        Game::Bloodborne => "Lamps",
        _ => "Bonfires",
    }
}

pub fn entries(game: Game, library: Library) -> Vec<Entry> {
    use Library::{Bosses, Checkpoints};
    match (game, library) {
        (Game::DarkSouls1, Bosses) => ds1_locations(library)
            .map(|item| Entry::new(item.name, ""))
            .collect(),
        (Game::DarkSouls1, Checkpoints) => ds1_locations(library)
            .map(|item| Entry::new(item.name, item.area))
            .collect(),
        (Game::DarkSouls2, Bosses) => darksouls2::resources::bosses::BOSSES
            .iter()
            .map(|item| Entry::new(item.name, ""))
            .collect(),
        (Game::DarkSouls3, Bosses) => darksouls3::resources::bosses::BOSSES
            .iter()
            .map(|item| Entry::new(item.name, ""))
            .collect(),
        (Game::Bloodborne, Bosses) => bloodborne::resources::bosses::BOSSES
            .iter()
            .map(|item| Entry::new(item.name, ""))
            .collect(),
        (Game::EldenRing, Bosses) => eldenring::resources::bosses::BOSSES
            .iter()
            .map(|item| Entry::new(item.name, item.main_area))
            .collect(),
        (Game::DarkSouls2, Checkpoints) => darksouls2::resources::bonfires::BONFIRES
            .iter()
            .map(|item| Entry::new(item.name, item.map_id.to_string()))
            .collect(),
        (Game::DarkSouls3, Checkpoints) => darksouls3::resources::bonfires::BONFIRES
            .iter()
            .map(|item| Entry::new(item.name, item.main_area))
            .collect(),
        (Game::Bloodborne, Checkpoints) => bloodborne::resources::bonfires::BONFIRES
            .iter()
            .map(|item| Entry::new(item.name, item.display_headstone()))
            .collect(),
        (Game::EldenRing, Checkpoints) => eldenring::resources::graces::GRACES
            .iter()
            .map(|item| Entry::new(item.name, item.main_area))
            .collect(),
        _ => Vec::new(),
    }
}

pub fn actions(game: Game, library: Library) -> &'static [(&'static str, Operation)] {
    use Operation::*;
    match (game, library) {
        (Game::DarkSouls3 | Game::EldenRing, Library::Bosses) => {
            &[("Revive", Revive), ("First encounter", FirstEncounter)]
        }
        (_, Library::Bosses) => &[("Revive", Revive)],
        (Game::DarkSouls2, Library::Checkpoints) => {
            &[("Rest", Rest), ("Light", Unlock), ("Light all", UnlockAll)]
        }
        (Game::DarkSouls3, Library::Checkpoints) => &[("Light", Unlock), ("Light all", UnlockAll)],
        (Game::EldenRing, Library::Checkpoints) => &[("Unlock", Unlock), ("Unlock all", UnlockAll)],
        _ => &[],
    }
}

pub async fn execute(action: &Action) -> Result<()> {
    use Library::{Bosses, Checkpoints};
    use Operation::*;
    let index = action.index;
    match (action.game, action.library) {
        (Game::DarkSouls1, Bosses | Checkpoints) => {
            let place =
                (ds1_locations(action.library).nth(index)).context("Choose a destination")?;
            match action.operation {
                Revive if action.library == Bosses => {
                    let flag = ds1_boss_flag(place.name).context("Unknown boss")?;
                    darksouls1::event::set_event(flag, false)
                }
                _ => place.warp(),
            }
        }
        (Game::DarkSouls2, Bosses) => {
            let boss = darksouls2::resources::bosses::BOSSES
                .get(index)
                .context("Choose a boss")?;
            match action.operation {
                Warp => boss.warp().await,
                Revive => boss.revive().await,
                _ => bail!("Unknown boss action"),
            }
        }
        (Game::EldenRing, Bosses) => {
            let boss = eldenring::resources::bosses::BOSSES
                .get(index)
                .context("Choose a boss")?;
            match action.operation {
                Warp => boss.warp().await,
                Revive => boss.revive(false),
                FirstEncounter => boss.revive(true),
                _ => bail!("Unknown boss action"),
            }
        }
        (Game::DarkSouls3, Bosses) => {
            let boss = darksouls3::resources::bosses::BOSSES
                .get(index)
                .context("Choose a boss")?;
            match action.operation {
                Warp => boss.warp().await,
                Revive => boss.revive(false),
                FirstEncounter => boss.revive(true),
                _ => bail!("Unknown boss action"),
            }
        }
        (Game::Bloodborne, Bosses) => {
            let boss = bloodborne::resources::bosses::BOSSES
                .get(index)
                .context("Choose a boss")?;
            match action.operation {
                Warp => boss.warp().await,
                Revive => boss.revive(),
                _ => bail!("Unknown boss action"),
            }
        }
        (Game::DarkSouls2, Checkpoints) => {
            let bonfire = darksouls2::resources::bonfires::BONFIRES
                .get(index)
                .context("Choose a bonfire")?;
            match action.operation {
                Warp => bonfire.warp(),
                Rest => bonfire.rest(),
                Unlock => bonfire.unlock(),
                UnlockAll => darksouls2::bonfire::light_all_bonfires(),
                _ => bail!("Unknown bonfire action"),
            }
        }
        (Game::DarkSouls3, Checkpoints) => {
            let bonfire = darksouls3::resources::bonfires::BONFIRES
                .get(index)
                .context("Choose a bonfire")?;
            match action.operation {
                Warp => bonfire.warp(),
                Unlock => bonfire.light(),
                UnlockAll => darksouls3::event::light_all_bonfires(),
                _ => bail!("Unknown bonfire action"),
            }
        }
        (Game::Bloodborne, Checkpoints) => bloodborne::resources::bonfires::BONFIRES
            .get(index)
            .context("Choose a lamp")?
            .warp(),
        (Game::EldenRing, Checkpoints) => {
            let grace = eldenring::resources::graces::GRACES
                .get(index)
                .context("Choose a grace")?;
            match action.operation {
                Warp => grace.warp(),
                Unlock => grace.unlock(),
                UnlockAll => eldenring::event::UnlockAllGraces.execute(),
                _ => bail!("Unknown grace action"),
            }
        }
        _ => bail!("No destination selected"),
    }
}

fn ds1_locations(
    library: Library,
) -> impl Iterator<Item = &'static darksouls1::resources::WarpLocation> {
    darksouls1::resources::WARP_LOCATIONS
        .iter()
        .filter(move |location| (location.area == "Boss") == (library == Library::Bosses))
}

pub fn ds1_warp_waits_for_load(library: Library, index: usize) -> Result<bool> {
    anyhow::ensure!(
        matches!(library, Library::Bosses | Library::Checkpoints),
        "Choose a travel library"
    );
    Ok(ds1_locations(library)
        .nth(index)
        .context("Choose a destination")?
        .coords
        .is_some())
}
