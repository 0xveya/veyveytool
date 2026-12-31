//! Markdown interchange for the app's notes. Reading and planning never write user data.
mod files;
mod markdown;
mod merge;
pub mod preview;
use anyhow::{Context, Result, ensure};
pub use files::{clipboard, read, write};
pub use merge::{Choice, Library, Plan, State};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use veyveytool_core::{
    maps::{AnnotationTarget, GameEdition},
    route,
};
use veyveytool_notes::{Note, content_hash};
use veyveytool_runs::Run;

const MAX_NOTES: usize = 4096;
const MAX_SPLITS: usize = 2000;
const MAX_TEXT: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Record {
    Strategy {
        note: Box<Note>,
    },
    Workspace {
        id: u64,
        name: String,
        game: Option<String>,
        text: String,
    },
    Map {
        id: u64,
        name: String,
        game: GameEdition,
        target: AnnotationTarget,
        label: String,
        text: String,
    },
    Run {
        run: Run,
    },
}

pub fn game_id(game: &str) -> String {
    route::parse_game(game)
        .map(|g| route::game_id(g).into())
        .unwrap_or_else(|_| game.to_owned())
}

impl Record {
    pub fn title(&self) -> &str {
        match self {
            Self::Strategy { note } => &note.title,
            Self::Workspace { name, .. } => name,
            Self::Map { label, name, .. } => {
                if label.is_empty() {
                    name
                } else {
                    label
                }
            }
            Self::Run { run } => &run.name,
        }
    }

    pub fn game(&self) -> &str {
        match self {
            Self::Strategy { note } => &note.game,
            Self::Workspace { game, .. } => game.as_deref().unwrap_or_default(),
            Self::Map { game, .. } => route::game_id(game.backend()),
            Self::Run { run } => &run.game,
        }
    }

    fn key(&self) -> String {
        match self {
            Self::Strategy { note } => format!("note:{}", note.id),
            Self::Workspace { id, .. } => format!("workspace:{id}"),
            Self::Map { id, target, .. } => format!(
                "map:{id}:{}",
                serde_json::to_string(target).expect("map target")
            ),
            Self::Run { run } => format!("run:{}", run.key),
        }
    }

    fn body(&mut self) -> Option<&mut String> {
        match self {
            Self::Strategy { note } => Some(&mut note.body),
            Self::Workspace { text, .. } | Self::Map { text, .. } => Some(text),
            Self::Run { .. } => None,
        }
    }

    fn fingerprint(&self) -> Result<u64> {
        Ok(content_hash(&serde_json::to_vec(self)?))
    }

    /// A plain file has no database id. Reopening its relative name finds
    /// the same workspace, including when its text has changed.
    pub fn plain(path: &str, name: &str, game: Option<String>, text: String) -> Self {
        Self::Workspace {
            id: content_hash(path.as_bytes()) % ((1 << 47) - 1) + 1,
            name: name.into(),
            game,
            text,
        }
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.title().len() <= 4096 && self.game().len() <= 128,
            "Note name or game is too long"
        );
        match self {
            Self::Strategy { note } => {
                ensure!(
                    i64::try_from(note.id).is_ok()
                        && i64::try_from(note.updated).is_ok()
                        && note.strat.as_ref().is_none_or(|s| s.is_possible()),
                    "Invalid id or time in {}",
                    note.title
                );
                ensure!(note.media.len() <= 1024, "Too many attachments");
            }
            Self::Map { id, .. } | Self::Workspace { id, .. } => {
                ensure!(*id < i64::MAX as u64, "Invalid note id")
            }
            Self::Run { run } => {
                ensure!(
                    !run.key.is_empty() && run.key.len() <= 256 && run.splits.len() <= MAX_SPLITS,
                    "Invalid run key or too many splits"
                );
                let mut keys = std::collections::HashSet::new();
                for split in &run.splits {
                    ensure!(
                        !split.key.is_empty()
                            && keys.insert(&split.key)
                            && split.key.len() <= 256
                            && split.name.len() <= 4096
                            && split.links.len() <= 256,
                        "Invalid or duplicate split in {}",
                        run.name
                    );
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Document {
    pub records: Vec<Record>,
    pub warnings: Vec<String>,
    originals: BTreeMap<String, u64>,
    images: BTreeMap<String, Vec<u8>>,
    labels: veyveytool_labels::Book,
}

#[derive(Clone, Debug)]
pub enum Selection {
    All,
    Game(String),
    Boss(String, u32),
    Note(u64),
    Workspace(u64),
    Maps(Option<u64>),
    Run(String),
    Split(String, String),
    Template,
}

impl Selection {
    pub fn matches(&self, r: &Record) -> bool {
        match self {
            Self::All => true,
            Self::Game(g) => {
                game_id(g) == game_id(r.game())
                    || matches!(r,Record::Run{run} if run.splits.iter().any(|s|game_id(&s.game)==game_id(g)))
            }
            Self::Boss(game, chr) => {
                matches!(r,Record::Strategy{note} if game_id(game)==game_id(&note.game) && note.about_boss(*chr))
            }
            Self::Note(id) => matches!(r,Record::Strategy{note} if note.id==*id),
            Self::Workspace(key) => matches!(r,Record::Workspace{id,..} if id==key),
            Self::Maps(key) => matches!(r,Record::Map{id,..} if key.is_none_or(|k|k==*id)),
            Self::Run(key) | Self::Split(key, _) => {
                matches!(r,Record::Run{run} if run.key==*key||run.name==*key)
            }
            Self::Template => false,
        }
    }
}

impl Document {
    pub fn select(&mut self, selection: &Selection) -> Result<()> {
        self.records.retain(|r| selection.matches(r));
        if let Selection::Split(_, key) = selection {
            let Some(Record::Run { run }) = self.records.first_mut() else {
                anyhow::bail!("No such run")
            };
            let split = run.split(key).context("No such split")?.clone();
            run.splits = vec![split];
            run.key = format!("{}-{}", run.key, key);
        }
        if matches!(selection, Selection::Run(_)) {
            ensure!(
                self.records.len() <= 1,
                "Several runs share this name. Use the run key."
            )
        }
        ensure!(
            !self.records.is_empty() || matches!(selection, Selection::Template),
            "No matching notes"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
