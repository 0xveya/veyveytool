//! `CustomLoadouts.csv` of SilkySouls2 and SilkySouls3: a `LOADOUT,name` line,
//! an `ITEM,name,infusion,upgrade,quantity` line for each item, then `END`.
use super::{Item, Loadout};

/// The loadouts of such a file, or `None` if it isn't one.
pub(super) fn loadouts(text: &str) -> Option<Vec<Loadout>> {
    let text = text.trim().trim_start_matches('\u{feff}');
    if text.len() > super::MAX_IMPORT || !text.starts_with("LOADOUT,") {
        return None;
    }
    let mut loadouts: Vec<Loadout> = Vec::new();
    for line in text.lines() {
        let (kind, rest) = line.trim_end().split_once(',').unwrap_or((line, ""));
        match (kind, loadouts.last_mut()) {
            ("LOADOUT", _) => loadouts.push(Loadout {
                name: rest.into(),
                items: Vec::new(),
            }),
            ("ITEM", Some(loadout)) => loadout.items.extend(item(rest)),
            _ => {}
        }
    }
    Some(loadouts)
}

/// Read from the end, as names have commas: `Soul of Nadalia, Bride of Ash`.
fn item(line: &str) -> Option<Item> {
    let mut parts = line.rsplitn(4, ',');
    let quantity = parts.next()?.trim().parse().unwrap_or(1);
    let upgrade = parts.next()?.trim().parse().ok()?;
    let infusion = parts.next()?.trim();
    Some(Item {
        item_name: parts.next()?.trim().into(),
        quantity,
        upgrade,
        infusion: (infusion != "Normal").then(|| infusion.into()),
        ..Item::default()
    })
}
