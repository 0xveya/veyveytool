//! Recording boss fights, and what recorded fights say.
//!
//! [`Control`] belongs to the game service. While recording is switched on and
//! a game is attached, it keeps two threads: [`sampler`] reads the game once per
//! frame, and [`writer`] stores what that adds, so a slow disk never delays the
//! reading.
pub mod attacks;
pub mod behavior;
pub mod book;
pub mod cast;
pub mod choices;
pub mod course;
pub mod hotkey;
pub mod punishes;
pub mod report;
pub mod sample;
mod sampler;
pub mod scope;
pub mod strats;
pub mod summary;
pub mod weapons;
mod writer;

use anyhow::{Context, Result};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use veyveytool_fights::record::Mode;
use veyveytool_games::{
    Game,
    eldenring::{self, damage},
};
use veyveytool_storage::Fights;

/// How long closing the app waits for the end of a fight to be stored.
const LAST_WAIT: Duration = Duration::from_secs(5);

/// The category everyone starts with. It can be changed but never deleted.
pub const NORMAL: i64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// In the category that [`choose_category`] was last told.
    Record(bool),
    /// Also changes a fight that is being recorded.
    Mode(Mode),
    /// Tries again after a problem.
    Retry,
}

impl Action {
    /// What is shown once it is done.
    pub fn acknowledgement(self) -> &'static str {
        match self {
            Self::Record(true) | Self::Retry => "Recording boss fights",
            Self::Record(false) => "Stopped recording",
            Self::Mode(Mode::Attempt) => "Fights count as attempts",
            Self::Mode(Mode::Practice) => "Fights count as practice",
        }
    }
}

/// Whether fights are being recorded right now.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Off,
    /// Switched on, but no supported game is attached.
    NoGame,
    /// The next boss fight is recorded.
    Waiting,
    Recording {
        /// Unknown until the boss's health bar appears.
        boss: Option<String>,
        since: Instant,
    },
}

/// The last fight that was stored.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub id: i64,
    /// Counts the attempts at this boss.
    pub number: i64,
    pub mode: Mode,
    pub boss: String,
    pub boss_name: String,
    pub at: Instant,
}

/// What of recording can fail while the rest goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// All of it.
    Recording,
    /// Reading the fight from the game.
    Reading,
    /// Storing the fight itself.
    Fight,
    Hits,
    Positions,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub state: State,
    pub mode: Mode,
    /// How often someone chose the mode.
    pub mode_choices: u32,
    /// What fights are recorded in while it is on.
    pub category: i64,
    /// The ID of the fight that is being recorded, once it has one.
    pub current: Option<i64>,
    pub saved: Option<Saved>,
    /// The boss being fought while recording is off. Only for someone who has
    /// recorded before.
    pub missed: Option<String>,
    /// What keeps fights from being recorded completely, until that part works again.
    pub problems: BTreeMap<Part, String>,
    /// Goes up whenever stored fights change, so lists know to load again.
    pub changes: u64,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            state: State::Off,
            mode: Mode::Attempt,
            mode_choices: 0,
            category: NORMAL,
            current: None,
            saved: None,
            missed: None,
            problems: BTreeMap::new(),
            changes: 0,
        }
    }
}

impl Status {
    pub fn is_on(&self) -> bool {
        self.state != State::Off
    }

    /// The worst problem there is.
    pub fn problem(&self) -> Option<&String> {
        self.problems.values().next()
    }

    /// Takes the problems away until they come up again. The positions of a fight
    /// aren't stored again after they couldn't be, so that one stays as long as it goes
    /// on.
    fn forget_problems(&mut self) {
        let goes_on = self.current.is_some();
        self.problems
            .retain(|part, _| goes_on && *part == Part::Positions);
    }
}

/// The status, as the threads share it.
#[derive(Clone, Debug, Default)]
struct Shared(Arc<Mutex<Status>>);

impl Shared {
    fn get(&self) -> MutexGuard<'_, Status> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes how some part went: its problem is there until it works again.
    fn report(&self, part: Part, result: Result<()>) {
        let mut status = self.get();
        match result {
            Ok(()) => status.problems.remove(&part),
            Err(error) => status.problems.insert(part, format!("{error:#}")),
        };
    }
}

/// Whether fights can be recorded in the attached game.
fn supported() -> bool {
    eldenring::fight::supported()
}

/// Whoever is being fought, for someone who has recorded fights before.
fn unrecorded() -> Option<String> {
    if !supported() || !veyveytool_storage::any_fights() {
        return None;
    }
    eldenring::fight::boss_here().ok()?.map(|boss| boss.name)
}

const CATEGORY: &str = "category";

/// Remembers the category to record in once recording is switched on. The page does
/// this whenever it shows another one, so hotkeys record in that one too.
pub fn choose_category(fights: &Fights, category: i64) -> Result<()> {
    fights.save_setting(CATEGORY, &category.to_string())
}

/// The category to record in, which is the first one when the chosen one was deleted.
pub fn chosen_category(fights: &Fights) -> Result<i64> {
    let chosen = fights.setting(CATEGORY)?.and_then(|id| id.parse().ok());
    let categories = fights.categories()?;
    let known = categories
        .iter()
        .find(|category| Some(category.id) == chosen);
    Ok(known.map_or(NORMAL, |category| category.id))
}

/// Switches recording on and off for the game service.
#[derive(Default)]
pub struct Control {
    shared: Shared,
    worker: Option<Worker>,
    /// Those that still store the end of a fight.
    writers: Vec<JoinHandle<()>>,
    /// The mode was chosen since the start.
    chosen: Arc<AtomicBool>,
    /// It couldn't start on this attachment, so it isn't tried all the time.
    failed: Option<u64>,
}

impl Control {
    /// Starts with the mode that was used last. It arrives a moment later,
    /// because opening many recorded fights for the first time takes seconds.
    pub fn new() -> Self {
        let control = Self::default();
        if !veyveytool_storage::any_fights() {
            return control;
        }
        let (shared, chosen) = (control.shared.clone(), control.chosen.clone());
        let read = move || {
            let mode = veyveytool_storage::fights_if_any()
                .and_then(|fights| fights.map_or(Ok(None), |fights| fights.setting("mode")));
            let mut status = shared.get();
            if matches!(mode, Ok(Some(mode)) if mode == "practice")
                && !chosen.load(Ordering::Acquire)
            {
                status.mode = Mode::Practice;
            }
        };
        // Without it, recording starts with attempts.
        let _ = std::thread::Builder::new()
            .name("veyveytool-fight-mode".into())
            .spawn(read);
        control
    }

    pub fn status(&self) -> Status {
        self.shared.get().clone()
    }

    pub fn apply(&mut self, action: Action) -> Result<()> {
        match action {
            Action::Record(true) => {
                // Opens the database now, so a problem with it shows here.
                let fights = veyveytool_storage::fights().context("Open the recorded fights")?;
                let category = chosen_category(fights)?;
                let mut status = self.shared.get();
                status.category = category;
                if status.state == State::Off {
                    status.state = State::NoGame;
                }
                status.forget_problems();
                self.failed = None;
            }
            Action::Record(false) => {
                self.end_worker();
                let mut status = self.shared.get();
                status.state = State::Off;
                status.problems.clear();
            }
            Action::Mode(mode) => {
                let mut status = self.shared.get();
                status.mode = mode;
                status.mode_choices += 1;
                self.chosen.store(true, Ordering::Release);
                drop(status);
                let name = match mode {
                    Mode::Attempt => "attempt",
                    Mode::Practice => "practice",
                };
                veyveytool_storage::fights()?.save_setting("mode", name)?;
            }
            // What still runs tries again by itself, and a fight can be going on.
            Action::Retry => {
                self.failed = None;
                self.shared.get().forget_problems();
            }
        }
        Ok(())
    }

    /// Starts or ends the threads as the game comes and goes. Called by the
    /// service all the time.
    pub fn poll(&mut self, attached: Option<Game>) {
        let on = self.shared.get().is_on();
        if !on || attached != Some(Game::EldenRing) {
            self.release();
            if !on && attached == Some(Game::EldenRing) {
                self.shared.get().missed = unrecorded();
            }
            return;
        }
        let generation = veyveytool_games::attached::generation();
        if let Some(worker) = &self.worker {
            if !worker.is_over() {
                return;
            }
            self.end_worker();
            self.failed = Some(generation);
            let problem = anyhow::anyhow!("Recording ended unexpectedly");
            self.shared.report(Part::Recording, Err(problem));
        }
        if self.failed == Some(generation) {
            self.shared.get().state = State::NoGame;
            return;
        }
        let started = if supported() {
            Worker::start(self.shared.clone())
        } else {
            Err(anyhow::anyhow!(
                "Fights can only be recorded in Elden Ring 2.7.2"
            ))
        };
        let started = started.map(|worker| {
            self.shared.get().state = State::Waiting;
            self.worker = Some(worker);
        });
        if started.is_err() {
            self.failed = Some(generation);
        }
        self.shared.report(Part::Recording, started);
    }

    /// Doesn't wait until a fight is stored, which can take seconds when the disk
    /// is full or the database busy.
    fn end_worker(&mut self) {
        self.writers.retain(|writer| !writer.is_finished());
        if let Some(worker) = self.worker.take() {
            self.writers.push(worker.stop());
        }
    }

    /// Takes everything out of the game before it is let go. Recording stays
    /// switched on, and what was recorded is still stored.
    pub fn release(&mut self) {
        self.end_worker();
        let mut status = self.shared.get();
        status.missed = None;
        if status.is_on() {
            status.state = State::NoGame;
        }
    }
}

impl Drop for Control {
    /// Waits until everything is stored. When that doesn't work at all, the app still
    /// has to close.
    fn drop(&mut self) {
        self.end_worker();
        let since = Instant::now();
        while since.elapsed() < LAST_WAIT && self.writers.iter().any(|one| !one.is_finished()) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let writers = self.writers.drain(..);
        writers.filter(JoinHandle::is_finished).for_each(join);
    }
}

fn join(thread: JoinHandle<()>) {
    if thread.join().is_err() {
        eprintln!("Recording a fight ended unexpectedly");
    }
}

/// The two threads.
struct Worker {
    stop: Arc<AtomicBool>,
    sampler: JoinHandle<()>,
    writer: JoinHandle<()>,
}

impl Worker {
    fn start(shared: Shared) -> Result<Self> {
        let fights = veyveytool_storage::fights()?;
        let hits = damage::Reader::open()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel();
        let backlog = writer::Backlog::default();
        let writer = std::thread::Builder::new()
            .name("veyveytool-fight-writer".into())
            .spawn({
                let (shared, backlog) = (shared.clone(), backlog.clone());
                move || writer::Writer::new(fights, shared, backlog).run(&receiver)
            })?;
        let sampler = std::thread::Builder::new()
            .name("veyveytool-fight-sampler".into())
            .spawn({
                let stop = stop.clone();
                move || sampler::Sampler::default().run(hits, &stop, &sender, &shared, &backlog)
            })?;
        Ok(Self {
            stop,
            sampler,
            writer,
        })
    }

    fn is_over(&self) -> bool {
        self.sampler.is_finished() || self.writer.is_finished()
    }

    /// Stops reading the game and takes everything out of it. The thread that
    /// is returned still stores the fight that was going on, as far as it got.
    fn stop(self) -> JoinHandle<()> {
        self.stop.store(true, Ordering::Release);
        join(self.sampler);
        self.writer
    }
}
