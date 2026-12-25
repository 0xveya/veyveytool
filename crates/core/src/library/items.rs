use super::{Action, Choice, Entry, Library};
use anyhow::{Context, Result, bail, ensure};
use veyveytool_games::{
    Game, darksouls1 as ds1, darksouls2 as ds2, darksouls3 as ds3, eldenring as er,
};

pub fn entries(game: Game, library: Library) -> Vec<Entry> {
    macro_rules! items {
        ($game:ident) => {{
            use $game::resources::items::{ITEMS, ItemCategory};
            if library == Library::Categories {
                ItemCategory::ARRAY
                    .iter()
                    .map(|item| Entry::new(item.to_string(), ""))
                    .collect()
            } else {
                ITEMS
                    .iter()
                    .map(|item| Entry::new(item.name, item.category.to_string()))
                    .collect()
            }
        }};
    }
    match game {
        Game::DarkSouls1 => {
            if library == Library::Categories {
                ds1::resources::ItemGroup::ALL
                    .iter()
                    .map(|group| Entry::new(group.name(), ""))
                    .collect()
            } else {
                ds1::resources::ITEMS
                    .iter()
                    .map(|item| Entry::new(item.name, item.group.name()))
                    .collect()
            }
        }
        Game::DarkSouls2 => items!(ds2),
        Game::DarkSouls3 => items!(ds3),
        Game::EldenRing => items!(er),
        Game::Bloodborne => Vec::new(),
    }
}

#[derive(Default)]
pub struct Options {
    pub quantity: bool,
    pub upgrade: bool,
    pub modifiers: Vec<Choice>,
    pub modifier_label: &'static str,
    pub affinities: Vec<Choice>,
    pub hint: Option<String>,
}

pub fn options(game: Game, library: Library, index: usize, modifier: Option<usize>) -> Options {
    if library == Library::Categories && game == Game::DarkSouls1 {
        return Options { hint: Some("One of each weapon, full stacks for other groups. Serial spawning with 10 ms between items; cancel at any time.".into()), ..Options::default() };
    }
    if library == Library::Categories {
        return Options {
            quantity: true,
            upgrade: true,
            ..Options::default()
        };
    }
    match game {
        Game::DarkSouls1 => {
            let item = &ds1::resources::ITEMS[index];
            let infusions = ds1_infusions(item);
            let infusion = modifier
                .and_then(|index| infusions.get(index))
                .map_or(ds1::item::Infusion::Normal, |(infusion, _)| *infusion);
            Options {
                quantity: item.stack_size > 1,
                upgrade: ds1_max_upgrade(item, infusion) > 0,
                modifiers: if infusions.len() > 1 {
                    Choice::list(infusions.iter().map(|(_, label)| (*label).into()))
                } else {
                    Vec::new()
                },
                modifier_label: "Infusion",
                hint: Some(format!(
                    "Stack limit: {} · Upgrade limit: +{}",
                    item.stack_size,
                    ds1_max_upgrade(item, infusion)
                )),
                ..Options::default()
            }
        }
        Game::DarkSouls2 => {
            let item = ds2::resources::items::ITEMS[index];
            let request = ds2::item::ItemSpawnRequest {
                item,
                quantity: 1,
                upgrade: 0,
                infusion: ds2::resources::items::infusions::Infusion::Normal,
            };
            Options {
                quantity: request.can_quantity(),
                upgrade: request.can_upgrade(),
                modifiers: if request.can_infuse() {
                    Choice::list(item.available_infusions().iter().map(ToString::to_string))
                } else {
                    Vec::new()
                },
                modifier_label: "Infusion",
                ..Options::default()
            }
        }
        Game::DarkSouls3 => {
            use ds3::resources::items::infusions::{INFUSIONS, Infusion};
            let item = ds3::resources::items::ITEMS[index];
            let request = ds3::item::ItemSpawnRequest {
                item,
                quantity: 1,
                upgrade: 0,
                infusion: Infusion::Normal,
            };
            Options {
                quantity: request.can_quantity(),
                upgrade: request.can_upgrade(),
                modifiers: if request.can_infuse() {
                    Choice::list(INFUSIONS.iter().map(ToString::to_string))
                } else {
                    Vec::new()
                },
                modifier_label: "Infusion",
                ..Options::default()
            }
        }
        Game::EldenRing => {
            let item = er::resources::items::ITEMS[index];
            let request = er::item::ItemSpawnRequest::new(item);
            let mut options = Options {
                quantity: request.can_quantity(),
                upgrade: request.can_upgrade(),
                ..Options::default()
            };
            if request.can_aow() {
                let ashes = item.valid_aows();
                options.modifiers = Choice::list(ashes.iter().map(|ash| ash.name.into()));
                options.modifier_label = "Ash of War";
                let ash = modifier
                    .and_then(|index| ashes.get(index))
                    .copied()
                    .unwrap_or(request.aow);
                options.affinities = Choice::list(
                    ash.valid_affinities()
                        .iter()
                        .map(|affinity| affinity.name.into()),
                );
            }
            options
        }
        Game::Bloodborne => Options::default(),
    }
}

pub fn execute(action: &Action) -> Result<()> {
    let index = action.index;
    let options = options(action.game, action.library, index, action.modifier);
    let quantity = if options.quantity {
        number(&action.quantity, 1).context("Invalid quantity")?
    } else {
        1
    };
    let upgrade = if options.upgrade {
        number(&action.upgrade, 0).context("Invalid upgrade")?
    } else {
        0
    };
    ensure!(quantity > 0, "Quantity must be positive");
    let category = action.library == Library::Categories;
    match action.game {
        Game::DarkSouls1 => {
            if category {
                bail!(
                    "Start category spawning through the resident game service for progress and cancellation"
                );
            }
            let item = &ds1::resources::ITEMS[index];
            let infusions = ds1_infusions(item);
            let infusion = action
                .modifier
                .and_then(|index| infusions.get(index))
                .map_or(ds1::item::Infusion::Normal, |(infusion, _)| *infusion);
            item.spawn_request(quantity, upgrade, infusion)?.spawn()
        }
        Game::DarkSouls2 => {
            use ds2::resources::items::{ITEMS, ItemCategory, infusions::Infusion};
            if category {
                let category = *ItemCategory::ARRAY
                    .get(index)
                    .context("Choose a category")?;
                return ds2::item::mass_spawn(category, quantity, upgrade, Infusion::Normal);
            }
            let item = ITEMS[index];
            let infusion = action
                .modifier
                .and_then(|index| item.available_infusions().get(index).copied())
                .unwrap_or(Infusion::Normal);
            let mut request = ds2::item::ItemSpawnRequest {
                item,
                quantity,
                upgrade,
                infusion,
            };
            request.spawn()
        }
        Game::DarkSouls3 => {
            use ds3::resources::items::{
                ITEMS, ItemCategory,
                infusions::{INFUSIONS, Infusion},
            };
            if category {
                let category = *ItemCategory::ARRAY
                    .get(index)
                    .context("Choose a category")?;
                return ds3::item::mass_spawn(category, quantity, upgrade, Infusion::Normal);
            }
            let infusion = action
                .modifier
                .and_then(|index| INFUSIONS.get(index).copied())
                .unwrap_or(Infusion::Normal);
            ds3::item::ItemSpawnRequest {
                item: ITEMS[index],
                quantity,
                upgrade,
                infusion,
            }
            .spawn()
        }
        Game::EldenRing => {
            use er::resources::items::{ITEMS, ItemCategory};
            if category {
                let category = *ItemCategory::ARRAY
                    .get(index)
                    .context("Choose a category")?;
                return er::item::mass_spawn(category, quantity.into(), upgrade.into());
            }
            let item = ITEMS[index];
            let mut request = er::item::ItemSpawnRequest::new(item)
                .with_quantity(quantity.into())
                .with_upgrade(upgrade.into());
            if let Some(ash) = action
                .modifier
                .and_then(|index| item.valid_aows().get(index).copied())
            {
                request.aow = ash;
            }
            if let Some(affinity) = action
                .affinity
                .and_then(|index| request.aow.valid_affinities().get(index).copied())
            {
                request.affinity = affinity;
            }
            request.spawn()
        }
        Game::Bloodborne => bail!("Item spawning is unavailable for Bloodborne"),
    }
}

pub(super) fn number(text: &str, default: u32) -> Result<u32> {
    let text = text.trim();
    if text.is_empty() {
        Ok(default)
    } else {
        Ok(text.parse()?)
    }
}

/// What an item is called, and its id in the game.
pub(super) fn identity(game: Game, index: usize) -> Option<(&'static str, u32)> {
    match game {
        Game::DarkSouls1 => (ds1::resources::ITEMS.get(index)).map(|item| (item.name, item.id)),
        Game::DarkSouls2 => (ds2::resources::items::ITEMS.get(index))
            .map(|item| (item.name, item.id.cast_unsigned())),
        Game::DarkSouls3 => {
            (ds3::resources::items::ITEMS.get(index)).map(|item| (item.name, item.id))
        }
        Game::EldenRing => {
            (er::resources::items::ITEMS.get(index)).map(|item| (item.name, item.id))
        }
        Game::Bloodborne => None,
    }
}

/// Where an item is in the list: the first one of that name, or the one with
/// this id.
pub(super) fn find(game: Game, name: &str, id: Option<u32>) -> Option<usize> {
    let items = || {
        (0..count(game, Library::Items))
            .filter_map(|index| Some((index, identity(game, index)?)))
            .filter(|(_, (known, _))| *known == name)
    };
    (items().find(|(_, (_, known))| id.is_none_or(|id| *known == id)))
        .or_else(|| items().next())
        .map(|(index, _)| index)
}

/// How many of an item can be spawned, and how far it can be upgraded.
pub(super) struct Limits {
    pub stack: u32,
    pub quantity: u32,
    pub upgrade: u32,
}

pub(super) fn limits(game: Game, index: usize, modifier: Option<usize>) -> Limits {
    let (stack, quantity, upgrade) = match game {
        Game::DarkSouls1 => {
            let item = &ds1::resources::ITEMS[index];
            let infusion = modifier
                .and_then(|index| ds1_infusions(item).get(index).copied())
                .map_or(ds1::item::Infusion::Normal, |(infusion, _)| infusion);
            let upgrade = ds1_max_upgrade(item, infusion);
            (item.stack_size, item.stack_size, upgrade)
        }
        Game::DarkSouls2 => {
            let item = &ds2::resources::items::ITEMS[index];
            let stack = item.stack_size.unsigned_abs();
            let upgrade = item.max_upgrade.unwrap_or_default().unsigned_abs();
            (stack, stack, upgrade)
        }
        Game::DarkSouls3 => {
            let item = &ds3::resources::items::ITEMS[index];
            (item.stack_size, item.max_quantity(), item.max_upgrade())
        }
        Game::EldenRing | Game::Bloodborne => (1, 1, 0),
    };
    Limits {
        stack: stack.max(1),
        quantity: quantity.max(1),
        upgrade,
    }
}

pub fn count(game: Game, library: Library) -> usize {
    macro_rules! count {
        ($game:ident) => {{
            use $game::resources::items::{ITEMS, ItemCategory};
            if library == Library::Categories {
                ItemCategory::ARRAY.len()
            } else {
                ITEMS.len()
            }
        }};
    }
    match game {
        Game::DarkSouls1 => {
            if library == Library::Categories {
                ds1::resources::ItemGroup::ALL.len()
            } else {
                ds1::resources::ITEMS.len()
            }
        }
        Game::DarkSouls2 => count!(ds2),
        Game::DarkSouls3 => count!(ds3),
        Game::EldenRing => count!(er),
        Game::Bloodborne => 0,
    }
}

pub fn ds1_category_requests(index: usize) -> Result<Vec<ds1::item::ItemSpawnRequest>> {
    let group = *ds1::resources::ItemGroup::ALL
        .get(index)
        .context("Choose a category")?;
    ds1::resources::ITEMS
        .iter()
        .filter(|item| item.group == group)
        .map(|item| {
            item.spawn_request(
                if group == ds1::resources::ItemGroup::Weapons {
                    1
                } else {
                    item.stack_size
                },
                0,
                ds1::item::Infusion::Normal,
            )
        })
        .collect()
}

fn ds1_infusions(item: &ds1::resources::Item) -> Vec<(ds1::item::Infusion, &'static str)> {
    use ds1::item::Infusion::*;
    [
        (Normal, "Normal"),
        (Crystal, "Crystal"),
        (Lightning, "Lightning"),
        (Raw, "Raw"),
        (Magic, "Magic"),
        (Enchanted, "Enchanted"),
        (Divine, "Divine"),
        (Occult, "Occult"),
        (Fire, "Fire"),
        (Chaos, "Chaos"),
    ]
    .into_iter()
    .filter(|(infusion, _)| item.spawn_request(1, 0, *infusion).is_ok())
    .collect()
}

fn ds1_max_upgrade(item: &ds1::resources::Item, infusion: ds1::item::Infusion) -> u32 {
    (0..=15)
        .rev()
        .find(|upgrade| item.spawn_request(1, *upgrade, infusion).is_ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{Library, entries};
    use veyveytool_games::Game;

    #[test]
    fn every_category_has_items_in_the_list() {
        for game in [
            Game::DarkSouls1,
            Game::DarkSouls2,
            Game::DarkSouls3,
            Game::EldenRing,
        ] {
            let items = entries(game, Library::Items);
            for category in entries(game, Library::Categories) {
                assert!(
                    items.iter().any(|item| item.detail == category.name),
                    "{game:?} has no {}",
                    category.name
                );
            }
        }
    }
}
