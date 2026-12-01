//! Offline map packs and contracts for future per-save/run tracking.
//!
//! Source coordinates stay in named spaces. A schematic or image position must
//! never be used as a game warp or live-player coordinate without calibration.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub mod instances;
pub mod library;
pub mod links;
pub mod spatial;
pub mod tracking;
pub mod warp;

/// Shared marker identities; the desktop and previews use the same local assets.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MarkerIcon {
    Bonfire,
    Lamp,
    Grace,
    Boss,
    Enemy,
    Npc,
    Item,
    Door,
    Secret,
    Covenant,
    #[default]
    Landmark,
    Geometry,
    Connection,
}

impl MarkerIcon {
    pub fn for_place(game: GameEdition, kind: &str) -> Self {
        match kind {
            "bonfire" | "checkpoint" => match game {
                GameEdition::Bloodborne => Self::Lamp,
                GameEdition::EldenRing => Self::Grace,
                _ => Self::Bonfire,
            },
            "boss" => Self::Boss,
            "enemy" | "dummy-character" => Self::Enemy,
            "npc" | "character" | "player-spawn" => Self::Npc,
            "item" => Self::Item,
            "door" => Self::Door,
            "secret" => Self::Secret,
            "covenant" => Self::Covenant,
            "map-piece" | "collision" | "navmesh" => Self::Geometry,
            "map-connection" => Self::Connection,
            _ => Self::Landmark,
        }
    }
    pub const ALL: [Self; 13] = [
        Self::Bonfire,
        Self::Lamp,
        Self::Grace,
        Self::Boss,
        Self::Enemy,
        Self::Npc,
        Self::Item,
        Self::Door,
        Self::Secret,
        Self::Covenant,
        Self::Landmark,
        Self::Geometry,
        Self::Connection,
    ];
    pub fn svg(self) -> &'static str {
        match self {
            Self::Bonfire => include_str!("../../../assets/map-icons/bonfire.svg"),
            Self::Lamp => include_str!("../../../assets/map-icons/lamp.svg"),
            Self::Grace => include_str!("../../../assets/map-icons/grace.svg"),
            Self::Boss => include_str!("../../../assets/map-icons/boss.svg"),
            Self::Enemy => include_str!("../../../assets/map-icons/enemy.svg"),
            Self::Npc => include_str!("../../../assets/map-icons/npc.svg"),
            Self::Item => include_str!("../../../assets/map-icons/item.svg"),
            Self::Door => include_str!("../../../assets/map-icons/door.svg"),
            Self::Secret => include_str!("../../../assets/map-icons/secret.svg"),
            Self::Covenant => include_str!("../../../assets/map-icons/covenant.svg"),
            Self::Landmark => include_str!("../../../assets/map-icons/landmark.svg"),
            Self::Geometry => include_str!("../../../assets/map-icons/geometry.svg"),
            Self::Connection => include_str!("../../../assets/map-icons/connection.svg"),
        }
    }
}

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GameEdition {
    DarkSoulsRemastered,
    DarkSouls2Scholar,
    DarkSouls3,
    Bloodborne,
    EldenRing,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapPack {
    pub schema_version: u32,
    pub id: String,
    pub game: GameEdition,
    pub sources: Vec<Source>,
    pub spaces: Vec<CoordinateSpace>,
    pub layers: Vec<Layer>,
    pub places: Vec<Place>,
    pub routes: Vec<Route>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub surfaces: Vec<spatial::Surface>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calibrations: Vec<spatial::Calibration>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub uri: String,
    pub observed_on: String,
    pub sha256: Option<String>,
    pub reuse: Reuse,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reuse {
    Unspecified,
    PermissionRequired,
    LocalGame,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Evidence {
    pub source_id: String,
    /// Original source ID or JSON pointer, never a translated display name.
    pub record: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpaceKind {
    /// Arbitrary XYZ units, Y up. May represent disconnected or distorted areas.
    Schematic,
    /// Native map-local XYZ units, Y up, scoped to an edition and map ID.
    Game,
    /// XY pixels from the image's top-left; Z is zero.
    Pixels,
    /// Longitude, latitude, zero; web-map coordinates are not game coordinates.
    WebMercator,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoordinateSpace {
    pub id: String,
    pub kind: SpaceKind,
    pub map_id: Option<String>,
    /// A translation into a parent space of the same kind, when documented.
    pub origin: Option<Position>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Accuracy {
    Schematic,
    FilePlacement,
    Calibrated,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub space_id: String,
    pub coordinates: [f64; 3],
    pub accuracy: Accuracy,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layer {
    pub id: String,
    pub name: String,
    pub space_id: String,
    pub floor_id: Option<String>,
    pub geometry: Vec<Geometry>,
    pub asset: Option<Asset>,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Geometry {
    pub kind: String,
    pub points: Vec<[f64; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Asset {
    Image {
        uri: String,
        width: u32,
        height: u32,
    },
    Tiles {
        template: String,
        min_zoom: u8,
        max_zoom: u8,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub icon: MarkerIcon,
    pub area_id: String,
    pub floor_id: Option<String>,
    pub positions: Vec<Position>,
    pub bindings: Vec<Binding>,
    pub evidence: Evidence,
    /// Named destination links are independent of schematic pin coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp: Option<warp::WarpTarget>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Binding {
    /// Entity IDs are not event flags, item IDs, or proof of a kill.
    Entity {
        map_id: String,
        entity_id: i32,
    },
    EventFlag {
        flag_id: u32,
        when_set: ProgressState,
    },
    ItemLot {
        item_lot_id: u32,
    },
    /// Use a stable backend catalog key, never a list index.
    Catalog {
        catalog: String,
        entry_id: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum RouteEndpoint {
    Place { place_id: String },
    Position { position: Position },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Route {
    pub id: String,
    pub kind: String,
    pub from: RouteEndpoint,
    pub to: RouteEndpoint,
    pub one_way: bool,
    pub via: Vec<Position>,
    /// Source prose/IDs only until each condition has a verified game binding.
    pub requirements: Vec<String>,
    pub evidence: Evidence,
}

impl MapPack {
    /// Named aliases in different views share one manual annotation identity.
    pub fn annotation_target(&self, place_id: &str) -> Result<AnnotationTarget> {
        let place = self
            .places
            .iter()
            .find(|p| p.id == place_id)
            .ok_or_else(|| anyhow::anyhow!("Unknown annotated place: {place_id}"))?;
        Ok(match &place.warp {
            Some(warp::WarpTarget::Catalog { destination_id }) => AnnotationTarget::Destination {
                game: self.game,
                destination_id: destination_id.clone(),
            },
            _ => AnnotationTarget::Place {
                place: PlaceRef {
                    pack_id: self.id.clone(),
                    place_id: place.id.clone(),
                },
            },
        })
    }
    /// Keep observations tied to the same stable place refs as visible pins,
    /// notes and goals. Unbound locations remain unknown and are not polled.
    pub fn tracking_watches<'a>(
        &self,
        visible: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<tracking::Watch>> {
        let places: std::collections::BTreeMap<_, _> =
            self.places.iter().map(|p| (p.id.as_str(), p)).collect();
        let mut seen = BTreeSet::new();
        let mut watches = Vec::new();
        for id in visible {
            ensure!(seen.insert(id), "Duplicate visible map place");
            let place = places
                .get(id)
                .ok_or_else(|| anyhow::anyhow!("Unknown visible map place: {id}"))?;
            if let Some(warp::WarpTarget::Catalog { destination_id }) = &place.warp {
                watches.push(tracking::Watch {
                    place: PlaceRef {
                        pack_id: self.id.clone(),
                        place_id: place.id.clone(),
                    },
                    destination_id: destination_id.clone(),
                });
            }
        }
        ensure!(
            watches.len() <= tracking::MAX_WATCHES,
            "Too many visible map observations"
        );
        Ok(watches)
    }

    /// Check imported references and coordinates before a renderer consumes them.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema_version == SCHEMA_VERSION,
            "Unsupported map schema"
        );
        ensure!(!self.id.is_empty(), "Empty map pack ID");
        fn unique<'a>(ids: impl Iterator<Item = &'a str>) -> Result<BTreeSet<&'a str>> {
            let mut found = BTreeSet::new();
            for id in ids {
                ensure!(
                    !id.is_empty() && found.insert(id),
                    "Empty or duplicate ID: {id}"
                );
            }
            Ok(found)
        }
        let sources = unique(self.sources.iter().map(|s| s.id.as_str()))?;
        let spaces = unique(self.spaces.iter().map(|s| s.id.as_str()))?;
        let places = unique(self.places.iter().map(|p| p.id.as_str()))?;
        unique(self.layers.iter().map(|l| l.id.as_str()))?;
        unique(self.routes.iter().map(|r| r.id.as_str()))?;
        let position = |p: &Position| -> Result<()> {
            ensure!(
                spaces.contains(p.space_id.as_str()),
                "Unknown space: {}",
                p.space_id
            );
            ensure!(
                p.coordinates.iter().all(|n| n.is_finite()),
                "Non-finite position"
            );
            Ok(())
        };
        let evidence = |e: &Evidence| -> Result<()> {
            ensure!(
                sources.contains(e.source_id.as_str()),
                "Unknown source: {}",
                e.source_id
            );
            ensure!(!e.record.is_empty(), "Missing source record");
            Ok(())
        };
        for space in &self.spaces {
            ensure!(
                space.kind != SpaceKind::Game || space.map_id.is_some(),
                "Native space needs a map ID"
            );
            let mut visited = BTreeSet::new();
            let mut current = space;
            while let Some(origin) = &current.origin {
                position(origin)?;
                ensure!(
                    visited.insert(current.id.as_str()),
                    "Coordinate space cycle"
                );
                current = self
                    .spaces
                    .iter()
                    .find(|s| s.id == origin.space_id)
                    .unwrap();
                ensure!(current.kind == space.kind, "Coordinate space kinds differ");
            }
        }
        for layer in &self.layers {
            ensure!(
                spaces.contains(layer.space_id.as_str()),
                "Unknown layer space"
            );
            evidence(&layer.evidence)?;
            ensure!(
                layer
                    .geometry
                    .iter()
                    .flat_map(|g| &g.points)
                    .flatten()
                    .all(|n| n.is_finite()),
                "Non-finite geometry"
            );
        }
        for place in &self.places {
            evidence(&place.evidence)?;
            for p in &place.positions {
                position(p)?;
            }
            if let Some(target) = &place.warp {
                warp::validate(self.game, target)?;
            }
        }
        unique(self.surfaces.iter().map(|s| s.id.as_str()))?;
        for surface in &self.surfaces {
            ensure!(
                spaces.contains(surface.space_id.as_str()),
                "Unknown surface space"
            );
            evidence(&surface.evidence)?;
            surface.geometry.validate()?;
            ensure!(
                !surface.landing_surface
                    || matches!(surface.geometry, spatial::Primitive::Mesh { .. }),
                "Landing surfaces need triangulated geometry"
            );
        }
        for calibration in &self.calibrations {
            ensure!(
                spaces.contains(calibration.from.as_str())
                    && spaces.contains(calibration.to.as_str()),
                "Unknown calibration space"
            );
            evidence(&calibration.evidence)?;
            calibration.transform.transform([0.; 3])?;
            if calibration.verified {
                calibration.transform.inverse()?;
            }
        }
        for route in &self.routes {
            evidence(&route.evidence)?;
            for endpoint in [&route.from, &route.to] {
                match endpoint {
                    RouteEndpoint::Place { place_id } => ensure!(
                        places.contains(place_id.as_str()),
                        "Unknown route endpoint: {place_id}"
                    ),
                    RouteEndpoint::Position { position: p } => position(p)?,
                }
            }
            for p in &route.via {
                position(p)?;
            }
        }
        Ok(())
    }
}

/// A persistent pack/place reference shared by map pins, notes and goals.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct PlaceRef {
    pub pack_id: String,
    pub place_id: String,
}

/// TODO: replace these opaque IDs with the save/run subsystem's IDs when it exists.
/// A path is not a save identity; copies, characters and NG cycles need isolation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrackingScope {
    pub game: GameEdition,
    pub save_id: String,
    pub character_id: String,
    pub ng_cycle: u32,
    pub run_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProgressState {
    Alive,
    Dead,
    Present,
    Collected,
    Unlocked,
    Locked,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AnnotationTarget {
    Place {
        place: PlaceRef,
    },
    Destination {
        game: GameEdition,
        destination_id: String,
    },
    Position {
        position: Position,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub scope: TrackingScope,
    pub target: AnnotationTarget,
    pub note: String,
    pub manual_state: Option<ProgressState>,
    #[serde(default)]
    pub goal: bool,
    pub goals: Vec<PlaceRef>,
}

/// Automatic observations stay separate from manual annotations and static data.
#[derive(Clone, Debug)]
pub struct TrackingSnapshot {
    pub scope: TrackingScope,
    pub player: Option<Position>,
    pub observations: Vec<(PlaceRef, ProgressState)>,
    pub observed_at: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrackingUnavailable {
    SavesAndRunsNotImplemented,
}

/// Stub for the future Maps tab. Implement through the serialized service worker;
/// do not attach independently or infer collected/killed state from missing data.
pub fn tracking_snapshot(_scope: &TrackingScope) -> Result<TrackingSnapshot, TrackingUnavailable> {
    Err(TrackingUnavailable::SavesAndRunsNotImplemented)
}
