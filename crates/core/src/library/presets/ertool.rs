//! What ERTool, EldenRingTool by kh0nsu, saves: a build or a set of graces per
//! line. Its files are only read.
use super::{Item, Loadout, Route, Site};
use veyveytool_games::eldenring::resources::items::{ITEMS, Item as Known};

/// Where an item is called something else there, and which one it is.
pub(super) const NAMES: &[(&str, u32)] = &[
    ("Academy Glintstone Key", 0x4000_1fad),
    ("Ancestral Spirit's Horn", 0x2000_17de),
    ("Arrow", 0x02fa_f080),
    ("Aspects of the Crucible Breath", 0x4000_1d60),
    ("Aspects of the Crucible Horns", 0x4000_1d56),
    ("Aspects of the Crucible Tail", 0x4000_1d4c),
    ("Beast Claw Incantation", 0x4000_1aa4),
    ("Beast Claw Weapon", 0x0415_3a20),
    ("Godrick's Great Rune Restored", 0x4000_00bf),
    ("Godrick's Great Rune Unrestored", 0x4000_1fd4),
    ("Golden Vow Consumable", 0x401e_90e2),
    ("Golden Vow Incantation", 0x4000_19c8),
    ("Larval Tear", 0x4000_1ff9),
    ("Letter from Volcano Manor", 0x4000_1fbf),
    ("Lord of Blood's Favor", 0x4000_1fda),
    ("Malenia's Great Rune Restored", 0x4000_00c4),
    ("Malenia's Great Rune Unrestored", 0x4000_1fd9),
    ("Mohg's Great Rune Restored", 0x4000_00c3),
    ("Mohg's Great Rune Unrestored", 0x4000_1fd8),
    ("Morgott's Great Rune Restored", 0x4000_00c1),
    ("Morgott's Great Rune Unrestored", 0x4000_1fd6),
    ("Nox Monk Bracelets", 0x1004_6d98),
    ("Nox Monk Greaves", 0x1004_6dfc),
    ("Radahn's Great Rune Restored", 0x4000_00c0),
    ("Radahn's Great Rune Unrestored", 0x4000_1fd5),
    ("Ruins Map", 0x401e_a3d0),
    ("Rykard's Great Rune Restored", 0x4000_00c2),
    ("Rykard's Great Rune Unrestored", 0x4000_1fd7),
    ("Talisman Pouch", 0x4000_2738),
    ("Terra Magicus", 0x4000_1022),
    ("Unalloyed Gold Needle", 0x4000_2004),
];

fn lines(text: &str) -> impl Iterator<Item = &str> {
    let text = text.trim_start_matches('\u{feff}');
    text.lines().map(str::trim).filter(|line| !line.is_empty())
}

/// The builds of a `builds.txt`, or `None` if it isn't one:
/// `Name|Item|Infusion|Ash of War|Level|Quantity;Item|…`.
pub(super) fn loadouts(text: &str) -> Option<Vec<Loadout>> {
    if text.len() > super::MAX_IMPORT {
        return None;
    }
    let builds = lines(text).map(|line| {
        let (name, items) = line.split_once('|')?;
        let items = items.split(';').filter(|item| !item.is_empty()).map(item);
        Some(Loadout {
            name: name.into(),
            items: items.collect::<Option<_>>()?,
        })
    });
    builds
        .collect::<Option<Vec<_>>>()
        .filter(|all| !all.is_empty())
}

fn item(text: &str) -> Option<Item> {
    let mut parts = text.split('|');
    let mut next = || parts.next();
    let (name, infusion, ash) = (next()?, next()?, next()?);
    let (level, quantity) = (next()?.parse().ok()?, next()?.parse().ok()?);
    let set = |value: &str, none: [&str; 2]| (!none.contains(&value)).then(|| value.into());
    let mut item = Item {
        item_name: name.into(),
        item_id: None,
        quantity,
        upgrade: level,
        infusion: None,
        ash_of_war_name: set(ash, ["Default", ""]),
        affinity_name: set(infusion, ["Normal", "Standard"]),
    };
    let Some((known, upgrade)) = known(name, level) else {
        // Said to be unknown under the name it has there.
        return Some(item);
    };
    item.item_name = known.name.into();
    let first = ITEMS.iter().find(|item| item.name == known.name);
    item.item_id = (first.is_some_and(|first| first.id != known.id)).then_some(known.id);
    item.upgrade += upgrade;
    item.quantity = quantity.clamp(1, i64::from(known.stack_size.max(1)));
    Some(item)
}

/// The item of that name, and its upgrade where that's part of the name. What
/// has a `level` is the weapon, if something else is called like it.
fn known(name: &str, level: i64) -> Option<(&'static Known, i64)> {
    /// Weapons have ids up to here.
    const WEAPONS: u32 = 0x1000_0000;
    /// Ashes of War have ids from here on.
    const ASHES: u32 = 0x8000_0000;
    if let Some((_, id)) = NAMES.iter().find(|(known, _)| *known == name) {
        return Some((ITEMS.iter().find(|item| item.id == *id)?, 0));
    }
    let (name, is_ash) = match name.strip_prefix("Ash of War: ") {
        Some(name) => (name, true),
        None => (name, false),
    };
    let find = |name: &str| {
        let called = |item: &&Known| item.name == name && (item.id >= ASHES) == is_ash;
        let weapon = || (ITEMS.iter()).find(|item| called(item) && item.id < WEAPONS);
        let first = || ITEMS.iter().find(called);
        (level > 0).then(weapon).flatten().or_else(first)
    };
    find(name).map(|item| (item, 0)).or_else(|| {
        // Spirit ashes: `Lone Wolf Ashes +10`, once written `+ 10`.
        let (name, upgrade) = name.rsplit_once('+')?;
        Some((find(name.trim_end())?, upgrade.trim_start().parse().ok()?))
    })
}

/// The sets of a `grace_profiles.txt`, or `None` if it isn't one:
/// `Name:76100,76101,…`.
pub(super) fn routes(text: &str) -> Option<Vec<Route>> {
    if text.len() > super::MAX_IMPORT {
        return None;
    }
    let sets = lines(text).map(|line| {
        let (name, flags) = line.rsplit_once(':')?;
        let flags = flags
            .split(',')
            .map(str::trim)
            .filter(|flag| !flag.is_empty());
        let graces = flags.map(|flag| {
            Some(Site {
                flag_id: flag.parse().ok()?,
                name: String::new(),
                main_area: String::new(),
                is_dlc: false,
            })
        });
        Some(Route {
            name: name.into(),
            graces: graces.collect::<Option<_>>()?,
        })
    });
    sets.collect::<Option<Vec<_>>>()
        .filter(|all| !all.is_empty())
}
