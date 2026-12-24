#![doc = include_str!("../README.md")]
mod import;
mod share;

pub use import::import;
use serde::{Deserialize, Serialize};
use veyveytool_links::Link;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Split {
    pub key: String,
    pub name: String,
    /// The heading it's under. Neighbours with the same one are together.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// The event flag the game sets when it's done. Two splits with the same
    /// one are for the first and the second time it's set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// Markdown, as it was typed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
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

impl Split {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            key: key(),
            name: name.into(),
            ..Self::default()
        }
    }

    /// The first link of a kind.
    pub fn link(&self, kind: &str) -> Option<&Link> {
        self.links.iter().find(|link| link.kind == kind)
    }
}

impl Run {
    pub fn new(name: impl Into<String>, splits: impl IntoIterator<Item = String>) -> Self {
        Self::with(name, splits.into_iter().map(Split::new).collect())
    }

    pub fn with(name: impl Into<String>, splits: Vec<Split>) -> Self {
        Self {
            key: key(),
            name: name.into(),
            game: String::new(),
            splits,
        }
    }

    pub fn split(&self, key: &str) -> Option<&Split> {
        self.splits.iter().find(|split| split.key == key)
    }

    pub fn split_mut(&mut self, key: &str) -> Option<&mut Split> {
        self.splits.iter_mut().find(|split| split.key == key)
    }

    pub fn position(&self, key: &str) -> Option<usize> {
        self.splits.iter().position(|split| split.key == key)
    }

    /// Whether the split at `index` is the first under its heading.
    pub fn starts_group(&self, index: usize) -> bool {
        let group = |index: usize| self.splits.get(index).map_or("", |split| &split.group);
        !group(index).is_empty()
            && index
                .checked_sub(1)
                .is_none_or(|before| group(before) != group(index))
    }

    /// The splits as [`edit`](Self::edit) takes them.
    pub fn text(&self) -> String {
        let mut text = Vec::new();
        let mut group = "";
        for split in &self.splits {
            if split.group != group {
                group = &split.group;
                text.push(format!("# {group}").trim_end().to_owned());
            }
            text.push(if is_heading(&split.name).is_some() {
                format!("\\{}", split.name)
            } else {
                split.name.clone()
            });
        }
        text.join("\n")
    }

    /// Set the splits to the lines of `text`. A line that was a split before
    /// still is that split wherever it is now, and one that was changed in
    /// place is a split that was renamed. `# Name` is a heading for the splits
    /// after it, until the next one or a `#` alone.
    pub fn edit(&mut self, text: &str) {
        let rows = rows(text);
        let mut old: Vec<_> = std::mem::take(&mut self.splits)
            .into_iter()
            .map(Some)
            .collect();
        let mut splits = vec![None; rows.len()];
        // Two may have the same name: the one under the same heading first.
        for same_group in [true, false] {
            for (split, row) in splits.iter_mut().zip(&rows) {
                if split.is_none() {
                    *split = (old.iter_mut())
                        .find(|old| {
                            old.as_ref().is_some_and(|old: &Split| {
                                old.name == row.name && (!same_group || old.group == row.group)
                            })
                        })
                        .and_then(Option::take);
                }
            }
        }
        // One that got a similar name wherever it is.
        for (split, row) in splits.iter_mut().zip(&rows) {
            if split.is_none() {
                *split = (old.iter_mut())
                    .find(|old| {
                        old.as_ref()
                            .is_some_and(|old| is_similar(&old.name, &row.name))
                    })
                    .and_then(Option::take);
            }
        }
        // With as many lines as before, one that's new was changed in place.
        if old.len() == rows.len() {
            for (split, old) in splits.iter_mut().zip(old) {
                if split.is_none() {
                    // What was known about the old one isn't true for this.
                    *split = old.map(|old| Split {
                        flag: None,
                        links: Vec::new(),
                        ..old
                    });
                }
            }
        }
        self.splits = (splits.into_iter().zip(rows))
            .map(|(split, row)| Split {
                name: row.name,
                group: row.group,
                ..split.unwrap_or_else(|| Split::new(""))
            })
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

struct Row {
    name: String,
    group: String,
}

/// The heading in a `# Heading` line, empty for a `#` alone.
fn is_heading(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('#')?;
    (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim())
}

/// One name per line, without list markers and empty lines.
fn rows(text: &str) -> Vec<Row> {
    let mut group = "";
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches(['•', '*']).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(heading) = is_heading(line) {
            group = heading;
            continue;
        }
        let escaped = line
            .strip_prefix('\\')
            .filter(|rest| is_heading(rest).is_some());
        rows.push(Row {
            name: escaped.unwrap_or(line).to_owned(),
            group: group.to_owned(),
        });
    }
    rows
}

/// Whether one name may be another way to write the other: they share a word,
/// or one starts like the other.
fn is_similar(a: &str, b: &str) -> bool {
    let start = |text: &str| -> String { text.to_lowercase().chars().take(4).collect() };
    let (a, b) = (words(a), words(b));
    (a.iter()).any(|word| word.chars().count() > 3 && b.contains(word))
        || a.first().zip(b.first()).is_some_and(|(a, b)| {
            let (a, b) = (start(a), start(b));
            a.chars().count() == 4 && a == b
        })
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace(['\'', '’'], "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !matches!(*word, "" | "the" | "of" | "and"))
        .map(ToOwned::to_owned)
        .collect()
}

/// Whether a split is about this boss, going by the words of both names:
/// `Bell Gargoyles` and `Gargoyles`, but not `Asylum Demon` and `Taurus Demon`.
pub fn is_about(split: &str, boss: &str) -> bool {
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
    fn a_renamed_split_is_found_when_others_moved_and_another_one_starts_anew() {
        let mut edited = run(&["Asylum Demon", "Gargoyles", "Gwyn"]);
        edited.splits[1].flag = Some(3);
        let before = keys(&edited);
        edited.edit("Taurus\nAsylum\nBell Gargoyles\nGwyn");
        assert_eq!(keys(&edited)[1..], before);
        assert_eq!(edited.splits[2].flag, Some(3));
        // Another boss in its place keeps the saves but not its flag.
        edited.edit("Taurus\nAsylum\nQuelaag\nGwyn");
        assert_eq!(keys(&edited)[1..], before);
        assert_eq!(edited.splits[2].flag, None);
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
    fn headings_group_the_splits_after_them() {
        let mut edited = run(&["Asylum", "Gargoyles", "Sif", "# 1 fan"]);
        edited.splits[1].flag = Some(3);
        let before = keys(&edited);
        edited.edit("Asylum\n# Parish\nGargoyles\n#\nSif\n\\# 1 fan");
        assert_eq!(keys(&edited), before);
        assert_eq!(edited.splits[1].group, "Parish");
        assert_eq!(edited.splits[1].flag, Some(3));
        assert_eq!(edited.splits[2].group, "");
        assert_eq!(edited.splits[3].name, "# 1 fan");
        let starts = |run: &Run| (0..4).map(|at| run.starts_group(at)).collect::<Vec<_>>();
        assert_eq!(starts(&edited), [false, true, false, false]);
        let text = edited.text();
        edited.edit(&text);
        assert_eq!((keys(&edited), edited.text()), (before, text));
    }

    #[test]
    fn the_same_name_is_kept_under_its_own_heading() {
        let mut edited = run(&[]);
        edited.edit("# First\nRotten\n# Second\nRotten");
        let before = keys(&edited);
        edited.edit("# Second\nRotten\n# First\nRotten");
        assert_eq!(keys(&edited), [before[1].clone(), before[0].clone()]);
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
