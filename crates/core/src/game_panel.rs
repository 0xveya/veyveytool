//! The panel over a game: a thread that draws it, reads the game's input for
//! it, and says what was chosen. What's on it comes from the window.
use crate::game_overlay::{self, BLOCK_ALL, KEEPALIVE, Layer, POINTER, Shared, lock};
use anyhow::{Context as _, Result};
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tokio::sync::{
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    oneshot,
};
use veyveytool_games::Game;
use veyveytool_overlay_host::overlay::{Frame, InputState, protocol as p};
pub use veyveytool_panel::{
    Along, Arrangement, Button, Entrance, Line, Motion, Page, Piece, Place, Row, Speed, Tone,
};
use veyveytool_panel::{Keys, Outcome, Panel, draw};

/// The settings of how it comes and goes, a [`Motion`].
pub const FILE: &str = "panel.toml";
/// How often the input is read while the panel is open.
const OPEN: Duration = Duration::from_millis(8);
/// How often it's asked whether the key was pressed.
const WAITING: Duration = Duration::from_millis(15);
/// How often pieces are drawn that change all the time.
const LIVELY: Duration = Duration::from_millis(33);
/// How often the line in the corner is looked after.
const CLOSED: Duration = Duration::from_millis(100);
/// The game doesn't get what is still held when the panel closes, for this
/// long.
const LET_GO: Duration = Duration::from_millis(800);
/// How long the game may take to show a panel that was opened.
const DRAWN_WITHIN: Duration = Duration::from_secs(3);

/// How long something that was moved stays there until it's kept.
const SETTLES: Duration = Duration::from_millis(400);
/// The windows on a picture before they come in. The game has to have drawn them
/// once, or a slow one would miss how they do.
const BEFORE: f32 = 1e-6;

#[derive(Clone, Debug)]
pub struct Shown<A> {
    /// The windows. A closed panel doesn't need them.
    pub pages: Vec<Page<A>>,
    /// What stays over the game while it's closed.
    pub pieces: Vec<Piece>,
    /// Where everything is. Only looked at when the number is another one than
    /// before, as the panel knows best what was moved on it.
    pub arrangement: (u64, Arrangement),
    pub colors: draw::Colors,
    /// How the windows look, come and go.
    pub motion: Motion,
    /// The key in the game that opens and closes it, see [`key`].
    pub key: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event<A> {
    Chose(A),
    /// The window with this name is searched for this.
    Searched(&'static str, String),
    /// The key was pressed in the game.
    Pressed,
    /// The game listens for the key now, and the player looks at it.
    Listens,
    /// Something was moved, and this is where everything is now.
    Moved(Arrangement),
    Closed,
    /// It can't be shown.
    Failed(String),
}

/// What the overlay listens for, from a combination like `RShift` or `Ctrl+F2`.
pub fn key(combo: &str) -> Option<u32> {
    use veyveytool_hotkeys::{combination, is_alone, matcher, windows_key};
    let combo = combination(combo).ok()??;
    let (key, held) = windows_key(&combo).ok()?;
    if is_alone(&combo) {
        return Some(key | p::WATCH_ALONE);
    }
    let flags = [
        (matcher::CTRL, p::WATCH_CONTROL),
        (matcher::SHIFT, p::WATCH_SHIFT),
        (matcher::ALT, p::WATCH_ALT),
        (matcher::WIN, p::WATCH_SUPER),
    ];
    let flags = flags.into_iter().filter(|(held_, _)| held & held_ != 0);
    Some(flags.fold(key, |key, (_, flag)| key | flag))
}

/// Hears once whether the game drew the panel, or why not.
type Opener = oneshot::Sender<Result<(), String>>;

struct State<A> {
    shown: Shown<A>,
    is_new: bool,
    is_open: bool,
    /// The window to open it at.
    page: Option<String>,
    /// Let everything be moved now.
    is_arranging: bool,
    /// Whoever opened it and waits for the game to show it.
    opening: Option<Opener>,
    /// What is typed in the game is for a search.
    is_typing: bool,
    is_over: bool,
}

struct Inner<A> {
    state: Mutex<State<A>>,
    wake: Condvar,
}

impl<A> Inner<A> {
    fn lock(&self) -> MutexGuard<'_, State<A>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Goes away with its last owner.
pub struct GamePanel<A>(Arc<Inner<A>>);

impl<A> Drop for GamePanel<A> {
    fn drop(&mut self) {
        self.0.lock().is_over = true;
        self.0.wake.notify_all();
    }
}

impl<A: Clone + Send + 'static> GamePanel<A> {
    pub fn start(game: Game, shown: Shown<A>) -> Result<(Self, UnboundedReceiver<Event<A>>)> {
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                shown,
                is_new: true,
                is_open: false,
                page: None,
                is_arranging: false,
                opening: None,
                is_typing: false,
                is_over: false,
            }),
            wake: Condvar::new(),
        });
        let (events, receive) = unbounded_channel();
        let worker = Worker {
            overlay: game_overlay::shared(game),
            events,
            started: Instant::now(),
            panel: Panel::new([1920., 1080.]),
            arrangement: None,
            moved: None,
            open: None,
            letting_go: None,
            shown: 0.,
            looked: Instant::now(),
            drawn: None,
            listens: false,
            ticked: None,
        };
        let theirs = inner.clone();
        std::thread::Builder::new()
            .name("veyveytool-panel".into())
            .spawn(move || worker.run(&theirs))
            .context("Start the panel")?;
        Ok((Self(inner), receive))
    }

    /// What's on it from now on.
    pub fn show(&self, shown: Shown<A>) {
        let mut state = self.0.lock();
        state.shown = shown;
        state.is_new = true;
        self.0.wake.notify_all();
    }

    pub fn is_open(&self) -> bool {
        self.0.lock().is_open
    }

    /// Whether the player types something into it.
    pub fn is_typing(&self) -> bool {
        self.0.lock().is_typing
    }

    /// Let the pieces and windows be moved around.
    pub fn arrange(&self) {
        self.0.lock().is_arranging = true;
        self.0.wake.notify_all();
    }

    /// Opens it, at this window if there's one with that name. Answers once
    /// the game shows it, or can't.
    pub fn open(&self, page: Option<&str>) -> oneshot::Receiver<Result<(), String>> {
        let (send, receive) = oneshot::channel();
        let mut state = self.0.lock();
        state.is_open = true;
        state.page = page.map(ToOwned::to_owned);
        state.opening = Some(send);
        self.0.wake.notify_all();
        receive
    }

    pub fn close(&self) {
        let mut state = self.0.lock();
        state.is_open = false;
        state.opening = None;
        self.0.wake.notify_all();
    }
}

struct Open {
    keys: Keys,
    /// How much was typed at the last look.
    typed: Option<u32>,
    /// Waits until the game shows it. Until then the game keeps its input.
    opening: Option<Opener>,
    /// The tag its pictures carry, and since when.
    published: Option<(u32, Instant)>,
}

struct Worker<A> {
    overlay: Shared,
    events: UnboundedSender<Event<A>>,
    started: Instant,
    panel: Panel<A>,
    /// The number of the arrangement the window gave.
    arrangement: Option<u64>,
    /// What the window doesn't know yet, and since when.
    moved: Option<(Arrangement, Instant)>,
    open: Option<Open>,
    /// Since when it's closed, while the game doesn't get the input yet.
    letting_go: Option<Instant>,
    /// How much of the windows is there, from 0 to 1, and when that was.
    shown: f32,
    looked: Instant,
    /// What was drawn last.
    drawn: Option<(Vec<u8>, Instant)>,
    /// The window knows that the key works.
    listens: bool,
    /// When everything else than the key was looked after.
    ticked: Option<Instant>,
}

impl<A: Clone> Worker<A> {
    fn run(mut self, inner: &Inner<A>) {
        loop {
            let mut state = inner.lock();
            if state.is_over || self.events.is_closed() {
                break;
            }
            let is_idle = !state.is_open
                && self.open.is_none()
                && self.letting_go.is_none()
                && self.shown == 0.
                && state.shown.key.is_none()
                && (state.shown.pieces.iter()).all(|piece| piece.is_empty());
            if is_idle {
                if self.drawn.take().is_some() {
                    lock(&self.overlay).release(Layer::Panel);
                }
                drop(
                    inner
                        .wake
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner),
                );
                continue;
            }
            self.follow(&mut state);
            let (colors, key) = (state.shown.colors, state.shown.key);
            let has_pieces = (state.shown.pieces.iter()).any(|piece| !piece.is_empty());
            // The window never waits for the game.
            drop(state);
            if let Some(event) = key.and_then(|key| self.listen(key)) {
                let _ = self.events.send(event);
            }
            let is_moving = self.open.is_some() || self.letting_go.is_some() || self.shown > 0.;
            let every = match has_pieces && self.panel.is_lively() {
                true => LIVELY,
                false => CLOSED,
            };
            let is_due = (self.ticked).is_none_or(|last| last.elapsed() >= every);
            let event = if is_moving || (is_due && has_pieces) {
                self.ticked = Some(Instant::now());
                self.tick(&colors)
            } else {
                if !has_pieces && self.drawn.take().is_some() {
                    lock(&self.overlay).release(Layer::Panel);
                }
                None
            };
            if let Some(event) = event {
                if matches!(event, Event::Closed | Event::Failed(_)) {
                    if let Event::Failed(problem) = &event
                        && let Some(reply) = self.open.as_mut().and_then(|open| open.opening.take())
                    {
                        let _ = reply.send(Err(problem.clone()));
                    }
                    self.close();
                    let mut state = inner.lock();
                    if state.opening.is_none() {
                        state.is_open = false;
                    }
                }
                let _ = self.events.send(event);
            }
            self.tell_moved();
            let wait = if self.open.is_some() || self.letting_go.is_some() || self.shown > 0. {
                OPEN
            } else if key.is_some() {
                WAITING
            } else {
                every
            };
            let mut state = inner.lock();
            state.is_typing = self.open.is_some() && self.panel.is_typing();
            if !state.is_over {
                drop(inner.wake.wait_timeout(state, wait));
            }
        }
        lock(&self.overlay).release(Layer::Panel);
    }

    /// Opens, closes and fills the panel as the window wants it.
    fn follow(&mut self, state: &mut State<A>) {
        if std::mem::take(&mut state.is_new) {
            let (number, arrangement) = &state.shown.arrangement;
            if self.arrangement.replace(*number) != Some(*number) {
                self.panel.arrange_as(arrangement.clone());
                self.moved = None;
            }
            // There are none for a closed panel, and it may still be leaving.
            if state.is_open || self.shown == 0. {
                self.panel.update(state.shown.pages.clone());
            }
            if self.panel.move_like(state.shown.motion) && self.open.is_some() {
                // Show the new one.
                self.shown = BEFORE;
            }
            self.panel.show_pieces(state.shown.pieces.clone());
        }
        if state.opening.is_some() {
            self.close();
        }
        let page = state.page.take();
        match (&self.open, state.is_open) {
            (None, true) => {
                let mut overlay = lock(&self.overlay);
                overlay.retry();
                overlay.block(Layer::Panel, 0);
                self.letting_go = None;
                self.panel.open(page.as_deref());
                self.open = Some(Open {
                    keys: Keys::default(),
                    typed: None,
                    opening: state.opening.take(),
                    published: None,
                });
            }
            (Some(_), false) => self.close(),
            _ => {}
        }
        if std::mem::take(&mut state.is_arranging) && self.open.is_some() {
            self.panel.arrange();
        }
    }

    /// Whether the key was pressed, or works now.
    fn listen(&mut self, key: u32) -> Option<Event<A>> {
        let mut overlay = lock(&self.overlay);
        if overlay.is_pressed(key) {
            return Some(Event::Pressed);
        }
        if self.listens || !overlay.is_in_front() {
            return None;
        }
        self.listens = true;
        Some(Event::Listens)
    }

    /// Tells the window where everything is, once it stays there.
    fn tell_moved(&mut self) {
        if let Some(arrangement) = self.panel.take_moved() {
            self.moved = Some((arrangement, Instant::now()));
        }
        let is_settled = |(_, since): &mut (Arrangement, Instant)| {
            self.open.is_none() || since.elapsed() >= SETTLES
        };
        if let Some((arrangement, _)) = self.moved.take_if(is_settled) {
            let _ = self.events.send(Event::Moved(arrangement));
        }
    }

    fn close(&mut self) {
        if self.open.take().is_some() {
            self.panel.close();
            self.letting_go = Some(Instant::now());
            // The game gets its pointer back at once.
            lock(&self.overlay).keep_pointer(Layer::Panel);
        }
    }

    fn tick(&mut self, colors: &draw::Colors) -> Option<Event<A>> {
        let mut overlay = lock(&self.overlay);
        let Some(status) = overlay.render_status() else {
            let problem = overlay.problem().map(ToOwned::to_owned);
            if self.letting_go.take().is_some() {
                overlay.block(Layer::Panel, 0);
            }
            self.shown = 0.;
            return problem.filter(|_| self.open.is_some()).map(Event::Failed);
        };
        let display = status.display;
        self.panel.resize(display);
        if let Some(open) = &mut self.open
            && let Some((tag, since)) = open.published
            && open.opening.is_some()
        {
            if status.drawn_tag == tag && status.drawn > 0 {
                overlay.block(Layer::Panel, BLOCK_ALL | POINTER);
                if let Some(reply) = open.opening.take() {
                    let _ = reply.send(Ok(()));
                }
            } else if since.elapsed() >= DRAWN_WITHIN {
                return Some(Event::Failed(format!(
                    "The game didn't draw the panel ({:?}, {}×{}, frame {}, {:?})",
                    status.backend, display[0], display[1], status.frames, status.state
                )));
            }
        }
        let sample = if self.open.is_some() || self.letting_go.is_some() {
            overlay.sample(Layer::Panel)
        } else {
            None
        };
        if let Some(since) = self.letting_go {
            let is_held = sample.is_some_and(|(input, _)| Keys::is_held(&input));
            if !is_held || since.elapsed() > LET_GO {
                self.letting_go = None;
                overlay.block(Layer::Panel, 0);
            }
        }
        let mut event = None;
        let mut frame = Frame::new();
        if let Some(open) = &mut self.open {
            let panel = &mut self.panel;
            let Open {
                keys,
                typed,
                opening,
                published,
            } = open;
            let (tag, _) = published
                .get_or_insert_with(|| (status.drawn_tag.wrapping_add(1).max(1), Instant::now()));
            frame.tag = *tag;
            if opening.is_none()
                && let Some((input, is_new)) = sample
            {
                let now = self.started.elapsed().as_millis() as u64;
                let before = typed.replace(status.typed.count);
                let text = status.typed.since(before.unwrap_or(status.typed.count));
                let mut outcomes: Vec<_> = (keys.look(&input, now, panel.is_typing()).into_iter())
                    .map(|(press, times)| panel.press_again(press, times))
                    .collect();
                outcomes.push(panel.enter(&text));
                if is_new && input.foreground() {
                    point(panel, &input);
                    panel.turn(input.wheel[0]);
                }
                if let Some(is_down) = keys.mouse(&input) {
                    outcomes.push(panel.mouse(is_down));
                }
                // The search is told at once: something else may come with it.
                for outcome in &outcomes {
                    if let Outcome::Searched(name, text) = outcome {
                        let _ = (self.events).send(Event::Searched(name, text.clone()));
                    }
                }
                event = outcomes.into_iter().find_map(|outcome| match outcome {
                    Outcome::Stay | Outcome::Searched(..) => None,
                    Outcome::Chose(action) => Some(Event::Chose(action)),
                    Outcome::Close => Some(Event::Closed),
                });
            }
        }
        let seconds = self.looked.elapsed().as_secs_f32();
        self.looked = Instant::now();
        self.shown = match &self.open {
            Some(open) if open.opening.is_some() => self.shown.max(BEFORE),
            open => self.panel.go(self.shown, open.is_some(), seconds),
        };
        self.panel.tick(self.started.elapsed().as_secs_f32());
        self.panel.draw(&mut frame, colors, self.shown);
        let bytes = frame.encode();
        let is_due = (self.drawn.as_ref())
            .is_none_or(|(last, at)| *last != bytes || at.elapsed() >= KEEPALIVE);
        if is_due && overlay.show(Layer::Panel, (!frame.is_empty()).then_some(frame)) {
            self.drawn = Some((bytes, Instant::now()));
        }
        event
    }
}

/// Where the desktop's pointer is, or how far the mouse went without one.
fn point<A: Clone>(panel: &mut Panel<A>, input: &InputState) {
    if input.flags & p::INPUT_POINTER != 0 {
        panel.point_at(input.cursor);
    } else {
        panel.point(input.mouse_delta.map(|by| by as f32));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_combination_is_a_key_and_what_is_held_with_it() {
        assert_eq!(key("RShift"), Some(0xa1 | p::WATCH_ALONE));
        assert_eq!(key("F2"), Some(0x71));
        let held = p::WATCH_CONTROL | p::WATCH_ALT;
        assert_eq!(key("Ctrl+Alt+P"), Some(0x50 | held));
        assert_eq!(key(""), None);
        assert_eq!(key("nonsense"), None);
    }

    #[test]
    fn a_panel_that_no_game_shows_says_why() {
        let shown = Shown {
            pages: Vec::new(),
            pieces: Vec::new(),
            arrangement: Default::default(),
            colors: (&veyveytool_theme::Theme::default().palette()).into(),
            motion: Motion::default(),
            key: None,
        };
        let (panel, _events) = GamePanel::<()>::start(Game::DarkSouls2, shown).unwrap();
        let answer = panel.open(None).blocking_recv().unwrap();
        assert!(!answer.unwrap_err().is_empty());
        let deadline = Instant::now() + Duration::from_secs(5);
        while panel.is_open() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!panel.is_open());
    }
}
