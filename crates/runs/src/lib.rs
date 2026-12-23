#![doc = include_str!("../README.md")]
mod import;

pub use import::import;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Split {
    pub key: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub key: String,
    pub name: String,
    /// Id of the game it's a run of; empty for any game.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub game: String,
    #[serde(default)]
    pub splits: Vec<Split>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runs {
    #[serde(default)]
    pub entries: Vec<Run>,
}

fn key() -> String {
    format!("{:016x}", fastrand::u64(..))
}

impl Run {
    pub fn new(name: impl Into<String>, splits: impl IntoIterator<Item = String>) -> Self {
        Self {
            key: key(),
            name: name.into(),
            game: String::new(),
            splits: (splits.into_iter())
                .map(|name| Split { key: key(), name })
                .collect(),
        }
    }

    pub fn split(&self, key: &str) -> Option<&Split> {
        self.splits.iter().find(|split| split.key == key)
    }

    /// The splits as [`edit`](Self::edit) takes them.
    pub fn text(&self) -> String {
        let names: Vec<_> = self
            .splits
            .iter()
            .map(|split| split.name.as_str())
            .collect();
        names.join("\n")
    }

    /// Set the splits to the lines of `text`. A line that was a split before
    /// still is that split wherever it is now, and one that was changed in
    /// place is a split that was renamed.
    pub fn edit(&mut self, text: &str) {
        let names = lines(text);
        let mut old: Vec<_> = std::mem::take(&mut self.splits)
            .into_iter()
            .map(Some)
            .collect();
        let mut splits: Vec<_> = names
            .iter()
            .map(|name| {
                (old.iter_mut())
                    .find(|split| split.as_ref().is_some_and(|split| split.name == *name))
                    .and_then(Option::take)
            })
            .collect();
        // With as many lines as before, one that's new was changed in place.
        if old.len() == names.len() {
            for ((split, old), name) in splits.iter_mut().zip(old).zip(&names) {
                if split.is_none() {
                    *split = old.map(|old| Split {
                        name: name.clone(),
                        ..old
                    });
                }
            }
        }
        self.splits = (splits.into_iter().zip(names))
            .map(|(split, name)| split.unwrap_or_else(|| Split { key: key(), name }))
            .collect();
    }
}

impl Runs {
    pub fn get(&self, key: &str) -> Option<&Run> {
        self.entries.iter().find(|run| run.key == key)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Run> {
        self.entries.iter_mut().find(|run| run.key == key)
    }

    /// The runs of a game, and those of any game.
    pub fn of<'a>(&'a self, game: &'a str) -> impl Iterator<Item = &'a Run> {
        (self.entries.iter()).filter(move |run| run.game.is_empty() || run.game == game)
    }
}

/// One name per line, without list markers and empty lines.
fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| line.trim().trim_start_matches(['•', '*']).trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

/// Whether a split is about this boss, going by the words of both names:
/// `Bell Gargoyles` and `Gargoyles`, but not `Asylum Demon` and `Taurus Demon`.
pub fn is_about(split: &str, boss: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        text.to_lowercase()
            .replace(['\'', '’'], "")
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !matches!(*word, "" | "the" | "of" | "and"))
            .map(ToOwned::to_owned)
            .collect()
    };
    let (split, boss) = (words(split), words(boss));
    let within =
        |a: &[String], b: &[String]| !a.is_empty() && a.iter().all(|word| b.contains(word));
    within(&split, &boss) || within(&boss, &split)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(names: &[&str]) -> Run {
        Run::new("Any%", names.iter().map(|name| (*name).to_owned()))
    }

    fn keys(run: &Run) -> Vec<String> {
        run.splits.iter().map(|split| split.key.clone()).collect()
    }

    #[test]
    fn splits_keep_their_keys_when_edited() {
        let mut edited = run(&["Asylum", "Gargoyles", "Sif", "Gwyn"]);
        let before = keys(&edited);
        // Moved.
        edited.edit("Asylum\nSif\n\n  Gargoyles\nGwyn\n");
        let moved = keys(&edited);
        assert_eq!(moved, [0, 2, 1, 3].map(|index| before[index].clone()));
        // Renamed.
        edited.edit("Asylum\nGreat Grey Wolf Sif\nGargoyles\nGwyn");
        assert_eq!(keys(&edited), moved);
        assert_eq!(edited.splits[1].name, "Great Grey Wolf Sif");
        // One added and one removed.
        edited.edit("Asylum\nTaurus\nGreat Grey Wolf Sif\nGargoyles\nGwyn");
        assert_eq!(edited.splits.len(), 5);
        assert!(!moved.contains(&edited.splits[1].key));
        edited.edit("Asylum\nGargoyles");
        assert_eq!(keys(&edited), [0, 2].map(|index| moved[index].clone()));
        assert_eq!(edited.text(), "Asylum\nGargoyles");
    }

    #[test]
    fn two_splits_with_one_name_stay_two() {
        let mut edited = run(&["Parry", "Parry"]);
        let before = keys(&edited);
        edited.edit("Parry\nParry");
        assert_eq!(keys(&edited), before);
        assert_ne!(before[0], before[1]);
    }

    #[test]
    fn splits_are_about_bosses_by_whole_words() {
        for (split, boss) in [
            ("Gargoyles", "Bell Gargoyles"),
            ("Kill the Bell Gargoyles", "Bell Gargoyles"),
            ("Ornstein & Smough", "Ornstein and Smough"),
            ("Seath", "Seath the Scaleless"),
        ] {
            assert!(is_about(split, boss), "{split} / {boss}");
        }
        for (split, boss) in [
            ("Taurus Demon", "Asylum Demon"),
            ("Sen's Fortress", "Iron Golem"),
            ("", "Gwyn"),
            ("Gwyndolin", "Gwyn"),
        ] {
            assert!(!is_about(split, boss), "{split} / {boss}");
        }
    }

    #[test]
    fn runs_of_any_game_are_in_every_game() {
        let mut runs = Runs::default();
        runs.entries.push(run(&[]));
        runs.entries.push(Run {
            game: "dark-souls-3".into(),
            ..run(&[])
        });
        assert_eq!(runs.of("dark-souls-3").count(), 2);
        assert_eq!(runs.of("elden-ring").count(), 1);
    }
}
