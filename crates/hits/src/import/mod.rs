//! Reading what other hit counters have saved. Nothing of theirs is changed.
mod ahc;
mod hcm;
mod peeporun;

use crate::{Best, Mark, Tally};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use veyveytool_runs::Run;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    AutoHitCounter,
    HitCounterManager,
    PeepoRun,
}

impl Tool {
    pub const ALL: [Self; 3] = [
        Self::AutoHitCounter,
        Self::HitCounterManager,
        Self::PeepoRun,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::AutoHitCounter => "auto-hit-counter",
            Self::HitCounterManager => "hit-counter-manager",
            Self::PeepoRun => "peeporun",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::AutoHitCounter => "AutoHitCounter",
            Self::HitCounterManager => "HitCounterManager",
            Self::PeepoRun => "peepoRun",
        }
    }
}

/// What a global hotkey of another tool does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    AddHit,
    RemoveHit,
    AddWayHit,
    RemoveWayHit,
    Next,
    Previous,
    Reset,
    SaveBest,
    Practice,
    StartTimer,
    PauseTimer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub action: Action,
    /// The Windows virtual-key code.
    pub vk: u32,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// How a page is fed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    AutoHitCounter,
    HitCounterManager,
    PeepoRun,
}

/// A page to show on stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Design {
    pub name: String,
    pub feed: Feed,
    /// Everything the page needs is in here.
    pub folder: PathBuf,
    /// The page itself, from the folder on.
    pub page: PathBuf,
    /// The tool's settings for its looks.
    pub style: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub run: Run,
    pub tally: Tally,
    /// The tool came with it, and it was never played.
    pub is_shipped: bool,
}

/// Only options that were explicitly saved by the other counter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub practice: Option<bool>,
    pub new_game: Option<bool>,
    /// Hotkeys only run while the game has the focus.
    pub keys_only_in_game: Option<bool>,
    /// The game gets the hotkeys' keys too.
    pub shares_keys: Option<bool>,
}

/// Where a tool told about each hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sending {
    pub address: String,
    /// Who plays, as they call themselves there.
    pub user: String,
}

/// What one tool has.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub tool: Tool,
    /// Its folder.
    pub at: PathBuf,
    pub sets: Vec<Set>,
    /// The index of the run it was showing.
    pub current: Option<usize>,
    pub keys: Vec<Key>,
    pub options: Options,
    pub sending: Option<Sending>,
    pub designs: Vec<Design>,
    /// What can't be taken over.
    pub left: Vec<String>,
}

impl Found {
    fn new(tool: Tool, at: &Path) -> Self {
        Self {
            tool,
            at: at.to_owned(),
            sets: Vec::new(),
            current: None,
            keys: Vec::new(),
            options: Options::default(),
            sending: None,
            designs: Vec::new(),
            left: Vec::new(),
        }
    }

    /// `None` if there's nothing to import.
    fn some(self) -> Option<Self> {
        (!self.sets.is_empty()
            || !self.designs.is_empty()
            || !self.keys.is_empty()
            || self.sending.is_some()
            || self.options != Options::default())
        .then_some(self)
    }
}

/// Where to look.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// Folders for settings: `%APPDATA%`, also those of Wine and Proton
    /// prefixes, and `~/.config`.
    pub settings: Vec<PathBuf>,
    /// Folders where someone may have unpacked a program.
    pub likely: Vec<PathBuf>,
}

/// Everything the other tools left on this computer. What can't be read is an
/// error next to the rest.
pub fn find(places: &Places) -> Vec<Result<Found>> {
    let folders = |parents: &[PathBuf], name: &str| -> Vec<PathBuf> {
        parents.iter().map(|parent| parent.join(name)).collect()
    };
    let unpacked = unpacked(&places.likely);
    let mut found = Vec::new();
    let mut seen = Vec::new();
    let mut add = |folder: &Path, read: fn(&Path, &[PathBuf]) -> Result<Option<Found>>| {
        // The same one by two ways.
        let real = fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
        if folder.is_dir() && !seen.contains(&real) {
            seen.push(real);
            found.extend(read(folder, &unpacked).transpose());
        }
    };
    for folder in folders(&places.settings, "AutoHitCounter") {
        add(&folder, ahc::read);
    }
    for folder in &unpacked {
        if folder.join(hcm::SAVE).is_file() {
            add(folder, |folder, _| hcm::read(folder));
        }
    }
    for folder in folders(&places.settings, "peeporun") {
        add(&folder, |folder, _| peeporun::read(folder));
    }
    found
}

/// What is in a file or folder someone chose or dropped.
pub fn read(path: &Path) -> Result<Found> {
    ensure!(path.exists(), "{} isn't there", path.display());
    let is_kind = |kind: &str| path.is_file() && path.extension().is_some_and(|own| own == kind);
    let folder = if path.is_dir() {
        path
    } else {
        path.parent().context("It's in no folder")?
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let found = if is_kind("xml") && name != hcm::SAVE {
        hcm::file(path)?
    } else if is_kind("json") && !matches!(&*name, "Profiles.json" | "DefaultProfiles.json") {
        ahc::file(path)?
    } else if folder.join(hcm::SAVE).is_file() {
        hcm::read(folder)?
    } else if name == "settings.txt"
        && folder
            .file_name()
            .is_some_and(|name| name == "AutoHitCounter")
        || ["Profiles.json", "DefaultProfiles.json"]
            .iter()
            .any(|name| folder.join(name).is_file())
    {
        ahc::read(folder, &[folder.to_owned()])?
    } else if folder.join("presets").is_dir() || folder.join("presets.toml").is_file() {
        peeporun::read(folder)?
    } else {
        // The folder it was unpacked to, or the one around that.
        let inside = unpacked(&[folder.to_owned()]);
        match inside
            .iter()
            .find(|folder| folder.join(hcm::SAVE).is_file())
        {
            Some(folder) => hcm::read(folder)?,
            None => bail!("No hit counter's files are in {}", folder.display()),
        }
    };
    found.with_context(|| format!("There are no splits in {}", folder.display()))
}

/// The folders, and those in them two levels deep.
fn unpacked(likely: &[PathBuf]) -> Vec<PathBuf> {
    const MOST: usize = 4000;
    let mut folders = Vec::new();
    let mut level: Vec<PathBuf> = likely.to_vec();
    for _ in 0..3 {
        let mut next = Vec::new();
        for folder in &level {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            next.extend(
                entries
                    // Not through links, which may lead anywhere.
                    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                    .map(|entry| entry.path()),
            );
        }
        folders.append(&mut level);
        next.truncate(MOST.saturating_sub(folders.len()));
        next.sort();
        level = next;
    }
    folders
}

fn text(path: &Path) -> Result<String> {
    /// Far more than any of these files.
    const MOST: u64 = 64 << 20;
    let read = || {
        let size = fs::metadata(path)?.len();
        if size > MOST {
            return Err(std::io::Error::other("it's too large"));
        }
        fs::read(path)
    };
    let bytes = read().with_context(|| format!("Couldn't read {}", path.display()))?;
    Ok(veyveytool_runs::decode(&bytes))
}

/// The id of the game someone means, empty if none of ours.
fn game(name: &str) -> &'static str {
    let words: Vec<String> = (name.to_lowercase())
        .split(|c: char| !c.is_alphanumeric())
        .map(ToOwned::to_owned)
        .collect();
    let text = words.join(" ");
    let has = |name: &str| format!(" {text} ").contains(&format!(" {name} "));
    let any = |names: &[&str]| names.iter().any(|name| has(name));
    if any(&["dark souls 3", "dark souls iii", "ds3", "dks3"]) {
        "dark-souls-3"
    } else if any(&["dark souls 2", "dark souls ii", "ds2", "dks2", "sotfs"]) {
        "dark-souls-2"
    } else if any(&["elden ring", "er"]) && !has("nightreign") {
        "elden-ring"
    } else if any(&["bloodborne", "bb"]) {
        "bloodborne"
    } else if any(&["dark souls", "ds1", "dsr", "dks1", "ds"]) {
        "dark-souls-1"
    } else {
        ""
    }
}

/// The best attempt from the hits of its splits. Most tools can't tell whether
/// there was one, so it takes a hit or an attempt.
fn best(run: &Run, marks: &[Mark], attempts: u32) -> Option<Best> {
    let was_there = attempts > 0 || marks.iter().any(|mark| mark.total() > 0);
    was_there.then(|| Best {
        marks: (run.splits.iter().zip(marks))
            .map(|(split, mark)| (split.key.clone(), *mark))
            .collect(),
        time_ms: marks.iter().map(|mark| mark.ms).sum(),
    })
}

/// Puts the hits so far into a tally that is at the split with this index;
/// after the last one it's done.
fn progress(run: &Run, tally: &mut Tally, marks: &[Mark], at: usize) {
    tally.now.marks = (run.splits.iter().zip(marks))
        .filter(|(_, mark)| **mark != Mark::default())
        .map(|(split, mark)| (split.key.clone(), *mark))
        .collect();
    tally.now.time_ms = marks.iter().map(|mark| mark.ms).sum();
    tally.now.is_done = at >= run.splits.len() && !run.splits.is_empty();
    if let Some(split) = run.splits.get(at).filter(|_| at > 0) {
        tally.now.at.clone_from(&split.key);
    } else if tally.now.is_done
        && let Some(last) = run.splits.last()
    {
        tally.now.at.clone_from(&last.key);
    }
}

fn count(number: Option<i64>) -> u32 {
    number.unwrap_or(0).clamp(0, 1_000_000) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_known_by_the_names_people_use() {
        for (name, id) in [
            ("Dark Souls Remastered", "dark-souls-1"),
            (
                "Dark Souls 3 The Ringed City (All Bosses) [EN]",
                "dark-souls-3",
            ),
            ("Dark Souls III", "dark-souls-3"),
            ("DS2 SotFS Any%", "dark-souls-2"),
            ("Elden Ring", "elden-ring"),
            ("Elden Ring Nightreign", ""),
            ("Bloodborne", "bloodborne"),
            ("Hollow Knight", ""),
            ("Server", ""),
        ] {
            assert_eq!(game(name), id, "{name}");
        }
    }

    #[test]
    fn programs_are_found_where_they_were_unpacked() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("Downloads/HitCounterManager_1.21");
        fs::create_dir_all(&folder).unwrap();
        let row = "<ProfileRow><Title>A</Title></ProfileRow>";
        let save = format!(
            "<SettingsRoot><Profiles><ProfileList><Profile><Name>P</Name><Rows>{row}</Rows>\
             </Profile></ProfileList></Profiles></SettingsRoot>"
        );
        fs::write(folder.join(hcm::SAVE), save).unwrap();
        let places = Places {
            // Twice the same.
            likely: vec![place.path().join("Downloads"), place.path().to_owned()],
            ..Places::default()
        };
        let found = find(&places);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].as_ref().unwrap().tool, Tool::HitCounterManager);
        assert_eq!(read(&folder).unwrap().sets.len(), 1);
        assert_eq!(read(place.path()).unwrap().sets.len(), 1);
        assert!(read(&place.path().join("nothing")).is_err());
    }
}
