use super::{Action, Choice, Entry, Library};
use anyhow::{Context, Result, bail, ensure};
use gubtool_bindings::{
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
                DS1_CATEGORIES
                    .iter()
                    .map(|(_, label)| Entry::new(*label, ""))
                    .collect()
            } else {
                ds1::resources::ITEMS
                    .iter()
                    .map(|item| Entry::new(item.name, ds1_category(item.category)))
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
                let (category, _) = DS1_CATEGORIES.get(index).context("Choose a category")?;
                let requests = ds1::resources::ITEMS
                    .iter()
                    .filter(|item| item.category == *category)
                    .map(|item| {
                        item.spawn_request(
                            quantity.min(item.stack_size),
                            upgrade.min(ds1_max_upgrade(item, ds1::item::Infusion::Normal)),
                            ds1::item::Infusion::Normal,
                        )
                    })
                    .collect::<Result<Vec<_>>>()?;
                for request in requests {
                    request.spawn()?;
                }
                return Ok(());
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
            request.clamp_values();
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

fn number(text: &str, default: u32) -> Result<u32> {
    let text = text.trim();
    if text.is_empty() {
        Ok(default)
    } else {
        Ok(text.parse()?)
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
                DS1_CATEGORIES.len()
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

const DS1_CATEGORIES: &[(ds1::item::ItemCategory, &str)] = &[
    (ds1::item::ItemCategory::Weapon, "Weapons"),
    (ds1::item::ItemCategory::Armor, "Armor"),
    (ds1::item::ItemCategory::Ring, "Rings"),
    (ds1::item::ItemCategory::Goods, "Goods"),
];

fn ds1_category(category: ds1::item::ItemCategory) -> &'static str {
    DS1_CATEGORIES
        .iter()
        .find(|(value, _)| *value == category)
        .unwrap()
        .1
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
