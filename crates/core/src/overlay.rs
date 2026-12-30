//! In-game drawing for agents and tests: `veyveytool agent overlay <game> …`.
//! Runs inside the game worker, which owns the game attachment.
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::time::Duration;
use veyveytool_games::Game;
pub use veyveytool_overlay_host::check_bundle;
use veyveytool_overlay_host::overlay::{
    Color, Frame, Overlay, Projection, RemoteCamera, protocol as p,
};
use veyveytool_overlay_host::{GameMemory, connect, wait_rendering};

/// How long a game may take to show the next picture.
const RENDERS_WITHIN: Duration = Duration::from_secs(3);

/// Where the game keeps its live camera, when known: Elden Ring's
/// `CSCameraImp` → current `CSPersCam` at +0x08,
/// rows R/U/F/C at +0x10 and the vertical FoV in radians at +0x50 (1.16+).
fn camera(game: Game) -> Option<RemoteCamera> {
    match game {
        Game::EldenRing => Some(RemoteCamera {
            base: veyveytool_games::eldenring::camera::manager_pointer().ok()?,
            offsets: [0x08, 0, 0, 0],
            offset_count: 2,
            matrix_offset: 0x10,
            fov_offset: Some(0x50),
            fov_in_degrees: false,
            fov: 1.,
            near: 0.1,
            far: f32::INFINITY,
        }),
        _ => None,
    }
}

/// The player's position in the camera's space, when known.
fn player(game: Game, fallback: Option<[f32; 3]>) -> Option<[f32; 3]> {
    match game {
        Game::EldenRing => veyveytool_games::eldenring::player::physics_coords().ok(),
        _ => fallback,
    }
}

fn status_json(overlay: &Overlay<GameMemory>) -> Result<Value> {
    let status = overlay.status()?;
    Ok(json!({
        "buffer": format!("{:#x}", overlay.base()),
        "frames": status.frames,
        "backend": format!("{:?}", status.backend),
        "display": status.display,
        "state": format!("{:?}", status.state),
        "drawn": status.drawn,
        "control": status.control,
    }))
}

/// A frame exercising every primitive: screen text, crosshair, frame border,
/// shapes, and world markers at the player when a camera is known.
pub fn test_pattern(
    game: Game,
    display: [f32; 2],
    player: Option<[f32; 3]>,
    projection: Projection,
) -> Frame {
    let [w, h] = if display[0] > 0. && display[1] > 0. {
        display
    } else {
        [1920., 1080.]
    };
    let mut f = Frame::new();
    let accent = Color::rgb(255, 196, 64);
    f.fill_rect([24., 24.], [560., 140.], Color::BLACK.with_alpha(150), 8.)
        .rect([24., 24.], [560., 140.], accent, 2., 8.)
        .text([40., 36.], "veyveytool overlay", accent, 30.)
        .text(
            [40., 76.],
            &format!(
                "{} · {}x{}",
                crate::route::game_id(game),
                w as u32,
                h as u32
            ),
            Color::WHITE,
            20.,
        )
        .text(
            [40., 104.],
            match (player, projection) {
                (Some(_), Projection::Remote(_) | Projection::Matrix(_)) => "world marker: player",
                _ => "screen-space test (no camera for this game)",
            },
            Color::WHITE.with_alpha(200),
            18.,
        );
    let (cx, cy) = (w / 2., h / 2.);
    f.line([cx - 24., cy], [cx + 24., cy], Color::GREEN, 2.)
        .line([cx, cy - 24.], [cx, cy + 24.], Color::GREEN, 2.)
        .circle([cx, cy], 40., Color::GREEN, 2.)
        .rect([8., 8.], [w - 8., h - 8.], accent.with_alpha(160), 3., 0.)
        .fill_circle([w - 60., 60.], 18., Color::RED)
        .fill_convex(
            &[[w - 120., 40.], [w - 96., 80.], [w - 144., 80.]],
            Color::BLUE,
        )
        .polyline(
            &(0..12)
                .map(|i| {
                    [
                        40. + i as f32 * 30.,
                        h - 60. + if i % 2 == 0 { -20. } else { 20. },
                    ]
                })
                .collect::<Vec<_>>(),
            Color::CYAN,
            3.,
            false,
        );
    if let Some(pos) = player {
        f.projection = projection;
        let up = |d: f32| [pos[0], pos[1] + d, pos[2]];
        f.line_3d(pos, up(2.2), Color::MAGENTA, 3.)
            .point_3d(up(2.2), Color::MAGENTA, 7.)
            .sphere(up(1.0), 1.0, Color::YELLOW, 2.)
            .ring_3d(pos, [0., 1., 0.], 1.5, Color::CYAN, 2.)
            .aabb(
                [pos[0] - 3., pos[1], pos[2] - 3.],
                [pos[0] + 3., pos[1] + 3., pos[2] + 3.],
                Color::GREEN.with_alpha(180),
                1.5,
            )
            .text_3d(up(2.6), "player", Color::WHITE, 22.);
    }
    f
}

/// A camera matrix at a fixed address (FromSoftware rows right, up, forward,
/// position), for games whose camera pointer veyveytool does not know yet.
fn explicit_camera(address: &str, fov: Option<&str>) -> Result<RemoteCamera> {
    let base = u64::from_str_radix(address.trim_start_matches("0x"), 16)?;
    Ok(RemoteCamera {
        base,
        offsets: [0; 4],
        offset_count: 0,
        matrix_offset: 0,
        fov_offset: None,
        fov_in_degrees: false,
        fov: fov.map_or(Ok(0.75), str::parse)?,
        near: 0.1,
        far: f32::INFINITY,
    })
}

/// Fails unless the game draws pictures the overlay can add to.
pub(crate) fn ensure_rendering(overlay: &Overlay<GameMemory>) -> Result<()> {
    let is_rendering = wait_rendering(overlay, RENDERS_WITHIN)?;
    let status = overlay.status()?;
    ensure!(
        status.frames != 0,
        "The overlay is loaded, but its hooks never saw the game draw a picture"
    );
    let [width, height] = status.display;
    ensure!(
        is_rendering,
        "The overlay is loaded, but the game stopped drawing ({:?}, {width}×{height}, frame {})",
        status.backend,
        status.frames
    );
    Ok(())
}

/// Loads the overlay and says in one line what keeps it from drawing.
fn check(game: Game) -> Result<Value> {
    let embedded = check_bundle();
    if std::env::var_os("VEYVEYTOOL_OVERLAY_DLL").is_none() {
        embedded
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error:#}"))?;
    }
    let overlay = connect(game)?;
    ensure_rendering(&overlay)?;
    let mut out = status_json(&overlay)?;
    out["embedded"] = json!(embedded.is_ok());
    out["foreground"] = json!(overlay.input()?.map(|input| input.foreground()));
    Ok(out)
}

/// `check`, `test [seconds] [camera ADDRESS [FOV]]`, `status`, `clear`, `input`, `block keyboard|mouse|all|off`, `eject`.
pub fn agent(game: Game, args: &str, player_fallback: Option<[f32; 3]>) -> Result<Value> {
    let mut words = args.split_whitespace();
    let action = words.next().unwrap_or("status");
    if action == "check" {
        return check(game);
    }
    let mut overlay = connect(game)?;
    Ok(match action {
        "status" => status_json(&overlay)?,
        "test" => {
            let seconds: f32 = words.next().map_or(Ok(0.), str::parse)?;
            let rendering = wait_rendering(&overlay, RENDERS_WITHIN)?;
            let display = overlay.status()?.display;
            let camera = match (words.next(), words.next(), words.next()) {
                (Some("camera"), Some(address), fov) => Some(explicit_camera(address, fov)?),
                (None, ..) => camera(game),
                _ => bail!("overlay test [seconds] [camera ADDRESS [FOV]]"),
            };
            let projection = camera.map_or(Projection::None, Projection::Remote);
            let player = player(game, player_fallback);
            let mut frame = test_pattern(game, display, player, projection);
            frame.ttl_ms = (seconds.max(0.) * 1000.) as u32;
            overlay.publish(&frame)?;
            std::thread::sleep(Duration::from_millis(250));
            let mut out = status_json(&overlay)?;
            out["rendering"] = json!(rendering);
            out["published"] = json!(frame.len());
            out["player"] = json!(player);
            out["camera"] = json!(matches!(frame.projection, Projection::Remote(_)));
            out
        }
        "clear" => {
            overlay.clear()?;
            status_json(&overlay)?
        }
        "input" => {
            // The camera may be sampling it already, and goes on.
            let before = overlay.control();
            overlay.update_control(p::CONTROL_SAMPLE_INPUT, true)?;
            std::thread::sleep(Duration::from_millis(200));
            let input = overlay.input()?;
            overlay.set_control(before)?;
            match input {
                None => json!({ "input": null }),
                Some(s) => json!({
                    "frame": s.frame,
                    "foreground": s.foreground(),
                    "sampled": s.sampled(),
                    "raw_mouse": s.flags & p::INPUT_MOUSE_RAW != 0,
                    "mouse_delta": s.mouse_delta,
                    "mouse_buttons": s.mouse_buttons,
                    "wheel": s.wheel,
                    "cursor": s.cursor,
                    "keys_down": (0..=255u8).filter(|&vk| s.key(vk)).collect::<Vec<_>>(),
                    "pad": s.pad.map(|p| json!({
                        "index": p.index, "buttons": p.buttons,
                        "triggers": [p.left_trigger, p.right_trigger],
                        "left": p.left_stick, "right": p.right_stick,
                    })),
                }),
            }
        }
        "block" => {
            let flags = match words.next().unwrap_or("off") {
                "keyboard" => p::CONTROL_BLOCK_KEYBOARD,
                "mouse" => p::CONTROL_BLOCK_MOUSE,
                "all" => p::CONTROL_BLOCK_KEYBOARD | p::CONTROL_BLOCK_MOUSE,
                "off" => 0,
                other => bail!("block {other}: use keyboard, mouse, all or off"),
            };
            let keep = overlay.control() & !(p::CONTROL_BLOCK_KEYBOARD | p::CONTROL_BLOCK_MOUSE);
            overlay.set_control(keep | flags)?;
            status_json(&overlay)?
        }
        "eject" => {
            overlay.eject()?;
            json!({ "ejected": true })
        }
        other => bail!("overlay {other}: use check, test, status, clear, input, block or eject"),
    })
}
