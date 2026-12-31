use super::*;
use Action::*;
use Key::*;
use std::f32::consts::FRAC_PI_2;

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.0001, "{a} != {b}")
}
/// The camera follows the controls at once.
fn direct() -> Settings {
    Settings {
        movement_glide: 0.,
        rotation_glide: 0.,
        zoom_glide: 0.,
        ..Settings::default()
    }
}
fn frame(x: f32) -> Frame {
    Frame {
        pose: Pose {
            position: Vec3::X * x,
            ..Pose::default()
        },
        time_of_day: None,
        game_speed: None,
    }
}
fn path(xs: &[f32]) -> CameraPath {
    let mut p = CameraPath::default();
    for &x in xs {
        p.add(frame(x)).unwrap();
    }
    p
}
fn keys(k: Key, m: Modifiers) -> Input {
    Input {
        keys: [k].into(),
        modifiers: m,
        ..Input::default()
    }
}
const PLAIN: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: false,
};
const CTRL: Modifiers = Modifiers {
    ctrl: true,
    ..PLAIN
};
const ALT: Modifiers = Modifiers { alt: true, ..PLAIN };
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..PLAIN
};

#[test]
fn chords_fire_once_even_if_modifier_is_released_first() {
    let bindings = Bindings::default();
    let actions = |i: &Input, p: &Input| bindings.actions(i, p, Device::Both);
    for (key, modifiers, action) in [
        (F(10), CTRL, ReplaceNode),
        (F(10), ALT, InsertBefore),
        (F(10), SHIFT, InsertAfter),
        (F(10), PLAIN, AddNode),
        (PageDown, CTRL, NextNode),
        (Home, CTRL, FirstNode),
        (F(1), CTRL, Save(Slot::One)),
        (F(2), CTRL, Save(Slot::Two)),
        (F(3), CTRL, Save(Slot::Three)),
        (F(1), PLAIN, Recall(Slot::One)),
        (F(2), PLAIN, Recall(Slot::Two)),
        (F(3), PLAIN, Recall(Slot::Three)),
    ] {
        let held = keys(key, modifiers);
        assert_eq!(actions(&held, &Input::default()), [action].into());
        assert!(actions(&held, &held).is_empty());
        assert!(actions(&keys(key, PLAIN), &held).is_empty());
    }
    let held = keys(Num(8), ALT);
    assert_eq!(actions(&held, &held), [MoveForward].into());
}

#[test]
fn pad_chord_suppresses_navigation() {
    let mut input = Input::default();
    input.gamepad.buttons.insert(Button::R1);
    let actions = |i: &Input| Bindings::default().actions(i, &Input::default(), Device::Both);
    assert_eq!(actions(&input), [NextNode].into());
    input.gamepad.buttons.insert(Button::West);
    assert_eq!(actions(&input), [Slower, IncreaseSpeed].into());
}

#[test]
fn modifiers_and_gamepad_axes() {
    let s = direct();
    for (modifier, scale) in [(PLAIN, 1.), (ALT, 5.), (CTRL, 0.1)] {
        let mut c = Controller::new(Pose::default());
        let p = c.update(
            &keys(Num(8), modifier),
            &[MoveForward, MoveUp, TurnLeft].into(),
            &s,
            1. / 60.,
        );
        near(p.position.z, -0.03 * scale);
        near(p.position.y, 0.021 * scale);
        near(p.orientation.to_scaled_axis().y, 0.02 * scale.min(1.));
    }
    let mut input = Input::default();
    input.gamepad.sticks[1] = Vec2::X;
    input.gamepad.triggers[1] = 1.;
    let s = Settings {
        move_stick: Axis::Right,
        look_stick: Axis::Left,
        up_trigger: Axis::Right,
        down_trigger: Axis::Left,
        ..s
    };
    let p = Controller::new(Pose::default()).update(&input, &[Faster].into(), &s, 1. / 60.);
    near(p.position.x, 0.15);
    near(p.position.y, 0.105);
    assert_eq!(p.orientation, Quat::IDENTITY);
}

#[test]
fn smoothing_integrates_independently_of_frame_rate() {
    let s = Settings {
        movement_glide: 0.16,
        rotation_glide: 0.07,
        zoom_glide: 0.05,
        ..Settings::default()
    };
    let run = |fps| {
        let mut c = Controller::new(Pose::default());
        for i in 0..fps {
            let actions = if i < fps / 2 {
                [MoveUp, TurnRight, IncreaseFov].into()
            } else {
                Actions::default()
            };
            c.update(&Input::default(), &actions, &s, 1. / fps as f32);
        }
        c.pose()
    };
    let (a, b) = (run(24), run(144));
    near(a.position.y, b.position.y);
    near(a.orientation.dot(b.orientation), 1.);
    near(a.fov, b.fov);
}

#[test]
fn lock_mouse_inversion_roll_and_zoom_reset() {
    let mut c = Controller::new(Pose {
        fov: 0.75,
        ..Pose::default()
    });
    let s = Settings {
        invert_y: true,
        ..direct()
    };
    let input = Input {
        mouse_delta: Vec2::Y * 10.,
        ..Input::default()
    };
    let p = c.update(&input, &[TiltRight, IncreaseFov].into(), &s, 1. / 60.);
    assert!(p.fov > 0.75);
    let (_, pitch, roll) = p.orientation.to_euler(glam::EulerRot::YXZ);
    near(pitch, 0.04);
    near(roll, -0.02);
    assert_eq!(c.update(&input, &[ToggleLock, MoveUp].into(), &s, 1.), p);
    let reset = c.update(&Input::default(), &[ResetTilt, ResetFov].into(), &s, 1.);
    near(reset.fov, 0.75);
    near(reset.orientation.to_euler(glam::EulerRot::YXZ).2, 0.);
}

#[test]
fn shake_does_not_accumulate() {
    let s = Settings {
        shake_frequency_movement: 1.,
        shake_frequency_rotation: 2.,
        shake_movement_strength: 0.1,
        shake_rotation_strength: 0.2,
        ..Settings::default()
    };
    let mut c = Controller::new(Pose::default());
    let p = c.output(&s, 0.125);
    assert_ne!(p.position, Vec3::ZERO);
    assert_ne!(p.orientation, Quat::IDENTITY);
    assert_eq!(c.pose(), Pose::default());
    assert_eq!(c.output(&Settings::default(), 0.125), Pose::default());
}

#[test]
fn timeline_edits_preserve_selection_and_strict_order() {
    let mut p = path(&[]);
    assert_eq!(p.sample(0.), None);
    assert!(!p.first());
    p.insert_before(frame(1.)).unwrap();
    assert_eq!(p.sample(99.), Some(frame(1.).pose));
    p.insert_before(frame(0.)).unwrap();
    p.insert_after(frame(0.5)).unwrap();
    assert_eq!(p.active(), Some(1));
    assert_eq!(p.node_time(1), Some(0.5));
    assert!(p.retime(1.).is_err() && p.retime(f32::NAN).is_err());
    assert!(p.retime_at(2, 1e30).is_err() && p.set_duration(1e30).is_err());
    p.retime(0.75).unwrap();
    assert_eq!(p.sample(0.75), Some(frame(0.5).pose));
    assert_eq!(p.replace(frame(2.)), Some(frame(0.5)));
    assert_eq!(
        p.nodes().iter().map(|n| n.time).collect::<Vec<_>>(),
        [0., 0.75, 1.]
    );
    assert_eq!(
        p.delete(),
        Some(Node {
            time: 0.75,
            frame: frame(2.),
            ..Node::default()
        })
    );
    near(p.duration(), 1.);
    p.first();
    assert!(p.next_node() && !p.next_node() && p.previous_node());
    p.last();
    p.delete();
    p.delete();
    assert_eq!(p.active(), None);
}

#[test]
fn spline_passes_through_knots_and_respects_shape() {
    let mut p = path(&[0., 1., 2., 3.]);
    p.select(2);
    p.replace(Frame {
        pose: Pose {
            position: Vec3::Y,
            ..Pose::default()
        },
        time_of_day: None,
        game_speed: None,
    });
    let points = p.polyline(8);
    assert_eq!(points.len(), 25);
    for (i, n) in p.nodes().iter().enumerate() {
        assert_eq!(points[i * 8], n.frame.pose.position);
        assert_eq!(p.sample(n.time), Some(n.frame.pose));
    }
    let before = p.sample(1.25);
    p.shape(1., 1.).unwrap();
    assert_ne!(before, p.sample(1.25));
    assert!(p.shape(-1., 0.).is_err());
    assert_eq!(p.sample(-1.), Some(frame(0.).pose));
    assert_eq!(p.sample(4.), Some(frame(3.).pose));
}

#[test]
fn rotation_crosses_half_turn_without_flips() {
    let mut p = CameraPath::default();
    for (angle, sign) in [(160_f32, 1.), (175., -1.), (-175., 1.), (-160., -1.)] {
        let mut f = frame(0.);
        f.pose.orientation = Quat::from_rotation_y(angle.to_radians()) * sign;
        p.add(f).unwrap();
    }
    p.constant_speed = true;
    let mut prev = p.sample(0.).unwrap().orientation;
    for i in 1..=300 {
        let q = p.sample(i as f32 / 100.).unwrap().orientation;
        assert!(q.is_normalized() && prev.dot(q).abs() > 0.9999);
        prev = q;
    }
    near((p.sample(1.5).unwrap().orientation * Vec3::NEG_Z).z, 1.);
}

#[test]
fn clock_wraps_midnight_and_fov_is_smooth() {
    let mut p = CameraPath::default();
    for (x, h) in [(0., 23.), (1., 1.)] {
        let mut f = frame(x);
        f.time_of_day = Some(h);
        f.pose.fov = 1. + x;
        p.add(f).unwrap();
    }
    let mid = p.frame(0.5).unwrap();
    near(mid.time_of_day.unwrap(), 0.);
    near(mid.pose.fov, 1.5);
    assert!(p.sample(0.1).unwrap().fov < 1.1);
    p.add(frame(2.)).unwrap();
    assert_eq!(p.frame(1.5).unwrap().time_of_day, None);
}

#[test]
fn constant_speed_rebuilds_after_geometry_changes() {
    let mut p = path(&[0., 1., 10.]);
    p.constant_speed = true;
    near(p.node_time(1).unwrap(), 0.2);
    let movable = |p: &CameraPath| [0, 1, 2].map(|i| p.time_range(i).is_some());
    assert_eq!(movable(&p), [false, false, true]);
    assert!(p.retime_at(1, 0.5).is_err());
    for i in 0..=20 {
        let x = p.sample(i as f32 / 10.).unwrap().position.x;
        assert!((x - i as f32 / 2.).abs() < 0.003, "{x}");
    }
    p.replace(frame(2.));
    near(p.node_time(1).unwrap(), 1.);
    p.insert_before(frame(1.)).unwrap();
    assert!(p.sample(1.).unwrap().position.is_finite());
    p.delete();
    near(p.node_time(1).unwrap(), 1.);
}

#[test]
fn the_last_key_ends_a_constant_speed_path_anywhere_after_its_holds() {
    // The first move is short, so key 2 shows far earlier than its own time.
    let mut p = path(&[0., 1., 10.]);
    p.retime_at(2, 10.).unwrap();
    p.retime_at(1, 9.).unwrap();
    p.constant_speed = true;
    near(p.node_time(1).unwrap(), 1.);
    p.retime_at(2, 5.).unwrap();
    near(p.node_time(1).unwrap(), 0.5);
    near(p.duration(), 5.);
    assert!(p.retime_at(2, 0.).is_err());

    // A hold keeps its second while the moves share the rest.
    let mut p = path(&[0., 1., 1., 2.]);
    p.constant_speed = true;
    p.retime_at(3, 5.).unwrap();
    let shown = [0, 1, 2, 3].map(|i| p.node_time(i).unwrap());
    for (shown, wanted) in shown.into_iter().zip([0., 2., 3., 5.]) {
        near(shown, wanted);
    }
    assert!(p.retime_at(3, 1.).is_err());
}

#[test]
fn a_hold_too_short_to_tell_changes_nothing() {
    let mut p = path(&[0., 1., 1., 2.]);
    p.retime_at(3, 80_002.).unwrap();
    p.retime_at(2, 80_001.).unwrap();
    p.retime_at(1, 80_000.).unwrap();
    p.constant_speed = true;
    let before = p.nodes().to_vec();
    let start = p.node_time(1).unwrap();
    assert!(p.retime_at(2, start.next_up()).is_err());
    assert_eq!(p.nodes(), before);
}

#[test]
fn keys_pushed_along_stay_apart() {
    let mut p = path(&[0., 1.]);
    p.retime_at(1, 1e-8).unwrap();
    p.select(0);
    p.insert_before(frame(2.)).unwrap();
    assert!(p.nodes().is_sorted_by(|a, b| a.time < b.time));
    near(p.duration(), 1.);
}

#[test]
fn a_path_stops_growing_at_a_day() {
    let mut p = path(&[0., 1.]);
    p.retime_at(1, path::MAX_TIME - 1.).unwrap();
    p.add(frame(2.)).unwrap();
    assert!(p.add(frame(3.)).is_err());
    p.select(0);
    assert!(p.insert_before(frame(3.)).is_err());
    assert_eq!(p.nodes().len(), 3);
    // Between two keys there's still room.
    p.insert_after(frame(0.5)).unwrap();
    near(p.duration(), path::MAX_TIME);
}

#[test]
fn playback_seek_pause_loop_and_finish() {
    let mut p = path(&[0., 1., 2.]);
    let mut state = Playback::default();
    state.speed = 2.;
    state.play(&p);
    state.advance(&p, 0.25);
    near(state.time(), 0.5);
    state.pause();
    state.advance(&p, 1.);
    near(state.time(), 0.5);
    state.seek(&p, state.time() - 2.);
    state.pause();
    near(state.time(), 0.);
    state.play(&p);
    state.advance(&p, 4.);
    assert_eq!(state.state, State::Paused);
    near(state.time(), 2.);
    p.looping = true;
    state.play(&p);
    state.advance(&p, 2.25);
    near(state.time(), 0.5);
    state.stop();
    assert_eq!(state.state, State::Stopped);
    state.seek(&p, 5.);
    near(state.time(), 2.);
}

#[test]
fn player_relative_capture_playback_and_overlay_share_basis() {
    let mut p = CameraPath::new("Follow", Mode::PlayerRelative);
    let start = Transform {
        position: Vec3::X,
        orientation: Quat::from_rotation_y(FRAC_PI_2),
    };
    let end = Transform {
        position: Vec3::Y,
        orientation: Quat::IDENTITY,
    };
    assert!(p.record(frame(0.), None).is_err());
    p.add(p.record(frame(2.), Some(start)).unwrap()).unwrap();
    assert_eq!(p.sample_world(0., None), None);
    let world = p.sample_world(0., Some(end)).unwrap().pose;
    assert!(world.position.abs_diff_eq(Vec3::Y + Vec3::Z, 0.00001));
    assert!((world.orientation * Vec3::NEG_Z).abs_diff_eq(Vec3::X, 0.00001));
    assert!(p.overlay(None, None, 1.).is_empty());
    let markers = p.overlay(Some(end), Some(0.), 1.);
    assert!(markers.contains(&Marker::Text {
        position: world.position,
        label: "1".into(),
        style: Style::Active
    }));
    assert!(markers.contains(&Marker::Point {
        position: world.position,
        style: Style::Playhead
    }));
    assert_eq!(
        markers
            .iter()
            .filter(|m| matches!(m, Marker::Line { .. }))
            .count(),
        8
    );
}

#[test]
fn projection_respects_aspect_view_and_clip_plane() {
    let pose = Pose {
        orientation: Quat::from_rotation_y(FRAC_PI_2),
        fov: FRAC_PI_2,
        ..Pose::default()
    };
    let screen = |p| project(pose, 2., UVec2::new(200, 100), p);
    assert!(
        screen(-Vec3::X)
            .unwrap()
            .abs_diff_eq(Vec2::new(100., 50.), 0.001)
    );
    assert!(
        screen(Vec3::new(-1., 1., -2.))
            .unwrap()
            .abs_diff_eq(Vec2::new(200., 0.), 0.001)
    );
    assert_eq!(screen(Vec3::X), None);
    assert_eq!(screen(Vec3::ZERO), None);
}

fn press(tool: &mut CameraTool, b: &mut MockBackend, k: Key, m: Modifiers) -> Vec<Event> {
    b.input = keys(k, m);
    let events = tool.tick(b, 0.).unwrap();
    b.input = Input::default();
    tool.tick(b, 0.).unwrap();
    events
}

#[test]
fn enable_save_move_recall_and_restore_input() {
    let mut tool = CameraTool::default();
    tool.config.settings = direct();
    let mut b = MockBackend {
        game_pose: frame(10.).pose,
        ..Default::default()
    };
    assert_eq!(
        press(&mut tool, &mut b, Insert, PLAIN),
        [Event::Camera(true)]
    );
    assert!(b.enabled && tool.enabled());
    assert_eq!(b.pose, b.game_pose);
    assert_eq!(b.blocked, Some(Device::Both));
    assert_eq!(
        press(&mut tool, &mut b, F(1), CTRL),
        [Event::Saved(Slot::One)]
    );
    b.input = keys(Num(6), PLAIN);
    tool.tick(&mut b, 1.).unwrap();
    near(b.pose.position.x, 11.8);
    press(&mut tool, &mut b, F(1), PLAIN);
    assert_eq!(b.pose, b.game_pose);
    press(&mut tool, &mut b, NumDecimal, PLAIN);
    assert_eq!(b.blocked, None);
    press(&mut tool, &mut b, NumDecimal, PLAIN);
    press(&mut tool, &mut b, Insert, PLAIN);
    assert!(!b.enabled && !tool.enabled());
    assert_eq!(b.blocked, None);
}

#[test]
fn game_actions_work_without_free_camera() {
    let mut tool = CameraTool::default();
    tool.config.settings.skip_frames = 3;
    let mut b = MockBackend {
        time: Some(23.5),
        ..Default::default()
    };
    b.input.keys = [Num(0), Delete, PageDown].into();
    tool.tick(&mut b, 0.5).unwrap();
    assert!(b.paused && !b.hud);
    assert_eq!(b.skipped, 3);
    b.input = keys(Right, ALT);
    for _ in 0..2 {
        tool.tick(&mut b, 0.5).unwrap();
    }
    near(b.time.unwrap(), 0.5);
    b.input = keys(PageUp, ALT);
    tool.tick(&mut b, 0.5).unwrap();
    near(b.speed, 1.5);
    press(&mut tool, &mut b, End, ALT);
    assert!(b.speed_enabled);
    assert!(!b.enabled);
}

#[test]
fn record_navigate_play_and_delete() {
    let mut tool = CameraTool::default();
    tool.config.settings = direct();
    let mut b = MockBackend {
        time: Some(23.),
        ..Default::default()
    };
    press(&mut tool, &mut b, Insert, PLAIN);
    press(&mut tool, &mut b, F(4), PLAIN);
    press(&mut tool, &mut b, F(10), PLAIN);
    b.input = keys(Num(6), PLAIN);
    tool.tick(&mut b, 1.).unwrap();
    b.time = Some(1.);
    press(&mut tool, &mut b, F(10), PLAIN);
    assert_eq!(tool.active_path().unwrap().nodes().len(), 2);
    press(&mut tool, &mut b, Home, CTRL);
    near(b.pose.position.x, 0.);
    assert_eq!(b.time, Some(23.));
    assert!(!tool.controller.locked);
    press(&mut tool, &mut b, F(7), PLAIN);
    tool.tick(&mut b, 0.5).unwrap();
    near(b.pose.position.x, 0.9);
    near(b.time.unwrap(), 0.);
    assert!(b.markers.contains(&Marker::Point {
        position: b.pose.position,
        style: Style::Playhead
    }));
    assert!(b.markers.iter().any(|m| matches!(
        m,
        Marker::Line {
            style: Style::Path,
            ..
        }
    )));
    press(&mut tool, &mut b, F(7), PLAIN);
    tool.tick(&mut b, 2.).unwrap();
    near(b.pose.position.x, 0.9);
    press(&mut tool, &mut b, F(8), PLAIN);
    press(&mut tool, &mut b, F(10), SHIFT);
    assert_eq!(tool.active_path().unwrap().active(), Some(1));
    press(&mut tool, &mut b, F(9), CTRL);
    assert_eq!(tool.active_path().unwrap().nodes().len(), 2);
    assert_eq!(
        press(&mut tool, &mut b, F(4), CTRL),
        [Event::PathDeleted("Path 1".into())]
    );
    assert!(tool.active_path().is_none() && b.markers.is_empty());
}

#[test]
fn relative_playback_waits_for_player_and_resets_on_detach() {
    let mut tool = CameraTool::default();
    let mut b = MockBackend::default();
    let mut p = CameraPath::new("Follow", Mode::PlayerRelative);
    p.add(frame(0.)).unwrap();
    p.add(frame(2.)).unwrap();
    tool.add_path(p);
    tool.set_enabled(&mut b, true).unwrap();
    b.input = keys(F(7), PLAIN);
    assert!(tool.tick(&mut b, 0.5).is_err());
    near(tool.playback.time(), 0.);
    b.player = Some(Transform {
        position: Vec3::Y,
        ..Default::default()
    });
    tool.tick(&mut b, 0.5).unwrap();
    assert_eq!(b.pose.position, Vec3::X + Vec3::Y);
    b.attached = false;
    assert_eq!(tool.tick(&mut b, 0.).unwrap(), [Event::Detached]);
    assert_eq!(tool.playback.state, State::Stopped);
    assert!(!tool.enabled());
}

#[test]
fn constant_speed_preserves_stationary_zoom_and_retimes_it() {
    let mut p = path(&[0., 1., 1., 4.]);
    p.constant_speed = true;
    p.select(2);
    let mut zoom = frame(1.);
    zoom.pose.fov = 0.5;
    p.replace(zoom);
    near(p.node_time(1).unwrap(), 0.5);
    near(p.node_time(2).unwrap(), 1.5);
    let mid = p.sample(1.).unwrap();
    near(mid.position.x, 1.);
    near(mid.fov, (Pose::default().fov + 0.5) * 0.5);
    // The end of the hold goes where it's put, and only the hold changes.
    p.retime(1.).unwrap();
    near(p.node_time(1).unwrap(), 0.5);
    near(p.node_time(2).unwrap(), 1.);
    near(p.duration(), 2.5);
    assert!(p.retime(0.4).is_err() && p.retime_at(1, 0.4).is_err());
}

#[test]
fn custom_chord_overrides_movement_modifier() {
    let mut bindings = Bindings::default();
    bindings
        .0
        .push((ToggleTimeOverride, Chord::Key(Num(8), CTRL)));
    let input = keys(Num(8), CTRL);
    assert_eq!(
        bindings.actions(&input, &Input::default(), Device::Both),
        [ToggleTimeOverride].into()
    );
    assert!(bindings.actions(&input, &input, Device::Both).is_empty());
}

#[test]
fn quarter_roll_is_edge_triggered() {
    let mut tool = CameraTool::default();
    let mut b = MockBackend::default();
    tool.set_enabled(&mut b, true).unwrap();
    b.input = keys(Num(1), ALT);
    for _ in 0..60 {
        tool.tick(&mut b, 1. / 60.).unwrap();
    }
    near((b.pose.orientation * Vec3::X).y, 1.);
    press(&mut tool, &mut b, Num(2), PLAIN);
    for _ in 0..60 {
        tool.tick(&mut b, 1. / 60.).unwrap();
    }
    near(b.pose.orientation.dot(Quat::IDENTITY), 1.);
}

#[test]
fn game_speed_records_interpolates_and_applies_on_playback() {
    let mut tool = CameraTool::default();
    let mut b = MockBackend {
        speed: 0.25,
        ..Default::default()
    };
    // Speed override is off initially: keyframe should not capture speed.
    press(&mut tool, &mut b, Insert, PLAIN);
    press(&mut tool, &mut b, F(10), PLAIN);
    assert_eq!(
        tool.active_path().unwrap().nodes()[0].frame.game_speed,
        None
    );

    // Enable speed override and replace node 0, then add node 1 at 1.25x and node 2 with speed off.
    b.speed_enabled = true;
    press(&mut tool, &mut b, F(10), CTRL);
    assert_eq!(
        tool.active_path().unwrap().nodes()[0].frame.game_speed,
        Some(0.25)
    );
    b.speed = 1.25;
    press(&mut tool, &mut b, F(10), PLAIN);
    b.speed_enabled = false;
    press(&mut tool, &mut b, F(10), PLAIN);
    let p = tool.active_path().unwrap();
    assert_eq!(p.nodes()[1].frame.game_speed, Some(1.25));
    assert_eq!(p.nodes()[2].frame.game_speed, None);

    // Smooth interpolation between nodes 0 and 1; None between nodes 1 and 2.
    near(p.frame(0.5).unwrap().game_speed.unwrap(), 0.75);
    assert!(p.frame(0.1).unwrap().game_speed.unwrap() < 0.35);
    assert_eq!(p.frame(1.5).unwrap().game_speed, None);

    // Navigating to node 0 applies its recorded speed.
    b.speed = 2.0;
    press(&mut tool, &mut b, Home, CTRL);
    near(b.speed, 0.25);

    // Playback interpolates and applies game speed.
    press(&mut tool, &mut b, F(7), PLAIN);
    tool.tick(&mut b, 0.5).unwrap();
    near(b.speed, 0.75);
}

fn rich_path() -> CameraPath {
    let mut p = CameraPath::new("Malenia Intro", Mode::PlayerRelative);
    p.looping = true;
    p.constant_speed = true;
    p.add(Frame {
        pose: Pose {
            position: Vec3::new(1.5, 2.25, -4.0),
            orientation: Quat::from_rotation_y(0.75).normalize(),
            fov: 55_f32.to_radians(),
        },
        time_of_day: Some(18.5),
        game_speed: Some(0.35),
    })
    .unwrap();
    p.add(Frame {
        pose: Pose {
            position: Vec3::new(-2.0, 3.0, 1.25),
            orientation: Quat::from_rotation_x(-0.25).normalize(),
            fov: 38_f32.to_radians(),
        },
        time_of_day: Some(21.0),
        game_speed: Some(1.0),
    })
    .unwrap();
    p.retime(3.5).unwrap();
    p.shape(0.4, 0.8).unwrap();
    p
}

#[test]
fn shared_path_json_and_code_round_trip() {
    let original = SharedPath::new(
        "elden-ring",
        rich_path(),
        Some("Stand near the fog gate".into()),
    );
    assert_eq!(original.format, SHARE_FORMAT);
    assert_eq!(original.version, SHARE_VERSION);
    assert_eq!(original.game, "elden-ring");

    let json = original.to_json().unwrap();
    let from_json = SharedPath::from_json(&json, "elden-ring").unwrap();
    assert_eq!(from_json, original);
    assert_eq!(
        SharedPath::from_text(&json, "elden-ring").unwrap(),
        original
    );

    let code = original.to_code().unwrap();
    assert!(code.starts_with(SHARE_PREFIX));
    assert!(share_size_note(&code).contains("Discord"));
    let pasted = format!("```\n{}\n  {} \n```", &code[..16], &code[16..]);
    let from_code = SharedPath::from_code(&pasted, "elden-ring").unwrap();
    assert_eq!(from_code, original);
    let before = code.replacen('-', ":", 1);
    let from_before = SharedPath::from_code(&before, "elden-ring").unwrap();
    assert_eq!(from_before, original);
    assert_eq!(
        SharedPath::from_text(&pasted, "elden-ring").unwrap(),
        original
    );
}

#[test]
fn shared_path_rejects_wrong_game_and_unknown_versions() {
    let shared = SharedPath::new("elden-ring", rich_path(), None);
    let json = shared.to_json().unwrap();

    let err = SharedPath::from_json(&json, "dark-souls-3")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("elden-ring") && err.contains("dark-souls-3"),
        "{err}"
    );

    let future = json.replace("\"version\": 1", "\"version\": 99");
    let err = SharedPath::from_json(&future, "elden-ring")
        .unwrap_err()
        .to_string();
    assert!(err.contains("99") && err.contains("newer"), "{err}");

    let v0 = json.replace("\"version\": 1", "\"version\": 0");
    assert!(SharedPath::from_json(&v0, "elden-ring").is_err());

    let bad_format = json.replace(SHARE_FORMAT, "other.format");
    let err = SharedPath::from_json(&bad_format, "elden-ring")
        .unwrap_err()
        .to_string();
    assert!(err.contains("Unsupported camera path format"), "{err}");

    let err = SharedPath::from_code("vvcam2-AAAA", "elden-ring")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("vvcam2") && err.contains("unsupported version"),
        "{err}"
    );

    assert!(SharedPath::from_code("vey1-layout-AAAA", "elden-ring").is_err());
    assert!(SharedPath::from_code("vvcam1-!!!not-base64!!!", "elden-ring").is_err());

    let huge_code = format!("{SHARE_PREFIX}{}", "A".repeat(MAX_CODE + 1));
    assert!(
        SharedPath::from_code(&huge_code, "elden-ring")
            .unwrap_err()
            .to_string()
            .contains("too long")
    );

    // Payload that inflates past MAX_DECODED is refused before deserializing.
    let bomb = SharedPath::new(
        "elden-ring",
        CameraPath::default(),
        Some("a".repeat((1 << 20) + 64)),
    );
    let bomb_code = bomb.to_code().unwrap();
    let err = SharedPath::from_code(&bomb_code, "elden-ring")
        .unwrap_err()
        .to_string();
    assert!(err.contains("unpacks to more than"), "{err}");
}

#[test]
fn shared_path_validates_keyframe_invariants() {
    let mut base: serde_json::Value = serde_json::from_str(
        &SharedPath::new("elden-ring", rich_path(), None)
            .to_json()
            .unwrap(),
    )
    .unwrap();

    // A time so large that adding seconds to it changes nothing.
    let mut endless = base.clone();
    let last = endless["path"]["nodes"].as_array_mut().unwrap();
    last.last_mut().unwrap()["time"] = serde_json::json!(1e30);
    let err = SharedPath::from_json(&endless.to_string(), "elden-ring").unwrap_err();
    assert!(err.to_string().contains("invalid time"), "{err}");

    // Out-of-bounds active index is normalized rather than panicking.
    let mut oob_active = base.clone();
    oob_active["path"]["active"] = serde_json::json!(99);
    let parsed = SharedPath::from_json(&oob_active.to_string(), "elden-ring").unwrap();
    assert_eq!(parsed.path.active(), Some(0));

    // Non-zero first node time is rejected.
    let mut bad_start = base.clone();
    bad_start["path"]["nodes"][0]["time"] = serde_json::json!(0.5);
    assert!(SharedPath::from_json(&bad_start.to_string(), "elden-ring").is_err());

    // Non-increasing node times are rejected.
    let mut bad_order = base.clone();
    bad_order["path"]["nodes"][1]["time"] = serde_json::json!(0.0);
    assert!(SharedPath::from_json(&bad_order.to_string(), "elden-ring").is_err());

    // Zero quaternion is rejected.
    let mut zero_quat = base.clone();
    zero_quat["path"]["nodes"][0]["frame"]["pose"]["orientation"] =
        serde_json::json!([0.0, 0.0, 0.0, 0.0]);
    assert!(SharedPath::from_json(&zero_quat.to_string(), "elden-ring").is_err());

    // Invalid game speed is rejected.
    base["path"]["nodes"][0]["frame"]["game_speed"] = serde_json::json!(0.0);
    assert!(SharedPath::from_json(&base.to_string(), "elden-ring").is_err());
}

#[test]
fn import_path_deduplicates_names_and_activates() {
    let mut tool = CameraTool::default();
    assert_eq!(
        tool.import_path(CameraPath::new("Intro", Mode::World)),
        "Intro"
    );
    assert_eq!(tool.active_path().unwrap().name, "Intro");
    assert_eq!(
        tool.import_path(CameraPath::new("Intro", Mode::World)),
        "Intro 2"
    );
    assert_eq!(tool.active_path().unwrap().name, "Intro 2");
    assert_eq!(
        tool.import_path(CameraPath::new("Intro", Mode::World)),
        "Intro 3"
    );
    assert_eq!(
        tool.import_path(CameraPath::new("   ", Mode::World)),
        "Imported path"
    );
    assert_eq!(
        tool.import_path(CameraPath::new("", Mode::World)),
        "Imported path 2"
    );
}

#[test]
fn resting_sticks_and_triggers_never_move_the_camera() {
    let mut input = Input::default();
    // Typical worn-stick and trigger noise at rest.
    input.gamepad.sticks = [Vec2::new(0.11, -0.09), Vec2::new(-0.07, 0.12)];
    input.gamepad.triggers = [0.05, 0.03];
    let s = Settings::default();
    let start = Pose::default();
    let mut c = Controller::new(start);
    for _ in 0..10_000 {
        c.update(&input, &Actions::default(), &s, 1. / 180.);
    }
    assert_eq!(c.pose(), start);
}

#[test]
fn deadzone_rescales_to_full_tilt() {
    assert_eq!(stick_deadzone(Vec2::new(0.1, 0.1), 0.18), Vec2::ZERO);
    near(stick_deadzone(Vec2::X, 0.18).x, 1.);
    near(stick_deadzone(Vec2::X * 0.59, 0.18).x, 0.5);
    assert_eq!(trigger_deadzone(0.05, 0.08), 0.);
    near(trigger_deadzone(1., 0.08), 1.);
    assert_eq!(stick_deadzone(Vec2::NAN, 0.18), Vec2::ZERO);
}

#[test]
fn smoothed_motion_comes_to_a_complete_stop() {
    let s = Settings {
        movement_glide: 0.33,
        rotation_glide: 0.33,
        ..Settings::default()
    };
    let mut c = Controller::new(Pose::default());
    for _ in 0..30 {
        c.update(
            &Input::default(),
            &[MoveForward, TurnLeft].into(),
            &s,
            1. / 60.,
        );
    }
    for _ in 0..2_000 {
        c.update(&Input::default(), &Actions::default(), &s, 1. / 60.);
    }
    let settled = c.pose();
    for _ in 0..1_000 {
        c.update(&Input::default(), &Actions::default(), &s, 1. / 60.);
    }
    assert_eq!(c.pose(), settled);
}

fn fov_path(fovs: &[f32]) -> CameraPath {
    let mut p = CameraPath::default();
    for (i, &fov) in fovs.iter().enumerate() {
        let mut f = frame(i as f32);
        f.pose.fov = fov;
        f.time_of_day = Some(6. + i as f32 * 6.);
        p.add(f).unwrap();
    }
    p
}

#[test]
fn bezier_matches_linear_and_ease_shapes() {
    for x in [0., 0.1, 0.25, 0.5, 0.75, 0.9, 1.] {
        near(
            bezier(
                Handle::LINEAR,
                Handle {
                    x: 2. / 3.,
                    y: 2. / 3.,
                },
                x,
            ),
            x,
        );
    }
    let ease = |x| bezier(Handle::EASE, Handle { x: 2. / 3., y: 1. }, x);
    near(ease(0.5), 0.5);
    assert!(ease(0.1) < 0.1 && ease(0.9) > 0.9);
    // Overshooting handles go past the target and come back.
    let back = bezier(Handle { x: 0.3, y: 0. }, Handle { x: 0.7, y: 1.6 }, 0.8);
    assert!(back > 1.);
}

#[test]
fn auto_curves_keep_the_original_playback() {
    let p = fov_path(&[1., 0.5]);
    let mut q = p.clone();
    q.apply_preset(0, Channel::Fov, CurvePreset::Auto).unwrap();
    for t in [0.1, 0.4, 0.8] {
        assert_eq!(p.frame(t), q.frame(t));
    }
    // Auto FoV is smoothstep of the (linear) motion.
    let s = 0.25f32 * 0.25 * (3. - 2. * 0.25);
    near(p.frame(0.25).unwrap().pose.fov, 1. - 0.5 * s);
}

#[test]
fn presets_shape_each_channel_independently() {
    let mut p = fov_path(&[1., 0.5, 1.]);
    p.apply_preset(0, Channel::Fov, CurvePreset::Linear)
        .unwrap();
    near(p.frame(0.25).unwrap().pose.fov, 0.875);
    // Motion is untouched by the FoV curve.
    assert_eq!(
        p.frame(0.25).unwrap().pose.position,
        fov_path(&[1., 0.5, 1.]).frame(0.25).unwrap().pose.position
    );
    p.apply_preset(0, Channel::Fov, CurvePreset::Hold).unwrap();
    near(p.frame(0.99).unwrap().pose.fov, 1.);
    near(p.frame(1.).unwrap().pose.fov, 0.5);
    // Ease in to key 1 converts key 0's segment to Bézier and slows the end.
    p.apply_preset(0, Channel::Fov, CurvePreset::Linear)
        .unwrap();
    p.apply_preset(1, Channel::Fov, CurvePreset::EaseIn)
        .unwrap();
    assert_eq!(
        p.curve(0, Channel::Fov).unwrap().interpolation,
        Interpolation::Bezier
    );
    let near_end = p.frame(0.95).unwrap().pose.fov;
    assert!((near_end - 0.5).abs() < 0.5 * 0.05, "{near_end}");
    // Time of day still follows its own Auto curve.
    near(p.frame(0.5).unwrap().time_of_day.unwrap(), 9.);
}

#[test]
fn motion_curve_reshapes_progress_and_values_round_trip() {
    let mut p = path(&[0., 1., 2.]);
    near(p.value_at(0.5, Channel::Motion).unwrap(), 0.5);
    p.apply_preset(0, Channel::Motion, CurvePreset::Smooth)
        .unwrap();
    p.apply_preset(1, Channel::Motion, CurvePreset::Smooth)
        .unwrap();
    let early = p.value_at(0.1, Channel::Motion).unwrap();
    assert!(early < 0.1, "{early}");
    near(p.value_at(1., Channel::Motion).unwrap(), 1.);
    // Key 1 eases out into a linear arrival at key 2: a slow start.
    let leaving = p.value_at(1.5, Channel::Motion).unwrap();
    assert!(leaving > 1. && leaving < 1.5, "{leaving}");
    p.set_value(1, Channel::Fov, Some(0.3)).unwrap();
    near(p.key_value(1, Channel::Fov).unwrap(), 0.3);
    p.set_value(1, Channel::GameSpeed, Some(0.5)).unwrap();
    p.set_value(1, Channel::GameSpeed, None).unwrap();
    assert_eq!(p.key_value(1, Channel::GameSpeed), None);
    assert!(p.set_value(1, Channel::Motion, Some(1.)).is_err());
    assert!(
        p.set_curve(
            0,
            Channel::Fov,
            Curve {
                interpolation: Interpolation::Bezier,
                outgoing: Handle { x: 1.5, y: 0. },
                incoming: Handle::EASE,
            }
        )
        .is_err()
    );
}

#[test]
fn curves_survive_sharing_and_old_paths_still_load() {
    let mut p = fov_path(&[1., 0.5]);
    p.apply_preset(1, Channel::Fov, CurvePreset::EaseIn)
        .unwrap();
    let code = SharedPath::new("elden-ring", p.clone(), None)
        .to_code()
        .unwrap();
    let back = SharedPath::from_text(&code, "elden-ring").unwrap().path;
    assert_eq!(back.nodes(), p.nodes());
    let plain = serde_json::to_string(&fov_path(&[1., 0.5])).unwrap();
    assert!(!plain.contains("curves"));
}

#[test]
fn retime_and_move_keys_by_index() {
    let mut p = path(&[0., 1., 2.]);
    p.select(0);
    p.retime_at(1, 0.4).unwrap();
    assert_eq!(p.active(), Some(0));
    near(p.nodes()[1].time, 0.4);
    assert!(p.retime_at(1, 3.).is_err());
    let mut pose = p.nodes()[2].frame.pose;
    pose.position = Vec3::new(5., 1., -2.);
    p.set_pose(2, pose).unwrap();
    assert_eq!(
        p.sample(p.duration()).unwrap().position,
        Vec3::new(5., 1., -2.)
    );
    assert!(p.set_pose(2, Pose { fov: 0., ..pose }).is_err());
}

#[test]
fn keymap_presets_fly_with_numpad_or_wasd() {
    for keymap in Keymap::ALL {
        let bindings = Bindings::preset(keymap);
        assert_eq!(bindings.keymap(), Some(keymap));
        // No key chord does two things.
        let mut chords: Vec<_> = bindings
            .0
            .iter()
            .filter(|(_, c)| matches!(c, Chord::Key(..)))
            .map(|(_, c)| format!("{c:?}"))
            .collect();
        let count = chords.len();
        chords.sort();
        chords.dedup();
        assert_eq!(chords.len(), count, "{keymap:?} binds a key twice");
        // Punctuation never reaches the camera through the overlay.
        assert!(bindings.0.iter().all(|(_, c)| !matches!(
            c,
            Chord::Key(Char(ch), _) if !ch.is_ascii_uppercase() && !ch.is_ascii_digit()
        )));
    }
    assert_eq!(Bindings::default().keymap(), Some(Keymap::Numpad));
    let mut tool = CameraTool::default();
    tool.config.bindings = Bindings::preset(Keymap::Wasd);
    tool.config.settings = direct();
    let mut b = MockBackend::default();
    press(&mut tool, &mut b, F(6), PLAIN);
    assert!(b.enabled);
    let fly = |tool: &mut CameraTool, b: &mut MockBackend| {
        let start = tool.controller.pose().position;
        b.input = keys(Char('W'), PLAIN);
        for _ in 0..5 {
            tool.tick(b, 0.1).unwrap();
        }
        b.input = Input::default();
        tool.tick(b, 0.1).unwrap();
        tool.controller.pose().position.distance(start)
    };
    assert!(fly(&mut tool, &mut b) > 0.01);
    // Once the game gets the keyboard back, W walks the player instead.
    press(&mut tool, &mut b, Char('I'), PLAIN);
    assert!(fly(&mut tool, &mut b) < 0.0001);
}

#[test]
fn looking_down_stops_at_the_pole_instead_of_flipping() {
    let s = direct();
    let mut c = Controller::default();
    let down = [TurnDown].into();
    for _ in 0..600 {
        c.update(&Input::default(), &down, &s, 1. / 60.);
    }
    let p = c.pose();
    let forward = p.orientation * Vec3::NEG_Z;
    assert!(forward.y < -0.999, "{forward}");
    // Still upright: right stays level and up still points away from the floor side.
    let right = p.orientation * Vec3::X;
    assert!(right.y.abs() < 1e-3, "{right}");
    assert!((p.orientation * Vec3::Y).z < 0., "flipped over");
    // Turning while looking down spins around the vertical without flipping.
    let before = forward;
    c.update(&Input::default(), &[TurnLeft].into(), &s, 1. / 60.);
    let after = c.pose().orientation * Vec3::NEG_Z;
    assert!(after.y < -0.999 && before.y < -0.999);
    // Looking back up works right away.
    c.update(&Input::default(), &[TurnUp].into(), &s, 1. / 60.);
    assert!((c.pose().orientation * Vec3::NEG_Z).y > after.y);
}

#[test]
fn pole_clamp_survives_big_steps_and_roll() {
    // One large flick lands at the pole instead of jumping over it.
    let q = look(Quat::IDENTITY, 0., -2.);
    assert!((q * Vec3::NEG_Z).y < -0.999);
    assert!((q * Vec3::Y).z < 0., "flipped over");
    let q = look(Quat::from_rotation_z(0.01), 0.3, -3.);
    assert!((q * Vec3::NEG_Z).y.abs() <= 0.9999);
    // Small steps are untouched.
    let small = look(Quat::IDENTITY, 0.1, -0.2);
    let plain = Quat::from_rotation_y(0.1) * Quat::from_rotation_x(-0.2);
    near(small.dot(plain).abs(), 1.);
}

#[test]
fn zoomed_in_lens_turns_slower() {
    let s = Settings::default();
    let turn = |fov: f32| {
        let mut c = Controller::new(Pose::default());
        c.set_pose(Pose {
            fov,
            ..Pose::default()
        });
        c.update(&Input::default(), &[TurnLeft].into(), &s, 1. / 60.);
        c.pose().orientation.to_euler(glam::EulerRot::YXZ).0
    };
    let wide = turn(Pose::default().fov);
    let narrow = turn(0.2);
    assert!(narrow > 0. && narrow < wide / 3., "{narrow} vs {wide}");
}

#[test]
fn deleting_the_first_key_keeps_the_others_apart() {
    let mut p = path(&[0., 1., 2., 3.]);
    p.retime_at(3, 100f32.next_up()).unwrap();
    p.retime_at(2, 100.).unwrap();
    p.retime_at(1, 2f32.powi(-18)).unwrap();
    p.select(0);
    p.delete().unwrap();
    assert!(p.nodes().is_sorted_by(|a, b| a.time < b.time));
}

#[test]
fn a_layout_only_uses_keys_that_reach_the_camera() {
    for (_, chord) in Keymap::ALL.into_iter().flat_map(|k| Bindings::preset(k).0) {
        if let Chord::Key(key, _) = chord {
            assert!(Key::all().any(|k| k == key), "{key:?}");
        }
    }
}

#[test]
fn letters_picked_as_lowercase_still_work() {
    let key: Key = serde_json::from_str(r#"{"Char":"w"}"#).unwrap();
    assert_eq!(key, Key::Char('W'));
}

#[test]
fn two_directions_at_once_are_as_fast_as_one() {
    let way = |actions: &[Action]| {
        let mut c = Controller::new(Pose::default());
        let actions = actions.iter().copied().collect();
        c.update(&Input::default(), &actions, &direct(), 1. / 60.);
        c.pose().position.length()
    };
    near(way(&[MoveForward, MoveRight]), way(&[MoveForward]));
}

#[test]
fn left_stays_left_and_up_stays_up_at_every_tilt() {
    for tilt in [0., 0.6, 1.57, 3.1, -2.2] {
        let start = Quat::from_rotation_y(2.) * Quat::from_rotation_z(tilt);
        let seen = |q: Quat| start.inverse() * (q * Vec3::NEG_Z);
        let left = seen(look(start, 0.01, 0.));
        assert!(left.x < -0.0099 && left.y.abs() < 1e-4, "{tilt}: {left}");
        let up = seen(look(start, 0., 0.01));
        assert!(up.y > 0.0099 && up.x.abs() < 1e-4, "{tilt}: {up}");
    }
}

#[test]
fn turning_in_circles_never_jumps_or_changes_the_tilt() {
    let euler = |q: Quat| q.to_euler(glam::EulerRot::YXZ);
    for (pitch, tilt) in [(0., 0.), (0.9, 0.), (-1.2, 0.)] {
        let mut q =
            Quat::from_rotation_y(0.3) * Quat::from_rotation_x(pitch) * Quat::from_rotation_z(tilt);
        for _ in 0..3 * 628 {
            let next = look(q, 0.01, 0.);
            near(euler(Quat::from_rotation_y(-0.01) * next).0, euler(q).0);
            q = next;
        }
        assert!((euler(q).1 - pitch).abs() < 1e-3);
        assert!((euler(q).2 - tilt).abs() < 1e-3);
    }
    // Tilted, going around leads past the poles and back, still without a jump.
    let mut q = Quat::from_rotation_z(0.8);
    for _ in 0..3 * 628 {
        let next = look(q, 0.01, 0.);
        assert!(q.angle_between(next) < 0.05, "{q} to {next}");
        assert!((euler(next).2 - 0.8).abs() < 1e-2);
        q = next;
    }
}

#[test]
fn quarter_tilts_and_resets_glide_and_end_exactly() {
    let tilt = |c: &Controller| c.pose().orientation.to_euler(glam::EulerRot::YXZ).2;
    let mut c = Controller::new(Pose::default());
    let step = |c: &mut Controller, actions: &[Action]| {
        let actions = actions.iter().copied().collect();
        c.update(&Input::default(), &actions, &direct(), 1. / 60.);
    };
    step(&mut c, &[QuarterRollLeft]);
    assert!(tilt(&c) > 0.1 && tilt(&c) < 0.6, "{}", tilt(&c));
    for _ in 0..60 {
        step(&mut c, &[]);
    }
    near(tilt(&c), std::f32::consts::FRAC_PI_2);
    step(&mut c, &[ResetTilt]);
    assert!(tilt(&c) > 0.9 && tilt(&c) < 1.5, "{}", tilt(&c));
    // Turning meanwhile doesn't disturb it.
    for _ in 0..60 {
        step(&mut c, &[TurnRight]);
    }
    near(tilt(&c), 0.);
    // A tilt by hand takes over.
    step(&mut c, &[QuarterRollRight]);
    step(&mut c, &[TiltLeft]);
    let held = tilt(&c);
    step(&mut c, &[]);
    near(tilt(&c), held);
}

#[test]
fn the_slowest_flight_gets_as_far_in_small_steps_far_from_the_origin() {
    let mut s = Settings::default();
    s.set_feel(Feel {
        speed: Feel::SPEED[0],
        turning: Feel::TURNING[0],
        smoothness: Feel::SMOOTHNESS[1],
        invert_y: false,
    });
    let far = Vec3::new(3000., 500., -3000.);
    let actions = [MoveRight, Slower].into_iter().collect();
    let way = |steps: u32, dt: f32| {
        let mut c = Controller::new(Pose {
            position: far,
            ..Pose::default()
        });
        for _ in 0..steps {
            c.update(&Input::default(), &actions, &s, dt);
        }
        c.pose().position.x - far.x
    };
    // Ten seconds, one of them lost to the soft start.
    let expected = s.movement_speed * s.slow_multiplier * 60. * 9.;
    for (steps, dt) in [(600, 1. / 60.), (10_000, 1. / 1000.)] {
        let way = way(steps, dt);
        assert!((way - expected).abs() < 0.002, "{way} for {expected}");
    }
}

#[test]
fn flying_starts_and_stops_softly_without_being_asked() {
    let s = Settings::default();
    let mut c = Controller::new(Pose::default());
    let mut step = |actions: &[Action]| {
        let before = c.pose().position;
        let actions = actions.iter().copied().collect();
        c.update(&Input::default(), &actions, &s, 1. / 60.);
        c.pose().position.distance(before)
    };
    let first = step(&[MoveForward]);
    assert!(first > 0. && first < s.movement_speed * 0.2, "{first}");
    let full = (0..60).map(|_| step(&[MoveForward])).last().unwrap();
    assert!((full - s.movement_speed).abs() < 0.0005, "{full}");
    let after = step(&[]);
    assert!(after < full && after > full * 0.8, "{after}");
}

#[test]
fn the_feel_of_flying_round_trips_within_its_limits() {
    let mut s = Settings::default();
    let usual = s.feel();
    near(usual.speed, 1.);
    near(usual.turning, 1.);
    s.set_feel(usual);
    near(s.movement_speed, Settings::default().movement_speed);
    near(s.rotation_glide, Settings::default().rotation_glide);
    s.set_feel(Feel {
        speed: 1000.,
        turning: f32::NAN,
        smoothness: 0.,
        invert_y: true,
    });
    near(s.feel().speed, Feel::SPEED[1]);
    near(s.feel().turning, 1.);
    assert_eq!(
        (s.movement_glide, s.rotation_glide, s.zoom_glide),
        (0., 0., 0.)
    );
    assert!(s.invert_y);
}
