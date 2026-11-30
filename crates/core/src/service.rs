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
    pub covenant: Option<u8>,
    pub revision: u64,
    pub game: Option<Game>,
    pub connection: Option<String>,
    pub processes: Vec<connection::Process>,
    pub scanned: bool,
    pub status: String,
    pub values: Vec<(Section, Vec<Option<String>>)>,
    pub target: Option<target::Target>,
    pub logging: bool,
    pub duplicates: bool,
    pub events: Vec<(String, u32, bool)>,
    pub diagnostics: Vec<(&'static str, String)>,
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
    Event(events::Action),
    Utility(utility::Tool, usize),
    Covenant(u8),
}

/// A bounded command queue. Dropping all clients shuts down its worker.
#[derive(Clone)]
pub struct Client {
    worker: std::sync::Arc<Worker>,
}
struct Worker {
    sender: Option<mpsc::Sender<Request>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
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
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (sender, mut commands) = mpsc::channel(32);
    let (updates, receiver) = watch::channel(Snapshot::default());
    let thread = std::thread::Builder::new()
        .name("veyveytool-game".into())
        .spawn(move || {
            let _guard = guard;
            runtime.block_on(async move {
                let mut state = State {
                    game,
                    snapshot: Snapshot::default(),
                    events: events::Events::new(game),
                };
                state.snapshot.game = Some(game);
                state.snapshot.search = Some(std::sync::Arc::new(crate::search::Index::new(game)));
                state.refresh_values();
                updates.send_replace(state.snapshot.clone());
                let mut ticker = tokio::time::interval(std::time::Duration::from_millis(100));
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    if commands.is_closed() {
                        break;
                    }
                    tokio::select! {
                        request = commands.recv() => {
                            let Some(request) = request else { break; };
                            if commands.is_closed(){break;}
                            state.snapshot.status = match state.apply(request).await {
                                Ok(message) => message,
                                Err(error) => format!("{error:#}"),
                            };
                            state.snapshot.revision += 1;
                        }
                        _ = ticker.tick(), if state.snapshot.connection.is_some() => {
                            state.poll();
                        }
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
            }),
        },
        receiver,
    ))
}

struct State {
    game: Game,
    snapshot: Snapshot,
    events: Option<events::Events>,
}
impl State {
    async fn apply(&mut self, request: Request) -> Result<String> {
        match request {
            Request::Game(game) => {
                ensure!(
                    self.snapshot.connection.is_none(),
                    "Detach before switching games"
                );
                self.game = game;
                self.snapshot = Snapshot {
                    revision: self.snapshot.revision,
                    game: Some(game),
                    ..Snapshot::default()
                };
                self.events = events::Events::new(game);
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
                self.poll();
            }
            Request::Detach => {
                attached::detach();
                self.snapshot.connection = None;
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
                connection::execute(command, &input, clear)?;
                self.refresh_values();
            }
            Request::Increment {
                section,
                index,
                amount,
            } => {
                ensure!(self.snapshot.connection.is_some(), "Attach to a game first");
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
                library::execute(action).await?;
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
                utility::open(self.game, tool, index)?;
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
        Ok(String::new())
    }

    fn refresh_values(&mut self) {
        self.snapshot.values = Section::ALL
            .into_iter()
            .filter(|section| {
                section.available(self.game)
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
            self.snapshot.connection = None;
            self.snapshot.target = None;
            self.snapshot.values.clear();
            self.snapshot.status = "The game process closed.".into();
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
        self.snapshot.target = target::read(self.game);
        self.snapshot.covenant = if self.game == Game::DarkSouls2 {
            darksouls2::covenant::Covenant.get().ok().map(|c| c as u8)
        } else {
            None
        };
        if let Some(events) = &mut self.events {
            events.poll();
            self.snapshot.logging = events.enabled();
            self.snapshot.duplicates = events.logger().is_show_duplicates();
            self.snapshot.events = events
                .logger()
                .entries()
                .iter()
                .rev()
                .take(60)
                .map(|r| {
                    (
                        r.time_stamp.format("%H:%M:%S").to_string(),
                        r.event_id,
                        r.state,
                    )
                })
                .collect();
        }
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
}
