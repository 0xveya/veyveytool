use super::*;
use Command::*;

#[test]
fn editor_and_pad_share_the_persisted_library() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Storage::open(tmp.path(), None)?;
    let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
    s.apply(Enable(true))?;
    s.apply(Save("Wide".into()))?;
    s.apply(RenameSpot("Wide".into(), "Bridge".into()))?;
    s.apply(Edit(Action::Save(Slot::Two)))?;
    s.apply(Edit(Action::AddNode))?;
    s.apply(Fov(45.))?;
    let mut input = Input::default();
    input.gamepad.buttons.insert(Button::South);
    s.tick(input, 0.01)?;
    s.apply(Mode(veyveytool_camera::Mode::PlayerRelative))?;
    s.apply(Duration(4.))?;
    s.apply(Seek(2.))?;
    s.tick(Input::default(), 0.01)?;
    let view = s.snapshot();
    assert!(!view.markers.is_empty());
    assert!((view.pose.fov.to_degrees() - 52.5).abs() < 0.001);
    s.apply(Shape(0.25, 0.7))?;
    s.apply(Pause)?;
    s.apply(Stealth)?;
    // Elden Ring has no way to fade the model.
    assert!(s.apply(HideModel).is_err());
    s.apply(Hud)?;
    s.apply(Speed(0.2))?;
    s.apply(Enable(false))?;
    let view = s.snapshot();
    assert!(view.controls.hud && !view.controls.stealth && !view.controls.paused);
    assert!(view.markers.is_empty() && !view.controls.speed_enabled);
    for write in s.pending {
        write.write(&db, Game::EldenRing)?;
    }
    let loaded = db.camera(key(Game::EldenRing))?;
    assert_eq!(loaded.paths[0].duration(), 4.);
    assert_eq!(loaded.paths[0].nodes()[1].ease, 0.7);
    assert_eq!(loaded.poses["Bridge"], loaded.slots[&Slot::Two]);
    assert!(!loaded.poses.contains_key("Wide"));
    Ok(())
}

#[test]
fn dark_souls_simulates_lighting_and_pauses_by_speed() -> Result<()> {
    let mut s = Session::new(Game::DarkSouls1, CameraData::default(), true);
    s.apply(Enable(true))?;
    let caps = s.snapshot().capabilities;
    assert_eq!(Some(caps), Capabilities::of(Game::DarkSouls1));
    assert!(caps.pause && caps.speed && caps.hud && caps.stealth && caps.hide_model);
    assert!(caps.time_of_day && caps.simulated_lighting);
    // No world clock: lighting is simulated and never touches game time.
    assert!(s.apply(Clock(6, 0)).is_err());
    assert_eq!(s.snapshot().controls.clock, None);
    s.apply(TimeOfDay(Some(22.)))?;
    assert_eq!(s.snapshot().controls.sun, Some(22.));
    // DSR grades the picture with its own filter, so no overlay tint.
    assert_eq!(s.backend.tint(), None);
    let mut ds3 = Session::new(Game::DarkSouls3, CameraData::default(), true);
    ds3.apply(TimeOfDay(Some(22.)))?;
    assert!(ds3.backend.tint().is_some_and(|[_, _, _, a]| a > 100));
    ds3.apply(TimeOfDay(Some(12.)))?;
    assert_eq!(ds3.backend.tint(), None);
    for command in [Pause, Advance, Speed(0.5), Hud, Stealth, HideModel] {
        s.apply(command)?;
    }
    let view = s.snapshot();
    assert!(view.controls.speed_enabled && !view.controls.hud);
    assert!(view.controls.stealth && view.controls.model_hidden);
    // Each one turns off on its own.
    s.apply(Stealth)?;
    let view = s.snapshot();
    assert!(!view.controls.stealth && view.controls.model_hidden);
    // The player goes to the camera and back; DS2 can't move it yet.
    assert!(s.apply(PlayerBack).is_err());
    s.apply(PlayerToCamera)?;
    s.apply(PlayerToCamera)?;
    assert!(s.snapshot().controls.player_moved);
    s.apply(PlayerBack)?;
    assert!(!s.snapshot().controls.player_moved);
    // Noclip needs the free camera, ends with it, and leaves the player
    // where the camera took it.
    let mut er = Session::new(Game::EldenRing, CameraData::default(), true);
    assert!(er.apply(NoClip).is_err());
    er.apply(Enable(true))?;
    er.apply(NoClip)?;
    er.tick(Input::default(), 0.01)?;
    assert!(er.snapshot().controls.noclip && er.snapshot().controls.player_moved);
    er.apply(Enable(false))?;
    let controls = er.snapshot().controls;
    assert!(!controls.noclip && controls.player_moved);
    er.apply(Enable(true))?;
    er.apply(NoClip)?;
    er.apply(PlayerBack)?;
    assert!(!er.snapshot().controls.noclip && !er.snapshot().controls.player_moved);
    let mut ds2 = Session::new(Game::DarkSouls2, CameraData::default(), true);
    assert!(ds2.apply(PlayerToCamera).is_err());
    assert!(!ds2.snapshot().capabilities.noclip);
    ds2.apply(Enable(true))?;
    assert!(ds2.apply(NoClip).is_err());
    assert!(
        !Capabilities::of(Game::EldenRing)
            .unwrap()
            .simulated_lighting
    );
    assert_eq!(key(Game::DarkSouls1), "dark-souls-1");
    assert!(!supported(Game::Bloodborne));
    Ok(())
}

#[test]
fn spots_need_a_new_name_and_have_to_exist() -> Result<()> {
    let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
    s.apply(Save("Wide".into()))?;
    s.apply(Save("Low".into()))?;
    s.pending.clear();
    let mut refused = |command, reason: &str| {
        let error = s.apply(command).expect_err(reason);
        assert_eq!(error.to_string(), reason);
    };
    refused(Save("Wide".into()), "Choose a unique spot name");
    refused(Save("  ".into()), "Choose a unique spot name");
    refused(
        RenameSpot("Wide".into(), "Low".into()),
        "Choose a unique spot name",
    );
    refused(
        RenameSpot("Gone".into(), "New".into()),
        "Spot no longer exists",
    );
    refused(DeleteSpot("Gone".into()), "Spot no longer exists");
    refused(Recall("Gone".into()), "Spot no longer exists");
    assert_eq!(s.snapshot().spots, ["Low", "Wide"]);
    assert!(s.pending.is_empty() && !s.snapshot().enabled);
    // Going to a spot turns the camera on.
    s.apply(Recall("Low".into()))?;
    assert!(s.snapshot().enabled);
    Ok(())
}

#[test]
fn a_path_is_renamed_only_while_it_is_selected() -> Result<()> {
    let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
    s.apply(Edit(Action::AddPath))?;
    s.apply(Edit(Action::AddPath))?;
    let names = s.snapshot().paths;
    s.apply(SelectPath(names[0].clone()))?;
    s.pending.clear();
    assert!(
        s.apply(RenamePath(names[0].clone(), names[1].clone()))
            .is_err()
    );
    assert!(s.apply(RenamePath(names[1].clone(), "New".into())).is_err());
    assert!(s.pending.is_empty());
    s.apply(RenamePath(names[0].clone(), "New".into()))?;
    assert_eq!(s.snapshot().paths, ["New".to_owned(), names[1].clone()]);
    // Saved under the new name before the old one goes.
    assert!(matches!(
        &s.pending[..],
        [Write::Path(p), Write::RemovePath(old)] if p.name == "New" && *old == names[0]
    ));
    Ok(())
}

#[test]
fn a_failed_edit_does_not_save_the_path() -> Result<()> {
    let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
    assert!(s.apply(Loop).is_err());
    assert!(s.apply(SelectNode(0)).is_err());
    s.apply(Edit(Action::AddPath))?;
    s.pending.clear();
    assert!(s.apply(RetimeNode(5, 1.)).is_err());
    assert!(s.apply(SelectNode(0)).is_err());
    assert!(s.apply(Fov(45.)).is_err());
    assert!(s.pending.is_empty());
    s.apply(Loop)?;
    assert!(matches!(&s.pending[..], [Write::Path(p)] if p.looping));
    Ok(())
}

#[test]
fn frame_worker_serializes_and_stops_before_detach() -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut session = Session::new(Game::EldenRing, CameraData::default(), true);
            session.apply(Enable(true))?;
            let mut path = CameraPath::default();
            path.add(Frame::default()).unwrap();
            path.add(Frame::default()).unwrap();
            session.tool.add_path(path);
            session.apply(Edit(Action::PlayPause))?;
            let worker = Worker::spawn(session)?;
            let shared = worker.session.clone();
            let guard = shared.lock().await;
            let position = guard.tool.playback.time();
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            assert_eq!(guard.tool.playback.time(), position);
            drop(guard);
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                while shared.lock().await.tool.playback.time() <= position {
                    tokio::time::sleep(IDLE_TICK).await;
                }
            })
            .await?;
            let mut snapshot = crate::service::Snapshot::default();
            worker.publish(&mut snapshot).await?;
            assert!(snapshot.camera.unwrap().enabled);
            shared.lock().await.apply(Save("Late".into()))?;
            worker.release().await?;
            // What changed until the end still gets saved.
            let (mut unsaved, ended) = worker.end().await;
            ended?;
            let folder = tempfile::tempdir()?;
            let db = Storage::open(folder.path(), None)?;
            unsaved.save_to(&db)?;
            assert!(unsaved.writes.is_empty());
            let spots = db.camera(key(Game::EldenRing))?.poses;
            assert!(spots.contains_key("Late"));
            let guard = shared.lock().await;
            assert!(guard.stopped && guard.backend.blocked.is_none());
            Ok(())
        })
}

#[test]
fn session_records_and_plays_per_keyframe_game_speed() -> Result<()> {
    let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
    s.apply(Enable(true))?;
    s.apply(Speed(0.25))?;
    s.apply(Edit(Action::AddNode))?;
    s.apply(Speed(0.75))?;
    s.apply(Edit(Action::AddNode))?;
    let path = s.snapshot().path.unwrap();
    assert_eq!(path.nodes()[0].frame.game_speed, Some(0.25));
    assert_eq!(path.nodes()[1].frame.game_speed, Some(0.75));
    s.apply(SelectNode(0))?;
    assert!((s.snapshot().controls.speed - 0.25).abs() < 0.001);
    s.apply(Seek(0.5))?;
    s.tick(Input::default(), 0.01)?;
    assert!((s.snapshot().controls.speed - 0.5).abs() < 0.001);
    assert!(s.snapshot().controls.speed_enabled);
    s.apply(Enable(false))?;
    assert!(!s.snapshot().controls.speed_enabled);
    Ok(())
}

#[test]
fn time_of_day_survives_camera_off_and_on_until_released() -> Result<()> {
    let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
    s.apply(TimeOfDay(Some(18.5)))?;
    s.apply(Enable(true))?;
    s.apply(Enable(false))?;
    assert_eq!(s.snapshot().controls.sun, Some(18.5));
    s.apply(TimeOfDay(Some(25.)))?;
    assert_eq!(s.snapshot().controls.sun, Some(1.));
    s.apply(TimeOfDay(None))?;
    assert_eq!(s.snapshot().controls.sun, None);
    Ok(())
}

#[test]
fn timeline_commands_edit_and_save_the_path() -> Result<()> {
    let mut s = Session::new(Game::EldenRing, CameraData::default(), true);
    s.apply(Enable(true))?;
    s.apply(Edit(Action::AddNode))?;
    s.apply(Edit(Action::AddNode))?;
    s.apply(Edit(Action::AddNode))?;
    s.pending.clear();
    s.apply(RetimeNode(1, 0.5))?;
    s.apply(NodeValue(1, Channel::Fov, Some(0.4)))?;
    s.apply(NodePreset(1, Channel::Fov, CurvePreset::Smooth))?;
    let pose = Pose {
        position: Vec3::new(3., 1., 2.),
        ..Pose::default()
    };
    s.apply(NodePose(2, pose))?;
    let path = s.snapshot().path.unwrap();
    assert_eq!(path.nodes()[1].time, 0.5);
    assert_eq!(path.nodes()[1].frame.pose.fov, 0.4);
    assert_eq!(
        path.curve(1, Channel::Fov).unwrap().interpolation,
        Interpolation::Bezier
    );
    assert_eq!(path.nodes()[2].frame.pose.position, pose.position);
    assert_eq!(s.pending.len(), 4);
    // Keys can be selected (and so inspected) with the camera off.
    s.apply(Enable(false))?;
    s.apply(SelectNode(0))?;
    assert_eq!(s.snapshot().path.unwrap().active(), Some(0));
    Ok(())
}

#[test]
fn agent_export_and_import_round_trip_and_persist() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Storage::open(tmp.path(), None)?;
    let file = tmp.path().join("my shot.json");

    let mut exporter = Session::new(Game::EldenRing, CameraData::default(), true);
    exporter.apply(Enable(true))?;
    exporter.apply(Edit(Action::AddPath))?;
    exporter.apply(RenamePath("Path 1".into(), "Erdtree Pan".into()))?;
    exporter.apply(Sun(19.5))?;
    exporter.apply(Speed(0.4))?;
    exporter.apply(Edit(Action::AddNode))?;
    exporter.apply(Fov(42.))?;
    exporter.apply(Sun(21.0))?;
    exporter.apply(Speed(0.8))?;
    exporter.apply(Edit(Action::AddNode))?;
    exporter.apply(Shape(0.3, 0.6))?;
    exporter.apply(Duration(5.0))?;
    exporter.apply(Loop)?;
    exporter.apply(Constant)?;
    exporter.apply(Mode(veyveytool_camera::Mode::PlayerRelative))?;

    let exported_state = exporter.agent(&format!("export {}", file.display()))?;
    assert_eq!(exported_state["path"]["name"], "Erdtree Pan");
    assert_eq!(exported_state["path"]["constant_speed"], true);

    let mut importer = Session::new(Game::EldenRing, CameraData::default(), true);
    let first = importer.agent(&format!("import {}", file.display()))?;
    assert_eq!(first["path"]["name"], "Erdtree Pan");
    assert_eq!(first["path"]["nodes"], 2);
    assert_eq!(first["path"]["duration"], 5.0);
    assert_eq!(first["path"]["mode"], "PlayerRelative");
    assert_eq!(first["path"]["looping"], true);
    assert_eq!(first["path"]["constant_speed"], true);

    // Importing the same path again gets a unique name and becomes active.
    let second = importer.agent(&format!("import {}", file.display()))?;
    assert_eq!(second["path"]["name"], "Erdtree Pan 2");
    assert_eq!(importer.tool.paths().len(), 2);

    // Persist via Write path and reload from SQLite.
    for write in importer.pending.drain(..) {
        write.write(&db, Game::EldenRing)?;
    }
    let loaded = db.camera(key(Game::EldenRing))?;
    assert_eq!(loaded.paths.len(), 2);
    let orig = exporter.snapshot().path.unwrap();
    let reloaded = loaded
        .paths
        .iter()
        .find(|p| p.name == "Erdtree Pan")
        .unwrap();
    assert_eq!(reloaded.mode(), orig.mode());
    assert_eq!(reloaded.looping, orig.looping);
    assert_eq!(reloaded.constant_speed, orig.constant_speed);
    assert_eq!(reloaded.nodes(), orig.nodes());

    // Wrong-game file is rejected cleanly.
    let other_file = tmp.path().join("other.json");
    let other = SharedPath::new("dark-souls-3", orig, None).to_json()?;
    std::fs::write(&other_file, other)?;
    assert!(
        importer
            .agent(&format!("import {}", other_file.display()))
            .is_err()
    );
    assert_eq!(importer.tool.paths().len(), 2);
    Ok(())
}
