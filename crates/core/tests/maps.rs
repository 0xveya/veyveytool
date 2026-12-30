mod common;

use std::collections::BTreeSet;
use veyveytool_core::maps::{GameEdition, warp::*};

#[test]
fn observation_errors_stay_unknown_and_manual_marks_remain_separate() {
    use veyveytool_core::maps::{ProgressState, tracking::ObservationState};
    let failed = ObservationState::from_read(Err(anyhow::anyhow!("flag memory read failed")));
    assert!(matches!(failed, ObservationState::Unknown { .. }));
    assert_eq!(failed.effective(None), None);
    assert_eq!(
        failed.effective(Some(ProgressState::Dead)),
        Some(ProgressState::Dead)
    );
    let live = ObservationState::Known {
        state: ProgressState::Alive,
    };
    assert_eq!(
        live.effective(Some(ProgressState::Dead)),
        Some(ProgressState::Dead)
    );
    assert_eq!(
        live,
        ObservationState::Known {
            state: ProgressState::Alive
        }
    );
}

#[test]
fn map_watch_requires_unique_places_and_valid_catalog_ids() {
    use veyveytool_core::maps::{
        PlaceRef,
        tracking::{Watch, WatchRequest},
    };
    let destination = destinations(GameEdition::Bloodborne)
        .into_iter()
        .find(|d| d.name == "Cleric Beast")
        .unwrap();
    assert!(destination.automatic.is_some());
    let mut request = WatchRequest {
        game: GameEdition::Bloodborne,
        expected_pid: 1234,
        watches: vec![Watch {
            place: PlaceRef {
                pack_id: "native:bloodborne".into(),
                place_id: "boss-cleric-beast".into(),
            },
            destination_id: destination.id,
        }],
    };
    request.validate().unwrap();
    request.watches.push(request.watches[0].clone());
    assert!(request.validate().is_err());
    request.watches.pop();
    request.watches[0].destination_id = "invalid".into();
    assert!(request.validate().is_err());
}

#[test]
fn checkpoint_icons_follow_each_games_marker_language() {
    use veyveytool_core::maps::MarkerIcon;
    assert_eq!(
        MarkerIcon::for_place(GameEdition::DarkSouls3, "bonfire"),
        MarkerIcon::Bonfire
    );
    assert_eq!(
        MarkerIcon::for_place(GameEdition::Bloodborne, "bonfire"),
        MarkerIcon::Lamp
    );
    assert_eq!(
        MarkerIcon::for_place(GameEdition::EldenRing, "bonfire"),
        MarkerIcon::Grace
    );
    for game in GameEdition::ALL {
        for destination in destinations(game) {
            if destination.kind == DestinationKind::Checkpoint {
                assert_eq!(destination.icon, MarkerIcon::for_place(game, "checkpoint"));
            }
        }
    }
}

#[test]
fn every_game_has_unique_working_catalog_and_point_requests() {
    for game in GameEdition::ALL {
        let targets = destinations(game);
        let ids: BTreeSet<_> = targets.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(
            ids.len(),
            targets.len(),
            "Duplicate destination in {game:?}"
        );
        assert!(
            targets
                .iter()
                .any(|d| d.kind == DestinationKind::Checkpoint)
        );
        let point = targets.iter().find(|d| d.coordinates.is_some()).unwrap();
        for destination in &targets {
            validate(
                game,
                &WarpTarget::Catalog {
                    destination_id: destination.id.clone(),
                },
            )
            .unwrap();
            if let (Some(coordinates), Some(orientation)) =
                (destination.coordinates, destination.orientation.clone())
            {
                validate(
                    game,
                    &WarpTarget::Point {
                        anchor_id: destination.id.clone(),
                        frame: destination.frame.clone(),
                        coordinates,
                        orientation,
                    },
                )
                .unwrap();
            }
        }
        let request = WarpTarget::Point {
            anchor_id: point.id.clone(),
            frame: point.frame.clone(),
            coordinates: point.coordinates.unwrap(),
            orientation: point.orientation.clone().unwrap(),
        };
        validate(game, &request).unwrap();
        let mut wrong = request.clone();
        if let WarpTarget::Point { frame, .. } = &mut wrong {
            *frame = NativeFrame::Checkpoint { id: u64::MAX };
        }
        assert!(validate(game, &wrong).is_err());
        if let WarpTarget::Point { coordinates, .. } = &mut wrong {
            coordinates[1] = f64::NAN;
        }
        if let WarpTarget::Point { frame, .. } = &mut wrong {
            *frame = point.frame.clone();
        }
        assert!(validate(game, &wrong).is_err());
    }
}

#[test]
fn map_warp_requires_the_requested_attached_process() {
    common::use_own_data();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (client, mut updates) =
            veyveytool_core::service::start(veyveytool_games::Game::Bloodborne).unwrap();
        client
            .send(veyveytool_core::service::Request::MapWarp(WarpRequest {
                game: GameEdition::Bloodborne,
                expected_pid: 1234,
                target: WarpTarget::Catalog {
                    destination_id: "boss:12411700".into(),
                },
            }))
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                updates.changed().await.unwrap();
                if updates
                    .borrow()
                    .status
                    .contains("Attach to the requested game process first")
                {
                    break;
                }
            }
        })
        .await
        .unwrap();
        client
            .send(veyveytool_core::service::Request::WatchMap(
                veyveytool_core::maps::tracking::WatchRequest {
                    game: GameEdition::Bloodborne,
                    expected_pid: 1234,
                    watches: vec![],
                },
            ))
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                updates.changed().await.unwrap();
                if updates.borrow().status.contains("before observing its map") {
                    break;
                }
            }
        })
        .await
        .unwrap();
        assert!(updates.borrow().map.is_none());
    });
}

#[test]
fn bundled_packs_load_and_ds1_links_warps_and_kills() {
    use veyveytool_core::maps::{GameEdition, library, warp};
    for game in GameEdition::ALL {
        library::pack(game).unwrap();
    }
    let game = GameEdition::DarkSoulsRemastered;
    warp::find(game, "asylum demon").unwrap();
    for query in ["Chaos Witch Quelaag", "boss-sif"] {
        warp::find(game, query).unwrap();
    }
    assert!(warp::find(game, "zzzz").is_err());
    let bosses: Vec<_> = warp::destinations(game)
        .into_iter()
        .filter(|d| d.kind == warp::DestinationKind::Boss)
        .collect();
    assert_eq!(bosses.len(), 26);
    assert!(bosses.iter().all(|d| d.automatic.is_some()));
}

#[test]
fn everything_on_a_map_can_be_observed() {
    use veyveytool_core::maps::{library, tracking::WatchRequest};
    for game in GameEdition::ALL {
        let pack = library::pack(game).unwrap();
        let watches = pack.tracking_watches();
        assert_eq!(watches.len(), pack.places.len());
        WatchRequest {
            game,
            expected_pid: 1234,
            watches,
        }
        .validate()
        .unwrap();
    }
}
