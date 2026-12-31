//! Shared file operations for the CLI and the app. Call off the app thread.
use anyhow::Result;
use std::path::Path;
use veyveytool_note_files::{self as files, Library, Record, Selection};
use veyveytool_saves::Noted;

pub fn export(path: &Path, selection: Selection, saves: Option<Vec<Noted>>) -> Result<Vec<String>> {
    let mut doc = Library::from_rows(veyveytool_storage::global()?.note_rows()?)?.document();
    if matches!(selection, Selection::All | Selection::Game(_)) {
        let saves = match saves {
            Some(saves) => saves,
            None => match veyveytool_saves::default_state_dir().filter(|dir| dir.is_dir()) {
                Some(dir) if !veyveytool_saves::is_v0(&dir) => {
                    veyveytool_saves::Organizer::open(&dir)?.view().notes
                }
                Some(_) => {
                    doc.warnings
                        .push("Skipped old save library. Import it in Saves first.".into());
                    vec![]
                }
                None => vec![],
            },
        };
        for (i, n) in saves.into_iter().enumerate() {
            let name = format!("Save · {}", n.name);
            let record = Record::plain(
                &format!("save:{}:{i}:{}", n.game, n.name),
                &name,
                Some(files::game_id(&n.game)),
                n.text,
            );
            if selection.matches(&record) {
                doc.warnings
                    .push(format!("{name} exported as a workspace note"));
                doc.records.push(record);
            }
        }
    }
    doc.select(&selection)?;
    let mut dirs = vec![veyveytool_storage::data_dir()?.join("notes-media")];
    if let Ok(config) = veyveytool_core::config::dir() {
        dirs.push(config.join("notes-media"));
    }
    files::write(path, doc, &dirs)
}
