//! Stable catalog destinations and explicit native-coordinate warp requests.
//! Execute only through the serialized game service. Catalog coordinates are
//! sourced from Gubtool; they are not evidence of collision or live calibration.
use super::GameEdition;
use crate::library::{self, Library, Operation};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use veyveytool_games::{Game, bloodborne, darksouls1, darksouls2, darksouls3, eldenring};

pub const BACKEND_REVISION: &str = "8414387592e60bb41edc453d1d499b1cc6f70aa7";

impl GameEdition {
    pub const ALL: [Self; 5] = [
        Self::DarkSoulsRemastered,
        Self::DarkSouls2Scholar,
        Self::DarkSouls3,
        Self::Bloodborne,
        Self::EldenRing,
    ];
    pub fn backend(self) -> Game {
        match self {
            Self::DarkSoulsRemastered => Game::DarkSouls1,
            Self::DarkSouls2Scholar => Game::DarkSouls2,
            Self::DarkSouls3 => Game::DarkSouls3,
            Self::Bloodborne => Game::Bloodborne,
            Self::EldenRing => Game::EldenRing,
        }
    }
}

impl From<Game> for GameEdition {
    fn from(game: Game) -> Self {
        match game {
            Game::DarkSouls1 => Self::DarkSoulsRemastered,
            Game::DarkSouls2 => Self::DarkSouls2Scholar,
            Game::DarkSouls3 => Self::DarkSouls3,
            Game::Bloodborne => Self::Bloodborne,
            Game::EldenRing => Self::EldenRing,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum NativeFrame {
    /// A native block ID, in area/block/map/variant order.
    Map { id: [u8; 4] },
    /// Coordinates relative to the backend's transition through this checkpoint.
    Checkpoint { id: u64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Orientation {
    Yaw { radians: f64 },
    Quaternion { xyzw: [f64; 4] },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DestinationKind {
    Boss,
    Checkpoint,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Destination {
    pub id: String,
    pub game: GameEdition,
    pub name: String,
    pub kind: DestinationKind,
    pub frame: NativeFrame,
    pub coordinates: Option<[f64; 3]>,
    pub orientation: Option<Orientation>,
    pub icon: super::MarkerIcon,
    pub automatic: Option<super::tracking::StatusBinding>,
    /// Native map (area, block, region, index) the destination lies in, when
    /// known; compared with `tracking::PlayerPosition::map`.
    #[serde(default)]
    pub map: Option<[u8; 4]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NativePlanView {
    pub frame: NativeFrame,
    pub projection: super::spatial::PlanView,
}

impl Destination {
    /// Click a native XZ view with an explicit landing elevation. Schematic
    /// views must first be calibrated into this destination's native frame.
    pub fn point_at(
        &self,
        view: &NativePlanView,
        pixel: [f64; 2],
        elevation: f64,
    ) -> Result<WarpTarget> {
        ensure!(
            view.frame == self.frame,
            "Map view belongs to a different native frame"
        );
        let target = WarpTarget::Point {
            anchor_id: self.id.clone(),
            frame: self.frame.clone(),
            coordinates: view.projection.point_at(pixel, elevation)?,
            orientation: self
                .orientation
                .clone()
                .context("Anchor has no native orientation")?,
        };
        validate(self.game, &target)?;
        Ok(target)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum WarpTarget {
    Catalog {
        destination_id: String,
    },
    /// Free points require an explicit native frame, elevation and orientation.
    /// The anchor supplies the map transition, DLC rules and encounter context.
    Point {
        anchor_id: String,
        frame: NativeFrame,
        coordinates: [f64; 3],
        orientation: Orientation,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WarpRequest {
    pub game: GameEdition,
    pub expected_pid: u32,
    pub target: WarpTarget,
}

struct Entry {
    destination: Destination,
    library: Library,
    index: usize,
    resource: usize,
}

fn coordinate_key(p: [f32; 3]) -> String {
    p.map(|x| format!("{:08x}", x.to_bits())).join("-")
}
fn checkpoint(id: u64) -> NativeFrame {
    NativeFrame::Checkpoint { id }
}
fn yaw(angle: f32) -> Option<Orientation> {
    Some(Orientation::Yaw {
        radians: f64::from(angle),
    })
}
fn coords(p: [f32; 3]) -> Option<[f64; 3]> {
    Some(p.map(f64::from))
}

fn entries(game: GameEdition) -> Vec<Entry> {
    let mut result = Vec::new();
    let mut add = |library: Library,
                   index,
                   resource,
                   id: String,
                   name: &str,
                   frame,
                   coordinates,
                   orientation| {
        result.push(Entry {
            destination: Destination {
                id,
                game,
                name: name.into(),
                kind: if library == Library::Bosses {
                    DestinationKind::Boss
                } else {
                    DestinationKind::Checkpoint
                },
                frame,
                coordinates,
                orientation,
                icon: super::MarkerIcon::for_place(
                    game,
                    if library == Library::Bosses {
                        "boss"
                    } else {
                        "checkpoint"
                    },
                ),
                automatic: None,
                map: None,
            },
            library,
            index,
            resource,
        });
    };
    match game {
        GameEdition::DarkSoulsRemastered => {
            let mut bosses = 0;
            let mut locations = 0;
            for (resource, p) in darksouls1::resources::WARP_LOCATIONS.iter().enumerate() {
                let (library, index) = if p.area == "Boss" {
                    let n = bosses;
                    bosses += 1;
                    (Library::Bosses, n)
                } else {
                    let n = locations;
                    locations += 1;
                    (Library::Checkpoints, n)
                };
                let suffix = p.coords.map_or_else(|| "checkpoint".into(), coordinate_key);
                add(
                    library,
                    index,
                    resource,
                    format!("location:{}:{suffix}", p.bonfire),
                    p.name,
                    checkpoint(u64::from(p.bonfire)),
                    p.coords.map(|p| p.map(f64::from)),
                    p.coords.and(yaw(p.angle)),
                );
            }
        }
        GameEdition::DarkSouls2Scholar => {
            for (i, p) in darksouls2::resources::bosses::BOSSES.iter().enumerate() {
                add(
                    Library::Bosses,
                    i,
                    i,
                    format!("boss:{}", p.death_flag),
                    p.name,
                    NativeFrame::Map {
                        id: (p.map_id as u32).to_be_bytes(),
                    },
                    coords([p.pos[0], p.pos[1], p.pos[2]]),
                    Some(Orientation::Quaternion {
                        xyzw: p.quaternion.map(f64::from),
                    }),
                );
            }
            for (i, p) in darksouls2::resources::bonfires::BONFIRES.iter().enumerate() {
                add(
                    Library::Checkpoints,
                    i,
                    i,
                    format!("checkpoint:{}", p.bonfire_id),
                    p.name,
                    checkpoint(u64::from(p.bonfire_id)),
                    None,
                    None,
                );
            }
        }
        GameEdition::DarkSouls3 => {
            for (i, p) in darksouls3::resources::bosses::BOSSES.iter().enumerate() {
                add(
                    Library::Bosses,
                    i,
                    i,
                    format!("boss:{}:{}", p.bonfire_id, coordinate_key(p.coords)),
                    p.name,
                    checkpoint(u64::from(p.bonfire_id)),
                    coords(p.coords),
                    yaw(p.angle),
                );
            }
            for (i, p) in darksouls3::resources::bonfires::BONFIRES.iter().enumerate() {
                add(
                    Library::Checkpoints,
                    i,
                    i,
                    format!("checkpoint:{}:{}", p.bonfire_id, p.name),
                    p.name,
                    checkpoint(u64::from(p.bonfire_id)),
                    None,
                    None,
                );
            }
        }
        GameEdition::Bloodborne => {
            for (i, p) in bloodborne::resources::bosses::BOSSES.iter().enumerate() {
                add(
                    Library::Bosses,
                    i,
                    i,
                    format!("boss:{}", p.death_flag),
                    p.name,
                    checkpoint(u64::from(p.bonfire_id)),
                    coords(p.coords),
                    yaw(p.angle),
                );
            }
            for (i, p) in bloodborne::resources::bonfires::BONFIRES.iter().enumerate() {
                add(
                    Library::Checkpoints,
                    i,
                    i,
                    format!("checkpoint:{}", p.id),
                    p.name,
                    checkpoint(u64::from(p.id)),
                    None,
                    None,
                );
            }
        }
        GameEdition::EldenRing => {
            for (i, p) in eldenring::resources::bosses::BOSSES.iter().enumerate() {
                add(
                    Library::Bosses,
                    i,
                    i,
                    format!(
                        "boss:{}:{}:{}",
                        p.block_id,
                        coordinate_key(p.coords),
                        p.name
                    ),
                    p.name,
                    NativeFrame::Map {
                        id: p.block_id.to_be_bytes(),
                    },
                    coords(p.coords),
                    yaw(p.angle),
                );
            }
            for (i, p) in eldenring::resources::graces::GRACES.iter().enumerate() {
                add(
                    Library::Checkpoints,
                    i,
                    i,
                    format!("checkpoint:{}", p.grace_entity_id),
                    p.name,
                    checkpoint(p.grace_entity_id as u64),
                    None,
                    None,
                );
            }
        }
    }
    for entry in &mut result {
        entry.destination.map = match (game, entry.library) {
            // DSR bonfire IDs start with the area and block: 1012962 → m10_01.
            (GameEdition::DarkSoulsRemastered, _) => {
                let id = darksouls1::resources::WARP_LOCATIONS[entry.resource].bonfire;
                Some([(id / 100_000) as u8, ((id / 10_000) % 10) as u8, 0, 0])
            }
            (GameEdition::DarkSouls2Scholar, Library::Bosses) => Some(
                (darksouls2::resources::bosses::BOSSES[entry.resource].map_id as u32).to_be_bytes(),
            ),
            (GameEdition::DarkSouls2Scholar, _) => Some(
                (darksouls2::resources::bonfires::BONFIRES[entry.resource].map_id as u32)
                    .to_be_bytes(),
            ),
            (GameEdition::DarkSouls3, Library::Bosses) => {
                let id = darksouls3::resources::bosses::BOSSES[entry.resource].bonfire_id;
                Some([(id / 100_000) as u8, ((id / 10_000) % 10) as u8, 0, 0])
            }
            (GameEdition::DarkSouls3, _) => {
                let id = darksouls3::resources::bonfires::BONFIRES[entry.resource].bonfire_id;
                Some([(id / 100_000) as u8, ((id / 10_000) % 10) as u8, 0, 0])
            }
            (GameEdition::EldenRing, Library::Bosses) => Some(
                eldenring::resources::bosses::BOSSES[entry.resource]
                    .block_id
                    .to_be_bytes(),
            ),
            _ => None,
        };
    }
    for entry in &mut result {
        use super::{ProgressState, tracking::StatusBinding};
        let flag = match (game, entry.library) {
            (GameEdition::DarkSouls2Scholar, Library::Bosses) => {
                Some(darksouls2::resources::bosses::BOSSES[entry.resource].death_flag)
            }
            (GameEdition::Bloodborne, Library::Bosses) => {
                Some(bloodborne::resources::bosses::BOSSES[entry.resource].death_flag)
            }
            (GameEdition::DarkSoulsRemastered, Library::Bosses) => {
                let name = darksouls1::resources::WARP_LOCATIONS[entry.resource].name;
                DS1_BOSS_FLAGS
                    .iter()
                    .find(|(boss, _)| *boss == name)
                    .map(|(_, flag)| *flag)
            }
            (GameEdition::EldenRing, Library::Bosses) => eldenring::resources::bosses::BOSSES
                [entry.resource]
                .flags
                .first()
                .map(|f| f.0),
            _ => None,
        };
        entry.destination.automatic = if let Some(flag_id) = flag {
            Some(StatusBinding::EventFlag {
                flag_id,
                when_set: ProgressState::Dead,
                when_clear: ProgressState::Alive,
            })
        } else {
            match (game, entry.library) {
                (GameEdition::DarkSouls2Scholar, Library::Checkpoints) => {
                    Some(StatusBinding::Ds2Bonfire {
                        bonfire_id: darksouls2::resources::bonfires::BONFIRES[entry.resource]
                            .bonfire_id,
                    })
                }
                (GameEdition::EldenRing, Library::Checkpoints) => Some(StatusBinding::EventFlag {
                    flag_id: eldenring::resources::graces::GRACES[entry.resource].flag_id,
                    when_set: ProgressState::Unlocked,
                    when_clear: ProgressState::Locked,
                }),
                _ => None,
            }
        };
    }
    result
}

/// The DS1 destination for a backend warp location `(area, name)`.
#[cfg(feature = "schematic-maps")]
pub(crate) fn ds1_destination_id(area: &str, name: &str) -> Option<String> {
    let resource = darksouls1::resources::WARP_LOCATIONS
        .iter()
        .position(|p| p.area == area && p.name == name)?;
    entries(GameEdition::DarkSoulsRemastered)
        .into_iter()
        .find(|e| e.resource == resource)
        .map(|e| e.destination.id)
}

/// DSR boss death flags (the event flags SoulSplitter and the community
/// autosplitters use), keyed by Gubtool's short boss names.
const DS1_BOSS_FLAGS: &[(&str, u32)] = &[
    ("Asylum Demon", 16),
    ("Sanctuary Guardian", 11210000),
    ("Artorias", 11210001),
    ("Bed of Chaos", 10),
    ("Bell Gargoyles", 3),
    ("Butterfly", 11200900),
    ("Capra Demon", 11010902),
    ("Ceaseless", 11410900),
    ("Centipede", 11410901),
    ("Firesage", 11410410),
    ("Four Kings", 13),
    ("Gaping Dragon", 2),
    ("Gwyndolin", 11510900),
    ("Gwyn", 15),
    ("Iron Golem", 11),
    ("Kalameet", 11210004),
    ("Manus", 11210002),
    ("Nito", 7),
    ("Ornstein and Smough", 12),
    ("Pinwheel", 6),
    ("Pricilla", 4),
    ("Quelagg", 9),
    ("Seath", 14),
    ("Sif", 5),
    ("Stray Demon", 11810900),
    ("Taurus Demon", 11010901),
];

pub fn destinations(game: GameEdition) -> Vec<Destination> {
    entries(game).into_iter().map(|e| e.destination).collect()
}

/// Every destination with the area Travel lists it under (empty if unknown).
#[cfg(any(test, not(feature = "schematic-maps")))]
pub(super) fn destinations_with_areas(game: GameEdition) -> Vec<(Destination, String)> {
    let bosses = library::entries(game.backend(), Library::Bosses);
    let checkpoints = library::entries(game.backend(), Library::Checkpoints);
    entries(game)
        .into_iter()
        .map(|entry| {
            let listed = match entry.library {
                Library::Bosses => &bosses,
                _ => &checkpoints,
            };
            let area = &listed[entry.index].detail;
            // Dark Souls II lists its checkpoints by map number.
            let named = area.chars().any(char::is_alphabetic) && area != "Boss";
            (
                entry.destination,
                if named { area.clone() } else { String::new() },
            )
        })
        .collect()
}

/// Reads a map id like `m10_02_00_00`.
pub fn parse_map_id(id: &str) -> Option<[u8; 4]> {
    let mut parts = id.strip_prefix(['m', 'M'])?.split('_');
    let mut next = || parts.next()?.parse::<u8>().ok();
    Some([next()?, next()?, next()?, next()?])
}

/// Writes a map id like `m10_02_00_00`.
pub fn format_map_id([a, b, c, d]: [u8; 4]) -> String {
    format!("m{a:02}_{b:02}_{c:02}_{d:02}")
}

/// Build a validated [`WarpTarget::Point`] for an arbitrary native position in
/// `map` (area, block, region, index) by picking the closest coordinate-bearing
/// anchor destination on that map.
pub fn point_for_map(
    game: GameEdition,
    map: [u8; 4],
    coordinates: [f64; 3],
    yaw_rad: f64,
) -> Option<WarpTarget> {
    let anchor = destinations(game)
        .into_iter()
        .filter(|d| d.map == Some(map) && d.coordinates.is_some() && d.orientation.is_some())
        .min_by(|a, b| {
            let dist = |c: [f64; 3]| (0..3).map(|k| (c[k] - coordinates[k]).powi(2)).sum::<f64>();
            dist(a.coordinates.unwrap()).total_cmp(&dist(b.coordinates.unwrap()))
        })?;
    let orientation = match anchor.orientation {
        Some(Orientation::Yaw { .. }) => Orientation::Yaw { radians: yaw_rad },
        Some(Orientation::Quaternion { .. }) => {
            let half = yaw_rad * 0.5;
            Orientation::Quaternion {
                xyzw: [0.0, half.sin(), 0.0, half.cos()],
            }
        }
        None => return None,
    };
    let target = WarpTarget::Point {
        anchor_id: anchor.id,
        frame: anchor.frame,
        coordinates,
        orientation,
    };
    validate(game, &target).ok()?;
    Some(target)
}

fn resolve(game: GameEdition, target: &WarpTarget) -> Result<Entry> {
    let id = match target {
        WarpTarget::Catalog { destination_id } => destination_id,
        WarpTarget::Point { anchor_id, .. } => anchor_id,
    };
    let mut matching = entries(game)
        .into_iter()
        .filter(|e| &e.destination.id == id);
    let entry = matching.next().context("Unknown map warp destination")?;
    ensure!(matching.next().is_none(), "Ambiguous map warp destination");
    if let WarpTarget::Point {
        frame,
        coordinates,
        orientation,
        ..
    } = target
    {
        ensure!(
            entry.destination.coordinates.is_some(),
            "This anchor has no native coordinate frame"
        );
        ensure!(
            &entry.destination.frame == frame,
            "Point belongs to a different native frame"
        );
        ensure!(
            coordinates
                .iter()
                .all(|n| n.is_finite() && n.abs() <= f64::from(f32::MAX)),
            "Warp coordinates must be finite f32 values"
        );
        match (orientation, &entry.destination.orientation) {
            (Orientation::Yaw { radians }, Some(Orientation::Yaw { .. })) => ensure!(
                radians.is_finite() && radians.abs() <= f64::from(f32::MAX),
                "Warp angle must be finite"
            ),
            (Orientation::Quaternion { xyzw }, Some(Orientation::Quaternion { .. })) => ensure!(
                xyzw.iter().all(|n| n.is_finite())
                    && (xyzw.iter().map(|n| n * n).sum::<f64>() - 1.).abs() < 0.05,
                "Warp quaternion must be normalized"
            ),
            _ => anyhow::bail!("Orientation does not match this game's warp format"),
        }
    }
    Ok(entry)
}

/// A warp target from loose agent/CLI input: a destination ID, a map place
/// ID, or a name (exact first, then fuzzy; ambiguity is an error).
pub fn find(game: GameEdition, query: &str) -> Result<WarpTarget> {
    let query = query.trim();
    ensure!(!query.is_empty(), "Supply a warp target");
    let destinations = destinations(game);
    if destinations.iter().any(|d| d.id == query) {
        return Ok(WarpTarget::Catalog {
            destination_id: query.into(),
        });
    }
    let pack = super::library::pack(game)?;
    let linked = |place: &super::Place| match &place.warp {
        Some(target @ WarpTarget::Catalog { .. }) => Some(target.clone()),
        _ => None,
    };
    if let Some(place) = pack.places.iter().find(|p| p.id == query) {
        return linked(place).context("That map place has no warp destination");
    }
    let lower = query.to_lowercase();
    let mut candidates: Vec<(String, WarpTarget)> = Vec::new();
    for exact in [true, false] {
        let hit = |name: &str| {
            if exact {
                name.to_lowercase() == lower
            } else {
                crate::search::fuzzy_matches(name, query)
            }
        };
        for place in &pack.places {
            if let Some(target) = linked(place).filter(|_| hit(&place.name)) {
                candidates.push((place.name.clone(), target));
            }
        }
        for destination in &destinations {
            if hit(&destination.name) {
                candidates.push((
                    destination.name.clone(),
                    WarpTarget::Catalog {
                        destination_id: destination.id.clone(),
                    },
                ));
            }
        }
        candidates.dedup_by(|a, b| matches!((&a.1, &b.1), (WarpTarget::Catalog { destination_id: x }, WarpTarget::Catalog { destination_id: y }) if x == y));
        let mut ids: Vec<&WarpTarget> = Vec::new();
        for (_, target) in &candidates {
            if !ids.iter().any(|t| matches!((t, target), (WarpTarget::Catalog { destination_id: x }, WarpTarget::Catalog { destination_id: y }) if x == y)) {
                ids.push(target);
            }
        }
        match ids.len() {
            0 => continue,
            1 => return Ok(ids[0].clone()),
            _ => anyhow::bail!(
                "{query:?} matches several destinations: {}. Use a destination ID from `agent places`",
                candidates
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .take(8)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
    anyhow::bail!("No warp destination matches {query:?}")
}

/// Pure validation. Does not read or write game memory.
pub fn validate(game: GameEdition, target: &WarpTarget) -> Result<Destination> {
    Ok(resolve(game, target)?.destination)
}

pub(crate) fn ds1_waits_for_load(target: &WarpTarget) -> Result<bool> {
    let entry = resolve(GameEdition::DarkSoulsRemastered, target)?;
    Ok(matches!(target, WarpTarget::Point { .. })
        || darksouls1::resources::WARP_LOCATIONS[entry.resource]
            .coords
            .is_some())
}

/// Called only by `service::Request::MapWarp` after attachment/readiness checks.
pub(crate) async fn execute(game: GameEdition, target: &WarpTarget) -> Result<()> {
    let entry = resolve(game, target)?;
    if matches!(target, WarpTarget::Catalog { .. }) {
        return library::execute(library::Action {
            game: game.backend(),
            library: entry.library,
            index: entry.index,
            operation: Operation::Warp,
            quantity: String::new(),
            upgrade: String::new(),
            modifier: None,
            affinity: None,
        })
        .await;
    }
    let WarpTarget::Point {
        coordinates,
        orientation,
        ..
    } = target
    else {
        unreachable!()
    };
    let p = coordinates.map(|n| n as f32);
    let angle = match orientation {
        Orientation::Yaw { radians } => *radians as f32,
        _ => 0.,
    };
    match game {
        GameEdition::DarkSoulsRemastered => darksouls1::travel::warp_with_coords(
            darksouls1::resources::WARP_LOCATIONS[entry.resource].bonfire,
            p,
            angle,
        ),
        GameEdition::DarkSouls3 => {
            let original = darksouls3::resources::bosses::BOSSES[entry.resource];
            darksouls3::resources::bosses::Boss {
                coords: p,
                angle,
                ..original
            }
            .warp()
            .await
        }
        GameEdition::Bloodborne => {
            let original = &bloodborne::resources::bosses::BOSSES[entry.resource];
            bloodborne::resources::bosses::Boss {
                name: original.name,
                bonfire_id: original.bonfire_id,
                death_flag: original.death_flag,
                coords: p,
                angle,
            }
            .warp()
            .await
        }
        GameEdition::DarkSouls2Scholar => {
            let original = &darksouls2::resources::bosses::BOSSES[entry.resource];
            let Orientation::Quaternion { xyzw } = orientation else {
                unreachable!()
            };
            darksouls2::resources::bosses::Boss {
                name: original.name,
                map_id: original.map_id,
                pos: [p[0], p[1], p[2], original.pos[3]],
                quaternion: xyzw.map(|n| n as f32),
                death_flag: original.death_flag,
                revive_flags: original.revive_flags,
                obj_ids: original.obj_ids,
                bonfire_id: original.bonfire_id,
            }
            .warp()
            .await
        }
        GameEdition::EldenRing => {
            let original = eldenring::resources::bosses::BOSSES[entry.resource];
            eldenring::utils::player_loaded_check()?;
            if original.dlc {
                eldenring::utils::dlc_check()?;
            }
            eldenring::travel::warp_to_block_id(original.block_id, p, angle, original.is_night)
                .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_for_map_resolves_and_validates_across_games() {
        for (game, map) in [
            (GameEdition::DarkSoulsRemastered, [10, 1, 0, 0]),
            (GameEdition::DarkSouls3, [30, 0, 0, 0]),
            (GameEdition::EldenRing, [10, 0, 0, 0]),
        ] {
            let target = point_for_map(game, map, [12.5, 4.0, -30.25], 0.5)
                .unwrap_or_else(|| panic!("expected point warp anchor for {game:?} {map:?}"));
            assert!(matches!(target, WarpTarget::Point { .. }));
            validate(game, &target).expect("generated point warp must validate");
        }
    }
}
