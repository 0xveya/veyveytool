//! What other programs on this computer have that veyveytool can take over.
//! `veyveytool import`, setup and Settings all offer what [`find`] finds.
pub mod hits;

use anyhow::{Result, ensure};
use serde::Serialize;
use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};
use veyveytool_saves::{
    default_state_dir,
    import::{self as saves, Source},
    migrate, quick,
};

/// What one other program has, by what kind of program it is.
#[derive(Clone, Debug)]
pub enum Found {
    /// A game's saves in a save organizer.
    Saves(Box<Source>),
    /// What another hit counter has.
    Hits(Box<veyveytool_hits::import::Found>),
}

/// What taking something over would do, before it's done.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Offer {
    /// Stays the same as long as it's the same program and files.
    pub id: String,
    pub title: String,
    pub detail: String,
    /// What would be added, a line for each.
    pub brings: Vec<String>,
    /// What is set here already and would only change if it may be replaced.
    pub replaces: Vec<String>,
    /// What there's no counterpart for here.
    pub left: Vec<String>,
}

/// What an import did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Imported {
    /// What was taken over, for the user.
    pub messages: Vec<String>,
    /// Why some of it wasn't.
    pub errors: Vec<String>,
}

/// What can be taken over without asking anything: on this computer, or only
/// from a file or folder that was chosen.
pub fn find(from: Option<&Path>) -> Result<Vec<Found>> {
    let mut sources = match from {
        None => saves::detect(),
        Some(path) if path.is_dir() => saves::folder(path, &[]).unwrap_or_default(),
        Some(path) => {
            ensure!(path.is_file(), "{} isn't there", path.display());
            Vec::new()
        }
    };
    // The others need a question answered, which the Saves tab asks.
    sources.retain(Source::is_ready);
    if let Some(library) = default_state_dir() {
        (sources.iter_mut()).for_each(|source| source.measure(&library));
    }
    let counters = match from {
        None => hits::find(),
        // It may be something else.
        Some(path) => veyveytool_hits::import::read(path).into_iter().collect(),
    };
    let saves = sources.into_iter().map(Box::new).map(Found::Saves);
    let counters = counters.into_iter().map(Box::new).map(Found::Hits);
    Ok(saves.chain(counters).collect())
}

impl Found {
    pub fn offer(&self) -> Offer {
        match self {
            Self::Saves(source) => saves_offer(source),
            Self::Hits(found) => Offer {
                replaces: hits::Here::load()
                    .map(|here| hits::replaces(found, &here))
                    .unwrap_or_default(),
                ..hits::offer(found)
            },
        }
    }
}

/// Takes all of it over. What is set here already stays, except for those
/// that come with whether they may replace it; saves always come beside what
/// is there. `progress` gets how much is done, and of how much.
pub fn import(
    found: Vec<(Found, bool)>,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<Imported> {
    let mut imported = Imported::default();
    let (mut sources, mut counters) = (Vec::new(), Vec::new());
    for (found, may_replace) in found {
        match found {
            Found::Saves(source) => sources.push(*source),
            Found::Hits(found) => counters.push((*found, may_replace)),
        }
    }
    if !sources.is_empty() {
        import_saves(sources, progress, &mut imported)?;
    }
    if !counters.is_empty() {
        hits::import(&counters, &mut imported)?;
    }
    Ok(imported)
}

fn import_saves(
    sources: Vec<Source>,
    progress: &mut dyn FnMut(usize, usize),
    imported: &mut Imported,
) -> Result<()> {
    let dir = default_state_dir().ok_or_else(|| anyhow::anyhow!("no folder for app data"))?;
    let mut organizer = quick::open(&dir)?;
    let migrated = migrate(&mut organizer, sources, &AtomicBool::new(false), progress)?;
    if !migrated.done.is_empty() {
        remember_saves(migrated.done)?;
    }
    imported.messages.extend(migrated.message);
    imported.errors.extend(migrated.errors);
    Ok(())
}

fn saves_offer(source: &Source) -> Offer {
    let counted = |saves: usize| match saves {
        1 => "1 save".to_owned(),
        saves => format!("{saves} saves"),
    };
    let space = source.space.map(|space| format!(", {space}"));
    let detail = format!(
        "{} from {}{}",
        counted(source.saves()),
        source.organizer,
        space.unwrap_or_default()
    );
    let profiles = source.profiles.iter();
    let unread = source.unread.iter();
    Offer {
        id: source.id.clone(),
        title: source.game.clone(),
        detail,
        brings: profiles
            .map(|profile| format!("{}, {}", profile.name, counted(profile.files.len())))
            .collect(),
        replaces: Vec::new(),
        left: unread
            .map(|path| format!("{} can't be read", veyveytool_saves::paths::short(path)))
            .collect(),
    }
}

/// The window doesn't offer again what's been imported.
fn remember_saves(ids: Vec<String>) -> Result<()> {
    let session = veyveytool_storage::session()?;
    let mut imported: BTreeSet<String> = session.load("saves-imported")?.unwrap_or_default();
    imported.extend(ids);
    session.set("saves-imported", &imported)
}

#[cfg(test)]
mod tests {
    use super::{Found, find};

    #[test]
    fn an_offer_says_what_it_brings() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Any%");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("asylum.sl2"), "save").unwrap();
        let mut sources = veyveytool_saves::import::folder(dir.path(), &[]).unwrap();
        let mut source = Box::new(sources.remove(0));
        source.set_game("Dark Souls Remastered");
        let offer = Found::Saves(source.clone()).offer();
        assert!(offer.detail.starts_with("1 save from "));
        std::fs::write(folder.join("capra.sl2"), "another").unwrap();
        source.read();
        let offer = Found::Saves(source.clone()).offer();
        assert_eq!(offer.title, "Dark Souls Remastered");
        assert_eq!(offer.id, source.id);
        assert!(offer.detail.starts_with("2 saves"));
        assert_eq!(offer.brings, ["Any%, 2 saves"]);
    }

    #[test]
    fn a_chosen_path_has_to_exist() {
        let dir = tempfile::tempdir().unwrap();
        assert!(find(Some(&dir.path().join("gone"))).is_err());
        assert!(find(Some(dir.path())).unwrap().is_empty());
    }
}
