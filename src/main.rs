// A GUI program on Windows: double-clicking the exe must not open a console.
// CLI subcommands reattach to the terminal they were started from instead.
#![cfg_attr(windows, windows_subsystem = "windows")]
pub use veyveytool_core::action;
mod app;
mod import_cli;
mod saves_cli;
#[cfg(feature = "inspector")]
mod tools;
mod update_cli;
pub use veyveytool_core::catalog;
pub use veyveytool_core::config;
pub use veyveytool_core::domain;
pub use veyveytool_core::hotkey;
pub use veyveytool_core::route;

use app::Tab;
use clap::{Args, Parser, Subcommand};
use domain::Section;
use route::GameArg;
use veyveytool_core::keybind;

#[derive(Parser)]
#[command(
    version,
    about = "Souls practice workspace",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    #[command(flatten)]
    open: Open,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Args, Default)]
struct Open {
    /// Select a workspace tab.
    #[arg(long, value_enum, conflicts_with = "feature")]
    tab: Option<Tab>,
    /// Select the game in the practice workspace.
    #[arg(long, value_enum)]
    game: Option<GameArg>,
    /// Jump directly to a practice feature.
    #[arg(long, value_enum)]
    feature: Option<Section>,
    /// Simulate an attached game so the full UI can be explored without one.
    #[arg(long)]
    mock: bool,
    /// Open "Bosses & AI" on this enemy (model id like c2240 or a name);
    /// `c2240@3000` also plays animation 3000.
    #[cfg(feature = "inspector")]
    #[arg(long)]
    enemy: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Open the desktop workspace.
    Open(Open),
    /// Discover and run practice actions headlessly for desktop hotkeys.
    #[command(name = "command")]
    GameActions {
        #[command(subcommand)]
        action: GameCommand,
    },
    /// Control a game from scripts and AI agents: every step prints one JSON
    /// object, e.g. `veyveytool agent warp ds1 "Asylum Demon"`.
    #[command(after_help = veyveytool_core::agent::HELP)]
    Agent {
        /// `batch [FILE|-] [--keep-going]`, `serve <game>`, or one step.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, required = true)]
        step: Vec<String>,
    },
    /// Global hotkeys without the window (Windows: a keyboard hook).
    Hotkeys {
        #[command(subcommand)]
        action: HotkeysCommand,
    },
    /// Configure shortcuts inside the desktop window.
    Keybind {
        #[command(subcommand)]
        action: keybind::Action,
    },
    /// Inspect, list and extract FromSoftware BDT archives (a cross-platform
    /// Rust port of nuxe), e.g. `veyveytool unpack extract <game-dir> /chr/c2240.anibnd.dcx -o out`.
    #[cfg(feature = "unpacker")]
    Unpack {
        #[command(subcommand)]
        action: veyveytool_unpacker::cli::Action,
    },
    /// Boss and enemy AI (decompiled), acts, attacks and animation events read
    /// straight from an installed game, e.g. `veyveytool inspect dsr c2240`.
    #[cfg(feature = "inspector")]
    Inspect(tools::Inspect),
    /// Organize game saves in the library bawa uses: list, load, import, and
    /// copy saves over from other organizers.
    Saves(saves_cli::Saves),
    /// Take over what other tools on this computer have: the saves of other
    /// organizers.
    Import(import_cli::Import),
    /// Check for updates, or build and install the newest commit (works with a
    /// private repository through your own git credentials).
    Update {
        #[command(subcommand)]
        action: update_cli::Action,
    },
    /// Print the licences of the software and data in this program.
    Licenses,
    /// Export, import or list strategy notes.
    #[cfg(feature = "inspector")]
    Notes {
        #[command(subcommand)]
        action: tools::NotesAction,
    },
}

#[derive(Subcommand)]
enum HotkeysCommand {
    /// Listen for the hotkeys from Settings until stopped, running each
    /// command in whichever target game is running.
    Listen,
}

#[derive(Subcommand)]
enum GameCommand {
    /// Run a resident DS1 action only while the game is foreground (Niri).
    Shortcut {
        #[arg(long, value_enum)]
        game: GameArg,
        #[arg(long)]
        pid: Option<u32>,
        name: String,
        #[arg(allow_negative_numbers = true)]
        argument: Option<String>,
    },
    /// List command names and argument forms for a game.
    List {
        #[arg(long, value_enum)]
        game: GameArg,
    },
    /// Apply one action to a running game, then exit.
    Run {
        /// One game, or a comma-separated list to run the command in
        /// whichever listed game is running (games without it are skipped).
        #[arg(long, value_enum, value_delimiter = ',', required = true)]
        game: Vec<GameArg>,
        /// Select a PID when more than one copy of the game is running.
        #[arg(long)]
        pid: Option<u32>,
        name: String,
        #[arg(allow_negative_numbers = true)]
        argument: Option<String>,
    },
}

/// `veyveytool agent ...`: one step, a batch, or a headless worker.
fn agent(step: Vec<String>) -> anyhow::Result<()> {
    use veyveytool_core::agent;
    let fail = |error: anyhow::Error| -> anyhow::Result<()> {
        println!(
            "{}",
            serde_json::json!({ "ok": false, "error": format!("{error:#}") })
        );
        std::process::exit(1)
    };
    match step.first().map(String::as_str) {
        Some("batch") => {
            let keep_going = step.iter().any(|a| a == "--keep-going");
            let source = step[1..].iter().find(|a| !a.starts_with("--"));
            let text = match source.map(String::as_str) {
                None | Some("-") => std::io::read_to_string(std::io::stdin())?,
                Some(path) => std::fs::read_to_string(path)?,
            };
            match agent::batch(&text, keep_going, std::io::stdout()) {
                Ok(true) => Ok(()),
                Ok(false) => std::process::exit(1),
                Err(error) => fail(error),
            }
        }
        Some("serve") => match step
            .get(1)
            .ok_or_else(|| anyhow::anyhow!("serve needs a game"))
            .and_then(|g| veyveytool_core::route::parse_game(g))
        {
            Ok(game) => agent::serve(game).or_else(fail),
            Err(error) => fail(error),
        },
        _ => {
            // Re-quote so the line parses exactly like a batch line.
            let line = step
                .iter()
                .map(|a| {
                    if a.is_empty()
                        || a.chars().any(char::is_whitespace)
                        || a.starts_with(['"', '\''])
                    {
                        format!("\"{a}\"")
                    } else {
                        a.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            let result = agent::parse(&line).and_then(|parsed| {
                let parsed = parsed.ok_or_else(|| anyhow::anyhow!("Empty step"))?;
                agent::Session::default().execute(&parsed)
            });
            match result {
                Ok(value) => {
                    println!("{}", serde_json::json!({ "ok": true, "result": value }));
                    Ok(())
                }
                Err(error) => fail(error),
            }
        }
    }
}

/// With the Windows GUI subsystem there is no console, so `--help`, errors
/// and command output would vanish. Attach to the parent terminal when there
/// is one (a double-click from Explorer has none, so nothing appears), while
/// preserving any redirected stdin/stdout/stderr pipes.
#[cfg(windows)]
fn attach_parent_console() {
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::Console::{
            ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE,
            STD_OUTPUT_HANDLE, SetStdHandle,
        },
    };
    let is_valid = |h: *mut core::ffi::c_void| !h.is_null() && h != INVALID_HANDLE_VALUE;
    let saved = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|kind| {
        // SAFETY: GetStdHandle has no preconditions and returns null or
        // INVALID_HANDLE_VALUE when there is no handle.
        (kind, unsafe { GetStdHandle(kind) })
    });
    if saved.iter().all(|&(_, h)| is_valid(h)) {
        return;
    }
    // SAFETY: AttachConsole has no preconditions; failure just means no console.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0 {
        for (kind, handle) in saved {
            if is_valid(handle) {
                // SAFETY: `handle` was just returned by `GetStdHandle` for `kind`
                // and was explicitly inherited (e.g. a redirected pipe or file).
                unsafe {
                    SetStdHandle(kind, handle);
                }
            }
        }
    }
}

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    attach_parent_console();
    let cli = Cli::parse();
    match cli.command {
        Some(Command::GameActions {
            action:
                GameCommand::Shortcut {
                    game,
                    pid,
                    name,
                    argument,
                },
        }) => hotkey::shortcut(game.into(), pid, &name, argument),
        Some(Command::Keybind { action }) => keybind::run(action),
        Some(Command::Hotkeys {
            action: HotkeysCommand::Listen,
        }) => veyveytool_core::desktop_hotkeys::listen_blocking(),
        Some(Command::Agent { step }) => agent(step),
        #[cfg(feature = "unpacker")]
        Some(Command::Unpack { action }) => {
            veyveytool_unpacker::cli::run(veyveytool_unpacker::cli::Command { action })
        }
        #[cfg(feature = "inspector")]
        Some(Command::Inspect(args)) => tools::inspect(args),
        #[cfg(feature = "inspector")]
        Some(Command::Notes { action }) => tools::notes(action),
        Some(Command::Saves(saves)) => saves_cli::run(saves),
        Some(Command::Import(args)) => import_cli::run(&args),
        Some(Command::Update { action }) => update_cli::run(action),
        Some(Command::Licenses) => Ok(veyveytool_notices::print()?),
        Some(Command::GameActions {
            action: GameCommand::List { game },
        }) => {
            hotkey::list(game.into());
            Ok(())
        }
        Some(Command::GameActions {
            action:
                GameCommand::Run {
                    game,
                    pid,
                    name,
                    argument,
                },
        }) => match game.as_slice() {
            [game] => hotkey::run((*game).into(), pid, &name, argument),
            games => hotkey::run_any(
                &games.iter().map(|g| (*g).into()).collect::<Vec<_>>(),
                pid,
                &name,
                argument,
            ),
        },
        command => {
            let open = match command {
                Some(Command::Open(open)) => open,
                _ => cli.open,
            };
            #[cfg(feature = "inspector")]
            let enemy = open.enemy.clone();
            #[cfg(not(feature = "inspector"))]
            let enemy: Option<String> = None;
            let feature = open
                .feature
                .or_else(|| enemy.is_some().then_some(Section::Inspector));
            let tab = open.tab.unwrap_or_else(|| {
                if open.game.is_some() || feature.is_some() {
                    Tab::Practice
                } else {
                    Tab::Home
                }
            });
            let game = open.game.map(Into::into);
            let selected_game = game.unwrap_or(veyveytool_core::game::Game::EldenRing);
            if let Some(feature) = feature {
                anyhow::ensure!(
                    feature.available(selected_game),
                    "{} is unavailable for {selected_game}",
                    feature.label()
                );
            }
            Ok(app::run(tab, game, feature, open.mock, enemy)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn every_command_takes_its_own_game() {
        Cli::command().debug_assert();
        for args in [
            "veyveytool saves --game dsr list",
            "veyveytool saves load a --game dsr",
            "veyveytool open --game dsr",
            "veyveytool --game dsr",
            "veyveytool command run --game dsr,ds3 saves next",
        ] {
            assert!(Cli::try_parse_from(args.split(' ')).is_ok(), "{args}");
        }
    }
}
