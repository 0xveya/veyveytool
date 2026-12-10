//! Serialized game operations on a dedicated thread, with read-only snapshots.
use crate::{catalog, connection, domain::Section, events, library, target, utility};
use anyhow::{Context, Result, ensure};
use gubtool_bindings::{
    Command, Game, attached, bloodborne, darksouls1, darksouls2, darksouls3, eldenring,
};
use tokio::sync::{mpsc, watch};

#[derive(Clone, Default)]
pub struct Snapshot {
    pub search: Option<std::sync::Arc<crate::search::Index>>,
    pub player_loaded: bool,
    pub map: Option<crate::maps::tracking::LiveSnapshot>,
    pub ds1_ready: bool,
    pub pid: Option<u32>,
    pub covenant: Option<u8>,
    pub revision: u64,
    pub game: Option<Game>,
    pub connection: Option<String>,
    pub processes: Vec<connection::Process>,
    pub scanned: bool,
    pub status: String,
    pub notification: Option<Notification>,
    pub values: Vec<(Section, Vec<Option<String>>)>,
    pub target: Option<target::Target>,
    pub ds1_settings: crate::ds1_practice::Settings,
    /// Every game's startup spawn, as saved on disk.
    pub startup_spawn: crate::startup_spawn::Settings,
    pub spawn_progress: SpawnProgress,
    pub ds1_event: Option<(u32, bool)>,
    pub ds1_position: Option<darksouls1::travel::Position>,
    pub ds1_soul_level: Option<u32>,
    pub ds1_temporal_aa: Option<bool>,
    pub logging: bool,
    pub duplicates: bool,
    /// Event flag history, oldest first (shared; rebuilt only on change).
    pub events: std::sync::Arc<Vec<events::EventRow>>,
    pub diagnostics: Vec<(&'static str, String)>,
    /// The latest command run through a global hotkey: (sequence, name).
    pub hotkey: Option<(u64, String)>,
    /// Where the player stands in native coordinates, when the game exposes it.
    pub player: Option<crate::maps::tracking::PlayerPosition>,
    /// Raw DS2 transform, kept for diagnostics of the position reader.
    pub ds2_transform: Option<[f32; 16]>,
}

/// A status event, ordered by when it happened rather than its source.
#[derive(Clone)]
pub struct Notification {
    pub message: String,
    pub error: bool,
    pub at: std::time::Instant,
}
impl Notification {
    pub fn new(message: String, error: bool) -> Self {
        Self {
            message,
            error,
            at: std::time::Instant::now(),
        }
    }
}
impl Snapshot {
    fn notify(&mut self, message: String, error: bool) {
        if message.is_empty() {
            return;
        }
        self.status = message.clone();
        self.notification = Some(Notification::new(message, error));
    }
}

#[derive(Clone, Default)]
pub struct SpawnProgress {
    pub done: usize,
    pub total: usize,
    pub running: bool,
}
struct SpawnJob {
    next: std::time::Instant,
    requests: std::collections::VecDeque<darksouls1::item::ItemSpawnRequest>,
}

pub enum Request {
    Game(Game),
    Scan,
    Attach(u32),
    Detach,
    Control {
        section: Section,
        index: usize,
        input: String,
        clear: bool,
    },
    Increment {
        section: Section,
        index: usize,
        amount: i32,
    },
    Library(library::Action),
    MapWarp(crate::maps::warp::WarpRequest),
    WatchMap(crate::maps::tracking::WatchRequest),
    Event(events::Action),
    Utility(utility::Tool, usize),
    Covenant(u8),
    Ds1Practice(crate::ds1_practice::Action),
    /// Change a game's startup spawn. A settings change: no attachment needed.
    StartupSpawn(Game, crate::startup_spawn::Change),
    CancelSpawn,
    SelectDestination {
        game: Game,
        library: library::Library,
        index: usize,
    },
    External {
        command: crate::ipc::Command,
        /// `Ok` carries the command's JSON output (empty for plain actions).
        reply: std::sync::mpsc::SyncSender<Result<String, String>>,
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
        deadline: std::time::Instant,
    },
}

impl Request {
    /// Visible acknowledgement shared by the real and simulated backends.
    pub fn acknowledgement(&self, game: Game) -> String {
        match self {
            Self::Game(game) => format!("Selected {game}"),
            Self::Scan => "Scan complete: select a process to attach".into(),
            Self::Attach(pid) => format!("Attached to {game} ({pid})"),
            Self::Detach => "Detached".into(),
            Self::Control { section, index, .. } | Self::Increment { section, index, .. } => {
                catalog::controls(game, *section).get(*index).map_or_else(
                    || "Control applied".into(),
                    |command| format!("Applied {command}"),
                )
            }
            Self::Library(action) => action.acknowledgement(),
            Self::MapWarp(_) => "Map warp requested".into(),
            Self::WatchMap(_) => String::new(),
            Self::Event(action) => format!("Event log: {action:?}"),
            Self::Utility(tool, _) => format!("Opened {}", tool.label()),
            Self::Covenant(_) => "Covenant changed".into(),
            Self::Ds1Practice(action) => format!("Practice: {action:?}"),
            Self::StartupSpawn(..) => "Startup spawn updated".into(),
            Self::CancelSpawn => "Cancelled spawning".into(),
            Self::SelectDestination {
                game,
                library,
                index,
            } => library::entries(*game, *library)
                .get(*index)
                .map_or_else(String::new, |entry| format!("Selected {}", entry.name)),
            Self::External { command, .. } => format!("Ran {}", command.name),
        }
    }
}

/// A bounded command queue. Dropping all clients shuts down its worker.
#[derive(Clone)]
pub struct Client {
    worker: std::sync::Arc<Worker>,
}
struct Worker {
    sender: Option<mpsc::Sender<Request>>,
    thread: Option<std::thread::JoinHandle<()>>,
    ipc: Option<crate::ipc::Server>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.ipc.take();
        self.sender.take();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("The game worker terminated unexpectedly");
        }
    }
}
impl Client {
    /// Queue an operation without waiting on the UI thread.
    pub fn send(&self, request: Request) -> Result<()> {
        self.worker
            .sender
            .as_ref()
            .context("The game worker has stopped")?
            .try_send(request)
            .context("The game worker is busy or has stopped")
    }
}

/// Start one service per process: upstream game attachment is process-global.
/// No window system or UI toolkit is required.
pub fn start(game: Game) -> Result<(Client, watch::Receiver<Snapshot>)> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ACTIVE: AtomicBool = AtomicBool::new(false);
    ensure!(
        !ACTIVE.swap(true, Ordering::AcqRel),
        "A game service is already running"
    );
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            ACTIVE.store(false, Ordering::Release);
        }
    }
    let guard = Guard;
    let ds1_settings = crate::ds1_practice::Settings::load()?;
    let startup_spawn = crate::startup_spawn::Settings::load()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (sender, mut commands) = mpsc::channel(32);
    let (updates, receiver) = watch::channel(Snapshot::default());
    let ipc = crate::ipc::Server::start(sender.clone(), receiver.clone())?;
    let thread = std::thread::Builder::new()
        .name("veyveytool-game".into())
        .spawn(move || {
            let _guard = guard;
            runtime.block_on(async move {
                let mut state = State {
                    game,
                    ds1_destination: None,
                    spawn_job: None,
                    map_watches: Vec::new(),
                    map_last_poll: None,
                    ds1: crate::ds1_practice::Runtime::new(ds1_settings),
                    snapshot: Snapshot::default(),
                    events: events::Events::new(game),
                    acts_error: None,
                    startup_spawn_modified: crate::startup_spawn::Settings::modified(),
                };
                state.snapshot.game = Some(game);
                state.snapshot.ds1_settings = state.ds1.settings.clone();
                state.snapshot.startup_spawn = startup_spawn;
                state.snapshot.search = Some(std::sync::Arc::new(crate::search::Index::new(game)));
                // Stored history shows before attaching.
                if let Some(events) = &state.events {
                    state.snapshot.events = events.history();
                }
                state.refresh_values();
                updates.send_replace(state.snapshot.clone());
                let mut ticker = tokio::time::interval(std::time::Duration::from_millis(100));
                let mut spawn_ticker = tokio::time::interval(std::time::Duration::from_millis(10));
                spawn_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut ds1_ticker = tokio::time::interval(crate::ds1_practice::HEAL_INTERVAL);
                ds1_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut settings_ticker = tokio::time::interval(std::time::Duration::from_secs(1));
                settings_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    if commands.is_closed() {
                        break;
                    }
                    tokio::select! {
                        request = commands.recv() => {
                            let Some(request) = request else { break; };
                            if commands.is_closed(){break;}
                            // Agent queries never touch the window's status line;
                            // background map subscriptions only report errors.
                            let agent = matches!(
                                &request,
                                Request::External { command, .. } if command.name.starts_with('@')
                            );
                            let watch = matches!(request, Request::WatchMap(_));
                            match state.apply(request).await {
                                Ok(_) if agent || watch => {}
                                Ok(message) => state.snapshot.notify(message, false),
                                Err(_) if agent => {}
                                Err(error) => state.snapshot.notify(format!("{error:#}"), true),
                            }
                            state.snapshot.revision += 1;
                        }
                        _ = spawn_ticker.tick(), if state.spawn_job.is_some() => { state.spawn_one(); }
                        _ = ticker.tick(), if state.snapshot.connection.is_some() && state.game != Game::DarkSouls1 => {
                            state.poll();
                        }
                        _ = ds1_ticker.tick(), if state.snapshot.connection.is_some() && state.game == Game::DarkSouls1 => { state.poll(); }
                        _ = settings_ticker.tick() => { state.reload_startup_spawn(); }
                    }
                    updates.send_replace(state.snapshot.clone());
                }
                if state.snapshot.connection.is_some() {
                    attached::detach();
                }
            });
        })
        .context("Start game worker")?;
    Ok((
        Client {
            worker: std::sync::Arc::new(Worker {
                sender: Some(sender),
                thread: Some(thread),
                ipc: Some(ipc),
            }),
        },
        receiver,
    ))
}

struct State {
    game: Game,
    snapshot: Snapshot,
    events: Option<events::Events>,
    /// The last target-acts error shown (it is polled, so shown once).
    acts_error: Option<String>,
    ds1: crate::ds1_practice::Runtime,
    ds1_destination: Option<(library::Library, usize)>,
    spawn_job: Option<SpawnJob>,
    map_watches: Vec<crate::maps::tracking::Watch>,
    map_last_poll: Option<std::time::Instant>,
    startup_spawn_modified: Option<std::time::SystemTime>,
}
impl State {
    async fn apply(&mut self, request: Request) -> Result<String> {
        let acknowledgement = request.acknowledgement(self.game);
        match request {
            Request::Game(game) => {
                ensure!(
                    self.snapshot.connection.is_none(),
                    "Detach before switching games"
                );
                self.map_watches.clear();
                self.map_last_poll = None;
                self.game = game;
                self.snapshot = Snapshot {
                    revision: self.snapshot.revision,
                    game: Some(game),
                    ..Snapshot::default()
                };
                self.snapshot.ds1_settings = self.ds1.settings.clone();
                self.snapshot.startup_spawn = crate::startup_spawn::Settings::load()?;
                self.events = events::Events::new(game);
                if let Some(events) = &self.events {
                    self.snapshot.events = events.history();
                }
                self.snapshot.search = Some(std::sync::Arc::new(crate::search::Index::new(game)));
                self.refresh_values();
            }
            Request::Scan => {
                ensure!(self.snapshot.connection.is_none(), "Detach before scanning");
                self.snapshot.processes = connection::scan();
                self.snapshot.scanned = true;
            }
            Request::Attach(pid) => {
                ensure!(
                    self.snapshot.connection.is_none(),
                    "Already attached to a game"
                );
                self.snapshot.connection = Some(
                    connection::connect(self.game, pid)
                        .await
                        .map_err(anyhow::Error::msg)?,
                );
                self.snapshot.pid = Some(pid);
                self.map_watches.clear();
                self.snapshot.map = None;
                self.map_last_poll = None;
                if self.game == Game::DarkSouls1 {
                    shared::command::ToggleCommand::set(
                        &darksouls1::target::SaveTargetHook,
                        self.ds1.settings.target_polling,
                    )?;
                }
                self.ds1.reset();
                self.poll();
            }
            Request::Detach => {
                self.map_watches.clear();
                self.map_last_poll = None;
                self.snapshot.map = None;
                self.cancel_spawn();
                attached::detach();
                self.ds1.reset();
                self.snapshot.connection = None;
                self.snapshot.ds1_ready = false;
                self.snapshot.pid = None;
                self.snapshot.target = None;
                self.snapshot.values.clear();
            }
            Request::Control {
                section,
                index,
                input,
                clear,
            } => {
                ensure!(
                    self.snapshot.connection.is_some() || section == Section::AttachOptions,
                    "Attach to a game first"
                );
                let command = catalog::controls(self.game, section)
                    .get(index)
                    .context("Choose a control")?;
                if self.game == Game::DarkSouls1 {
                    self.ds1.execute_control(command, &input, clear)?;
                } else {
                    connection::execute(command, &input, clear)?;
                }
                self.refresh_values();
            }
            Request::Increment {
                section,
                index,
                amount,
            } => {
                ensure!(self.snapshot.connection.is_some(), "Attach to a game first");
                self.ensure_ready()?;
                let Some(Command::Stat(command)) = catalog::controls(self.game, section).get(index)
                else {
                    anyhow::bail!("Choose a stat");
                };
                command.increment(amount)?;
                self.refresh_values();
            }
            Request::Library(action) => {
                ensure!(
                    self.snapshot.connection.is_some() && action.game == self.game,
                    "Attach to the selected game first"
                );
                self.ensure_ready()?;
                if action.game == Game::DarkSouls1 && action.library == library::Library::Categories
                {
                    ensure!(
                        !self.snapshot.spawn_progress.running,
                        "A category spawn is already running"
                    );
                    let requests = library::ds1_category_requests(action.index)?;
                    self.snapshot.spawn_progress = SpawnProgress {
                        done: 0,
                        total: requests.len(),
                        running: true,
                    };
                    self.spawn_job = Some(SpawnJob {
                        next: std::time::Instant::now(),
                        requests: requests.into(),
                    });
                } else {
                    if action.game == Game::DarkSouls1
                        && matches!(
                            action.library,
                            library::Library::Bosses | library::Library::Checkpoints
                        )
                    {
                        self.ds1
                            .begin_transition(!library::ds1_warp_waits_for_load(
                                action.library,
                                action.index,
                            )?)?;
                    }
                    if let Err(error) = library::execute(action).await {
                        self.ds1.transition_failed();
                        return Err(error);
                    }
                }
            }
            Request::MapWarp(request) => {
                ensure!(
                    self.snapshot.connection.is_some()
                        && self.game == request.game.backend()
                        && self.snapshot.pid == Some(request.expected_pid),
                    "Attach to the requested game process first"
                );
                self.map_warp(&request.target).await?;
            }
            Request::WatchMap(request) => {
                ensure!(
                    self.snapshot.connection.is_some()
                        && self.game == request.game.backend()
                        && self.snapshot.pid == Some(request.expected_pid),
                    "Attach to the requested game process before observing its map"
                );
                request.validate()?;
                self.map_watches = request.watches;
                self.map_last_poll = None;
                self.snapshot.map = None;
                self.poll();
            }
            Request::Event(action) => {
                ensure!(self.snapshot.connection.is_some(), "Attach to a game first");
                return self
                    .events
                    .as_mut()
                    .context("Event logging is unavailable for this game")?
                    .apply(action);
            }
            Request::Utility(tool, index) => {
                ensure!(self.snapshot.connection.is_some(), "Attach to a game first");
                self.ensure_ready()?;
                utility::open(self.game, tool, index)?;
            }
            Request::CancelSpawn => {
                self.cancel_spawn();
            }
            Request::StartupSpawn(game, change) => {
                return self.startup_spawn(game, change);
            }
            Request::Ds1Practice(action) => {
                ensure!(
                    self.game == Game::DarkSouls1,
                    "Select Dark Souls Remastered first"
                );
                self.practice(action).await?;
                self.snapshot.ds1_settings = self.ds1.settings.clone();
                self.snapshot.ds1_event = self.ds1.last_event;
                return Ok(self.ds1.notice.take().unwrap_or(acknowledgement));
            }
            Request::SelectDestination {
                game,
                library,
                index,
            } => {
                ensure!(
                    game == self.game
                        && matches!(
                            library,
                            library::Library::Bosses | library::Library::Checkpoints
                        ),
                    "Select travel for the current game"
                );
                ensure!(
                    index < library::entry_count(game, library),
                    "Choose a destination"
                );
                if game == Game::DarkSouls1 {
                    self.ds1_destination = Some((library, index));
                }
            }
            Request::External {
                command,
                reply,
                cancelled,
                deadline,
            } => {
                let name = command.name.clone();
                let result = self
                    .external(command, cancelled, deadline)
                    .await
                    .map_err(|error| format!("{error:#}"));
                let _ = reply.send(result.clone());
                result.map_err(anyhow::Error::msg)?;
                // Agent queries ("@state") are not hotkeys and do not flash.
                if !name.starts_with('@') {
                    let sequence = self.snapshot.hotkey.as_ref().map_or(0, |(s, _)| s + 1);
                    self.snapshot.hotkey = Some((sequence, name));
                }
            }
            Request::Covenant(value) => {
                ensure!(
                    self.snapshot.connection.is_some() && self.game == Game::DarkSouls2,
                    "Attach to Dark Souls II first"
                );
                darksouls2::covenant::Covenant.set(
                    darksouls2::covenant::CovenantKind::try_from(value)
                        .map_err(|()| anyhow::anyhow!("Choose a valid covenant"))?,
                )?;
            }
        }
        Ok(acknowledgement)
    }

    fn startup_spawn(
        &mut self,
        game: Game,
        change: crate::startup_spawn::Change,
    ) -> Result<String> {
        let settings = crate::startup_spawn::update(game, change)?;
        let message = crate::startup_spawn::describe(game, settings.get(game));
        self.snapshot.startup_spawn = settings;
        self.startup_spawn_modified = crate::startup_spawn::Settings::modified();
        Ok(message)
    }

    /// Pick up startup spawn changes made outside this worker (the CLI or
    /// another window), so the checkbox never shows a stale state.
    fn reload_startup_spawn(&mut self) {
        let modified = crate::startup_spawn::Settings::modified();
        if modified == self.startup_spawn_modified {
            return;
        }
        // Report a broken file once, not on every tick.
        self.startup_spawn_modified = modified;
        match crate::startup_spawn::Settings::load() {
            Ok(settings) => self.snapshot.startup_spawn = settings,
            Err(error) => self.snapshot.notify(format!("{error:#}"), true),
        }
    }

    fn cancel_spawn(&mut self) {
        self.spawn_job = None;
        self.snapshot.spawn_progress.running = false;
    }

    fn ensure_ready(&self) -> Result<()> {
        ensure!(
            self.game != Game::DarkSouls1 || darksouls1::state::snapshot()?.ready,
            "Wait for the game to finish loading"
        );
        Ok(())
    }

    fn spawn_one(&mut self) {
        if !darksouls1::state::snapshot().is_ok_and(|snapshot| snapshot.ready) {
            return;
        }
        if self
            .spawn_job
            .as_ref()
            .is_some_and(|job| std::time::Instant::now() < job.next)
        {
            return;
        }
        let next = self
            .spawn_job
            .as_mut()
            .and_then(|job| job.requests.pop_front());
        let Some(request) = next else {
            self.cancel_spawn();
            return;
        };
        match request.spawn() {
            Ok(()) => {
                self.snapshot.spawn_progress.done += 1;
                if let Some(job) = &mut self.spawn_job {
                    job.next = std::time::Instant::now() + std::time::Duration::from_millis(10);
                }
            }
            Err(error) => {
                self.cancel_spawn();
                self.snapshot
                    .notify(format!("Category spawn stopped: {error:#}"), true);
                return;
            }
        }
        if self
            .spawn_job
            .as_ref()
            .is_some_and(|job| job.requests.is_empty())
        {
            self.cancel_spawn();
        }
    }

    async fn practice(&mut self, action: crate::ds1_practice::Action) -> Result<()> {
        if matches!(action, crate::ds1_practice::Action::WarpSelected) {
            let (library, index) = self
                .ds1_destination
                .context("Choose a destination in Travel first")?;
            ensure!(
                self.snapshot.connection.is_some(),
                "Attach to the game first"
            );
            self.ds1
                .begin_transition(!library::ds1_warp_waits_for_load(library, index)?)?;
            let result = library::execute(library::Action {
                game: self.game,
                library,
                index,
                operation: library::Operation::Warp,
                quantity: String::new(),
                upgrade: String::new(),
                modifier: None,
                affinity: None,
            })
            .await;
            if result.is_err() {
                self.ds1.transition_failed();
            }
            result
        } else {
            if matches!(action, crate::ds1_practice::Action::RepeatAct(Some(_))) {
                self.ds1.ensure_target()?;
            }
            self.ds1.apply(action)
        }
    }

    fn player_loaded(&self) -> bool {
        match self.game {
            Game::DarkSouls1 => darksouls1::is_player_loaded(),
            Game::DarkSouls2 => darksouls2::is_player_loaded(),
            Game::DarkSouls3 => darksouls3::is_player_loaded(),
            Game::Bloodborne => bloodborne::is_player_loaded(),
            Game::EldenRing => eldenring::is_player_loaded(),
        }
    }

    async fn map_warp(&mut self, target: &crate::maps::warp::WarpTarget) -> Result<()> {
        self.ensure_ready()?;
        ensure!(
            self.player_loaded(),
            "Wait for the player to finish loading"
        );
        crate::maps::warp::validate(self.game.into(), target)?;
        self.snapshot.map = None;
        self.map_last_poll = None;
        if self.game == Game::DarkSouls1 {
            self.ds1
                .begin_transition(!crate::maps::warp::ds1_waits_for_load(target)?)?;
        }
        if let Err(error) = crate::maps::warp::execute(self.game.into(), target).await {
            self.ds1.transition_failed();
            return Err(error);
        }
        Ok(())
    }

    /// Agent commands: `@state`, `@progress`, `@warp <target>`, `@flag <id> [on|off]`
    /// and `@item <quantity> <name or id>`.
    async fn agent(&mut self, command: &crate::ipc::Command) -> Result<String> {
        let game: crate::maps::GameEdition = self.game.into();
        let value = match command.name.as_str() {
            "@state" => {
                let loaded = self.player_loaded();
                serde_json::json!({
                    "game": crate::route::game_id(self.game),
                    "pid": self.snapshot.pid,
                    "attached": self.snapshot.connection.is_some(),
                    "player_loaded": loaded,
                    "ready": self.ensure_ready().is_ok(),
                    "status": self.snapshot.status,
                    "position": self.snapshot.player,
                    "angle": self.snapshot.ds1_position.as_ref().map(|p| p.angle),
                    "ds2_transform": self.snapshot.ds2_transform,
                    "values": self.snapshot.values.iter().map(|(section, values)| {
                        let controls = catalog::controls(self.game, *section);
                        (section.label(), values.iter().zip(controls).filter_map(|(v, c)| {
                            v.as_ref().map(|v| (c.to_string(), v.clone()))
                        }).collect::<std::collections::BTreeMap<_, _>>())
                    }).collect::<std::collections::BTreeMap<_, _>>(),
                })
            }
            "@progress" => {
                self.ensure_ready()?;
                ensure!(
                    self.player_loaded(),
                    "Wait for the player to finish loading"
                );
                let pid = self.snapshot.pid.context("Attach first")?;
                let destinations: Vec<_> = crate::maps::warp::destinations(game)
                    .into_iter()
                    .filter(|d| d.automatic.is_some())
                    .collect();
                let watches: Vec<_> = destinations
                    .iter()
                    .map(|d| crate::maps::tracking::Watch {
                        place: crate::maps::PlaceRef {
                            pack_id: "catalog".into(),
                            place_id: d.id.clone(),
                        },
                        destination_id: d.id.clone(),
                    })
                    .collect();
                let live = crate::maps::tracking::observe(game, pid, &watches);
                serde_json::json!(
                    live.observations
                        .iter()
                        .zip(&destinations)
                        .map(|(o, d)| {
                            serde_json::json!({
                                "destination": d.id,
                                "name": d.name,
                                "kind": d.kind,
                                "state": o.state,
                            })
                        })
                        .collect::<Vec<_>>()
                )
            }
            "@warp" => {
                let query = command.value.as_deref().context("Supply a warp target")?;
                let target = crate::maps::warp::find(game, query)?;
                self.map_warp(&target).await?;
                serde_json::json!({ "warped": target })
            }
            "@flag" => {
                ensure!(
                    self.game == Game::DarkSouls1,
                    "Event flags are supported for DS1 only"
                );
                self.ensure_ready()?;
                let value = command.value.as_deref().context("Supply a flag id")?;
                let mut words = value.split_whitespace();
                let id: u32 = words.next().context("Supply a flag id")?.parse()?;
                if let Some(state) = words.next() {
                    darksouls1::event::set_event(id, state == "on")?;
                }
                serde_json::json!({ "flag": id, "set": darksouls1::event::get_event(id)? })
            }
            "@item" => {
                ensure!(
                    self.game == Game::DarkSouls1,
                    "Item spawning from the agent is supported for DS1 only"
                );
                self.ensure_ready()?;
                ensure!(
                    self.player_loaded(),
                    "Wait for the player to finish loading"
                );
                let value = command.value.as_deref().context("Supply an item")?;
                let (quantity, query) = value.split_once(' ').context("Supply an item")?;
                let quantity: u32 = quantity.parse()?;
                let items = darksouls1::resources::ITEMS;
                let item = query
                    .parse::<u32>()
                    .ok()
                    .and_then(|id| items.iter().find(|i| i.id == id))
                    .or_else(|| items.iter().find(|i| i.name.eq_ignore_ascii_case(query)))
                    .with_context(|| format!("No DS1 item named {query:?}"))?;
                item.spawn_request(quantity, 0, darksouls1::item::Infusion::Normal)?
                    .spawn()?;
                serde_json::json!({ "spawned": item.name, "id": item.id, "quantity": quantity })
            }
            other => anyhow::bail!("Unknown agent command {other}"),
        };
        Ok(value.to_string())
    }

    async fn external(
        &mut self,
        command: crate::ipc::Command,
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
        deadline: std::time::Instant,
    ) -> Result<String> {
        ensure!(
            !cancelled.load(std::sync::atomic::Ordering::Acquire)
                && std::time::Instant::now() <= deadline,
            "Resident command expired before execution; no mutation was performed"
        );
        ensure!(
            command.game == crate::route::game_id(self.game) && self.snapshot.connection.is_some(),
            "Resident is not attached to the requested game"
        );
        ensure!(
            command.pid.is_none_or(|pid| self.snapshot.pid == Some(pid)),
            "Resident PID changed before execution"
        );
        if command.name.starts_with('@') {
            return self.agent(&command).await;
        }
        if command.name == crate::startup_spawn::COMMAND {
            let change = crate::startup_spawn::Change::parse(command.value.as_deref())?;
            return self.startup_spawn(self.game, change);
        }
        ensure!(
            self.game != Game::DarkSouls1 || self.ds1.settings.global_hotkeys,
            "DS1 global command hotkeys are disabled in Utility"
        );
        if self.game == Game::DarkSouls1
            && let Some(action) =
                crate::hotkey::practice_action(&command.name, command.value.as_deref())?
        {
            self.practice(action).await?;
            return Ok(String::new());
        }
        let control = gubtool_bindings::commands(self.game)
            .get_command(&command.name)
            .context("Unknown command; use command list")?;
        let operation = crate::action::prepare(control, command.value.clone())?;
        if self.game == Game::DarkSouls1 {
            self.ds1
                .execute_prepared(control, command.value.as_deref(), operation)?;
        } else {
            operation()?;
        }
        self.refresh_values();
        Ok(String::new())
    }

    fn refresh_values(&mut self) {
        self.snapshot.values = Section::ALL
            .into_iter()
            .filter(|section| {
                section.available(self.game)
                    && (self.game != Game::DarkSouls1
                        || *section != Section::Target
                        || self.ds1.settings.target_polling)
                    && (self.snapshot.connection.is_some() || *section == Section::AttachOptions)
            })
            .map(|section| {
                (
                    section,
                    catalog::controls(self.game, section)
                        .iter()
                        .map(connection::read_value)
                        .collect(),
                )
            })
            .collect();
    }

    fn poll(&mut self) {
        attached::detach_if_invalid();
        if attached::game().ok() != Some(self.game) {
            self.map_watches.clear();
            self.map_last_poll = None;
            self.snapshot.map = None;
            self.cancel_spawn();
            self.snapshot.connection = None;
            self.snapshot.ds1_ready = false;
            self.snapshot.pid = None;
            self.snapshot.target = None;
            self.snapshot.values.clear();
            self.snapshot
                .notify("The game process closed.".into(), true);
            return;
        }
        match self.game {
            Game::DarkSouls1 => darksouls1::update(),
            Game::DarkSouls2 => darksouls2::update(),
            Game::DarkSouls3 => darksouls3::update(),
            Game::Bloodborne => bloodborne::update(),
            Game::EldenRing => eldenring::update(),
        }
        self.snapshot.player_loaded = match self.game {
            Game::DarkSouls1 => darksouls1::is_player_loaded(),
            Game::DarkSouls2 => darksouls2::is_player_loaded(),
            Game::DarkSouls3 => darksouls3::is_player_loaded(),
            Game::Bloodborne => bloodborne::is_player_loaded(),
            Game::EldenRing => eldenring::is_player_loaded(),
        };
        self.refresh_values();
        self.snapshot.player = None;
        self.snapshot.ds2_transform = None;
        if self.snapshot.player_loaded && self.game == Game::DarkSouls2 {
            // The first three floats of the player block are the position.
            if let (Ok(m), Ok(area)) = (
                darksouls2::player::position(),
                darksouls2::utility::get_area_id(),
            ) {
                self.snapshot.ds2_transform = Some(m);
                self.snapshot.player = Some(crate::maps::tracking::PlayerPosition {
                    coords: [m[0], m[1], m[2]],
                    map: area.to_be_bytes(),
                });
            }
        }
        if self.game == Game::DarkSouls1 {
            self.snapshot.ds1_ready =
                darksouls1::state::snapshot().is_ok_and(|snapshot| snapshot.ready);
            if let Err(error) = self.ds1.poll() {
                self.snapshot
                    .notify(format!("DS1 practice: {error:#}"), true);
            }
            self.snapshot.ds1_settings = self.ds1.settings.clone();
            self.snapshot.ds1_event = self.ds1.last_event;
            self.snapshot.ds1_position = darksouls1::travel::position().ok();
            if self.snapshot.player_loaded {
                self.snapshot.player = self.snapshot.ds1_position.as_ref().map(|p| {
                    crate::maps::tracking::PlayerPosition {
                        coords: p.coords,
                        map: p.block.to_be_bytes(),
                    }
                });
            }
            self.snapshot.ds1_soul_level = darksouls1::player::soul_level().ok();
            self.snapshot.ds1_temporal_aa = darksouls1::utility::has_temporal_anti_aliasing().ok();
        }
        self.snapshot.target = if self.game != Game::DarkSouls1 || self.ds1.settings.target_polling
        {
            target::read(self.game)
        } else {
            None
        };
        if self.game == Game::DarkSouls1
            && let Some(target) = &mut self.snapshot.target
        {
            match self.ds1.available_acts() {
                Ok(acts) => {
                    target.acts = acts;
                    self.acts_error = None;
                }
                // Polled every tick: say it once, not on every poll.
                Err(error) => {
                    let message = format!("Target acts: {error:#}");
                    if self.acts_error.as_deref() != Some(&message) {
                        self.acts_error = Some(message.clone());
                        self.snapshot.notify(message, true);
                    }
                }
            }
        }
        self.snapshot.covenant = if self.game == Game::DarkSouls2 {
            darksouls2::covenant::Covenant.get().ok().map(|c| c as u8)
        } else {
            None
        };
        if let Some(events) = &mut self.events {
            match events.poll() {
                Ok(Some(warning)) => self.snapshot.notify(warning, true),
                Ok(None) => {}
                Err(error) => self
                    .snapshot
                    .notify(format!("Event logging: {error:#}"), true),
            }
            self.snapshot.logging = events.enabled();
            self.snapshot.duplicates = events.logger().is_show_duplicates();
            let history = events.history();
            if !std::sync::Arc::ptr_eq(&history, &self.snapshot.events) {
                self.snapshot.events = history;
            }
        }
        self.poll_map();
        self.snapshot.diagnostics = vec![
            ("Process", attached::comm().unwrap_or_default().to_owned()),
            (
                "PID",
                attached::pid().map(|p| p.to_string()).unwrap_or_default(),
            ),
            (
                "Executable",
                attached::path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
            ("Module base", format!("{:#x}", attached::module_base())),
            (
                "Address size",
                if attached::is_32() {
                    "32-bit"
                } else {
                    "64-bit"
                }
                .into(),
            ),
            ("Uptime", format!("{:.1} s", attached::uptime())),
            (
                "Player loaded",
                if self.snapshot.player_loaded {
                    "Yes"
                } else {
                    "No"
                }
                .into(),
            ),
        ];
        if let Ok(Some(port)) = attached::port() {
            self.snapshot
                .diagnostics
                .push(("Worker port", port.to_string()));
        }
    }

    fn poll_map(&mut self) {
        if !self.snapshot.player_loaded
            || self.map_watches.is_empty()
            || (self.game == Game::DarkSouls1 && !self.snapshot.ds1_ready)
        {
            self.snapshot.map = None;
            self.map_last_poll = None;
            return;
        }
        if self
            .map_last_poll
            .is_some_and(|time| time.elapsed() < std::time::Duration::from_millis(500))
        {
            return;
        }
        let Some(pid) = self.snapshot.pid else {
            self.snapshot.map = None;
            return;
        };
        self.snapshot.map = Some(crate::maps::tracking::observe(
            self.game.into(),
            pid,
            &self.map_watches,
        ));
        self.map_last_poll = Some(std::time::Instant::now());
    }
}
