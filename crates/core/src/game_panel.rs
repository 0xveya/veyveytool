//! The panel over a game: a thread that draws it, reads the game's input for
//! it, and says what was chosen. What's on it comes from the window.
use crate::game_overlay::{self, BLOCK_ALL, KEEPALIVE, Layer, Shared, lock};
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
use veyveytool_overlay_host::overlay::Frame;
pub use veyveytool_panel::{Button, Page, Row};
use veyveytool_panel::{Keys, Outcome, Panel, draw};

/// How often the input is read while the panel is open.
const OPEN: Duration = Duration::from_millis(12);
/// How often the line in the corner is looked after.
const CLOSED: Duration = Duration::from_millis(100);
/// The game doesn't get what is still held when the panel closes, for this
/// long.
const LET_GO: Duration = Duration::from_millis(800);
/// How long the game may take to show a panel that was opened.
const DRAWN_WITHIN: Duration = Duration::from_secs(3);

/// The run's place, in the corner while the panel is closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub split: String,
    /// Hits in this split and in all of the run.
    pub here: u32,
    pub all: u32,
}

#[derive(Clone, Debug)]
pub struct Shown<A> {
    pub pages: Vec<Page<A>>,
    pub line: Option<Line>,
    pub status: Vec<String>,
    pub colors: draw::Colors,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event<A> {
    Chose(A),
    Closed,
    /// It can't be shown.
    Failed(String),
}

/// Hears once whether the game drew the panel, or why not.
type Opener = oneshot::Sender<Result<(), String>>;

struct State<A> {
    shown: Shown<A>,
    is_new: bool,
    is_open: bool,
    /// The page to open next.
    page: Option<String>,
    /// Whoever opened it and waits for the game to show it.
    opening: Option<Opener>,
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
                opening: None,
                is_over: false,
            }),
            wake: Condvar::new(),
        });
        let (events, receive) = unbounded_channel();
        let worker = Worker {
            overlay: game_overlay::shared(game),
            events,
            started: Instant::now(),
            open: None,
            letting_go: None,
            drawn: None,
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

    /// Opens it, at this page if there's one with that name. Answers once the
    /// game shows it, or can't.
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

struct Open<A> {
    panel: Panel<A>,
    keys: Keys,
    /// Waits until the game shows it. Until then the game keeps its input.
    opening: Option<Opener>,
    /// The tag its pictures carry, and since when.
    published: Option<(u32, Instant)>,
}

struct Worker<A> {
    overlay: Shared,
    events: UnboundedSender<Event<A>>,
    started: Instant,
    open: Option<Open<A>>,
    /// Since when it's closed, while the game doesn't get the input yet.
    letting_go: Option<Instant>,
    /// What was drawn last.
    drawn: Option<(Vec<u8>, Instant)>,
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
                && state.shown.line.is_none()
                && state.shown.status.is_empty();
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
            let line = state.shown.line.clone();
            let entries = state.shown.status.clone();
            let colors = state.shown.colors;
            // The window never waits for the game.
            drop(state);
            let event = self.tick(line.as_ref(), &entries, &colors);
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
            let wait = if self.open.is_some() || self.letting_go.is_some() {
                OPEN
            } else {
                CLOSED
            };
            let state = inner.lock();
            if !state.is_over {
                drop(inner.wake.wait_timeout(state, wait));
            }
        }
        lock(&self.overlay).release(Layer::Panel);
    }

    /// Opens, closes and fills the panel as the window wants it.
    fn follow(&mut self, state: &mut State<A>) {
        let is_new = std::mem::take(&mut state.is_new);
        if state.opening.is_some() {
            self.close();
        }
        match (&mut self.open, state.is_open) {
            (None, true) => {
                let mut overlay = lock(&self.overlay);
                overlay.retry();
                overlay.block(Layer::Panel, 0);
                self.letting_go = None;
                self.open = Some(Open {
                    panel: Panel::new(state.shown.pages.clone()),
                    keys: Keys::default(),
                    opening: state.opening.take(),
                    published: None,
                });
            }
            (Some(open), true) if is_new => open.panel.update(state.shown.pages.clone()),
            (Some(_), false) => self.close(),
            _ => {}
        }
        if let (Some(open), Some(page)) = (&mut self.open, state.page.take()) {
            open.panel.show(&page);
        }
    }

    fn close(&mut self) {
        if self.open.take().is_some() {
            self.letting_go = Some(Instant::now());
        }
    }

    fn tick(
        &mut self,
        line: Option<&Line>,
        entries: &[String],
        colors: &draw::Colors,
    ) -> Option<Event<A>> {
        let mut overlay = lock(&self.overlay);
        let Some(status) = overlay.render_status() else {
            let problem = overlay.problem().map(ToOwned::to_owned);
            if self.letting_go.take().is_some() {
                overlay.block(Layer::Panel, 0);
            }
            return problem.filter(|_| self.open.is_some()).map(Event::Failed);
        };
        let display = status.display;
        if let Some(open) = &mut self.open
            && let Some((tag, since)) = open.published
            && open.opening.is_some()
        {
            if status.drawn_tag == tag && status.drawn > 0 {
                overlay.block(Layer::Panel, BLOCK_ALL);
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
            let Open {
                panel,
                keys,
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
                let mut outcomes: Vec<_> = (keys.look(&input, now).into_iter())
                    .map(|press| panel.press(press))
                    .collect();
                if is_new && input.foreground() {
                    panel.point(input.mouse_delta.map(|by| by as f32), display);
                }
                if keys.clicked(&input) {
                    outcomes.push(panel.click(display));
                }
                event = outcomes.into_iter().find_map(|outcome| match outcome {
                    Outcome::Stay => None,
                    Outcome::Chose(action) => Some(Event::Chose(action)),
                    Outcome::Close => Some(Event::Closed),
                });
            }
            panel.draw(&mut frame, display, colors);
        } else if let Some(line) = line {
            draw::line(
                &mut frame,
                display,
                &line.split,
                line.here,
                line.all,
                colors,
            );
        }
        draw::status(&mut frame, display, entries, colors);
        let bytes = frame.encode();
        let is_due = (self.drawn.as_ref())
            .is_none_or(|(last, at)| *last != bytes || at.elapsed() >= KEEPALIVE);
        if is_due && overlay.show(Layer::Panel, (!frame.is_empty()).then_some(frame)) {
            self.drawn = Some((bytes, Instant::now()));
        }
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_that_no_game_shows_says_why() {
        let shown = Shown {
            pages: Vec::new(),
            line: None,
            status: Vec::new(),
            colors: (&veyveytool_theme::Theme::default().palette()).into(),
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
