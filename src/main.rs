mod app;
mod config;
mod practice;
mod runs;
mod saves;
mod sidebar;

use app::Tab;
use clap::Parser;

#[derive(Parser)]
#[command(version, about = "Souls practice workspace")]
struct Cli {
    /// Open directly to this tab.
    #[arg(long, value_enum, default_value = "home")]
    tab: Tab,
}

fn main() -> anyhow::Result<()> {
    app::run(Cli::parse().tab)?;
    Ok(())
}
