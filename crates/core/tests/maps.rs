use std::collections::BTreeSet;
use veyveytool_core::maps::{GameEdition, spatial::*, warp::*};

#[test]
fn real_map_aliases_share_annotation_and_observation_identity() {
    use veyveytool_core::maps::{AnnotationTarget, MapPack};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/maps/packs/dsmap-bloodborne.json");
    let pack: MapPack = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let place = pack
        .places
        .iter()
        .find(|p| p.name == "Cleric Beast")
        .unwrap();
    let watches = pack.tracking_watches([place.id.as_str()]).unwrap();
    let target = pack.annotation_target(&place.id).unwrap();
    assert!(
        matches!(target,AnnotationTarget::Destination {game:GameEdition::Bloodborne,destination_id} if destination_id==watches[0].destination_id)
    );
    assert_eq!(watches[0].place.place_id, place.id);
}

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
                pack_id: "dsmap:bloodborne".into(),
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
fn bloodborne_click_produces_a_native_point_target() {
    let destination = destinations(GameEdition::Bloodborne)
        .into_iter()
        .find(|d| d.name == "Cleric Beast")
        .unwrap();
    let view = NativePlanView {
        frame: destination.frame.clone(),
        projection: PlanView {
            min_xz: [-200., 0.],
            max_xz: [0., 100.],
            pixels: [400., 200.],
        },
    };
    let target = destination.point_at(&view, [100., 100.], -27.).unwrap();
    let WarpTarget::Point {
        frame, coordinates, ..
    } = target
    else {
        panic!("Expected point target")
    };
    assert_eq!(frame, destination.frame);
    assert_eq!(coordinates, [-150., -27., 50.]);
    let wrong_view = NativePlanView {
        frame: NativeFrame::Checkpoint { id: 0 },
        projection: view.projection,
    };
    assert!(
        destination
            .point_at(&wrong_view, [100., 100.], -27.)
            .is_err()
    );
}

#[test]
fn map_warp_requires_the_requested_attached_process() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (client, mut updates) =
            veyveytool_core::service::start(gubtool_bindings::Game::Bloodborne).unwrap();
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
fn plan_clicks_preserve_explicit_elevation_and_invert_vertical_axis() {
    let view = PlanView {
        min_xz: [10., 20.],
        max_xz: [110., 220.],
        pixels: [500., 400.],
    };
    assert_eq!(view.point_at([250., 100.], 37.).unwrap(), [60., 37., 170.]);
    assert!(view.point_at([-1., 100.], 37.).is_err());
    assert!(view.point_at([250., 100.], f64::NAN).is_err());
}

#[test]
fn ray_picks_the_nearest_of_stacked_floors_and_rejects_bad_indices() {
    let geometry = Primitive::Mesh {
        vertices: vec![
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 0., 2.],
            [0., 5., 0.],
            [2., 5., 0.],
            [0., 5., 2.],
        ],
        triangles: vec![[0, 1, 2], [3, 4, 5]],
    };
    let ray = Ray {
        origin: [0.5, 10., 0.5],
        direction: [0., -2., 0.],
    };
    let hit = ray.intersect(&geometry).unwrap().unwrap();
    assert_eq!(hit.triangle, 1);
    assert_eq!(hit.position, [0.5, 5., 0.5]);
    assert_eq!(hit.distance, 5.);
    let bad = Primitive::Mesh {
        vertices: vec![[0.; 3]],
        triangles: vec![[0, 1, 2]],
    };
    assert!(ray.intersect(&bad).is_err());
    assert!(
        Ray {
            origin: [5., 10., 5.],
            direction: [0., -1., 0.]
        }
        .intersect(&geometry)
        .unwrap()
        .is_none()
    );
}

#[test]
fn calibration_round_trips_rotation_scale_and_translation() {
    let matrix = Affine3 {
        rows: [[0., 0., -2., 100.], [0., 3., 0., -5.], [4., 0., 0., 20.]],
    };
    let point = [11., 17., 23.];
    let result = matrix
        .inverse()
        .unwrap()
        .transform(matrix.transform(point).unwrap())
        .unwrap();
    assert!((0..3).all(|i| (result[i] - point[i]).abs() < 1e-10));
    assert!(Affine3 { rows: [[0.; 4]; 3] }.inverse().is_err());
    let tiny = Affine3 {
        rows: [[1e-8, 0., 0., 0.], [0., 1e-8, 0., 0.], [0., 0., 1e-8, 0.]],
    };
    assert!(tiny.inverse().is_ok());
    let mut calibration = Calibration {
        from: "schematic".into(),
        to: "native".into(),
        transform: matrix,
        evidence: veyveytool_core::maps::Evidence {
            source_id: "survey".into(),
            record: "three anchors".into(),
        },
        verified: false,
    };
    let position = veyveytool_core::maps::Position {
        space_id: "schematic".into(),
        coordinates: point,
        accuracy: veyveytool_core::maps::Accuracy::Schematic,
    };
    assert!(calibration.apply(&position).is_err());
    calibration.verified = true;
    assert_eq!(calibration.apply(&position).unwrap().space_id, "native");
}

#[test]
fn bundled_packs_load_and_ds1_links_warps_and_kills() {
    use veyveytool_core::maps::{GameEdition, library, warp};
    for game in GameEdition::ALL {
        library::schematic(game).unwrap();
    }
    let game = GameEdition::DarkSoulsRemastered;
    let ds1 = library::schematic(game).unwrap();
    let linked = ds1.places.iter().filter(|p| p.warp.is_some()).count();
    assert!(linked >= 50, "only {linked} DS1 places link to warps");
    for query in ["Chaos Witch Quelaag", "boss-sif", "asylum demon"] {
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
