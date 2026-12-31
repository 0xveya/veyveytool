use super::{
    files::{bodies, leaf},
    *,
};
use anyhow::bail;
use std::{collections::HashSet, path::Path};
use veyveytool_core::{
    custom::{CustomWorkspace, Slot, Workspaces},
    maps::instances::MapInstance,
};
use veyveytool_notes::{Media, missing_image};
use veyveytool_storage::{Item, NoteRows, Storage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Mine,
    Theirs,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    New,
    Changed,
    Same,
    Conflict,
}

pub struct Plan {
    before: NoteRows,
    incoming: Document,
    pub rows: Vec<(State, String)>,
}

/// The four kinds of note stored in the database, without UI state.
#[derive(Default)]
pub struct Library {
    pub notes: Vec<Note>,
    pub labels: Vec<veyveytool_labels::Entry>,
    pub runs: Vec<Run>,
    pub workspaces: Vec<CustomWorkspace>,
    pub maps: Vec<MapInstance>,
}

fn unpack<T: serde::de::DeserializeOwned>(rows: Vec<Item>) -> Result<Vec<T>> {
    rows.into_iter()
        .map(|row| Ok(serde_json::from_str(&row.data)?))
        .collect()
}

impl Library {
    pub fn from_rows(rows: NoteRows) -> Result<Self> {
        Ok(Self {
            notes: rows.notes,
            labels: rows.labels,
            runs: unpack(rows.runs)?,
            workspaces: unpack(rows.workspaces)?,
            maps: unpack(rows.maps)?,
        })
    }

    pub fn document(&self) -> Document {
        let mut records: Vec<_> = self
            .notes
            .iter()
            .cloned()
            .map(|note| Record::Strategy {
                note: Box::new(note),
            })
            .collect();
        records.extend(
            self.workspaces
                .iter()
                .filter(|w| !w.notes.is_empty())
                .map(|w| Record::Workspace {
                    id: w.id,
                    name: w.name.clone(),
                    game: w.game.clone(),
                    text: w.notes.clone(),
                }),
        );
        for map in &self.maps {
            records.extend(
                map.notes
                    .iter()
                    .filter(|n| !n.note.is_empty())
                    .map(|n| Record::Map {
                        id: map.id,
                        name: map.name.clone(),
                        game: map.game,
                        target: n.target.clone(),
                        label: n.label.clone(),
                        text: n.note.clone(),
                    }),
            );
        }
        records.extend(self.runs.iter().cloned().map(|run| Record::Run { run }));
        Document {
            records,
            ..Default::default()
        }
    }

    fn insert(&mut self, record: Record, copy: bool) -> Result<()> {
        match record {
            Record::Strategy { note } => {
                let mut note = *note;
                if copy {
                    note.id = veyveytool_notes::random_id();
                    note.title.push_str(" (imported)");
                }
                if let Some(old) = self.notes.iter_mut().find(|n| n.id == note.id) {
                    *old = note;
                } else {
                    self.notes.push(note);
                }
            }
            Record::Workspace {
                mut id,
                name,
                game,
                text,
            } => {
                if copy {
                    id = veyveytool_notes::random_id() % (1 << 47);
                }
                if let Some(w) = self.workspaces.iter_mut().find(|w| w.id == id) {
                    w.notes = text;
                } else {
                    let mut store = Workspaces::default();
                    let key = store.create(game);
                    store.add(key, Slot::Notes);
                    let mut w = store.entries.remove(0);
                    w.id = id;
                    w.name = if copy {
                        format!("{name} (imported)")
                    } else {
                        name
                    };
                    w.notes = text;
                    self.workspaces.push(w);
                }
            }
            Record::Map {
                mut id,
                name,
                game,
                target,
                label,
                text,
            } => {
                if copy {
                    id = veyveytool_notes::random_id() % (1 << 47);
                }
                let index = match self.maps.iter().position(|m| m.id == id) {
                    Some(index) => index,
                    None => {
                        self.maps.push(MapInstance {
                            id,
                            name: if copy {
                                format!("{name} (imported)")
                            } else {
                                name
                            },
                            game,
                            scope: Default::default(),
                            notes: vec![],
                        });
                        self.maps.len() - 1
                    }
                };
                let map = &mut self.maps[index];
                ensure!(
                    map.game == game,
                    "Map belongs to another game. Choose both."
                );
                map.edit(&target, |n| {
                    n.note = text;
                    n.label = label;
                });
            }
            Record::Run { run } => {
                if copy {
                    self.runs.push(run.copy(format!("{} (imported)", run.name)));
                } else if let Some(old) = self.runs.iter_mut().find(|r| r.key == run.key) {
                    *old = run;
                } else {
                    self.runs.push(run);
                }
            }
        }
        Ok(())
    }

    fn rows(self, before: &NoteRows) -> Result<NoteRows> {
        // Keep the original JSON for untouched rows, including older layouts.
        fn pack<T: Serialize + serde::de::DeserializeOwned>(
            items: Vec<T>,
            key: impl Fn(&T) -> String,
            old: &[Item],
        ) -> Result<Vec<Item>> {
            let mut rows = Vec::new();
            for (i, item) in items.into_iter().enumerate() {
                let row = Item::new(key(&item), &serde_json::to_value(&item)?)?;
                if let Some(prev) = old.get(i)
                    && prev.key == row.key
                    && serde_json::to_value(serde_json::from_str::<T>(&prev.data)?)?
                        == serde_json::to_value(item)?
                {
                    rows.push(prev.clone());
                } else {
                    rows.push(row);
                }
            }
            Ok(rows)
        }
        Ok(NoteRows {
            notes: self.notes,
            labels: self.labels,
            runs: pack(self.runs, |r| r.key.clone(), &before.runs)?,
            workspaces: pack(self.workspaces, |w| w.id.to_string(), &before.workspaces)?,
            maps: pack(self.maps, |m| m.id.to_string(), &before.maps)?,
        })
    }
}

/// As the note stands in a file: without the paths on this computer.
fn portable(record: &Record) -> Record {
    let mut record = record.clone();
    if let Record::Strategy { note } = &mut record {
        for media in &mut note.media {
            match media {
                Media::Image { path, .. } => *path = leaf(path).to_owned(),
                Media::Video { .. } if media.is_online() => {}
                Media::Video { source, .. } => *source = format!("missing:{}", leaf(source)),
            }
        }
    }
    record
}

/// A Markdown file has no pictures or videos in it. Those of a note that is
/// here already are still here.
fn reconnect(incoming: &mut Record, local: &Record, warnings: &mut Vec<String>) {
    if let (Record::Strategy { note }, Record::Strategy { note: local }) = (&mut *incoming, local) {
        let same_count = note.media.len() == local.media.len();
        for (i, media) in note.media.iter_mut().enumerate() {
            let (Media::Image { path, .. } | Media::Video { source: path, .. }) = &mut *media;
            let Some(name) = missing_image(path).map(str::to_owned) else {
                continue;
            };
            let kind = std::mem::discriminant(&*media);
            let mut own = local.media.iter().enumerate();
            let found = own.find_map(|(j, other)| {
                let (Media::Image { path, .. } | Media::Video { source: path, .. }) = other;
                // An image added by its path has another name in the file.
                let moved = same_count && i == j && matches!(other, Media::Image { .. });
                let is_it = std::mem::discriminant(other) == kind && (leaf(path) == name || moved);
                (is_it && missing_image(path).is_none()).then(|| path.clone())
            });
            if let Some(own) = found {
                let (Media::Image { path, .. } | Media::Video { source: path, .. }) = media;
                *path = own;
                warnings.retain(|w| !w.ends_with(&format!(": {name}")));
            }
        }
    }
    let mut own = String::new();
    let mut local = local.clone();
    let _ = bodies(&mut local, |text| {
        own.push_str(text);
        Ok(())
    });
    let _ = bodies(incoming, |text| {
        let mut parts = text.split("(images/missing-");
        let mut whole = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let name = part.split(')').next().unwrap_or_default();
            let here = own.contains(&format!("(images/img-{name})"));
            whole.push_str(if here {
                "(images/img-"
            } else {
                "(images/missing-"
            });
            whole.push_str(part);
            if here {
                warnings.retain(|w| !w.ends_with(&format!(": images/img-{name}")));
            }
        }
        *text = whole;
        Ok(())
    });
}

impl Plan {
    pub fn new(before: NoteRows, mut incoming: Document) -> Result<Self> {
        ensure!(
            incoming.records.len() + incoming.labels.entries.len() <= MAX_NOTES,
            "Too many notes or labels"
        );
        let here = Library::from_rows(before.clone())?;
        let local: BTreeMap<_, _> = here
            .document()
            .records
            .into_iter()
            .map(|r| (r.key(), r))
            .collect();
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        for r in &mut incoming.records {
            r.validate()?;
            let key = r.key();
            if let Some(old) = local.get(&key) {
                reconnect(r, old, &mut incoming.warnings);
            }
            let r = &*r;
            ensure!(seen.insert(key.clone()), "Duplicate note: {}", r.title());
            let state = match local.get(&key) {
                Some(old) if old == r => State::Same,
                Some(old) => {
                    let base = incoming.originals.get(&key);
                    if base == Some(&old.fingerprint()?)
                        || base == Some(&portable(old).fingerprint()?)
                    {
                        State::Changed
                    } else {
                        State::Conflict
                    }
                }
                None if matches!(r,Record::Workspace{id,..} if here.workspaces.iter().any(|w|w.id==*id)) => {
                    State::Changed
                }
                None if matches!(r,Record::Map{id,game,..} if here.maps.iter().any(|m|m.id==*id && m.game!=*game)) => {
                    State::Conflict
                }
                None => State::New,
            };
            let title = match r {
                Record::Run { run } => format!("{} · {} splits", run.name, run.splits.len()),
                Record::Workspace { name, .. } => format!("{name} · workspace"),
                Record::Map { name, .. } => format!("{} · {name}", r.title()),
                Record::Strategy { note } => format!("{} · {}", note.title, note.game),
            };
            rows.push((state, title));
        }
        for label in &incoming.labels.entries {
            let state = match here.labels.iter().find(|l| l.key == label.key) {
                None => State::New,
                Some(l) if l == label => State::Same,
                Some(_) => {
                    incoming.warnings.push(format!(
                        "{} can have only one name. Both keeps yours.",
                        label.key.describe()
                    ));
                    State::Conflict
                }
            };
            rows.push((state, format!("{} · symbol", label.name)));
        }
        ensure!(!rows.is_empty(), "Nothing to import");
        Ok(Self {
            before,
            incoming,
            rows,
        })
    }

    pub fn warnings(&self) -> &[String] {
        &self.incoming.warnings
    }

    pub fn summary(&self) -> String {
        let count = |state| self.rows.iter().filter(|(s, _)| *s == state).count();
        format!(
            "{} new · {} changed · {} same · {} conflicts",
            count(State::New),
            count(State::Changed),
            count(State::Same),
            count(State::Conflict)
        )
    }

    pub fn apply(&self, choice: Choice, db: &Storage, media: &Path) -> Result<Library> {
        let mut here = Library::from_rows(self.before.clone())?;
        let mut states = self.rows.iter().map(|(s, _)| *s);
        for (r, state) in self.incoming.records.iter().zip(&mut states) {
            match state {
                State::New => here.insert(r.clone(), false)?,
                State::Same => {}
                _ if choice == Choice::Mine => {}
                _ => here.insert(r.clone(), choice == Choice::Both)?,
            }
        }
        for (entry, state) in self.incoming.labels.entries.iter().zip(states) {
            if state == State::New {
                here.labels.push(entry.clone());
            } else if choice == Choice::Theirs
                && let Some(l) = here.labels.iter_mut().find(|l| l.key == entry.key)
            {
                l.clone_from(entry);
            }
        }
        let rows = here.rows(&self.before)?;
        if rows == self.before {
            bail!("No changes to import");
        }
        for (name, data) in &self.incoming.images {
            let dest = media.join(name);
            if let Ok(meta) = dest.symlink_metadata() {
                ensure!(
                    meta.is_file()
                        && meta.len() == data.len() as u64
                        && std::fs::read(&dest)? == *data,
                    "Image name already in use: {name}"
                );
            } else {
                use std::io::Write;
                std::fs::create_dir_all(media)?;
                let mut temp = tempfile::NamedTempFile::new_in(media)?;
                temp.write_all(data)?;
                temp.persist_noclobber(dest)?;
            }
        }
        Library::from_rows(db.import_notes(self.before.clone(), rows)?)
    }
}
