//! Offline map packs bundled into the binary, with curated links that the
//! name-based generator could not make.
use super::{GameEdition, MapPack, warp::WarpTarget};
use anyhow::{Context, Result};
use std::sync::OnceLock;

fn source(game: GameEdition) -> &'static str {
    match game {
        GameEdition::DarkSoulsRemastered => {
            include_str!("../../../../data/maps/packs/dsmap-ds1.json")
        }
        GameEdition::DarkSouls2Scholar => {
            include_str!("../../../../data/maps/packs/dsmap-ds2.json")
        }
        GameEdition::DarkSouls3 => include_str!("../../../../data/maps/packs/dsmap-ds3.json"),
        GameEdition::Bloodborne => {
            include_str!("../../../../data/maps/packs/dsmap-bloodborne.json")
        }
        GameEdition::EldenRing => {
            include_str!("../../../../data/maps/packs/dsmap-elden-ring.json")
        }
    }
}

/// DS Map place → Gubtool DS1 warp location `(area, name)`. The generator
/// links only unique exact names; DSR's backend uses short labels such as
/// "Quelagg" or "Bonfire 1", so these were matched by hand against the
/// schematic layout. Bosses link their arena warp; bonfires their checkpoint.
const DS1_ALIASES: &[(&str, &str, &str)] = &[
    ("boss-chaos-witch-quelaag", "Boss", "Quelagg"),
    ("boss-moonlight-butterfly", "Boss", "Butterfly"),
    ("boss-sif", "Boss", "Sif"),
    ("boss-four-kings", "Boss", "Four Kings"),
    ("boss-gravelord-nito", "Boss", "Nito"),
    ("boss-dark-sun-gwyndolin", "Boss", "Gwyndolin"),
    ("boss-ornstein-smough", "Boss", "Ornstein and Smough"),
    ("boss-crossbreed-priscilla", "Boss", "Pricilla"),
    ("boss-seath", "Boss", "Seath"),
    ("boss-ceaseless-discharge", "Boss", "Ceaseless"),
    ("boss-demon-firesage", "Boss", "Firesage"),
    ("boss-centipede-demon", "Boss", "Centipede"),
    ("boss-gwyn", "Boss", "Gwyn"),
    ("boss-black-dragon-kalameet", "Boss", "Kalameet"),
    ("boss-knight-artorias", "Boss", "Artorias"),
    ("boss-manus", "Boss", "Manus"),
    ("bonfire-undead-burg", "Undead Burg", "Bonfire"),
    ("bonfire-undead-parish", "Undead Parish", "Andre"),
    ("bonfire-the-depths", "Depths", "Bonfire"),
    ("bonfire-blighttown-swamp", "Blighttown", "Swamp"),
    (
        "bonfire-daughter-of-chaos",
        "Blighttown",
        "Quelaag's Domain",
    ),
    ("bonfire-great-hollow", "Great Hollow", "Great Hollow"),
    ("bonfire-ash-lake", "Ash Lake", "Entrance"),
    ("bonfire-ash-lake-dragon", "Ash Lake", "Covenant"),
    ("bonfire-catacombs", "The Catacombs", "Bonfire "),
    ("bonfire-vamos", "The Catacombs", "Vamos"),
    (
        "bonfire-tomb-of-the-giants",
        "Tomb of the Giants",
        "Bonfire 1",
    ),
    (
        "bonfire-tomb-of-the-giants-lower",
        "Tomb of the Giants",
        "Bonfire 2",
    ),
    ("bonfire-sens-fortress", "Sen's Fortress", "Bonfire"),
    ("bonfire-anor-londo", "Anor Londo", "1st Bonfire"),
    ("bonfire-darkmoon-tomb", "Anor Londo", "Gwyndolin Bonfire"),
    ("bonfire-anor-interior", "Anor Londo", "Interior"),
    ("bonfire-painted-world", "Painted World", "Bonfire"),
    ("bonfire-archives-prison", "The Duke's Archives", "Cell"),
    (
        "bonfire-demon-ruins",
        "Demon Ruins",
        "Bonfire before Ceaseless",
    ),
    (
        "bonfire-demon-ruins-capra",
        "Demon Ruins",
        "Bonfire before Firesage",
    ),
    (
        "bonfire-demon-ruins-firesage",
        "Demon Ruins",
        "Bonfire before Centipede",
    ),
    (
        "bonfire-oolacile-township-dungeon",
        "Oolacile",
        "Township Dungeon",
    ),
];

/// DS2 place name → Gubtool bonfire name where the sources spell it differently.
const DS2_ALIASES: &[(&str, &str)] = &[
    ("Harval's Resting Place", "Harvel's Resting Place"),
    ("Priestess' Chamber", "Priestess's Chamber"),
    ("Unseen Path to Heide", "Unseen Path to Heide's"),
    ("The Blue Cathedral", "Cathedral of Blue"),
];

/// Lowercase letters and digits only, without "the", so "Fire Keepers'
/// Dwelling" and "Fire Keeper's Dwelling" compare equal.
fn normalize(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && *w != "the")
        .collect::<Vec<_>>()
        .concat()
}

/// Link unlinked bonfires and bosses to the one destination of the same kind
/// whose normalized name matches (or a DS2 alias). Ambiguous names stay unlinked.
fn link_by_name(game: GameEdition, pack: &mut MapPack) {
    use super::warp::DestinationKind;
    let destinations = super::warp::destinations(game);
    for place in pack.places.iter_mut().filter(|p| p.warp.is_none()) {
        let kind = match place.kind.as_str() {
            "bonfire" => DestinationKind::Checkpoint,
            "boss" => DestinationKind::Boss,
            _ => continue,
        };
        let wanted = DS2_ALIASES
            .iter()
            .find(|(from, _)| game == GameEdition::DarkSouls2Scholar && *from == place.name)
            .map_or_else(|| normalize(&place.name), |(_, to)| normalize(to));
        let mut matches = destinations
            .iter()
            .filter(|d| d.kind == kind && normalize(&d.name) == wanted);
        if let (Some(found), None) = (matches.next(), matches.next()) {
            place.warp = Some(WarpTarget::Catalog {
                destination_id: found.id.clone(),
            });
        }
    }
}

fn load(game: GameEdition) -> Result<MapPack> {
    let mut pack: MapPack = serde_json::from_str(source(game)).context("Parse bundled map")?;
    if game == GameEdition::DarkSoulsRemastered {
        for (place_id, area, name) in DS1_ALIASES {
            let destination = super::warp::ds1_destination_id(area, name)
                .with_context(|| format!("DS1 alias {area}/{name}"))?;
            if let Some(place) = pack
                .places
                .iter_mut()
                .find(|p| p.id == *place_id && p.warp.is_none())
            {
                place.warp = Some(WarpTarget::Catalog {
                    destination_id: destination,
                });
            }
        }
    }
    link_by_name(game, &mut pack);
    pack.validate()?;
    Ok(pack)
}

/// The schematic map for `game`, parsed and validated once.
pub fn schematic(game: GameEdition) -> Result<&'static MapPack> {
    static PACKS: [OnceLock<Result<MapPack, String>>; 5] = [const { OnceLock::new() }; 5];
    let index = GameEdition::ALL
        .iter()
        .position(|g| *g == game)
        .unwrap_or_default();
    PACKS[index]
        .get_or_init(|| load(game).map_err(|e| format!("{e:#}")))
        .as_ref()
        .map_err(|e| anyhow::anyhow!("{e}"))
}
