//! An immutable picture of the library for drawing.
use crate::{
    characters::Cache,
    games::{self, Known},
    meta::{self, Link, Meta, Pair},
};
use bawa_core::{EntryId, GameId, ProfileId, SaveLibrary, StoredEntryId};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct GameRow {
    pub id: GameId,
    pub name: String,
    pub known: Option<&'static Known>,
}

#[derive(Clone, Debug)]
pub struct ProfileRow {
    pub id: ProfileId,
    pub name: String,
}

/// A save or folder. Nodes are stored depth-first, so a folder's contents are
/// the nodes between it and `end`, and a closed folder is skipped in one step.
#[derive(Clone, Debug)]
pub struct Node {
    pub id: EntryId,
    pub stored_id: Option<StoredEntryId>,
    pub name: String,
    pub is_folder: bool,
    pub depth: usize,
    pub parent: Option<usize>,
    /// The index after the last node inside this one.
    pub end: usize,
    pub meta: Option<Arc<Meta>>,
}

/// A save or folder bound to a [`Link`]'s target.
#[derive(Clone, Debug)]
pub struct Linked {
    pub entry: EntryId,
    pub link: Link,
    pub name: String,
}

/// A save that's for a run.
/// A note on an entry.
#[derive(Clone, Debug)]
pub struct Noted {
    pub entry: EntryId,
    pub name: String,
    pub game: String,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Paired {
    pub save: EntryId,
    /// What the run was set on: the save, or a folder it's in.
    pub holder: EntryId,
    pub pair: Pair,
}

#[derive(Clone, Default)]
pub struct View {
    /// The state directory is in bawa 0.1's format and waits for the upgrade.
    pub needs_upgrade: bool,
    pub state_dir: PathBuf,
    pub games: Vec<GameRow>,
    pub game: Option<GameId>,
    pub save_file: Option<PathBuf>,
    pub known: Option<&'static Known>,
    /// The game's save file is read-only; `None` if there's no such file.
    pub read_only: Option<bool>,
    pub profiles: Vec<ProfileRow>,
    pub profile: Option<ProfileId>,
    pub nodes: Vec<Node>,
    pub active_save: Option<EntryId>,
    /// The save the last load replaced can be put back.
    pub can_undo_load: bool,
    /// State files bawa can't use, as text.
    pub problems: Vec<String>,
    pub(crate) index: HashMap<EntryId, usize>,
    /// Links in every profile of every game.
    pub linked: Vec<Linked>,
    /// What every entry of every game is about, as text to search.
    pub about: HashMap<EntryId, String>,
    /// The notes of every entry of every game.
    pub notes: Vec<Noted>,
    /// The runs of every save of every game.
    pub paired: Vec<Paired>,
    /// The values in use per field, and the tags as [`meta::TAG_KEY`].
    pub values: BTreeMap<String, BTreeSet<String>>,
    /// Every save of the active game: its entry, path and profile.
    pub finder: Arc<Vec<(EntryId, String, String)>>,
    pub(crate) finder_index: Arc<HashMap<EntryId, usize>>,
    /// The game and name of every profile that could be read.
    pub(crate) places: HashMap<ProfileId, (String, String)>,
    /// What bawa stores about an entry of any profile to know it again.
    pub(crate) stored: HashMap<EntryId, StoredEntryId>,
}

impl View {
    pub fn position(&self, id: EntryId) -> Option<usize> {
        self.index.get(&id).copied()
    }

    /// The id that an entry of any profile keeps, if it has one yet.
    pub fn stored_id(&self, id: EntryId) -> Option<StoredEntryId> {
        self.stored.get(&id).copied()
    }

    /// The entry of any profile with this stored id as text.
    pub fn stored_as(&self, id: &str) -> Option<EntryId> {
        let id: StoredEntryId = id.parse().ok()?;
        let mut all = self.stored.iter();
        all.find(|(_, stored)| **stored == id)
            .map(|(entry, _)| *entry)
    }

    pub fn finder_entry(&self, id: EntryId) -> Option<(&str, &str)> {
        let index = *self.finder_index.get(&id)?;
        let (_, path, profile) = self.finder.get(index)?;
        Some((path.as_str(), profile.as_str()))
    }

    pub fn node(&self, id: EntryId) -> Option<&Node> {
        self.nodes.get(self.position(id)?)
    }

    pub fn game_row(&self) -> Option<&GameRow> {
        self.games.iter().find(|row| Some(row.id) == self.game)
    }

    pub fn profile_row(&self) -> Option<&ProfileRow> {
        self.profiles
            .iter()
            .find(|row| Some(row.id) == self.profile)
    }

    /// The path of a node inside its profile, joined with `/`.
    pub fn path(&self, index: usize) -> String {
        let mut names = Vec::new();
        let mut next = Some(index);
        while let Some(node) = next.and_then(|index| self.nodes.get(index)) {
            names.push(node.name.as_str());
            next = node.parent;
        }
        names.reverse();
        names.join("/")
    }

    /// Where the entry is on disk.
    pub fn file(&self, id: EntryId) -> Option<PathBuf> {
        let index = self.position(id)?;
        let mut path = self
            .state_dir
            .join(&self.game_row()?.name)
            .join(&self.profile_row()?.name);
        path.extend(self.path(index).split('/'));
        Some(path)
    }

    /// The saves for this split of a run, or for no split of it in particular
    /// if it's empty.
    pub fn saves_for<'a>(
        &'a self,
        run: &'a str,
        split: &'a str,
    ) -> impl Iterator<Item = EntryId> + 'a {
        (self.paired.iter())
            .filter(move |paired| paired.pair.run == run && paired.pair.split == split)
            .map(|paired| paired.save)
    }

    /// The run the active save is in.
    pub fn active_run(&self) -> Option<&Pair> {
        let active = self.active_save?;
        Some(&(self.paired.iter().find(|paired| paired.save == active)?).pair)
    }

    /// How many saves a profile of the active game has.
    pub fn saves_in(&self, profile: ProfileId) -> usize {
        (self.finder.iter())
            .filter(|(save, ..)| save.profile() == profile)
            .count()
    }

    /// Saves in the active profile.
    pub fn save_count(&self) -> usize {
        self.nodes.iter().filter(|node| !node.is_folder).count()
    }

    pub(crate) fn of(library: &SaveLibrary, state_dir: PathBuf, characters: &Cache) -> Self {
        let mut view = Self {
            state_dir,
            games: library
                .games()
                .map(|game| {
                    let name = game.name().to_string_lossy().into_owned();
                    GameRow {
                        id: game.id(),
                        known: games::identify(&name, game.save_file_path()),
                        name,
                    }
                })
                .collect(),
            game: library.active_game(),
            problems: library
                .problems()
                .iter()
                .map(crate::organizer::describe_problem)
                .collect(),
            ..Self::default()
        };
        let mut metas = HashMap::new();
        for game in library.games() {
            for profile in game.profiles().into_iter().flatten() {
                view.describe(library, game, profile, characters, &mut metas);
            }
        }
        let Some(game) = view.game.and_then(|id| library.game(id).ok()) else {
            return view;
        };
        view.save_file = game.save_file_path().map(ToOwned::to_owned);
        view.known = view.game_row().and_then(|row| row.known);
        view.read_only = view
            .save_file
            .as_ref()
            .and_then(|file| file.metadata().ok())
            .map(|file| file.permissions().readonly());
        view.profile = game.active_profile();

        let mut finder = Vec::new();
        for profile in game.profiles().into_iter().flatten() {
            let name = profile.name().to_string_lossy().into_owned();
            view.profiles.push(ProfileRow {
                id: profile.id(),
                name: name.clone(),
            });
            let Ok(entries) = library.entries(profile.id()) else {
                continue;
            };
            let shown = view.profile == Some(profile.id());
            if shown {
                view.active_save = entries.active_save();
            }
            // The path to the current folder; `starts[depth]` is its length
            // before the entry at `depth` was added.
            let mut path = String::new();
            let mut starts: Vec<usize> = Vec::new();
            let mut open: Vec<usize> = Vec::new();
            for item in entries.walk(|_| true) {
                let Some(entry) = entries.get(item.id) else {
                    continue;
                };
                if let Some(start) = starts.get(item.depth) {
                    path.truncate(*start);
                }
                starts.truncate(item.depth);
                starts.push(path.len());
                if item.depth > 0 {
                    path.push('/');
                }
                let entry_name = entry.name().to_string_lossy();
                path.push_str(&entry_name);

                if entry.is_file() {
                    finder.push((item.id, path.clone(), name.clone()));
                }
                if shown {
                    let index = view.nodes.len();
                    for closed in open.drain(item.depth.min(open.len())..) {
                        view.nodes[closed].end = index;
                    }
                    view.nodes.push(Node {
                        id: item.id,
                        stored_id: entry.stored_id(),
                        name: entry_name.into_owned(),
                        is_folder: entry.is_folder(),
                        depth: item.depth,
                        parent: open.last().copied(),
                        end: index + 1,
                        meta: metas.remove(&item.id),
                    });
                    open.push(index);
                }
            }
            for closed in open {
                view.nodes[closed].end = view.nodes.len();
            }
        }
        view.index = view
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id, index))
            .collect();
        view.finder_index = Arc::new(
            finder
                .iter()
                .enumerate()
                .map(|(index, (id, ..))| (*id, index))
                .collect(),
        );
        view.finder = Arc::new(finder);
        view
    }

    /// What every save of a profile is about, whether it's shown or not.
    fn describe(
        &mut self,
        library: &SaveLibrary,
        game: &bawa_core::Game,
        profile: &bawa_core::Profile,
        characters: &Cache,
        metas: &mut HashMap<EntryId, Arc<Meta>>,
    ) {
        let Ok(entries) = library.entries(profile.id()) else {
            return;
        };
        let names = [game.name(), profile.name()].map(|name| name.to_string_lossy().into_owned());
        let known = games::identify(&names[0], game.save_file_path()).and_then(|known| known.game);
        self.places.insert(profile.id(), names.into());
        // The runs of the folders around the current entry, and how many
        // there were before the one at each depth.
        let mut around: Vec<(EntryId, Pair)> = Vec::new();
        let mut starts: Vec<usize> = Vec::new();
        for item in entries.walk(|_| true) {
            let id = item.id;
            let Some(entry) = entries.get(id) else {
                continue;
            };
            if let Some(start) = starts.get(item.depth) {
                around.truncate(*start);
            }
            starts.truncate(item.depth);
            starts.push(around.len());
            self.stored
                .extend(entry.stored_id().map(|stored| (id, stored)));
            let read = known.filter(|_| entry.is_file()).and_then(|game| {
                let read = characters.read(game, &entries.path(id)?)?;
                read.last().is_some().then_some(read)
            });
            let meta = (read.is_some() || !entry.metadata().is_empty()).then(|| {
                let meta = Meta::parse(entry.metadata());
                Arc::new(meta.of_character(read.as_ref().and_then(|read| read.last())))
            });
            if entry.is_file() {
                let inherited = around.iter().map(|(holder, pair)| Paired {
                    save: id,
                    holder: *holder,
                    pair: pair.clone(),
                });
                self.paired.extend(inherited);
            }
            let Some(meta) = meta else {
                continue;
            };
            if entry.is_file() {
                let own = (meta.runs.iter())
                    .filter(|pair| !around.iter().any(|(_, other)| other == *pair))
                    .map(|pair| Paired {
                        save: id,
                        holder: id,
                        pair: pair.clone(),
                    });
                self.paired.extend(own);
            } else {
                around.extend(meta.runs.iter().map(|pair| (id, pair.clone())));
            }
            if !meta.note.is_empty() {
                self.notes.push(Noted {
                    entry: id,
                    name: entry.name().to_string_lossy().into_owned(),
                    game: self.places[&profile.id()].0.clone(),
                    text: meta.note.clone(),
                });
            }
            let about = meta.text();
            if !about.is_empty() {
                self.about.insert(id, about);
            }
            for field in meta.fields() {
                add(&mut self.values, field.key, field.value);
            }
            if let Some(name) = meta.field(meta::CHARACTER) {
                add(&mut self.values, meta::CHARACTER, name);
            }
            for tag in &meta.tags {
                add(&mut self.values, meta::TAG_KEY, tag);
            }
            if !meta.links.is_empty() {
                let name = format!(
                    "{} / {}",
                    profile.name().display(),
                    entries.relative_path(id).unwrap_or_default()
                );
                self.linked.extend(meta.links.iter().map(|link| Linked {
                    entry: id,
                    link: link.clone(),
                    name: name.clone(),
                }));
            }
            metas.insert(id, meta);
        }
    }
}

fn add(values: &mut BTreeMap<String, BTreeSet<String>>, key: &str, value: &str) {
    match values.get_mut(key) {
        Some(known) if known.contains(value) => {}
        Some(known) => {
            known.insert(value.to_owned());
        }
        None => {
            values.insert(key.to_owned(), BTreeSet::from([value.to_owned()]));
        }
    }
}
