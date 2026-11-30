pub use veyveytool_core::action;
mod app;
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
}

#[derive(Subcommand)]
enum Command {
    /// Open the desktop workspace.
    Open(Open),
    /// Discover and run Gubtool actions headlessly for desktop hotkeys.
    #[command(name = "command")]
    GameActions {
        #[command(subcommand)]
        action: GameCommand,
    },
    /// Configure shortcuts inside the desktop window.
    Keybind {
        #[command(subcommand)]
        action: keybind::Action,
    },
    /// Open the upstream Gubtool terminal UI, including its diagnostic tools.
    Tui,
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
        #[arg(long, value_enum)]
        game: GameArg,
        /// Select a PID when more than one copy of the game is running.
        #[arg(long)]
        pid: Option<u32>,
        name: String,
        #[arg(allow_negative_numbers = true)]
        argument: Option<String>,
    },
}

fn main() -> anyhow::Result<()> {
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
        }) => hotkey::run(game.into(), pid, &name, argument),
        Some(Command::Tui) => {
            use std::io::IsTerminal;
            anyhow::ensure!(
                std::io::stdin().is_terminal() && std::io::stdout().is_terminal(),
                "Open 'veyveytool tui' in an interactive terminal"
            );
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            let _context = runtime.enter();
            veyveytool_core::terminal::run().map_err(|error| anyhow::anyhow!("{error}"))
        }
        command => {
            let open = match command {
                Some(Command::Open(open)) => open,
                _ => cli.open,
            };
            let tab = open.tab.unwrap_or_else(|| {
                if open.game.is_some() || open.feature.is_some() {
                    Tab::Practice
                } else {
                    Tab::Home
                }
            });
            let game = open.game.map(Into::into);
            let selected_game = game.unwrap_or(veyveytool_core::game::Game::EldenRing);
            if let Some(feature) = open.feature {
                anyhow::ensure!(
                    feature.available(selected_game),
                    "{} is unavailable for {selected_game}",
                    feature.label()
                );
            }
            Ok(app::run(tab, game, open.feature, open.mock)?)
        }
    }
}
