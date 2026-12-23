//! Read-only, attachment-scoped observations. Missing bindings and failed reads
//! remain unknown; automatic evidence never overwrites manual annotations.
use super::{GameEdition, PlaceRef, ProgressState, warp};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use veyveytool_games::{bloodborne, darksouls1, darksouls2, eldenring};

pub const MAX_WATCHES: usize = 256;

/// The player's native position and the map (area, block, ...) it is in.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerPosition {
    pub coords: [f32; 3],
    pub map: [u8; 4],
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
        anyhow::ensure!(
            self.watches.len() <= MAX_WATCHES,
            "Observe at most {MAX_WATCHES} visible map locations"
        );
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
                GameEdition::Bloodborne => {
                    bloodborne::event::get_event_flag(*flag_id).map_err(anyhow::Error::from)
                }
                GameEdition::EldenRing => {
                    eldenring::event::get_event(*flag_id).map_err(anyhow::Error::from)
                }
                _ => anyhow::bail!("No verified event reader for this map binding"),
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
