//! Serialized game operations on a dedicated thread, with read-only snapshots.
mod apply;
mod external;
#[cfg(feature = "launch")]
mod launch;

use crate::{catalog, connection, domain::Section, events, library, target, utility};
use anyhow::{Context, Result, ensure};
use tokio::sync::{mpsc, watch};
use veyveytool_games::eldenring::flask;
use veyveytool_games::{Game, attached, darksouls1, darksouls2};

#[derive(Clone, Default)]
pub struct Snapshot {
    pub camera: Option<std::sync::Arc<crate::camera::Snapshot>>,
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
    pub status: String,
    pub notification: Option<Notification>,
    pub values: Vec<(Section, Vec<Option<String>>)>,
    pub target: Option<target::Target>,
    /// The player's active special effects, where the game can list them.
    pub player_effects: Vec<target::Effect>,
    pub ds1_settings: crate::ds1_practice::Settings,
    /// Every game's startup spawn, as saved on disk.
    pub startup_spawn: crate::startup_spawn::Settings,
    /// Elden Ring loadouts and grace presets, as saved on disk.
    pub presets: library::presets::Shelves,
    pub spawn_progress: SpawnProgress,
    pub ds1_event: Option<(u32, bool)>,
    pub ds1_position: Option<darksouls1::travel::Position>,
    pub ds1_soul_level: Option<u32>,
    pub ds1_temporal_aa: Option<bool>,
    /// The body color veyveytool gave the character, `None` for its own.
    pub ds1_skin: Option<darksouls1::skin::Rgb>,
    pub logging: bool,
    pub duplicates: bool,
    /// Event flag history, oldest first (shared; rebuilt only on change).
    pub events: std::sync::Arc<Vec<events::EventRow>>,
    pub diagnostics: Vec<(&'static str, String)>,
    /// Whether boss fights are recorded, and how that goes.
    pub fights: crate::fights::Status,
    /// The latest command run through a global hotkey.
    pub hotkey: Option<HotkeyRun>,
    /// Where the player stands in native coordinates, when the game exposes it.
    pub player: Option<crate::maps::tracking::PlayerPosition>,
    /// Raw DS2 transform, kept for diagnostics of the position reader.
    pub ds2_transform: Option<[f32; 16]>,
    /// What the hit counter counts from.
    pub hits: std::sync::Arc<crate::hits::Feed>,
    /// What the loaded save changed last, which the player should see too.
    pub save_settings: Option<Notification>,
    /// Game launcher state, cached discovery and per-game launch settings.
    #[cfg(feature = "launch")]
    pub launch: crate::launch::Snapshot,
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
/// A command that a global hotkey ran.
#[derive(Clone, Debug)]
pub struct HotkeyRun {
    /// Tells two runs of the same command apart.
    pub sequence: u64,
    pub name: String,
    /// Why it failed. Only kept for recording fights, whose hotkeys say on the
    /// screen how it went.
    pub failed: Option<String>,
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
    Camera(crate::camera::Command),
    OpenCamera {
        preview: bool,
    },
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
    /// Read what a save made now is about. Nothing is answered if the player
    /// isn't loaded.
    Facts(tokio::sync::oneshot::Sender<crate::facts::Facts>),
    Event(events::Action),
    /// Count hits in the attached game, or stop it.
    CountHits(bool),
    /// A save of this game was loaded, which comes with these settings.
    SaveSettings(Game, Vec<crate::save_settings::Setting>),
    Utility(utility::Tool, usize),
    ErFlask(flask::Action),
    Covenant(u8),
    /// Make the enemy you target repeat an act, or pick by itself again.
    RepeatAct(Option<u32>),
    /// Put the boss you target into one of its [phases](crate::target::phases).
    ForcePhase(&'static str),
    Ds1Practice(crate::ds1_practice::Action),
    /// Change a game's startup spawn. A settings change: no attachment needed.
    StartupSpawn(Game, crate::startup_spawn::Change),
    /// Edit or run an Elden Ring loadout or grace preset.
    Preset(Game, library::presets::Command),
    CancelSpawn,
    /// Switch recording boss fights on or off, or how it is done.
    Fights(crate::fights::Action),
    SelectDestination {
        game: Game,
        library: library::Library,
        index: usize,
    },
    /// Start a game using its remembered launch options.
    #[cfg(feature = "launch")]
    LaunchGame {
        game: crate::launch::LaunchGame,
        ignore_missing: bool,
    },
    /// Stop a running game cleanly.
    #[cfg(feature = "launch")]
    StopGame(crate::launch::LaunchGame),
    /// Restart a game cleanly and re-attach.
    #[cfg(feature = "launch")]
    RestartGame {
        game: crate::launch::LaunchGame,
        ignore_missing: bool,
    },
    /// Save remembered per-game launch options immediately.
    #[cfg(feature = "launch")]
    UpdateLaunchConfig(crate::launch::LaunchGame, crate::launch::GameLaunchOptions),
    /// Re-scan Steam libraries, Proton versions, and installed wrappers.
    #[cfg(feature = "launch")]
    RefreshLaunchDiscovery,
    /// Dismiss pending pre-launch warnings without starting.
    #[cfg(feature = "launch")]
    DismissLaunchIssues,
    /// Manage saved mod sets, active selection, order, and isolated saves.
    #[cfg(feature = "launch")]
    Mods(crate::mods::ModRequest),
    External {
        command: crate::ipc::Command,
        /// `Ok` carries the command's JSON output (empty for plain actions).
        reply: std::sync::mpsc::SyncSender<Result<String, String>>,
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
        deadline: std::time::Instant,
    },
}

impl Request {
    /// Whether it's a write to the game or its settings, over in a moment.
    pub fn is_quick(&self) -> bool {
        match self {
            // Taking in a new mod may unpack an archive.
            #[cfg(feature = "launch")]
            Self::Mods(request) => !matches!(request, crate::mods::ModRequest::AddPath { .. }),
            Self::Control { .. }
            | Self::Increment { .. }
            | Self::Ds1Practice(_)
            | Self::Event(_)
            | Self::Covenant(_)
            | Self::RepeatAct(_) => true,
            _ => false,
        }
    }

    /// Visible acknowledgement shared by the real and simulated backends.
    pub fn acknowledgement(&self, game: Game) -> String {
        match self {
            Self::Camera(_) | Self::OpenCamera { .. } => String::new(),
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
            Self::WatchMap(_) | Self::Facts(_) | Self::CountHits(_) | Self::SaveSettings(..) => {
                String::new()
            }
            Self::Event(action) => format!("Event log: {action:?}"),
            Self::Utility(tool, _) => format!("Opened {}", tool.label()),
            Self::ErFlask(action) => match action {
                flask::Action::Upgrade => "Requested flask upgrade",
                flask::Action::AddCharge => "Requested another flask charge",
                flask::Action::Allot => "Opened Allot Flasks",
            }
            .into(),
            Self::Covenant(_) => "Covenant changed".into(),
            Self::RepeatAct(Some(act)) => format!("Repeats act {act}"),
            Self::ForcePhase(name) => format!("Forced {name}"),
            Self::RepeatAct(None) => "Picks by itself again".into(),
            Self::Ds1Practice(crate::ds1_practice::Action::Skin(_)) => "Skin color changed".into(),
            Self::Ds1Practice(crate::ds1_practice::Action::Shortcuts(_)) => String::new(),
            Self::Ds1Practice(action) => format!("Practice: {action:?}"),
            Self::StartupSpawn(..) => "Startup spawn updated".into(),
            Self::Preset(game, library::presets::Command::Run(kind, name)) => match kind {
                library::presets::Kind::Loadout => format!("Spawned {name}"),
                library::presets::Kind::Positions => format!("At {name}"),
                _ if *game == Game::DarkSouls2 => format!("Lit {name}"),
                library::presets::Kind::Graces => format!("Unlocked {name}"),
            },
            Self::Preset(_, library::presets::Command::SavePosition(name)) => {
                format!("Saved {name}")
            }
            Self::Preset(_, library::presets::Command::Edit(_)) => "Presets saved".into(),
            Self::CancelSpawn => "Cancelled spawning".into(),
            Self::Fights(action) => action.acknowledgement().into(),
            Self::SelectDestination {
                game,
                library,
                index,
            } => library::entries(*game, *library)
                .get(*index)
                .map_or_else(String::new, |entry| format!("Selected {}", entry.name)),
            #[cfg(feature = "launch")]
            Self::LaunchGame { game, .. } => format!("Starting {}", game.label()),
            #[cfg(feature = "launch")]
            Self::StopGame(game) => format!("Stopped {}", game.label()),
            #[cfg(feature = "launch")]
            Self::RestartGame { game, .. } => format!("Restarting {}", game.label()),
            #[cfg(feature = "launch")]
            Self::UpdateLaunchConfig(..)
            | Self::RefreshLaunchDiscovery
            | Self::DismissLaunchIssues
            | Self::Mods(_) => String::new(),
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
    own: crate::own::Inbox,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.ipc.take();
        self.sender.take();
        veyveytool_game::warp::set_stopping(true);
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

    /// The app's own commands from hotkeys, for a window that does them from
    /// now on.
    pub fn own_calls(&self) -> mpsc::UnboundedReceiver<crate::own::Call> {
        self.worker.own.open()
    }
}

fn load_or_default<T: Default>(load: fn() -> Result<T>, problems: &mut Vec<String>) -> T {
    load().unwrap_or_else(|error| {
        problems.push(format!("{error:#}"));
        T::default()
    })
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
    veyveytool_game::warp::set_stopping(false);
    // No settings file is worth not starting for.
    let mut problems = crate::config::set_aside_damaged();
    let layer = crate::config::layer();
    let ds1_settings = load_or_default(crate::ds1_practice::Settings::load, &mut problems);
    let startup_spawn = load_or_default(crate::startup_spawn::Settings::load, &mut problems);
    let presets = load_or_default(library::presets::Shelves::load, &mut problems);
    #[cfg(feature = "launch")]
    let launch_config = load_or_default(crate::launch::load, &mut problems);
    #[cfg(feature = "launch")]
    let mods_config = load_or_default(crate::mods::load, &mut problems);
    #[cfg(feature = "launch")]
    let launch_discovery = std::sync::Arc::new(crate::launch::DiscoveryCache::probe());
    #[cfg(feature = "launch")]
    let mods_look = crate::mods::look(&launch_discovery.steam, &mods_config);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (sender, mut commands) = mpsc::channel(32);
    let (updates, receiver) = watch::channel(Snapshot::default());
    let own = crate::own::Inbox::default();
    let ipc = crate::ipc::Server::start(sender.clone(), receiver.clone(), own.clone())?;
    let thread = std::thread::Builder::new()
        .name("veyveytool-game".into())
        .spawn(move || {
            let _guard = guard;
            runtime.block_on(async move {
                let mut state = State {
                    game,
                    damage: None,
                    fights: crate::fights::Control::new(),
                    camera: None,
                    camera_unsaved: None,
                    ds1_destination: None,
                    spawn_job: None,
                    flask: None,
                    map_watches: Vec::new(),
                    map_last_poll: None,
                    ds1: crate::ds1_practice::Runtime::new(ds1_settings),
                    snapshot: Snapshot::default(),
                    events: events::Events::new(game),
                    hits: crate::hits::Watch::default(),
                    keeper: Default::default(),
                    acts_error: None,
                    startup_spawn_modified: crate::startup_spawn::Settings::modified(),
                    presets_modified: library::presets::Shelves::modified(),
                    layer,
                    #[cfg(feature = "launch")]
                    launch_modified: crate::launch::modified(),
                    #[cfg(feature = "launch")]
                    mods_modified: crate::mods::modified(),
                    #[cfg(feature = "launch")]
                    mods_look: Some(mods_look),
                    #[cfg(feature = "launch")]
                    active_launch: None,
                };
                state.snapshot.game = Some(game);
                state.snapshot.ds1_settings = state.ds1.settings.clone();
                state.snapshot.startup_spawn = startup_spawn;
                state.snapshot.presets = presets;
                #[cfg(feature = "launch")]
                {
                    state.snapshot.launch.config = launch_config;
                    state.snapshot.launch.discovery = launch_discovery;
                    state.set_mods(mods_config);
                }
                if !problems.is_empty() {
                    state.snapshot.notify(problems.join("; "), true);
                }
                state.snapshot.search = Some(std::sync::Arc::new(crate::search::Index::new(game)));
                // Stored history shows before attaching.
                if let Some(events) = &state.events {
                    state.snapshot.events = events.history();
                }
                state.refresh_values();
                state.snapshot.fights = state.fights.status();
                updates.send_replace(state.snapshot.clone());
                let mut ticker = tokio::time::interval(std::time::Duration::from_millis(100));
                let mut spawn_ticker = tokio::time::interval(std::time::Duration::from_millis(10));
                spawn_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut ds1_ticker = tokio::time::interval(crate::ds1_practice::HEAL_INTERVAL);
                ds1_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut settings_ticker = tokio::time::interval(std::time::Duration::from_secs(1));
                settings_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut launch_ticker = tokio::time::interval(std::time::Duration::from_millis(50));
                launch_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    if commands.is_closed() { break; }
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
                            let watch = matches!(request, Request::WatchMap(_) | Request::Facts(_) | Request::CountHits(_) | Request::SaveSettings(..) | Request::Camera(_) | Request::OpenCamera { .. });
                            // Closing the app doesn't wait for a loading screen.
                            let done = tokio::select! {
                                done = state.serialized(request) => done,
                                () = closed(&commands) => break,
                            };
                            match done {
                                Ok(_) if agent || watch => {}
                                Ok(message) => state.snapshot.notify(message, false),
                                Err(_) if agent => {}
                                Err(error) => state.snapshot.notify(format!("{error:#}"), true),
                            }
                            state.snapshot.revision += 1;
                        }
                        _ = spawn_ticker.tick(), if state.spawn_job.is_some() => { state.spawn_one(); }
                        _ = ticker.tick(), if (state.snapshot.connection.is_some() || state.camera.is_some()) && state.game != Game::DarkSouls1 => {
                            if state.snapshot.connection.is_some() {
                                state.poll();
                                state.poll_save_settings().await;
                                if state.snapshot.connection.is_none()
                                    && let Err(error) = state.stop_camera().await
                                {
                                    state.snapshot.notify(format!("Camera: {error:#}"), true);
                                }
                            }
                        }
                        _ = ds1_ticker.tick(), if state.snapshot.connection.is_some() && state.game == Game::DarkSouls1 => {
                            state.poll();
                            state.poll_save_settings().await;
                        }
                        _ = launch_ticker.tick(), if state.launch_is_waiting() => {
                            if !state.poll_launch(&updates).await {
                                continue;
                            }
                            state.snapshot.revision += 1;
                        }
                        _ = settings_ticker.tick() => {
                            let mut changed = state.reload_changed_files();
                            changed |= state.forget_closed();
                            if !state.launch_is_waiting() {
                                changed |= state.poll_launch(&updates).await;
                            }
                            if state.snapshot.connection.is_none() && !state.launch_is_waiting() {
                                changed |= state.refresh_running_games();
                            }
                            // It was reported when it failed first.
                            let _ = state.save_camera();
                            // Nothing to tell, so nothing is drawn again.
                            if !changed && state.camera.is_none() {
                                continue;
                            }
                        }
                    }
                    if let Some(camera) = &state.camera
                        && let Err(error) = camera.publish(&mut state.snapshot).await
                    {
                        state.snapshot.notify(format!("Camera: {error:#}"), true);
                    }
                    state.snapshot.fights = state.fights.status();
                    updates.send_replace(state.snapshot.clone());
                }
                if let Err(error) = state.stop_camera().await {
                    eprintln!("Restore camera: {error:#}");
                }
                // These take their hook out while the game is still attached.
                state.fights.release();
                state.damage = None;
                if state.snapshot.connection.is_some() {
                    for problem in state.let_go() {
                        eprintln!("{problem}");
                    }
                    #[cfg(feature = "overlay")]
                    crate::practice_status::leave(game);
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
                own,
            }),
        },
        receiver,
    ))
}

/// Waits until no client is left.
async fn closed(commands: &mpsc::Receiver<Request>) {
    while !commands.is_closed() {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

struct State {
    /// Collects hits for an agent.
    damage: Option<crate::damage::Collector>,
    fights: crate::fights::Control,
    camera: Option<crate::camera::Worker>,
    /// What the last camera couldn't save.
    camera_unsaved: Option<crate::camera::Unsaved>,
    game: Game,
    snapshot: Snapshot,
    events: Option<events::Events>,
    hits: crate::hits::Watch,
    keeper: crate::save_settings::Keeper,
    /// The last target-acts error shown (it is polled, so shown once).
    acts_error: Option<String>,
    ds1: crate::ds1_practice::Runtime,
    ds1_destination: Option<(library::Library, usize)>,
    spawn_job: Option<SpawnJob>,
    flask: Option<flask::Pending>,
    map_watches: Vec<crate::maps::tracking::Watch>,
    map_last_poll: Option<std::time::Instant>,
    startup_spawn_modified: Option<std::time::SystemTime>,
    presets_modified: [Option<std::time::SystemTime>; 4],
    /// What was on top of the settings when they were read.
    layer: std::sync::Arc<crate::config::Layer>,
    #[cfg(feature = "launch")]
    launch_modified: Option<std::time::SystemTime>,
    #[cfg(feature = "launch")]
    mods_modified: Option<std::time::SystemTime>,
    /// A look at the mod folders that isn't done yet.
    #[cfg(feature = "launch")]
    mods_look: Option<std::sync::mpsc::Receiver<crate::mods::Found>>,
    #[cfg(feature = "launch")]
    active_launch: Option<crate::launch::Active>,
}
impl State {
    #[cfg(not(feature = "launch"))]
    fn launch_is_waiting(&self) -> bool {
        false
    }

    #[cfg(not(feature = "launch"))]
    async fn poll_launch(&mut self, _: &watch::Sender<Snapshot>) -> bool {
        false
    }

    #[cfg(not(feature = "launch"))]
    fn refresh_running_games(&mut self) -> bool {
        false
    }

    /// Processes that a scan found can't be attached to once they ended. Returns
    /// whether there were any.
    fn forget_closed(&mut self) -> bool {
        let before = self.snapshot.processes.len();
        (self.snapshot.processes).retain(|process| connection::is_running(process.pid));
        self.snapshot.processes.len() != before
    }

    /// Keeps the camera still through an entire operation, async warps
    /// included, so that they don't change the game against each other. Not
    /// for polling: it takes longer than a frame of the game, and the camera
    /// would stutter with every poll.
    async fn camera_guard(&self) -> Option<tokio::sync::OwnedMutexGuard<crate::camera::Session>> {
        Some(self.camera.as_ref()?.session.clone().lock_owned().await)
    }

    /// Stop the camera once the game has everything back. Until then it stays,
    /// so that stopping it can be tried again.
    async fn stop_camera(&mut self) -> Result<()> {
        if let Some(camera) = &self.camera {
            camera.release().await?;
        }
        if let Some(camera) = self.camera.take() {
            self.snapshot.camera = None;
            // Only now does nothing change any more.
            let (unsaved, ended) = camera.end().await;
            self.camera_unsaved = Some(unsaved);
            ended?;
        }
        self.save_camera()
    }

    /// Save what is left of the last camera. What can't be saved is kept.
    fn save_camera(&mut self) -> Result<()> {
        if let Some(unsaved) = &mut self.camera_unsaved {
            unsaved.save()?;
            self.camera_unsaved = None;
        }
        Ok(())
    }

    /// Start a camera, which reads what the last one saved.
    fn start_camera(&mut self, preview: bool) -> Result<()> {
        if self.camera.is_none() {
            self.save_camera()?;
            self.camera = Some(crate::camera::Worker::start(self.game, preview)?);
        }
        Ok(())
    }

    async fn serialized(&mut self, request: Request) -> Result<String> {
        if matches!(request, Request::Detach | Request::Game(_)) {
            if !matches!(request, Request::Detach) {
                ensure!(
                    self.snapshot.connection.is_none(),
                    "Detach before switching games"
                );
            }
            self.stop_camera().await?;
        }
        let camera_agent = matches!(
            &request,
            Request::External { command, .. } if command.name == "@camera"
        );
        if camera_agent && self.camera.is_none() {
            ensure!(
                self.snapshot.connection.is_some(),
                "Attach to the game first"
            );
            self.start_camera(false)?;
        }
        let mut guard = match request {
            Request::WatchMap(_) | Request::Facts(_) => None,
            _ => self.camera_guard().await,
        };
        match request {
            Request::External { command, reply, .. } if camera_agent => {
                let result = guard
                    .as_mut()
                    .context("Attach to the game first")
                    .and_then(|camera| camera.agent(command.value.as_deref().unwrap_or("state")))
                    .map(|value| value.to_string())
                    .map_err(|error| format!("{error:#}"));
                let _ = reply.send(result.clone());
                result.map_err(anyhow::Error::msg)
            }
            Request::Camera(command) => {
                guard
                    .as_mut()
                    .context("Attach to the game first")?
                    .apply(command)?;
                Ok(String::new())
            }
            Request::OpenCamera { preview } => {
                ensure!(
                    self.snapshot.connection.is_some() != preview,
                    "Attach to the game first"
                );
                self.start_camera(preview)?;
                Ok(String::new())
            }
            other => self.apply(other).await,
        }
    }

    /// Pick up startup spawn and preset changes made outside this worker (the
    /// CLI or another window) and what's set in Lua now, so nothing shows a stale state. Returns whether
    /// there were any.
    fn reload_changed_files(&mut self) -> bool {
        let mut changed = false;
        let modified = library::presets::Shelves::modified();
        if modified != self.presets_modified {
            changed = true;
            self.presets_modified = modified;
            match library::presets::Shelves::load() {
                Ok(presets) => self.snapshot.presets = presets,
                Err(error) => self.snapshot.notify(format!("{error:#}"), true),
            }
        }
        let layer = crate::config::layer();
        let before = std::mem::replace(&mut self.layer, layer);
        let layered = self.layer.changed(&before);
        if layered.iter().any(|part| part == "darksouls1-practice") {
            changed = true;
            if let Err(error) = self.ds1.read_layer(&before) {
                self.snapshot.notify(format!("{error:#}"), true);
            }
            self.snapshot.ds1_settings = self.ds1.settings.clone();
        }
        let modified = crate::startup_spawn::Settings::modified();
        if modified != self.startup_spawn_modified
            || layered.iter().any(|part| part == "startup-spawn")
        {
            changed = true;
            // Report a broken file once, not on every tick.
            self.startup_spawn_modified = modified;
            match crate::startup_spawn::Settings::load() {
                Ok(settings) => self.snapshot.startup_spawn = settings,
                Err(error) => self.snapshot.notify(format!("{error:#}"), true),
            }
        }
        #[cfg(feature = "launch")]
        {
            let modified = crate::launch::modified();
            if modified != self.launch_modified || layered.iter().any(|part| part == "launch") {
                changed = true;
                self.launch_modified = modified;
                match crate::launch::load() {
                    Ok(config) => {
                        self.snapshot.launch.config = config;
                        self.report_mods();
                    }
                    Err(error) => self.snapshot.notify(format!("{error:#}"), true),
                }
            }
            let mods_mod = crate::mods::modified();
            if mods_mod != self.mods_modified {
                changed = true;
                self.mods_modified = mods_mod;
                match crate::mods::load() {
                    Ok(config) => {
                        self.set_mods(config);
                        self.look_for_mods();
                    }
                    Err(error) => self.snapshot.notify(format!("{error:#}"), true),
                }
            }
            changed |= self.take_mods_look();
        }
        changed
    }

    fn cancel_spawn(&mut self) {
        self.spawn_job = None;
        self.snapshot.spawn_progress.running = false;
    }

    /// What acts on the character or the world needs both to be there.
    fn ensure_ready(&self) -> Result<()> {
        if self.game == Game::DarkSouls1 {
            darksouls1::state::snapshot()?.ensure_ready()
        } else {
            ensure!(self.player_loaded(), "Load a character first");
            Ok(())
        }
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

    fn player_loaded(&self) -> bool {
        (veyveytool_games::lifecycle(self.game).is_player_loaded)()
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

    /// The game-crate part of a poll: pointer caches, loaded state and every
    /// control's value. `@bench` times exactly this plus the target read.
    fn tick_game(&mut self) {
        let game = veyveytool_games::lifecycle(self.game);
        (game.update)();
        self.snapshot.player_loaded = (game.is_player_loaded)();
        self.refresh_values();
    }

    /// Game, player and target state for one tick.
    fn observe(&mut self) {
        self.tick_game();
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
        if self.snapshot.player_loaded && self.game == Game::DarkSouls3 {
            self.snapshot.player =
                veyveytool_games::darksouls3::player::position()
                    .ok()
                    .map(|(block, coords, _)| crate::maps::tracking::PlayerPosition {
                        coords,
                        map: block.to_be_bytes(),
                    });
        }
        if self.snapshot.player_loaded && self.game == Game::EldenRing {
            self.snapshot.player =
                veyveytool_games::eldenring::player::position()
                    .ok()
                    .map(|(block, coords)| crate::maps::tracking::PlayerPosition {
                        coords,
                        map: block.to_be_bytes(),
                    });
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
            self.snapshot.ds1_skin = self.ds1.skin.color(&self.ds1.settings.skin);
        }
        self.snapshot.player_effects = target::player_effects(self.game);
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
    }

    fn poll(&mut self) {
        attached::detach_if_invalid();
        if attached::game().ok() != Some(self.game) {
            self.flask = None;
            self.map_watches.clear();
            self.map_last_poll = None;
            self.snapshot.map = None;
            self.cancel_spawn();
            self.damage = None;
            self.fights.release();
            self.snapshot.connection = None;
            self.snapshot.ds1_ready = false;
            self.snapshot.pid = None;
            self.snapshot.target = None;
            self.snapshot.player_effects.clear();
            self.snapshot.values.clear();
            self.hits.reset();
            self.keeper.forget();
            if let Some(events) = &mut self.events {
                events.forget();
            }
            self.publish_hits();
            self.snapshot
                .notify("The game process closed.".into(), false);
            self.forget_closed();
            return;
        }
        // One page cache per tick: the pages the last tick read are fetched
        // together, so the whole observation costs one or two syscalls.
        veyveytool_games::frame::scope(|| self.observe());
        self.fights.poll(Some(self.game));
        if let Some(dialog) = self.flask.take() {
            match dialog.poll() {
                Ok(None) => self.flask = Some(dialog),
                Ok(Some(status)) => self.snapshot.notify(status.into(), false),
                Err(error) => self.snapshot.notify(format!("{error:#}"), true),
            }
        }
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
        self.poll_hits();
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
    }

    /// Turn on and off what the loaded save comes with.
    async fn poll_save_settings(&mut self) {
        use crate::save_settings::{Character, InGame};
        if self.snapshot.connection.is_none() {
            return;
        }
        let _guard = self.camera_guard().await;
        let is_ready = self.game != Game::DarkSouls1 || self.snapshot.ds1_ready;
        let character = match self.snapshot.player_loaded {
            false => Character::Away,
            true if is_ready => Character::Ready,
            true => Character::Arriving,
        };
        let now = std::time::Instant::now();
        let changes = (self.keeper).poll(self.game, character, now, &mut InGame(self.game));
        if !changes.is_empty() {
            let has_failed = !changes.failed.is_empty();
            let text = changes.describe(self.game);
            self.snapshot.save_settings = Some(Notification::new(text, has_failed));
            self.refresh_values();
        }
    }

    /// Put back what saves changed and take the hit counter out, while the
    /// game can still be reached. Tells what's still in it.
    fn let_go(&mut self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut switches = crate::save_settings::InGame(self.game);
        let is_playing = self.snapshot.player_loaded;
        let changes = self.keeper.let_go(is_playing, &mut switches);
        if !changes.failed.is_empty() {
            problems.push(changes.describe(self.game));
        }
        if let Err(error) = self.hits.let_go(self.game, self.events.as_mut()) {
            problems.push(format!("The hit counter is still in the game: {error:#}"));
        }
        self.publish_hits();
        problems
    }

    fn poll_hits(&mut self) {
        let is_loaded = self.snapshot.player_loaded;
        (self.hits).poll(self.game, is_loaded, self.events.as_mut());
        self.publish_hits();
    }

    fn publish_hits(&mut self) {
        if *self.snapshot.hits != self.hits.feed {
            self.snapshot.hits = std::sync::Arc::new(self.hits.feed.clone());
        }
    }

    fn facts(&self) -> Result<crate::facts::Facts> {
        self.ensure_ready()?;
        Ok(crate::facts::read(
            self.game,
            self.snapshot.player.as_ref(),
            self.snapshot.target.as_ref(),
        ))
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
