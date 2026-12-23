//! Stable catalog destinations and explicit native-coordinate warp requests.
//! Execute only through the serialized game service. Catalog coordinates are
//! sourced from Gubtool; they are not evidence of collision or live calibration.
mod entries;

use super::GameEdition;
use crate::library::{self, Operation};
use anyhow::{Context, Result, ensure};
use entries::{Entry, entries};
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

pub fn destinations(game: GameEdition) -> Vec<Destination> {
    entries(game).into_iter().map(|e| e.destination).collect()
}

/// Every destination with the area Travel lists it under (empty if unknown).
#[cfg(any(test, not(feature = "schematic-maps")))]
pub(super) fn destinations_with_areas(game: GameEdition) -> Vec<(Destination, String)> {
    let bosses = library::entries(game.backend(), library::Library::Bosses);
    let checkpoints = library::entries(game.backend(), library::Library::Checkpoints);
    entries(game)
        .into_iter()
        .map(|entry| {
            let listed = match entry.library {
                library::Library::Bosses => &bosses,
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
