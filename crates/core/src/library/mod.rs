//! Travel and item catalogs and actions, independent of presentation.
mod items;
pub mod presets;
mod travel;
pub use items::{Options, ds1_category_requests};
pub use travel::{checkpoint_label, ds1_warp_waits_for_load, status};
use veyveytool_games::Game;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Library {
    #[default]
    Checkpoints,
    Bosses,
    Items,
    Categories,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Warp,
    Revive,
    FirstEncounter,
    Unlock,
    UnlockAll,
    Rest,
    Spawn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub index: usize,
    pub label: String,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.label.fmt(f)
    }
}

impl Choice {
    fn list(labels: impl IntoIterator<Item = String>) -> Vec<Self> {
        labels
            .into_iter()
            .enumerate()
            .map(|(index, label)| Self { index, label })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Action {
    pub game: Game,
    pub library: Library,
    pub index: usize,
    pub operation: Operation,
    pub quantity: String,
    pub upgrade: String,
    pub modifier: Option<usize>,
    pub affinity: Option<usize>,
}

impl Action {
    pub fn acknowledgement(&self) -> String {
        let name = entries(self.game, self.library)
            .get(self.index)
            .map(|entry| entry.name.clone())
            .unwrap_or_default();
        match self.operation {
            Operation::Warp => format!("Warp requested: {name}"),
            Operation::Revive => format!("Revived: {name}"),
            Operation::FirstEncounter => format!("First encounter reset: {name}"),
            Operation::Unlock => format!(
                "{}: {name}",
                if self.game == Game::DarkSouls2 {
                    "Lit"
                } else {
                    "Unlocked"
                }
            ),
            Operation::UnlockAll => if self.game == Game::DarkSouls2 {
                "Lit all bonfires"
            } else {
                "Unlocked all graces"
            }
            .into(),
            Operation::Rest => format!("Rest requested: {name}"),
            Operation::Spawn => format!("Spawn requested: {name}"),
        }
    }
}

pub async fn execute(action: Action) -> anyhow::Result<()> {
    anyhow::ensure!(
        action.index < entry_count(action.game, action.library),
        "Choose a valid library entry"
    );
    let valid = match action.library {
        Library::Items | Library::Categories => action.operation == Operation::Spawn,
        _ => {
            action.operation == Operation::Warp
                || travel::actions(action.game, action.library)
                    .iter()
                    .any(|(_, op)| *op == action.operation)
        }
    };
    anyhow::ensure!(valid, "This action is unavailable for the selected library");
    match action.library {
        Library::Checkpoints | Library::Bosses => travel::execute(&action).await,
        Library::Items | Library::Categories => items::execute(&action),
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub detail: String,
    pub search: String,
}

impl Entry {
    fn new(name: impl Into<String>, detail: impl Into<String>) -> Self {
        let name = name.into();
        let detail = detail.into();
        let search = format!("{name} {detail}").to_lowercase();
        Self {
            name,
            detail,
            search,
        }
    }
}

pub fn entries(game: Game, library: Library) -> Vec<Entry> {
    match library {
        Library::Items | Library::Categories => items::entries(game, library),
        _ => travel::entries(game, library),
    }
}

pub use travel::actions as travel_actions;

/// Item options for a valid catalog index.
pub fn options(
    game: Game,
    library: Library,
    index: usize,
    modifier: Option<usize>,
) -> anyhow::Result<Options> {
    anyhow::ensure!(
        matches!(library, Library::Items | Library::Categories),
        "Choose the item library"
    );
    anyhow::ensure!(index < entry_count(game, library), "Choose a valid item");
    Ok(items::options(game, library, index, modifier))
}

pub fn entry_count(game: Game, library: Library) -> usize {
    match library {
        Library::Items | Library::Categories => items::count(game, library),
        _ => travel::entries(game, library).len(),
    }
}
