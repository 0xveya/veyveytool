//! Save commands for hotkeys: `veyveytool command run --game ds3 saves next`.
//!
//! They work on the library's files, so neither the window nor the game has to
//! be open; bawa notices the change by itself. An open window does it instead,
//! as it can ask the game what an imported save is about, and shows it.
use crate::{hits, route};
use anyhow::{Context, Result};
use veyveytool_games::Game;
use veyveytool_hits::Tally;
use veyveytool_runs::{Run, Runs};
use veyveytool_saves::{
    Organizer, RunOrder,
    quick::{self, Quick},
};

pub const COMMAND: &str = "saves";
/// Argument forms accepted by [`COMMAND`], for `command list`.
pub const ARGUMENT: &str =
    "load|next|previous|random|split|next-split|previous-split|import|read-only";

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
        Quick::Here => {
            let run = active_run(&organizer)?;
            let tally = hits::load_tallies()?.remove(&run.key);
            Some(order_at(&run, &tally.unwrap_or_default()))
        }
        _ => None,
    };
    Ok(action.run(&mut organizer, order.as_ref())?.said)
}

pub fn load_runs() -> Result<Runs> {
    let mut runs: Runs = veyveytool_storage::global()?.load_list(&veyveytool_storage::RUNS)?;
    crate::ready::rename_old(&mut runs.entries);
    Ok(runs)
}

pub fn save_runs(runs: &Runs) -> Result<()> {
    veyveytool_storage::global()?.save_list(&veyveytool_storage::RUNS, runs)
}

pub fn order(run: &Run) -> RunOrder {
    RunOrder {
        run: run.key.clone(),
        splits: run.splits.iter().map(|split| split.key.clone()).collect(),
        at: None,
    }
}

/// With the split it's at.
pub fn order_at(run: &Run, tally: &Tally) -> RunOrder {
    RunOrder {
        at: Some(tally.position(run)),
        ..order(run)
    }
}

pub fn active_order(organizer: &Organizer) -> Result<RunOrder> {
    Ok(order(&active_run(organizer)?))
}

/// The run the active save is for.
fn active_run(organizer: &Organizer) -> Result<Run> {
    let view = organizer.view();
    let pair = (view.active_run()).context("the active save isn't for a split of a run")?;
    let runs = load_runs()?;
    let run = (runs.get(&pair.run)).with_context(|| format!("{} was deleted", pair.run_name))?;
    Ok(run.clone())
}

/// The split a save is most likely for: the first one about a boss that's
/// still alive.
pub fn next_split<'a>(run: &'a Run, alive: &[String]) -> Option<&'a veyveytool_runs::Split> {
    (run.splits.iter())
        .find(|split| (alive.iter()).any(|boss| veyveytool_runs::is_about(&split.name, boss)))
}

/// What the Saves tab does that bawa has no setting for.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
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
    pub const FILE: &str = "saves.toml";

    pub fn load() -> anyhow::Result<Self> {
        crate::config::load(Self::FILE)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        crate::config::save(Self::FILE, self)
    }
}
