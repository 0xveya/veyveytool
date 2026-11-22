mod app;
mod config;
mod keybind;
mod practice;
mod runs;
mod saves;
mod sidebar;

use app::Tab;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    version,
    about = "Souls practice workspace",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// Open directly to this tab.
    #[arg(long, value_enum, default_value = "home")]
    tab: Tab,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Configure keyboard shortcuts for opening tabs.
    Keybind {
        #[command(subcommand)]
        action: keybind::Action,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Some(Command::Keybind { action }) => keybind::run(action),
        None => Ok(app::run(cli.tab)?),
    }
}
