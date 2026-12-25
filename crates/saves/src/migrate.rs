//! Importing several organizers' saves at once, and telling how it went.
use crate::{Organizer, import::Source};
use anyhow::Result;
use std::{path::PathBuf, sync::atomic::AtomicBool};

/// What became of the sources given to [`migrate`].
#[derive(Debug, Default)]
pub struct Migrated {
    /// What was imported, for the user.
    pub message: Option<String>,
    /// The ids of the imported sources.
    pub done: Vec<String>,
    /// Those that failed, or that need something answered first.
    pub waiting: Vec<Source>,
    /// Why some failed.
    pub errors: Vec<String>,
}

/// Imports the sources nothing has to be asked about, calling `progress` with
/// the number of saves done and how many there are.
pub fn migrate(
    organizer: &mut Organizer,
    sources: Vec<Source>,
    stop: &AtomicBool,
    progress: impl FnMut(usize, usize),
) -> Result<Migrated> {
    let (mut ready, waiting) = sources.into_iter().partition(Source::is_ready);
    let mut migrated = Migrated {
        waiting,
        ..Migrated::default()
    };
    let results = organizer.import_sources(&mut ready, stop, progress)?;
    let (mut copied, mut there, mut games) = (0, 0, Vec::new());
    let mut unread: Vec<PathBuf> = Vec::new();
    for (mut source, result) in ready.into_iter().zip(results) {
        match result {
            Ok(imported) => {
                copied += imported.copied;
                there += imported.there;
                unread.append(&mut source.unread);
                unread.extend(imported.failed.into_iter().map(|(file, _)| file));
                // Several organizers can have saves of one game.
                if !games.iter().any(|(game, _)| *game == source.game) {
                    games.push((source.game, organizer.has_save_file(imported.game)));
                }
                migrated.done.push(source.id);
            }
            Err(error) => {
                migrated.errors.push(format!("{}: {error:#}", source.game));
                source.problem = Some(format!("{error:#}"));
                migrated.waiting.push(source);
            }
        }
    }
    if !migrated.done.is_empty() {
        migrated.message = Some(summary(copied, there, &games, &unread));
    }
    Ok(migrated)
}

/// What an import into these games did, and whether they can be loaded.
fn summary(copied: usize, there: usize, games: &[(String, bool)], unread: &[PathBuf]) -> String {
    let saves = if copied == 1 { "save" } else { "saves" };
    let mut text = match games {
        [(game, _)] => format!("Imported {copied} {saves} of {game}"),
        _ => format!("Imported {copied} {saves} of {} games", games.len()),
    };
    if there > 0 {
        text += &format!(", {there} already here");
    }
    if let Some(first) = unread.first() {
        text += &format!(
            ", {} couldn't be read, like {}",
            unread.len(),
            first.display()
        );
    }
    let missing: Vec<_> = (games.iter())
        .filter(|(_, has_file)| !has_file)
        .map(|(game, _)| game.as_str())
        .collect();
    if let Some((last, others)) = missing.split_last() {
        text += " · Choose the save file of ";
        if !others.is_empty() {
            text += &format!("{} and ", others.join(", "));
        }
        text += last;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::summary;

    #[test]
    fn the_summary_names_what_is_missing() {
        let games = |missing: &[&str]| -> Vec<_> {
            let missing = missing.iter().map(|game| (String::from(*game), false));
            [("Sekiro".to_owned(), true)]
                .into_iter()
                .chain(missing)
                .collect()
        };
        assert_eq!(summary(1, 0, &games(&[]), &[]), "Imported 1 save of Sekiro");
        assert_eq!(
            summary(5, 2, &games(&["DSR"]), &[]),
            "Imported 5 saves of 2 games, 2 already here · Choose the save file of DSR"
        );
        let text = summary(9, 0, &games(&["DSR", "DS2", "DS3"]), &[]);
        assert!(text.ends_with(" · Choose the save file of DSR, DS2 and DS3"));
    }
}
