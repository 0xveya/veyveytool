//! The 2D maps, and what notes, marks and live progress on them refer to.
use serde::{Deserialize, Serialize};

pub mod instances;
pub mod library;
pub mod links;
pub mod tracking;
pub mod warp;

/// Shared marker identities for local map assets.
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum GameEdition {
    DarkSoulsRemastered,
    DarkSouls2Scholar,
    DarkSouls3,
    Bloodborne,
    EldenRing,
}

/// A game's 2D map. Its units are arbitrary, with Y up.
#[derive(Clone, Debug)]
pub struct MapPack {
    pub id: String,
    pub game: GameEdition,
    pub areas: Vec<Area>,
    pub places: Vec<Place>,
    pub routes: Vec<Route>,
}

#[derive(Clone, Debug)]
pub struct Area {
    pub id: String,
    pub name: String,
    pub center: [f64; 3],
    /// Relative to the center.
    pub outline: Vec<[f64; 3]>,
}

#[derive(Clone, Debug)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub icon: MarkerIcon,
    pub area_id: String,
    /// Relative to the area's center. Never a position in the game.
    pub offset: [f64; 3],
    pub destination_id: String,
}

impl Place {
    pub fn warp(&self) -> warp::WarpTarget {
        warp::WarpTarget::Catalog {
            destination_id: self.destination_id.clone(),
        }
    }
}

/// A line between two places, by their IDs.
#[derive(Clone, Debug)]
pub struct Route {
    pub from: String,
    pub to: String,
}

impl MapPack {
    /// What notes and marks on a place belong to. Not the place itself, whose
    /// ID can change with the map.
    pub fn annotation_target(&self, place: &Place) -> AnnotationTarget {
        AnnotationTarget::Destination {
            game: self.game,
            destination_id: place.destination_id.clone(),
        }
    }

    /// Everything the service can observe on this map.
    pub fn tracking_watches(&self) -> Vec<tracking::Watch> {
        self.places
            .iter()
            .map(|place| tracking::Watch {
                place: PlaceRef {
                    pack_id: self.id.clone(),
                    place_id: place.id.clone(),
                },
                destination_id: place.destination_id.clone(),
            })
            .collect()
    }
}

/// How well a position in the game is known.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Accuracy {
    Schematic,
    FilePlacement,
    Calibrated,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Position {
    pub space_id: String,
    pub coordinates: [f64; 3],
    pub accuracy: Accuracy,
}

/// A persistent pack/place reference shared by map pins, notes and goals.
#[derive(
    Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct PlaceRef {
    pub pack_id: String,
    pub place_id: String,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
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
