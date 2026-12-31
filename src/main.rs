// A GUI program on Windows: double-clicking the exe must not open a console.
// CLI subcommands reattach to the terminal they were started from instead.
#![cfg_attr(windows, windows_subsystem = "windows")]
pub use veyveytool_core::action;
mod app;
mod dev;
mod import;
mod import_cli;
#[cfg(feature = "launch")]
mod launch_cli;
mod note_files;
mod saves_cli;
#[cfg_attr(not(feature = "lua"), allow(dead_code))]
mod settings;
mod status_code;
#[cfg(all(feature = "unpacker", feature = "launch"))]
mod textures_cli;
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
    about = "A practice tool for Souls games",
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
    /// The page to open.
    #[arg(long, value_enum, conflicts_with = "feature")]
    tab: Option<Tab>,
    /// The game to practice.
    #[arg(long, value_enum)]
    game: Option<GameArg>,
    /// The practice page to open.
    #[arg(long, value_enum)]
    feature: Option<Section>,
    /// Try the app without a game.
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
    /// Read the code of what is on from a screenshot of a game.
    Decode { code: String },
    /// Open the app.
    Open(Open),
    /// Start, stop, restart, or list installed games.
    #[cfg(feature = "launch")]
    Launch(launch_cli::Launch),
    /// Run a practice command, for example from a desktop hotkey.
    #[command(name = "command")]
    GameActions {
        #[command(subcommand)]
        action: GameCommand,
    },
    /// Control a game from a script, with JSON output.
    #[command(after_help = veyveytool_core::agent::HELP)]
    Agent {
        /// `batch [FILE|-] [--keep-going]`, `serve <game>`, or one step.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, required = true)]
        step: Vec<String>,
    },
    /// Use the global hotkeys without opening the app.
    Hotkeys {
        #[command(subcommand)]
        action: HotkeysCommand,
    },
    /// Change the shortcuts inside the app.
    Keybind {
        #[command(subcommand)]
        action: keybind::Action,
    },
    /// List and unpack a game's archives.
    #[cfg(feature = "unpacker")]
    Unpack {
        #[command(subcommand)]
        action: veyveytool_unpacker::cli::Action,
    },
    /// Replace textures in a separate mod folder.
    #[cfg(all(feature = "unpacker", feature = "launch"))]
    Textures(textures_cli::Textures),
    /// Show the AI, attacks and animations of an enemy.
    #[cfg(feature = "inspector")]
    Inspect(tools::Inspect),
    /// Organize save files, in the same library as bawa.
    Saves(saves_cli::Saves),
    /// Import from other tools on this computer.
    Import(import_cli::Import),
    /// Check for updates and install them.
    Update {
        #[command(subcommand)]
        action: update_cli::Action,
    },
    /// Settings in Lua, from `init.lua` in the configuration folder.
    #[cfg(feature = "lua")]
    Config {
        #[command(subcommand)]
        action: ConfigCommand,
    },
    /// Run anything with a copy of your settings and data, to try changes on.
    Dev(dev::Dev),
    /// Print the licenses of everything veyveytool uses.
    Licenses,
    /// List, export and import notes.
    #[cfg(feature = "inspector")]
    Notes {
        #[command(subcommand)]
        action: tools::NotesAction,
    },
}

#[cfg(feature = "lua")]
#[derive(Subcommand)]
enum ConfigCommand {
    /// Say what's wrong in the file, if anything.
    Check,
    /// Print the settings there are now as an init.lua.
    Export,
    /// Print what an editor with lua-language-server needs to know.
    Types,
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
    let session = || {
        let session = agent::Session::default();
        #[cfg(feature = "viewer3d")]
        let session = session.with_paths(app::paths);
        session
    };
    match step.first().map(String::as_str) {
        Some("overlay") if step.get(1).is_some_and(|s| s == "bundled") => {
            #[cfg(feature = "overlay")]
            let check = veyveytool_core::overlay::check_bundle();
            #[cfg(not(feature = "overlay"))]
            let check = Err(anyhow::anyhow!("Built without the overlay feature"));
            check.or_else(fail)?;
            println!(r#"{{"ok":true,"result":{{"embedded":true}}}}"#);
            Ok(())
        }
        Some("batch") => {
            let keep_going = step.iter().any(|a| a == "--keep-going");
            let source = step[1..].iter().find(|a| !a.starts_with("--"));
            let text = match source.map(String::as_str) {
                None | Some("-") => std::io::read_to_string(std::io::stdin())?,
                Some(path) => std::fs::read_to_string(path)?,
            };
            match agent::batch(session(), &text, keep_going, std::io::stdout()) {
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
            let result = agent::parse_words(&step).and_then(|step| session().execute(&step));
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
    let mut cli = Cli::parse();
    if let Some(Command::Dev(dev)) = cli.command {
        // SAFETY: nothing has started a thread yet.
        let command = unsafe { dev.enter()? };
        cli = Cli::parse_from(std::iter::once("veyveytool".to_owned()).chain(command));
        anyhow::ensure!(
            !matches!(cli.command, Some(Command::Dev(_))),
            "Already a dev run"
        );
    }
    #[cfg(feature = "lua")]
    config::read_layer_with(app::lua_layer);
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
        Some(Command::Decode { code }) => {
            let (game, entries) = status_code::read(&code).map_err(anyhow::Error::msg)?;
            println!("{game}");
            for (name, state) in entries {
                println!("{name}  {state}");
            }
            Ok(())
        }
        Some(Command::Agent { step }) => agent(step),
        #[cfg(all(feature = "unpacker", feature = "launch"))]
        Some(Command::Textures(args)) => textures_cli::run(args),
        #[cfg(feature = "unpacker")]
        Some(Command::Unpack { action }) => {
            veyveytool_unpacker::cli::run(veyveytool_unpacker::cli::Command { action })
        }
        #[cfg(feature = "inspector")]
        Some(Command::Inspect(args)) => tools::inspect(args),
        #[cfg(feature = "inspector")]
        Some(Command::Notes { action }) => tools::notes(action),
        Some(Command::Saves(saves)) => saves_cli::run(saves),
        #[cfg(feature = "launch")]
        Some(Command::Launch(args)) => launch_cli::run(args),
        Some(Command::Import(args)) => import_cli::run(&args),
        Some(Command::Update { action }) => update_cli::run(action),
        #[cfg(feature = "lua")]
        Some(Command::Config { action }) => match action {
            ConfigCommand::Check => app::check_lua(),
            ConfigCommand::Export => app::export_lua().map(|text| print!("{text}")),
            ConfigCommand::Types => {
                print!("{}", app::lua_types());
                Ok(())
            }
        },
        Some(Command::Dev(_)) => unreachable!("it was replaced with what it runs"),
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
            "veyveytool dev",
            "veyveytool dev --fresh open --mock",
            "veyveytool dev --mock --game dsr",
            #[cfg(feature = "launch")]
            "veyveytool launch er",
            #[cfg(feature = "launch")]
            "veyveytool launch --list",
            #[cfg(feature = "launch")]
            "veyveytool launch dsr --ignore-missing",
        ] {
            assert!(Cli::try_parse_from(args.split(' ')).is_ok(), "{args}");
        }
    }
}
