//! The one link to the overlay in a game. Everything that draws there has a
//! layer of its own, and input goes to the topmost one that takes it.
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
    time::{Duration, Instant},
};
use veyveytool_games::Game;
use veyveytool_overlay_host::{
    GameMemory, connect, is_loaded,
    overlay::{Frame, InputState, Overlay, Status, protocol as p},
};

/// An unchanged layer is shown again this often. What isn't goes away, so a
/// crashed or closed veyveytool leaves nothing behind in the game.
pub const KEEPALIVE: Duration = Duration::from_millis(250);
const TTL: Duration = Duration::from_secs(1);
pub const MIN_INTERVAL: Duration = Duration::from_millis(1000 / 90);
const RETRY: Duration = Duration::from_secs(5);
pub const BLOCK_ALL: u32 = p::CONTROL_BLOCK_ALL;
/// With the mouse blocked, the desktop's own pointer is over the game.
pub const POINTER: u32 = p::CONTROL_POINTER;

/// How long the game may take to show what is left behind in it.
const LEAVES_WITHIN: Duration = Duration::from_secs(5);

/// From bottom to top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Camera,
    Panel,
    Message,
}

const LAYERS: usize = 3;

pub type Shared = Arc<Mutex<GameOverlay>>;

pub fn lock(overlay: &Shared) -> MutexGuard<'_, GameOverlay> {
    overlay.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The overlay of this game, connected to when it's first needed.
pub fn shared(game: Game) -> Shared {
    static ALL: LazyLock<Mutex<HashMap<Game, Shared>>> = LazyLock::new(Default::default);
    let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
    let overlay = all
        .entry(game)
        .or_insert_with(|| Arc::new(Mutex::new(GameOverlay::new(game))));
    overlay.clone()
}

enum Link {
    Idle(Option<Instant>),
    Connecting(Receiver<anyhow::Result<Overlay<GameMemory>>>),
    Ready(Box<Overlay<GameMemory>>),
}

#[derive(Default)]
struct Drawn {
    frame: Option<(Frame, Instant)>,
    /// The `CONTROL_BLOCK_*` flags it wants, and `CONTROL_POINTER`.
    blocks: u32,
    /// The game's frame when it last looked at the input.
    sampled: Option<u32>,
}

pub struct GameOverlay {
    game: Game,
    link: Link,
    status: String,
    layers: [Drawn; LAYERS],
    control: u32,
    /// How often the key that the game listens for was pressed.
    presses: Option<u32>,
    /// When the game last heard that its input stays blocked.
    beat: Option<Instant>,
    /// Something was left behind in the game, and nothing may replace it.
    has_left: bool,
}

/// Draws this in the game for as long as it runs, or takes away what is still
/// there of the last time. Nothing else is drawn from then on, until
/// [`come_back`].
pub(crate) fn leave(game: Game, draw: Option<impl FnOnce([f32; 2]) -> Frame>) {
    let overlay = shared(game);
    if draw.is_none() && !is_loaded() {
        return;
    }
    let deadline = Instant::now() + LEAVES_WITHIN;
    let mut own = loop {
        let mut own = lock(&overlay);
        if own.display().is_some() {
            break own;
        }
        // It can't be loaded, or the game shows nothing.
        if own.problem().is_some() || Instant::now() > deadline {
            return;
        }
        drop(own);
        std::thread::sleep(Duration::from_millis(20));
    };
    own.has_left = false;
    for layer in [Layer::Camera, Layer::Panel, Layer::Message] {
        own.block(layer, 0);
    }
    own.layers = Default::default();
    let frame = own.display().zip(draw).map(|(display, draw)| draw(display));
    own.publish(frame.as_ref());
    own.has_left = true;
}

/// Someone is there to draw again. What was left behind goes away.
pub(crate) fn come_back(game: Game) {
    let overlay = shared(game);
    lock(&overlay).has_left = false;
    if !is_loaded() {
        return;
    }
    // The game doesn't have to be waited for.
    let tidy = move || {
        let deadline = Instant::now() + LEAVES_WITHIN;
        while Instant::now() < deadline {
            let mut own = lock(&overlay);
            if own.has_left || own.problem().is_some() {
                return;
            }
            if own.is_ready() {
                let merged = merge(&own.layers, Instant::now());
                own.publish(merged.as_ref());
                return;
            }
            drop(own);
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let _ = std::thread::Builder::new()
        .name("veyveytool-overlay-tidy".into())
        .spawn(tidy);
}

/// Everything that is still fresh, from bottom to top.
fn merge(layers: &[Drawn], now: Instant) -> Option<Frame> {
    let mut fresh = (layers.iter())
        .filter_map(|layer| layer.frame.as_ref())
        .filter(|(_, at)| now.saturating_duration_since(*at) < TTL)
        .map(|(frame, _)| frame);
    let mut merged = fresh.next()?.clone();
    for frame in fresh {
        merged.append(frame);
    }
    merged.ttl_ms = TTL.as_millis() as u32;
    Some(merged)
}

impl GameOverlay {
    fn new(game: Game) -> Self {
        Self {
            game,
            link: Link::Idle(None),
            status: "Not loaded".into(),
            layers: Default::default(),
            control: 0,
            presses: None,
            beat: None,
            has_left: false,
        }
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    /// Why there's no overlay, if it was tried.
    pub fn problem(&self) -> Option<&str> {
        matches!(self.link, Link::Idle(Some(_))).then_some(self.status.as_str())
    }

    /// Tries it again at once, for someone who asks for it.
    pub fn retry(&mut self) {
        if let Link::Idle(retry) = &mut self.link {
            *retry = None;
        }
    }

    /// How big the game's picture is.
    pub fn display(&mut self) -> Option<[f32; 2]> {
        Some(self.render_status()?.display)
    }

    /// How the drawing in the game goes, while its picture has a size.
    pub fn render_status(&mut self) -> Option<Status> {
        match self.poll()?.status() {
            Ok(status)
                if status
                    .display
                    .iter()
                    .all(|side| side.is_finite() && *side > 0.) =>
            {
                Some(status)
            }
            Ok(status) => {
                self.fail(&anyhow::anyhow!(
                    "The game's picture has no size ({:?}, {:?})",
                    status.backend,
                    status.display
                ));
                None
            }
            Err(error) => {
                self.fail(&error.into());
                None
            }
        }
    }

    /// Whether the player looks at the game and there's something to draw in
    /// it with. Loads nothing.
    pub fn is_in_front(&mut self) -> bool {
        matches!(self.link, Link::Ready(_))
            && (self.sample(Layer::Message)).is_some_and(|(input, _)| input.foreground())
    }

    /// Whether this key was pressed in the game since the last call, which has
    /// to come often. Loads the overlay that listens for it.
    pub fn is_pressed(&mut self, key: u32) -> bool {
        let Some(overlay) = self.poll() else {
            return false;
        };
        let is_told = overlay.watched() == key;
        let told = if is_told { Ok(()) } else { overlay.watch(key) };
        let status = told.and_then(|()| overlay.status());
        match status {
            Ok(status) => {
                let before = self.presses.replace(status.presses);
                is_told && before.is_some_and(|before| before != status.presses)
            }
            Err(error) => {
                self.fail(&error.into());
                false
            }
        }
    }

    /// Goes on connecting in the background, if it isn't yet.
    pub fn is_ready(&mut self) -> bool {
        self.poll().is_some()
    }

    fn poll(&mut self) -> Option<&mut Overlay<GameMemory>> {
        let loaded = match &self.link {
            Link::Ready(_) => None,
            Link::Idle(retry) => {
                if retry.is_some_and(|t| t > Instant::now()) {
                    return None;
                }
                let (send, receive) = sync_channel(1);
                let game = self.game;
                let started = std::thread::Builder::new()
                    .name("veyveytool-overlay-load".into())
                    .spawn(move || {
                        let result = connect(game).and_then(|overlay| {
                            crate::overlay::ensure_rendering(&overlay)?;
                            Ok(overlay)
                        });
                        let _ = send.send(result);
                    });
                match started {
                    Ok(_) => {
                        self.status = "Loading".into();
                        self.link = Link::Connecting(receive);
                    }
                    Err(error) => self.fail(&error.into()),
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
                    self.fail(&error.into());
                    return None;
                }
                self.presses = None;
                self.link = Link::Ready(Box::new(overlay));
                self.status = "Ready".into();
                for layer in &mut self.layers {
                    layer.sampled = None;
                }
            }
            Some(Err(error)) => {
                self.fail(&error);
                return None;
            }
            None => {}
        }
        if let Err(error) = self.beat() {
            self.fail(&error);
        }
        match &mut self.link {
            Link::Ready(overlay) => Some(overlay),
            _ => None,
        }
    }

    /// Blocked input stays blocked only as long as the game hears of it.
    fn beat(&mut self) -> anyhow::Result<()> {
        let is_due = (self.beat).is_none_or(|last| last.elapsed() >= KEEPALIVE);
        if let Link::Ready(overlay) = &mut self.link
            && self.control & BLOCK_ALL != 0
            && is_due
        {
            overlay.beat()?;
            self.beat = Some(Instant::now());
        }
        Ok(())
    }

    fn fail(&mut self, error: &anyhow::Error) {
        self.status = format!("{error:#}");
        self.link = Link::Idle(Some(Instant::now() + RETRY));
    }

    /// Keep these inputs from the game while the layer wants them.
    pub fn block(&mut self, layer: Layer, flags: u32) {
        self.layers[layer as usize].blocks = flags;
        let blocks = (self.layers.iter()).fold(0, |all, layer| all | layer.blocks);
        let control = if blocks == 0 {
            0
        } else {
            blocks | p::CONTROL_SAMPLE_INPUT
        };
        if control == self.control {
            return;
        }
        self.control = control;
        self.beat = None;
        let result = match &mut self.link {
            Link::Ready(overlay) => overlay.set_control(control).map_err(Into::into),
            _ => return,
        };
        if let Err(error) = result.and_then(|()| self.beat()) {
            self.fail(&error);
        }
    }

    /// The game keeps its own pointer from now on, blocked or not.
    pub fn keep_pointer(&mut self, layer: Layer) {
        self.block(layer, self.layers[layer as usize].blocks & !POINTER);
    }

    /// Whether no layer above takes the input.
    pub fn is_free(&self, layer: Layer) -> bool {
        let above = &self.layers[layer as usize + 1..];
        above.iter().all(|above| above.blocks & BLOCK_ALL == 0)
    }

    /// What the game's window sees of keyboard, mouse and pad, and whether
    /// that's from another frame than what the layer got last. `None` while a
    /// layer above takes it.
    pub fn sample(&mut self, layer: Layer) -> Option<(InputState, bool)> {
        let sampled = self.poll()?.input();
        let sample = match sampled {
            Ok(sample) => sample?,
            Err(error) => {
                self.fail(&error.into());
                return None;
            }
        };
        let at = layer as usize;
        let last = self.layers[at].sampled.replace(sample.frame);
        (self.is_free(layer)).then(|| (sample, last.is_some_and(|last| last != sample.frame)))
    }

    /// Replaces what the layer draws; `false` if there's no overlay to draw
    /// it.
    pub fn show(&mut self, layer: Layer, frame: Option<Frame>) -> bool {
        let now = Instant::now();
        self.layers[layer as usize].frame = frame.map(|frame| (frame, now));
        let merged = merge(&self.layers, now);
        self.has_left || self.publish(merged.as_ref())
    }

    fn publish(&mut self, frame: Option<&Frame>) -> bool {
        let Some(overlay) = self.poll() else {
            return false;
        };
        let result = match frame {
            Some(frame) => overlay.publish(frame),
            None => overlay.clear(),
        };
        if let Err(error) = result {
            self.fail(&error.into());
            return false;
        }
        true
    }

    /// Takes the layer away and gives its inputs back to the game. Doesn't
    /// load an overlay for that.
    pub fn release(&mut self, layer: Layer) {
        self.block(layer, 0);
        self.layers[layer as usize] = Drawn::default();
        if matches!(self.link, Link::Ready(_)) {
            self.show(layer, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_overlay_host::overlay::{Color, Mat4, Projection};

    fn drawn(texts: u32, at: Instant) -> Drawn {
        let mut frame = Frame::new();
        for _ in 0..texts {
            frame.text([0., 0.], "text", Color::WHITE, 12.);
        }
        Drawn {
            frame: Some((frame, at)),
            ..Default::default()
        }
    }

    #[test]
    fn only_layers_that_are_kept_alive_are_drawn() {
        let now = Instant::now() + TTL;
        let old = now - TTL;
        assert!(merge(&[Drawn::default(), drawn(1, old)], now).is_none());
        let both = merge(&[drawn(1, now), drawn(2, now)], now).unwrap();
        assert_eq!((both.len(), both.ttl_ms), (3, 1000));
        assert_eq!(
            merge(&[drawn(1, old), drawn(2, now)], now).unwrap().len(),
            2
        );
        // World markers are only in the lowest layer.
        let mut world = drawn(1, now);
        world.frame.as_mut().unwrap().0.projection = Projection::Matrix(Mat4::IDENTITY);
        let both = merge(&[world, drawn(2, now)], now).unwrap();
        assert_ne!(both.projection, Projection::None);
    }

    /// The game says which panel it drew, whatever is drawn above and below.
    #[test]
    fn a_tag_survives_the_layers_around_it() {
        let now = Instant::now();
        let mut layers = [drawn(1, now), drawn(1, now), drawn(1, now)];
        assert_eq!(merge(&layers, now).unwrap().tag, 0);
        layers[1].frame.as_mut().unwrap().0.tag = 7;
        assert_eq!(merge(&layers, now).unwrap().tag, 7);
    }

    #[test]
    fn asking_who_is_in_front_loads_nothing() {
        let mut overlay = GameOverlay::new(Game::EldenRing);
        assert!(!overlay.is_in_front());
        assert!(matches!(overlay.link, Link::Idle(None)));
    }

    #[test]
    fn inputs_stay_blocked_as_long_as_a_layer_wants_it() {
        let mut overlay = GameOverlay::new(Game::EldenRing);
        overlay.block(Layer::Camera, p::CONTROL_BLOCK_MOUSE);
        assert_eq!(
            overlay.control,
            p::CONTROL_BLOCK_MOUSE | p::CONTROL_SAMPLE_INPUT
        );
        overlay.block(Layer::Panel, BLOCK_ALL);
        overlay.release(Layer::Panel);
        assert_eq!(
            overlay.control,
            p::CONTROL_BLOCK_MOUSE | p::CONTROL_SAMPLE_INPUT
        );
        overlay.release(Layer::Camera);
        assert_eq!(overlay.control, 0);
    }
}
