//! Read-only, attachment-scoped observations. Missing bindings and failed reads
//! remain unknown; automatic evidence never overwrites manual annotations.
use super::{GameEdition, PlaceRef, ProgressState, warp};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use veyveytool_games::{bloodborne, darksouls1, darksouls2, darksouls3, eldenring};

/// The player's native position and the map (area, block, ...) it is in.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerPosition {
    pub coords: [f32; 3],
    pub map: [u8; 4],
}

impl PlayerPosition {
    /// Where the player is as the coordinates of `map` say it, if the two are
    /// in the same place at all.
    pub fn within(&self, map: [u8; 4]) -> Option<[f32; 3]> {
        /// The lands of Elden Ring and its DLC, which are cut into tiles.
        const OVERWORLDS: [u8; 2] = [60, 61];
        const TILE: f32 = 256.;
        let [area, x, z, kind] = map;
        let [own_area, own_x, own_z, _] = self.map;
        if area != own_area {
            return None;
        }
        if OVERWORLDS.contains(&area) {
            // The others are larger tiles for what is seen from far away.
            let is_tile = kind % 10 == 0;
            let tiles = |own: u8, other: u8| TILE * (f32::from(own) - f32::from(other));
            let [at_x, at_y, at_z] = self.coords;
            return is_tile.then(|| [at_x + tiles(own_x, x), at_y, at_z + tiles(own_z, z)]);
        }
        (x == own_x).then_some(self.coords)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum StatusBinding {
    EventFlag {
        flag_id: u32,
        when_set: ProgressState,
        when_clear: ProgressState,
    },
    Ds2Bonfire {
        bonfire_id: u32,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Watch {
    pub place: PlaceRef,
    pub destination_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WatchRequest {
    pub game: GameEdition,
    pub expected_pid: u32,
    pub watches: Vec<Watch>,
}

impl WatchRequest {
    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(self.expected_pid > 0, "Attach before observing a map");
        let destinations = warp::destinations(self.game);
        let ids: std::collections::BTreeSet<_> =
            destinations.iter().map(|d| d.id.as_str()).collect();
        let mut places = std::collections::BTreeSet::new();
        for watch in &self.watches {
            anyhow::ensure!(
                !watch.place.pack_id.is_empty()
                    && !watch.place.place_id.is_empty()
                    && places.insert(&watch.place),
                "Empty or duplicate observed place"
            );
            anyhow::ensure!(
                ids.contains(watch.destination_id.as_str()),
                "Unknown observed destination"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ObservationState {
    Known { state: ProgressState },
    Unknown { reason: String },
}

impl ObservationState {
    /// Manual and automatic records remain separate even when a manual override
    /// is chosen for display. A missing observation never implies alive/present.
    pub fn effective(&self, manual: Option<ProgressState>) -> Option<ProgressState> {
        manual.or(match self {
            Self::Known { state } => Some(*state),
            Self::Unknown { .. } => None,
        })
    }
    pub fn from_read(result: Result<ProgressState>) -> Self {
        match result {
            Ok(state) => Self::Known { state },
            Err(error) => Self::Unknown {
                reason: format!("{error:#}"),
            },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Observation {
    pub place: PlaceRef,
    pub destination_id: String,
    pub state: ObservationState,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LiveSnapshot {
    pub game: GameEdition,
    pub pid: u32,
    pub observed_at_unix_ms: u128,
    pub observations: Vec<Observation>,
}

/// What to watch of a game: the places of its map, and those that only Travel
/// lists.
pub fn watches(game: GameEdition, map: Option<&super::MapPack>) -> Vec<Watch> {
    let mut watches = map.map_or_else(Vec::new, super::MapPack::tracking_watches);
    let known: std::collections::BTreeSet<_> = (watches.iter())
        .map(|watch| watch.destination_id.clone())
        .collect();
    let others = (warp::destinations(game).into_iter())
        .filter(|place| place.automatic.is_some() && !known.contains(&place.id));
    watches.extend(others.map(|place| Watch {
        place: PlaceRef {
            pack_id: "catalog".into(),
            place_id: place.id.clone(),
        },
        destination_id: place.id,
    }));
    watches
}

impl LiveSnapshot {
    /// What was read of a destination, whichever place on the map it is.
    pub fn of_destination(&self, id: &str) -> Option<ProgressState> {
        let mut observations = self.observations.iter();
        let observation = observations.find(|observation| observation.destination_id == id)?;
        observation.state.effective(None)
    }
}

pub(crate) fn read(game: GameEdition, binding: &StatusBinding) -> Result<ProgressState> {
    match binding {
        StatusBinding::EventFlag {
            flag_id,
            when_set,
            when_clear,
        } => {
            let value = match game {
                GameEdition::DarkSoulsRemastered => darksouls1::event::get_event(*flag_id),
                GameEdition::DarkSouls2Scholar => {
                    darksouls2::event::get_event_flag(*flag_id).map_err(anyhow::Error::from)
                }
                GameEdition::DarkSouls3 => {
                    darksouls3::event::get_event_flag(*flag_id).map_err(anyhow::Error::from)
                }
                GameEdition::Bloodborne => {
                    bloodborne::event::get_event_flag(*flag_id).map_err(anyhow::Error::from)
                }
                GameEdition::EldenRing => {
                    eldenring::event::get_event(*flag_id).map_err(anyhow::Error::from)
                }
            }?;
            Ok(if value { *when_set } else { *when_clear })
        }
        StatusBinding::Ds2Bonfire { bonfire_id } => {
            anyhow::ensure!(
                game == GameEdition::DarkSouls2Scholar,
                "Bonfire binding belongs to DS2"
            );
            let checkpoint = darksouls2::resources::bonfires::BONFIRES
                .iter()
                .find(|b| b.bonfire_id == *bonfire_id)
                .context("Unknown bonfire binding")?;
            Ok(if checkpoint.is_lit()? {
                ProgressState::Unlocked
            } else {
                ProgressState::Locked
            })
        }
    }
}

/// Read only the visible/subscribed destinations, once per unique catalog ID.
/// The service checks game, PID and loaded player before calling this function.
pub(crate) fn observe(game: GameEdition, pid: u32, watches: &[Watch]) -> LiveSnapshot {
    let destinations = warp::destinations(game);
    let catalog: BTreeMap<_, _> = destinations.iter().map(|d| (d.id.as_str(), d)).collect();
    let mut states = BTreeMap::<&str, ObservationState>::new();
    let observations = watches
        .iter()
        .map(|watch| {
            let state = states
                .entry(watch.destination_id.as_str())
                .or_insert_with(|| {
                    ObservationState::from_read((|| {
                        let destination = catalog
                            .get(watch.destination_id.as_str())
                            .context("Unknown destination")?;
                        read(
                            game,
                            destination
                                .automatic
                                .as_ref()
                                .context("No verified automatic binding")?,
                        )
                    })())
                })
                .clone();
            Observation {
                place: watch.place.clone(),
                destination_id: watch.destination_id.clone(),
                state,
            }
        })
        .collect();
    let observed_at_unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    LiveSnapshot {
        game,
        pid,
        observed_at_unix_ms,
        observations,
    }
}

#[cfg(test)]
mod tests {
    use super::PlayerPosition;

    #[test]
    fn a_position_is_told_as_another_tile_of_the_same_land_says_it() {
        let player = PlayerPosition {
            coords: [10., 5., -20.],
            map: [60, 42, 36, 0],
        };
        assert_eq!(player.within([60, 42, 36, 0]), Some([10., 5., -20.]));
        assert_eq!(player.within([60, 41, 38, 0]), Some([266., 5., -532.]));
        assert_eq!(player.within([60, 42, 36, 10]), Some([10., 5., -20.]));
        // The same numbers mean larger tiles there.
        assert_eq!(player.within([60, 10, 9, 2]), None);
        assert_eq!(player.within([61, 42, 36, 0]), None);
        assert_eq!(player.within([10, 1, 0, 0]), None);

        let inside = PlayerPosition {
            coords: [1., 2., 3.],
            map: [10, 1, 0, 0],
        };
        assert_eq!(inside.within([10, 1, 2, 3]), Some([1., 2., 3.]));
        assert_eq!(inside.within([10, 2, 0, 0]), None);
    }
}
