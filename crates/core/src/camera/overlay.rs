//! What the camera tool does through the in-game overlay: keyframe markers
//! drawn in the world, keyboard and mouse read inside the game, and input
//! blocking while the free camera has the controls.
use super::*;
use crate::game_overlay::{self, BLOCK_ALL, KEEPALIVE, Layer, MIN_INTERVAL, Shared, lock};
use veyveytool_games::Game;
use veyveytool_overlay_host::overlay::{
    Color, Frame, InputState, Projection, RemoteCamera, protocol as p,
};

/// The live render camera, as the game's camera table describes it. Games
/// whose camera moves between slots (Dark Souls II) are resolved again on
/// every publish.
fn remote_camera(game: Game) -> Result<RemoteCamera> {
    let api = veyveytool_games::camera::for_game(game)
        .ok_or_else(|| anyhow::anyhow!("No overlay camera for this game"))?;
    let remote = &api.remote;
    anyhow::ensure!(remote.offsets.len() <= 4, "Camera chain too long");
    let mut offsets = [0; 4];
    offsets[..remote.offsets.len()].copy_from_slice(remote.offsets);
    Ok(RemoteCamera {
        base: (remote.base)()?,
        offsets,
        offset_count: remote.offsets.len() as u32,
        matrix_offset: remote.matrix,
        fov_offset: Some(remote.fov),
        fov_in_degrees: false,
        fov: 1.,
        near: 0.1,
        far: f32::INFINITY,
    })
}

/// What the camera draws and reads through the game's overlay.
pub(super) struct CameraOverlay {
    game: Game,
    overlay: Shared,
    drawn: Vec<Marker>,
    tint: Option<[u8; 4]>,
    published: Option<Instant>,
}

impl CameraOverlay {
    pub fn new(game: Game) -> Self {
        Self {
            game,
            overlay: game_overlay::shared(game),
            drawn: Vec::new(),
            tint: None,
            published: None,
        }
    }
}

fn mirror(v: Vec3) -> [f32; 3] {
    [v.x, v.y, -v.z]
}

fn style(style: Style) -> (Color, f32) {
    match style {
        Style::Path => (Color::CYAN.with_alpha(200), 2.),
        Style::Node => (Color::WHITE.with_alpha(220), 1.5),
        Style::Active => (Color::YELLOW, 2.5),
        Style::Playhead => (Color::MAGENTA, 3.),
    }
}

/// Markers use the camera crate's space; the game's world is Z-mirrored.
/// The tint (simulated lighting) goes under everything else.
fn frame(markers: &[Marker], tint: Option<[u8; 4]>, camera: RemoteCamera) -> Frame {
    let mut f = Frame::new();
    f.projection = Projection::Remote(camera);
    if let Some([r, g, b, a]) = tint {
        // ImGui clips to the window, so this covers any resolution.
        f.fill_rect([0., 0.], [16384., 16384.], Color::rgba(r, g, b, a), 0.);
    }
    for marker in markers {
        match marker {
            Marker::Line { from, to, style: s } => {
                let (color, width) = style(*s);
                f.line_3d(mirror(*from), mirror(*to), color, width);
            }
            Marker::Point { position, style: s } => {
                let (color, width) = style(*s);
                f.point_3d(mirror(*position), color, 3. + width * 1.5);
            }
            Marker::Text {
                position,
                label,
                style: s,
            } => {
                let (color, _) = style(*s);
                let p = mirror(*position + Vec3::Y * 0.3);
                f.text_3d(p, label, color, 20.);
            }
        }
    }
    f
}

/// Windows virtual-key code for a binding key.
fn vk(key: Key) -> Option<u8> {
    Some(match key {
        Key::Char(c @ ('A'..='Z' | '0'..='9')) => c as u8,
        Key::Char(_) => return None,
        Key::F(n @ 1..=24) => 0x6F + n,
        Key::F(_) => return None,
        Key::Num(n @ 0..=9) => 0x60 + n,
        Key::Num(_) => return None,
        Key::NumMultiply => 0x6A,
        Key::NumAdd => 0x6B,
        Key::NumSubtract => 0x6D,
        Key::NumDecimal => 0x6E,
        Key::NumDivide => 0x6F,
        Key::Space => 0x20,
        Key::PageUp => 0x21,
        Key::PageDown => 0x22,
        Key::End => 0x23,
        Key::Home => 0x24,
        Key::Left => 0x25,
        Key::Up => 0x26,
        Key::Right => 0x27,
        Key::Down => 0x28,
        Key::Insert => 0x2D,
        Key::Delete => 0x2E,
        Key::Pause => 0x13,
        Key::ScrollLock => 0x91,
    })
}

/// Keys and mouse movement from one overlay sample. Only counts while the
/// game window is in front, so typing elsewhere never moves the camera.
pub(super) fn merge(input: &mut Input, sample: &InputState, fresh: bool) {
    if !sample.foreground() || !sample.sampled() {
        return;
    }
    for key in Key::all() {
        if vk(key).is_some_and(|code| sample.key(code)) {
            input.keys.insert(key);
        }
    }
    input.modifiers.shift |= sample.key(0x10);
    input.modifiers.ctrl |= sample.key(0x11);
    input.modifiers.alt |= sample.key(0x12);
    if fresh {
        input.mouse_delta += Vec2::new(sample.mouse_delta[0] as f32, sample.mouse_delta[1] as f32);
    }
}

impl CameraOverlay {
    pub fn status(&self) -> String {
        lock(&self.overlay).status().to_owned()
    }

    pub fn block(&mut self, device: Option<Device>) {
        let flags = match device {
            None => 0,
            Some(Device::KeyboardMouse) => p::CONTROL_BLOCK_KEYBOARD | p::CONTROL_BLOCK_MOUSE,
            Some(Device::Gamepad) => p::CONTROL_BLOCK_GAMEPAD,
            Some(Device::Both) => BLOCK_ALL,
        };
        lock(&self.overlay).block(Layer::Camera, flags | p::CONTROL_SAMPLE_INPUT);
    }

    /// Add the game window's keyboard and mouse to `input`, which has the pad.
    /// Nothing is left of it while a layer above takes the input.
    pub fn input(&mut self, input: &mut Input) {
        let mut overlay = lock(&self.overlay);
        if !overlay.is_free(Layer::Camera) {
            *input = Input::default();
        } else if let Some((sample, is_new)) = overlay.sample(Layer::Camera) {
            merge(input, &sample, is_new);
        }
    }

    pub fn draw(&mut self, markers: &[Marker], tint: Option<[u8; 4]>) {
        let now = Instant::now();
        let changed = self.drawn != markers || self.tint != tint;
        let visible = !markers.is_empty() || tint.is_some();
        let due = self.published.is_none_or(|t| {
            let age = now - t;
            (changed && age >= MIN_INTERVAL) || (visible && age >= KEEPALIVE)
        });
        if !due {
            return;
        }
        let mut overlay = lock(&self.overlay);
        // Connect first: on title and loading screens the camera can't be
        // resolved yet, and that must not keep the overlay from loading.
        if !overlay.is_ready() {
            return;
        }
        let camera = visible.then(|| remote_camera(self.game).ok()).flatten();
        let frame = camera.map(|camera| frame(markers, tint, camera));
        if !overlay.show(Layer::Camera, frame) {
            return;
        }
        self.published = Some(now);
        // Without a camera nothing was drawn; try again on the next tick.
        if !visible || camera.is_some() {
            markers.clone_into(&mut self.drawn);
            self.tint = tint;
        }
    }

    /// Stop drawing and give every input back to the game.
    pub fn release(&mut self) {
        lock(&self.overlay).release(Layer::Camera);
        self.drawn.clear();
        self.tint = None;
        self.published = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_bound_keys_only_in_foreground() {
        let mut sample = InputState {
            flags: p::INPUT_FOREGROUND | p::INPUT_SAMPLED,
            frame: 2,
            mouse_delta: [4, -2],
            ..Default::default()
        };
        sample.set_key(0x68, true); // Num8
        sample.set_key(0x10, true); // Shift
        sample.set_key(0x79, true); // F10
        let mut input = Input::default();
        merge(&mut input, &sample, true);
        assert!(input.keys.contains(&Key::Num(8)) && input.keys.contains(&Key::F(10)));
        assert!(input.modifiers.shift && !input.modifiers.ctrl);
        assert_eq!(input.mouse_delta, Vec2::new(4., -2.));
        let mut background = Input::default();
        sample.flags = p::INPUT_SAMPLED;
        merge(&mut background, &sample, true);
        assert!(background.keys.is_empty());
    }

    #[test]
    fn a_layer_above_keeps_the_pad_from_the_camera() {
        let mut overlay = CameraOverlay::new(Game::Bloodborne);
        lock(&overlay.overlay).block(Layer::Panel, BLOCK_ALL);
        let mut input = Input::default();
        input.modifiers.shift = true;
        input.gamepad.sticks[0] = Vec2::Y;
        overlay.input(&mut input);
        assert_eq!(input.gamepad.sticks[0], Vec2::ZERO);
        assert!(!input.modifiers.shift);
    }

    #[test]
    fn every_key_that_can_be_picked_is_sampled() {
        for key in Key::all() {
            let mut sample = InputState {
                flags: p::INPUT_FOREGROUND | p::INPUT_SAMPLED,
                ..Default::default()
            };
            sample.set_key(vk(key).unwrap(), true);
            let mut input = Input::default();
            merge(&mut input, &sample, true);
            assert!(input.keys.iter().eq([&key]), "{key:?}");
        }
    }

    #[test]
    fn markers_mirror_into_game_space() {
        let camera = RemoteCamera {
            base: 0,
            offsets: [0; 4],
            offset_count: 0,
            matrix_offset: 0,
            fov_offset: None,
            fov_in_degrees: false,
            fov: 1.,
            near: 0.1,
            far: 100.,
        };
        let markers = [Marker::Line {
            from: Vec3::new(1., 2., 3.),
            to: Vec3::ZERO,
            style: Style::Path,
        }];
        let f = frame(&markers, None, camera);
        assert_eq!(f.len(), 1);
        assert_eq!(frame(&markers, Some([0, 0, 40, 120]), camera).len(), 2);
        assert_eq!(mirror(Vec3::new(1., 2., 3.)), [1., 2., -3.]);
    }
}
