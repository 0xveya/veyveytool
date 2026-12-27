use crate::{Run, Split};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use veyveytool_links::Link;
use veyveytool_workspaces::share;

const KIND: &str = "run";
/// What a file with a code starts with.
pub(crate) const PREFIX: &str = "vey1:run:";
/// Goes up when an older veyveytool would drop something that matters. What's
/// only new is a field with a default.
const VERSION: u32 = 1;
pub(crate) const LONGEST_NAME: usize = 200;
const LONGEST_NOTE: usize = 10_000;
pub(crate) const MOST_SPLITS: usize = 2000;
/// Links that mean the same on another computer. A save, a workspace or a note
/// of one's own doesn't.
const SHARED_LINKS: [&str; 3] = ["place", "boss", "item"];

/// A run without what's only for the one who made it. Keys are left out, as
/// they are new for whoever adds it.
#[derive(Serialize, Deserialize)]
struct Shared {
    version: u32,
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    game: String,
    splits: Vec<SharedSplit>,
}

#[derive(Serialize, Deserialize)]
struct SharedSplit {
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    game: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    flag: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    links: Vec<Link>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    note: String,
}

impl Run {
    /// The run and its splits as a code to paste somewhere, with the notes on
    /// the splits only if `with_notes`.
    pub fn code(&self, with_notes: bool) -> Result<String> {
        let splits = (self.splits.iter())
            .map(|split| SharedSplit {
                name: split.name.clone(),
                group: split.group.clone(),
                game: split.game.clone(),
                flag: split.flag,
                links: (split.links.iter())
                    .filter(|link| SHARED_LINKS.contains(&link.kind.as_str()))
                    .cloned()
                    .collect(),
                note: if with_notes {
                    split.note.clone()
                } else {
                    String::new()
                },
            })
            .collect();
        let code = share::encode(
            KIND,
            &Shared {
                version: VERSION,
                name: self.name.clone(),
                game: self.game.clone(),
                splits,
            },
        )?;
        // Whoever gets it has to be able to add it.
        Self::from_code(&code)?;
        Ok(code)
    }

    /// The run in a code, as a new one.
    pub fn from_code(code: &str) -> Result<Self> {
        let shared: Shared = share::decode(KIND, code)?;
        ensure!(
            shared.version <= VERSION,
            "A newer veyveytool made this run; update to add it"
        );
        let is_short = |text: &str| text.chars().count() <= LONGEST_NAME;
        ensure!(
            !shared.name.trim().is_empty() && is_short(&shared.name) && is_short(&shared.game),
            "The run's name is too long or missing"
        );
        ensure!(!shared.splits.is_empty(), "It has no splits");
        ensure!(shared.splits.len() <= MOST_SPLITS, "It has too many splits");
        ensure!(
            shared
                .splits
                .iter()
                .all(|split| !split.name.trim().is_empty()),
            "A split has no name"
        );
        let mut splits = Vec::with_capacity(shared.splits.len());
        for split in shared.splits {
            ensure!(
                is_short(&split.name) && is_short(&split.group) && is_short(&split.game),
                "A split's name is too long"
            );
            ensure!(
                split.note.chars().count() <= LONGEST_NOTE,
                "A split's note is too long"
            );
            ensure!(split.links.len() <= 32, "A split has too many links");
            splits.push(Split {
                // One line each, as names are typed.
                name: one_line(&split.name),
                group: one_line(&split.group),
                game: split.game,
                flag: split.flag,
                links: (split.links.into_iter())
                    .filter(|link| SHARED_LINKS.contains(&link.kind.as_str()))
                    .collect(),
                note: split.note,
                ..Split::new("")
            });
        }
        let mut run = Self::with(one_line(&shared.name), splits);
        run.game = shared.game;
        Ok(run)
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(kind: &str) -> Link {
        Link {
            kind: kind.into(),
            game: "dark-souls-1".into(),
            id: "1".into(),
            name: "Gargoyles".into(),
        }
    }

    #[test]
    fn a_shared_run_is_new_and_has_nothing_private() {
        let mut run = Run::new("Any%", ["Asylum".to_owned(), "Gargoyles".to_owned()]);
        run.game = "dark-souls-1".into();
        run.splits[1].group = "Parish".into();
        run.splits[1].flag = Some(3);
        let note = "# Parry\n\n- stay left\n  *then* roll\n";
        run.splits[1].note = note.into();
        run.splits[1].links = vec![link("workspace"), link("boss"), link("note")];

        let added = Run::from_code(&run.code(false).unwrap()).unwrap();
        assert_eq!((&added.name, &added.game), (&run.name, &run.game));
        assert_ne!(added.key, run.key);
        assert_ne!(added.splits[1].key, run.splits[1].key);
        assert_eq!(added.splits[1].flag, Some(3));
        assert_eq!(added.splits[1].group, "Parish");
        assert_eq!(added.splits[1].links, [link("boss")]);
        assert_eq!(added.splits[1].note, "");

        let added = Run::from_code(&run.code(true).unwrap()).unwrap();
        assert_eq!(added.splits[1].note, note);
    }

    #[test]
    fn a_code_for_something_else_or_without_splits_is_refused() {
        let other = share::encode("workspace", &1).unwrap();
        assert!(Run::from_code(&other).is_err());
        let newer = Shared {
            version: VERSION + 1,
            name: "Any%".into(),
            game: String::new(),
            splits: Vec::new(),
        };
        let newer = Run::from_code(&share::encode(KIND, &newer).unwrap());
        assert!(newer.unwrap_err().to_string().contains("newer"));
        assert!(Run::new("Any%", []).code(false).is_err());
        let long = Run::new("Any%", ["a".repeat(LONGEST_NAME + 1)]);
        assert!(long.code(false).is_err());
    }
}
