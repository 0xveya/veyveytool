//! A pack of the bosses and checkpoints the app can warp to.
use crate::maps::{
    Accuracy, CoordinateSpace, Evidence, GameEdition, MapPack, Place, Position, Reuse,
    SCHEMA_VERSION, Source, SpaceKind,
    warp::{self, DestinationKind, NativeFrame, WarpTarget},
};
use anyhow::Result;

const SOURCE: &str = "travel-catalog";

/// Coordinates are only comparable within one of these.
fn space_id(frame: &NativeFrame) -> String {
    match frame {
        NativeFrame::Map { id: [a, b, c, d] } => format!("m{a:02}_{b:02}_{c:02}_{d:02}"),
        NativeFrame::Checkpoint { id } => format!("checkpoint-{id}"),
    }
}

pub(super) fn pack(game: GameEdition) -> Result<MapPack> {
    let mut spaces: Vec<CoordinateSpace> = Vec::new();
    let mut places = Vec::new();
    for (destination, area) in warp::destinations_with_areas(game) {
        let positions = destination.coordinates.map(|coordinates| {
            let id = space_id(&destination.frame);
            if !spaces.iter().any(|space| space.id == id) {
                spaces.push(CoordinateSpace {
                    id: id.clone(),
                    kind: SpaceKind::Game,
                    map_id: Some(id.clone()),
                    origin: None,
                });
            }
            Position {
                space_id: id,
                coordinates,
                accuracy: Accuracy::FilePlacement,
            }
        });
        places.push(Place {
            id: destination.id.clone(),
            name: destination.name,
            kind: match destination.kind {
                DestinationKind::Boss => "boss",
                DestinationKind::Checkpoint => "bonfire",
            }
            .into(),
            icon: destination.icon,
            area_id: area,
            floor_id: None,
            positions: positions.into_iter().collect(),
            bindings: Vec::new(),
            evidence: Evidence {
                source_id: SOURCE.into(),
                record: destination.id.clone(),
            },
            warp: Some(WarpTarget::Catalog {
                destination_id: destination.id,
            }),
        });
    }
    Ok(MapPack {
        schema_version: SCHEMA_VERSION,
        id: format!("catalog:{:?}", game.backend()),
        game,
        sources: vec![Source {
            id: SOURCE.into(),
            uri: format!("gubtool@{}", warp::BACKEND_REVISION),
            observed_on: "2026-12-01".into(),
            sha256: None,
            reuse: Reuse::LocalGame,
        }],
        spaces,
        layers: Vec::new(),
        places,
        routes: Vec::new(),
        surfaces: Vec::new(),
        calibrations: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::AnnotationTarget;

    #[test]
    fn every_game_gets_a_valid_pack_with_its_warps() {
        for game in GameEdition::ALL {
            let pack = pack(game).unwrap();
            pack.validate().unwrap();
            assert_eq!(pack.places.len(), warp::destinations(game).len());
            assert!(pack.places.iter().any(|p| p.kind == "boss"));
            assert!(pack.places.iter().any(|p| p.kind == "bonfire"));
        }
    }

    /// Notes written in a build with drawn maps must still find their place.
    #[test]
    fn notes_attach_to_the_destination_not_the_pack() {
        let pack = pack(GameEdition::DarkSoulsRemastered).unwrap();
        for place in &pack.places {
            assert_eq!(
                pack.annotation_target(&place.id).unwrap(),
                AnnotationTarget::Destination {
                    game: GameEdition::DarkSoulsRemastered,
                    destination_id: place.id.clone(),
                }
            );
        }
    }
}
