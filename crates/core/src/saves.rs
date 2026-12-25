//! Save commands for hotkeys: `veyveytool command run --game ds3 saves next`.
//!
//! They work on the library's files, so neither the window nor the game has to
//! be open; bawa notices the change by itself. An open window does it instead,
//! as it can ask the game what an imported save is about, and shows it.
use crate::{ipc, route};
use anyhow::{Context, Result};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU8, Ordering},
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    time::Duration,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use veyveytool_games::Game;
use veyveytool_runs::{Run, Runs};
use veyveytool_saves::{
    Answer, Organizer, RunOrder,
    quick::{self, Quick},
};

pub const COMMAND: &str = "saves";
/// Argument forms accepted by [`COMMAND`], for `command list`.
pub const ARGUMENT: &str = "load|next|previous|random|next-split|previous-split|import|read-only";

/// The forms to offer when binding a hotkey: value and description.
pub fn hotkeys() -> impl Iterator<Item = (&'static str, &'static str)> {
    Quick::ALL.into_iter()
}

/// Target game resolved for a save hotkey across one or more allowed games.
#[derive(Clone, Debug, PartialEq)]
pub enum TargetGame {
    Known(Game),
    /// Use whichever game is currently open in the library.
    OpenLibrary,
    /// Multiple allowed games are running and none is confirmed foreground.
    Ambiguous,
    /// None of the hotkey's allowed games is running.
    NoneRunning,
}

/// Choose which game a save hotkey applies to, consistently for desktop and
/// in-app shortcuts. Prefers the foreground game when multiple matching games
/// are running, and refuses ambiguous loads rather than guessing.
pub fn resolve_target_game(
    targets: &[Game],
    running: &[Game],
    foreground: Option<Game>,
) -> TargetGame {
    let mut matching: Vec<Game> = Vec::new();
    for game in running {
        if targets.contains(game) && !matching.contains(game) {
            matching.push(*game);
        }
    }
    match matching.as_slice() {
        [only] => TargetGame::Known(*only),
        many if many.len() > 1 => match foreground.filter(|fg| many.contains(fg)) {
            Some(game) => TargetGame::Known(game),
            None => TargetGame::Ambiguous,
        },
        _ => match targets {
            [only] => TargetGame::Known(*only),
            _ if crate::custom::GAMES
                .iter()
                .all(|game| targets.contains(game)) =>
            {
                TargetGame::OpenLibrary
            }
            _ => TargetGame::NoneRunning,
        },
    }
}

/// Best-effort detection of which supported game currently owns foreground focus.
pub fn foreground_game() -> Option<Game> {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("NIRI_SOCKET").is_some()
            && let Some(app_id) =
                compositor_app_id("niri", &["msg", "--json", "focused-window"], "app_id")
        {
            return game_from_app_id(&app_id);
        }
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
            && let Some(class) = compositor_app_id("hyprctl", &["-j", "activewindow"], "class")
        {
            return game_from_app_id(&class);
        }
    }
    #[cfg(windows)]
    {
        foreground_game_windows()
    }
    #[cfg(not(windows))]
    None
}

#[cfg(windows)]
fn foreground_game_windows() -> Option<Game> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    // SAFETY: GetForegroundWindow takes no pointers and returns null when no
    // window is focused.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: hwnd is non-null and pid is a valid writable u32.
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == 0 {
        return None;
    }
    let lookup = |pid| {
        veyveytool_games::attached::game_processes()
            .iter()
            .find(|p| p.pid.as_u32() == pid && p.exists())
            .map(|p| p.game_version.game())
    };
    lookup(pid).or_else(|| {
        veyveytool_games::attached::refresh_processes();
        lookup(pid)
    })
}

#[cfg(target_os = "linux")]
fn compositor_app_id(program: &str, args: &[&str], field: &str) -> Option<String> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + Duration::from_millis(250);
    while child.try_wait().ok()?.is_none() {
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    json.get(field)?.as_str().map(ToOwned::to_owned)
}

#[cfg(target_os = "linux")]
fn game_from_app_id(app_id: &str) -> Option<Game> {
    match app_id {
        "steam_app_570940" => Some(Game::DarkSouls1),
        "steam_app_335300" => Some(Game::DarkSouls2),
        "steam_app_374320" => Some(Game::DarkSouls3),
        "steam_app_1245620" => Some(Game::EldenRing),
        _ => None,
    }
}

/// Run a hotkey's save command on `game`'s saves or else those of the game open
/// in the library, in the window if there is one, and make sure it's seen.
pub fn hotkey(game: Option<Game>, value: Option<&str>) -> Result<()> {
    let command = ipc::Command {
        game: game.map_or("", route::game_id).into(),
        pid: None,
        name: COMMAND.into(),
        value: value.map(ToOwned::to_owned),
    };
    let done = match ipc::forward_saves(command)? {
        Some(answer) => answer.map_err(anyhow::Error::msg)?,
        None => {
            let done = run(game, value);
            match &done {
                Ok(said) => notify(said, false),
                Err(error) => notify(&format!("{error:#}"), true),
            }
            done?
        }
    };
    println!("{done}");
    Ok(())
}

/// Tell the desktop, when there's no window that could show it.
pub fn notify(text: &str, is_error: bool) {
    #[cfg(target_os = "linux")]
    {
        let mut command = std::process::Command::new("notify-send");
        command
            .args(["--app-name=veyveytool", "--expire-time=2500"])
            // The next one takes its place.
            .arg("--hint=string:x-canonical-private-synchronous:veyveytool-saves")
            .arg("--hint=boolean:transient:true")
            .arg(if is_error {
                "--icon=dialog-error"
            } else {
                "--icon=veyveytool"
            })
            .args(["--", text])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        // Not every desktop has it, and it may wait for one that's hung.
        if let Ok(mut child) = command.spawn() {
            std::thread::spawn(move || child.wait());
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (text, is_error);
}

/// Another process asks the window for a save command.
pub struct Call {
    /// The game's id, or `None` for the one that's open.
    pub game: Option<String>,
    pub value: Option<String>,
    pub reply: SyncSender<Answer>,
    state: Arc<AtomicU8>,
}

const WAITING: u8 = 0;
const TAKEN: u8 = 1;
const GIVEN_UP: u8 = 2;

impl Call {
    /// Whether it should still be done: a window that took too long is no
    /// longer waited for, and the asking process has done it.
    pub fn take(&self) -> bool {
        self.settle(TAKEN)
    }

    fn settle(&self, to: u8) -> bool {
        (self.state)
            .compare_exchange(WAITING, to, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

/// Where the window gets its calls from.
#[derive(Clone, Default)]
pub struct Inbox(Arc<Mutex<Option<UnboundedSender<Call>>>>);

impl Inbox {
    pub fn open(&self) -> UnboundedReceiver<Call> {
        let (send, receive) = unbounded_channel();
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(send);
        receive
    }

    /// `None` if no window took it, so nothing was done.
    pub(crate) fn ask(&self, game: String, value: Option<String>) -> Option<Answer> {
        const TAKE: Duration = Duration::from_millis(700);
        const DONE: Duration = Duration::from_secs(30);
        let state = Arc::new(AtomicU8::new(WAITING));
        let (reply, answer) = sync_channel(1);
        let call = |reply| Call {
            game: Some(game.clone()).filter(|game| !game.is_empty()),
            value: value.clone(),
            reply,
            state: state.clone(),
        };
        let mine = call(sync_channel(1).0);
        let send = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        send.send(call(reply)).ok()?;
        let stopped = || Err("veyveytool closed before it was done".to_owned());
        match answer.recv_timeout(TAKE) {
            Ok(answer) => Some(answer),
            Err(_) if mine.settle(GIVEN_UP) => None,
            Err(RecvTimeoutError::Disconnected) => Some(stopped()),
            Err(RecvTimeoutError::Timeout) => {
                Some(answer.recv_timeout(DONE).unwrap_or_else(|error| {
                    if error == RecvTimeoutError::Timeout {
                        Err("the save library is busy".into())
                    } else {
                        stopped()
                    }
                }))
            }
        }
    }
}

/// Run one save command on `game`'s saves, or else on those of the game that's
/// open, and say what it did.
pub fn run(game: Option<Game>, value: Option<&str>) -> Result<String> {
    let action = Quick::parse(value.unwrap_or_default())?;
    let dir = veyveytool_saves::default_state_dir().context("no folder for app data")?;
    let mut organizer = quick::open(&dir)?;
    if let Some(game) = game {
        quick::choose_game(&mut organizer, route::game_id(game))?;
    }
    let order = match action {
        Quick::Split(_) => Some(active_order(&organizer)?),
        _ => None,
    };
    Ok(action.run(&mut organizer, order.as_ref())?.said)
}

pub fn load_runs() -> Result<Runs> {
    veyveytool_storage::global()?.load_list(&veyveytool_storage::RUNS)
}

pub fn save_runs(runs: &Runs) -> Result<()> {
    veyveytool_storage::global()?.save_list(&veyveytool_storage::RUNS, runs)
}

pub fn order(run: &Run) -> RunOrder {
    RunOrder {
        run: run.key.clone(),
        splits: run.splits.iter().map(|split| split.key.clone()).collect(),
    }
}

/// The run the active save is for.
pub fn active_order(organizer: &Organizer) -> Result<RunOrder> {
    let view = organizer.view();
    let pair = (view.active_run()).context("the active save isn't for a split of a run")?;
    let runs = load_runs()?;
    let run = (runs.get(&pair.run)).with_context(|| format!("{} was deleted", pair.run_name))?;
    Ok(order(run))
}

/// The split a save is most likely for: the first one about a boss that's
/// still alive.
pub fn next_split<'a>(run: &'a Run, alive: &[String]) -> Option<&'a veyveytool_runs::Split> {
    (run.splits.iter())
        .find(|split| (alive.iter()).any(|boss| veyveytool_runs::is_about(&split.name, boss)))
}

/// What the Saves tab does that bawa has no setting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Preferences {
    /// Ask the attached game what a save is about when it's imported.
    pub describe: bool,
    /// Add imported saves to the run that's open.
    pub add_to_run: bool,
    /// Show what a hotkey did over the game.
    pub on_screen: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            describe: true,
            add_to_run: true,
            on_screen: true,
        }
    }
}

impl Preferences {
    pub(crate) const FILE: &str = "saves.toml";

    pub fn load() -> anyhow::Result<Self> {
        crate::config::load(Self::FILE)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        crate::config::save(Self::FILE, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_target_game_without_guessing_ambiguous_loads() {
        assert_eq!(
            resolve_target_game(
                &[Game::DarkSouls1, Game::DarkSouls3],
                &[Game::DarkSouls3],
                None,
            ),
            TargetGame::Known(Game::DarkSouls3)
        );
        // Two matching games running with no foreground confirmation must refuse.
        assert_eq!(
            resolve_target_game(
                &[Game::DarkSouls1, Game::DarkSouls3],
                &[Game::DarkSouls1, Game::DarkSouls3],
                None,
            ),
            TargetGame::Ambiguous
        );
        // Foreground game breaks the tie.
        assert_eq!(
            resolve_target_game(
                &[Game::DarkSouls1, Game::DarkSouls3],
                &[Game::DarkSouls1, Game::DarkSouls3],
                Some(Game::DarkSouls3),
            ),
            TargetGame::Known(Game::DarkSouls3)
        );
        // Single target works even when not running.
        assert_eq!(
            resolve_target_game(&[Game::DarkSouls1], &[], None),
            TargetGame::Known(Game::DarkSouls1)
        );
        // All-games hotkey falls back to the open library game.
        assert_eq!(
            resolve_target_game(&crate::custom::GAMES, &[], None),
            TargetGame::OpenLibrary
        );
        // Subset of games with none running reports NoneRunning.
        assert_eq!(
            resolve_target_game(&[Game::DarkSouls1, Game::DarkSouls3], &[], None),
            TargetGame::NoneRunning
        );
    }

    #[test]
    fn a_call_is_done_once() {
        let inbox = Inbox::default();
        // Without a window there's nobody to ask.
        assert!(inbox.ask(String::new(), None).is_none());

        let mut calls = inbox.open();
        let window = std::thread::spawn(move || {
            let call = calls.blocking_recv().unwrap();
            assert_eq!(call.game.as_deref(), Some("dark-souls-3"));
            assert!(call.take());
            // Longer than it may take to notice the call.
            std::thread::sleep(Duration::from_millis(900));
            call.reply.send(Ok("Loaded a".into())).unwrap();
            calls
        });
        let asked = inbox.ask("dark-souls-3".into(), Some("load".into()));
        assert_eq!(asked, Some(Ok("Loaded a".into())));

        // A window that hangs finds the call later, and mustn't repeat it.
        let mut calls = window.join().unwrap();
        assert!(inbox.ask(String::new(), Some("load".into())).is_none());
        let late = calls.blocking_recv().unwrap();
        assert_eq!(late.game, None);
        assert!(!late.take());

        drop(calls);
        assert!(inbox.ask(String::new(), None).is_none());
    }
}
