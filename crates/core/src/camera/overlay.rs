//! The camera tool's link to the in-game overlay DLL: keyframe markers drawn
//! in the world, keyboard and mouse read inside the game, and input blocking
//! while the free camera has the controls.
use super::*;
use std::sync::mpsc::{Receiver, TryRecvError};
use veyveytool_games::Game;
use veyveytool_overlay_host::overlay::{
    Color, Frame, InputState, Overlay, Projection, RemoteCamera, protocol as p,
};
use veyveytool_overlay_host::{GameMemory, connect};

/// Republish an unchanged frame this often; frames expire after `TTL` so a
/// crashed or closed veyveytool leaves nothing behind in the game.
const KEEPALIVE: Duration = Duration::from_millis(250);
const TTL_MS: u32 = 1000;
const MIN_INTERVAL: Duration = Duration::from_millis(1000 / 90);
const RETRY: Duration = Duration::from_secs(5);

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

enum Link {
    Idle(Option<Instant>),
    Connecting(Receiver<Result<Overlay<GameMemory>>>),
    Ready(Box<Overlay<GameMemory>>),
}

pub(super) struct GameOverlay {
    game: Game,
    link: Link,
    pub status: String,
    drawn: Vec<Marker>,
    tint: Option<[u8; 4]>,
    published: Option<Instant>,
    frame: Option<u32>,
    control: u32,
}

impl GameOverlay {
    pub fn new(game: Game) -> Self {
        Self {
            game,
            link: Link::Idle(None),
            status: "Not loaded".into(),
            drawn: Vec::new(),
            tint: None,
            published: None,
            frame: None,
            control: p::CONTROL_SAMPLE_INPUT,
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
    f.ttl_ms = TTL_MS;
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
                let p = mirror(*position + Vec3::Y * 0.08);
                f.text_3d(p, label, color, 20.);
            }
        }
    }
    f
}

/// Windows virtual-key code for a binding key.
fn vk(key: Key) -> Option<u8> {
    Some(match key {
        Key::Char(c @ ('a'..='z' | 'A'..='Z' | '0'..='9')) => c.to_ascii_uppercase() as u8,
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

/// Every key a binding can name.
fn keys() -> impl Iterator<Item = Key> {
    let chars = ('A'..='Z').chain('0'..='9').map(Key::Char);
    let fs = (1..=24).map(Key::F);
    let nums = (0..=9).map(Key::Num);
    use Key::*;
    let rest = [
        NumAdd,
        NumSubtract,
        NumMultiply,
        NumDivide,
        NumDecimal,
        Insert,
        Delete,
        Home,
        End,
        PageUp,
        PageDown,
        Up,
        Down,
        Left,
        Right,
        Space,
        Pause,
        ScrollLock,
    ];
    chars.chain(fs).chain(nums).chain(rest)
}

/// Keys and mouse movement from one overlay sample. Only counts while the
/// game window is in front, so typing elsewhere never moves the camera.
pub(super) fn merge(input: &mut Input, sample: &InputState, fresh: bool) {
    if !sample.foreground() || !sample.sampled() {
        return;
    }
    for key in keys() {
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

impl GameOverlay {
    /// Advance the background load; the overlay once it is usable.
    fn poll(&mut self) -> Option<&mut Overlay<GameMemory>> {
        let loaded = match &self.link {
            Link::Ready(_) => None,
            Link::Idle(retry) => {
                if retry.is_some_and(|t| t > Instant::now()) {
                    return None;
                }
                let (send, receive) = std::sync::mpsc::sync_channel(1);
                let game = self.game;
                let started = std::thread::Builder::new()
                    .name("veyveytool-overlay-load".into())
                    .spawn(move || {
                        let _ = send.send(connect(game));
                    });
                match started {
                    Ok(_) => {
                        self.status = "Loading".into();
                        self.link = Link::Connecting(receive);
                    }
                    Err(error) => self.fail(error.into()),
                }
                return None;
            }
            Link::Connecting(receive) => match receive.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err(anyhow::anyhow!("The overlay loader stopped")))
                }
            },
        };
        match loaded {
            Some(Ok(mut overlay)) => {
                if let Err(error) = overlay.set_control(self.control) {
                    self.fail(error.into());
                    return None;
                }
                self.link = Link::Ready(Box::new(overlay));
                self.status = "Ready".into();
                self.published = None;
                self.frame = None;
                self.drawn.clear();
            }
            Some(Err(error)) => {
                self.fail(error);
                return None;
            }
            None => {}
        }
        match &mut self.link {
            Link::Ready(overlay) => Some(overlay),
            _ => None,
        }
    }

    fn fail(&mut self, error: anyhow::Error) {
        self.status = format!("{error:#}");
        self.link = Link::Idle(Some(Instant::now() + RETRY));
    }

    fn set_control(&mut self, control: u32) {
        if control == self.control {
            return;
        }
        self.control = control;
        if let Link::Ready(overlay) = &mut self.link
            && let Err(error) = overlay.set_control(control)
        {
            self.fail(error.into());
        }
    }

    pub fn block(&mut self, device: Option<Device>) {
        let flags = match device {
            None => 0,
            Some(Device::KeyboardMouse) => p::CONTROL_BLOCK_KEYBOARD | p::CONTROL_BLOCK_MOUSE,
            Some(Device::Gamepad) => p::CONTROL_BLOCK_GAMEPAD,
            Some(Device::Both) => {
                p::CONTROL_BLOCK_KEYBOARD | p::CONTROL_BLOCK_MOUSE | p::CONTROL_BLOCK_GAMEPAD
            }
        };
        let blocks = p::CONTROL_BLOCK_KEYBOARD | p::CONTROL_BLOCK_MOUSE | p::CONTROL_BLOCK_GAMEPAD;
        self.set_control(self.control & !blocks | flags);
    }

    /// Add the game window's keyboard and mouse to `input`.
    pub fn input(&mut self, input: &mut Input) {
        let Some(overlay) = self.poll() else {
            return;
        };
        match overlay.input() {
            Ok(Some(sample)) => {
                let fresh = self.frame.is_some_and(|f| f != sample.frame);
                self.frame = Some(sample.frame);
                merge(input, &sample, fresh);
            }
            Ok(None) => {}
            Err(error) => self.fail(error.into()),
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
        // Connect first: on title and loading screens the camera can't be
        // resolved yet, and that must not keep the overlay from loading.
        if self.poll().is_none() {
            return;
        }
        let camera = visible.then(|| remote_camera(self.game).ok()).flatten();
        let Link::Ready(overlay) = &mut self.link else {
            return;
        };
        let result = match camera {
            Some(camera) => overlay.publish(&frame(markers, tint, camera)),
            None => overlay.clear(),
        };
        match result {
            // Without a camera nothing was drawn; try again on the next tick.
            Ok(()) if visible && camera.is_none() => self.published = Some(now),
            Ok(()) => {
                markers.clone_into(&mut self.drawn);
                self.tint = tint;
                self.published = Some(now);
            }
            Err(error) => self.fail(error.into()),
        }
    }

    /// Stop drawing and give every input back to the game.
    pub fn release(&mut self) {
        // Keep sampling input so the camera key can turn it back on.
        self.block(None);
        self.set_control(p::CONTROL_SAMPLE_INPUT);
        if let Link::Ready(overlay) = &mut self.link {
            let _ = overlay.clear();
        }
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
