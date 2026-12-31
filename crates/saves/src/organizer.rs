//! One blocking call per thing the user can do to the library.
use crate::{
    View,
    characters::Cache,
    games::{self, Known},
    import::{self, Source},
    meta::{self, Meta, Setting},
    origin::now,
};
use anyhow::{Context, Result, bail};
use bawa_core::{
    Change, EntryId, Error, GameId, ImportOptions, LoadOrigin, Parent, Position, Problem,
    ProblemKind, ProfileId, SaveLibrary, StoredEntryId,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const V0_STATE: &str = ".state";
const V0_ACTIVE_GAME: &str = "active_game";

/// The keys of a run and of its splits, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunOrder {
    pub run: String,
    pub splits: Vec<String>,
    /// The split being played, if the run's hits are counted.
    pub at: Option<usize>,
}

pub struct Organizer {
    library: SaveLibrary,
    state_dir: PathBuf,
    /// The only folder a game's save file may be written in, if set.
    confined: Option<PathBuf>,
    /// What [`catch_up`](Self::catch_up) found since `take_changes`.
    changed: bool,
    loaded: Option<String>,
    /// The save this one loaded, which [`catch_up`](Self::catch_up) finds too.
    told: Option<String>,
    /// The last split loaded via [`load_split`](Self::load_split), so adjacent
    /// splits sharing a save keep advancing instead of sticking on the first.
    last_split: Option<(String, EntryId, usize)>,
    /// What was loaded since `take_loads`, also by another app.
    loads: Vec<Loaded>,
    /// The save that was loaded last into each game, and when in Unix time in
    /// milliseconds.
    last_loads: HashMap<GameId, (EntryId, i64)>,
    characters: Cache,
}

/// What was put into a game, and which game that is if it's known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub game: Option<&'static str>,
    /// The settings that come with the save, as they were when it was loaded.
    pub settings: Vec<Setting>,
}

/// The settings that came with the save in the game and with the one it
/// replaced, kept beside the latter.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Brought {
    now: Vec<Setting>,
    before: Vec<Setting>,
}

impl Brought {
    fn file(kept: &Path) -> PathBuf {
        kept.with_added_extension("settings.json")
    }

    fn read(kept: &Path) -> Self {
        (fs::read(Self::file(kept)).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Loading works without, so nothing is said if this doesn't. Then there
    /// are none, which is better than those of another save.
    fn write(&self, kept: &Path) {
        let file = Self::file(kept);
        if self.now.is_empty() && self.before.is_empty() {
            let _ = fs::remove_file(file);
            return;
        }
        let staged = file.with_added_extension("new");
        let written = (serde_json::to_vec(self).map_err(std::io::Error::other)).and_then(|bytes| {
            fs::create_dir_all(kept.parent().expect("it's in a folder"))?;
            fs::write(&staged, bytes)?;
            fs::rename(&staged, &file)
        });
        if written.is_err() {
            let _ = fs::remove_file(file);
        }
    }
}

/// What became of the saves of a [`Source`].
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub game: GameId,
    pub copied: usize,
    /// How many were in the library already.
    pub there: usize,
    /// What couldn't be copied, and why.
    pub failed: Vec<(PathBuf, String)>,
}

/// Where the game's save goes before another one is loaded over it.
const BEFORE_LOAD: &str = ".veyveytool-before-load";

/// Where bawa says what was loaded last, as its `format` module describes.
const LOAD_RECORD: &str = ".last-load.json";

/// What bawa locks while it changes the state directory or loads a save.
const LOCK_FILE: &str = ".lock";

/// Whether the state directory was written by bawa 0.1, which can't read it
/// anymore once it's opened by a newer version or by [`Organizer::open`].
pub fn is_v0(state_dir: &Path) -> bool {
    if state_dir.join(".state.json").exists() {
        return false;
    }
    state_dir.join(V0_ACTIVE_GAME).exists() || !v0_files(state_dir).is_empty()
}

/// The `.state` files of games and profiles, relative to the directory.
fn v0_files(state_dir: &Path) -> Vec<PathBuf> {
    let folders = |path: &Path| -> Vec<PathBuf> {
        fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|item| !item.file_name().as_encoded_bytes().starts_with(b"."))
            .map(|item| item.path())
            .filter(|path| path.is_dir())
            .collect()
    };
    let games = folders(state_dir);
    let profiles: Vec<_> = games.iter().flat_map(|game| folders(game)).collect();
    games
        .into_iter()
        .chain(profiles)
        .map(|folder| folder.join(V0_STATE))
        .filter(|file| file.is_file())
        .filter_map(|file| Some(file.strip_prefix(state_dir).ok()?.to_owned()))
        .collect()
}

impl Organizer {
    /// Opens the state directory, creating it if needed. A directory of bawa
    /// 0.1 is upgraded, with a copy of its state files left in
    /// `.bawa-0.1-backup`; ask first, see [`is_v0`].
    pub fn open(state_dir: &Path) -> Result<Self> {
        if is_v0(state_dir) {
            let backup = state_dir.join(".bawa-0.1-backup");
            let mut files = v0_files(state_dir);
            if state_dir.join(V0_ACTIVE_GAME).exists() {
                files.push(V0_ACTIVE_GAME.into());
            }
            for file in files {
                let copy = backup.join(&file);
                fs::create_dir_all(copy.parent().expect("it's in the backup folder"))
                    .context("couldn't back up bawa 0.1's state")?;
                fs::copy(state_dir.join(&file), &copy)
                    .context("couldn't back up bawa 0.1's state")?;
            }
        }
        let mut organizer = Self {
            library: SaveLibrary::open(state_dir)?,
            state_dir: state_dir.to_owned(),
            confined: None,
            changed: false,
            loaded: None,
            told: None,
            last_split: None,
            loads: Vec::new(),
            last_loads: HashMap::new(),
            characters: Cache::default(),
        };
        organizer.read_all()?;
        Ok(organizer)
    }

    /// Reads every profile, so links and searches cover all of them.
    fn read_all(&mut self) -> Result<()> {
        let games: Vec<_> = self.library.games().map(|game| game.id()).collect();
        for game in games {
            self.read_game(game)?;
        }
        Ok(())
    }

    fn read_game(&mut self, game: GameId) -> Result<()> {
        self.library.read_game(game)?;
        let profiles: Vec<_> = (self.library.game(game)?.profiles().into_iter().flatten())
            .filter(|profile| !profile.is_read())
            .map(|profile| profile.id())
            .collect();
        for profile in profiles {
            self.library.read_profile(profile)?;
        }
        Ok(())
    }

    pub fn view(&self) -> View {
        let mut view = View::of(&self.library, self.state_dir.clone(), &self.characters);
        view.can_undo_load = (view.game)
            .and_then(|game| self.library.game(game).ok()?.save_file_path())
            .map(|file| self.before_load(file))
            .is_some_and(|kept| kept.exists());
        view
    }

    /// Never write a game's save file outside `folder`, whatever the library
    /// says, so a demo can't touch a real one.
    pub fn confine(&mut self, folder: PathBuf) {
        self.confined = Some(folder);
    }

    /// The game's save file as it is set now, also by another app, if it may
    /// be written.
    fn writable_save_file(&mut self, game: GameId) -> Result<PathBuf> {
        self.read_game(game)?;
        let file = self
            .library
            .game(game)?
            .save_file_path()
            .context("choose the game's save file first")?
            .to_owned();
        let real = real_path(&file)?;
        if let Some(folder) = &self.confined
            && !real.starts_with(real_path(folder)?)
        {
            bail!("{} is a real save file", file.display());
        }
        if real.starts_with(real_path(&self.state_dir)?) {
            bail!("{} is one of the organizer's saves", file.display());
        }
        Ok(file)
    }

    /// Where `file` is kept when a save is loaded over it. The name is made
    /// from its path, so it never goes back over another file.
    fn before_load(&self, file: &Path) -> PathBuf {
        let mut name = file.file_name().unwrap_or_default().to_owned();
        name.push(format!(
            "-{:016x}",
            fnv(file.as_os_str().as_encoded_bytes())
        ));
        self.state_dir.join(BEFORE_LOAD).join(name)
    }

    /// Keeps other windows and bawa from loading or changing anything until
    /// it's dropped. The library takes the same lock for what it reads or
    /// writes on disk, so nothing of that may be called meanwhile.
    fn lock(&self) -> Result<fs::File> {
        let path = self.state_dir.join(LOCK_FILE);
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .with_context(|| format!("couldn't open {}", path.display()))?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(fs::TryLockError::WouldBlock) if start.elapsed() < Duration::from_secs(3) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(fs::TryLockError::WouldBlock) => {
                    bail!("another app is busy with the saves; try again")
                }
                // The library does without there too.
                Err(fs::TryLockError::Error(error))
                    if error.kind() == std::io::ErrorKind::Unsupported =>
                {
                    return Ok(file);
                }
                Err(fs::TryLockError::Error(error)) => {
                    return Err(error).with_context(|| format!("couldn't lock {}", path.display()));
                }
            }
        }
    }

    /// Keep a copy of the game's save, whole or not at all.
    fn keep(&self, file: &Path, kept: &Path) -> Result<()> {
        let staged = kept.with_added_extension("new");
        let keep = || {
            fs::create_dir_all(kept.parent().expect("it's in a folder"))?;
            fs::copy(file, &staged)?;
            set_writable(&staged)?;
            fs::rename(&staged, kept)
        };
        keep().with_context(|| format!("couldn't keep a copy of {}", file.display()))
    }

    /// Swap the game's save with the one the last load replaced.
    pub fn undo_load(&mut self) -> Result<()> {
        let game = self.game()?;
        let file = self.writable_save_file(game)?;
        let _lock = self.lock()?;
        let kept = self.before_load(&file);
        if !kept.exists() {
            bail!("nothing was loaded yet");
        }
        let current = free_name(&kept);
        let source = fs::File::open(&kept).context("couldn't read the save that was replaced")?;
        let unlock = self.was_read_only(game).then_some(false);
        self.keep(&file, &current)?;
        let written = write_save(source, &file, Some(&current), unlock)?;
        promote(&current, &kept)?;
        written?;
        let brought = Brought::read(&kept);
        let brought = Brought {
            now: brought.before,
            before: brought.now,
        };
        brought.write(&kept);
        // It's none of the library's.
        self.last_loads.remove(&game);
        self.loads.push(Loaded {
            game: self.known_id(game),
            settings: brought.now,
        });
        Ok(())
    }

    fn known_id(&self, game: GameId) -> Option<&'static str> {
        let game = self.library.game(game).ok()?;
        games::identify(&game.name().to_string_lossy(), game.save_file_path())?.game
    }

    /// What a save changes in the game: its own settings and those of the
    /// folders it's in.
    pub fn settings(&self, save: EntryId) -> Vec<Setting> {
        let Ok(entries) = self.library.entries(save.profile()) else {
            return Vec::new();
        };
        let around: Vec<_> = std::iter::successors(Some(save), |id| entries.parent(*id))
            .filter_map(|id| Some(Meta::parse(entries.get(id)?.metadata()).settings))
            .collect();
        (meta::effective(around.iter().map(Vec::as_slice)).into_iter())
            .map(|(_, setting)| setting.clone())
            .collect()
    }

    fn was_loaded(&mut self, save: EntryId, settings: Vec<Setting>) {
        let game = self.game_of(save.profile()).ok();
        if let Some(game) = game {
            self.last_loads.insert(game, (save, now()));
        }
        self.loads.push(Loaded {
            game: game.and_then(|game| self.known_id(game)),
            settings,
        });
    }

    /// Another app or window loaded it. What that replaced is only kept by
    /// windows of this app, which have written this already.
    fn was_loaded_elsewhere(&mut self, save: EntryId) {
        let settings = self.settings(save);
        let file = (self.game_of(save.profile()).ok())
            .and_then(|game| self.library.game(game).ok()?.save_file_path());
        if let Some(file) = file {
            let kept = self.before_load(file);
            let mut brought = Brought::read(&kept);
            if brought.now != settings {
                brought.now.clone_from(&settings);
                brought.write(&kept);
            }
        }
        self.was_loaded(save, settings);
    }

    /// The save that was loaded last into the game with this id, and when.
    pub(crate) fn last_load(&self, game: &str) -> Option<(EntryId, i64)> {
        let loads = self.last_loads.iter();
        let its = loads.filter(|(id, _)| self.known_id(**id) == Some(game));
        its.map(|(_, load)| *load).max_by_key(|(_, at)| *at)
    }

    pub(crate) fn library(&self) -> &SaveLibrary {
        &self.library
    }

    pub(crate) fn characters(&self) -> &Cache {
        &self.characters
    }

    /// What was loaded since the last call, oldest first.
    pub fn take_loads(&mut self) -> Vec<Loaded> {
        std::mem::take(&mut self.loads)
    }

    /// The folder that holds the library.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.state_dir
    }

    /// Where an entry is on disk.
    pub fn path(&self, entry: EntryId) -> Option<PathBuf> {
        self.library.entries(entry.profile()).ok()?.path(entry)
    }

    pub fn watch(&mut self, wake: impl FnMut() + Send + 'static) -> Result<()> {
        Ok(self.library.watch(wake)?)
    }

    /// Catch up with changes made by bawa or in a file manager; `None` if
    /// another process is busy with the directory, to try again later.
    pub fn catch_up(&mut self) -> Result<Option<()>> {
        // Tracking makes the library compare all of itself around every
        // operation, so it's only on for changes that aren't known already.
        self.library.track_changes(true);
        let result = self.library.catch_up();
        let mut observed = None;
        for change in self.library.drain_changes() {
            self.changed = true;
            if let Change::SaveLoaded {
                save,
                origin: LoadOrigin::Observed,
            } = change
            {
                let name = save.name.to_string_lossy().into_owned();
                if self.told.take().as_ref() != Some(&name) {
                    self.loaded = Some(name);
                    observed = Some(save.id);
                }
            }
        }
        self.library.track_changes(false);
        if let Some(save) = observed {
            self.was_loaded_elsewhere(save);
        }
        let result = match result {
            Err(Error::Busy) => return Ok(None),
            Err(Error::CatchUpFailed { failed }) => {
                let text: Vec<_> = failed.iter().map(|error| describe(error)).collect();
                Err(anyhow::anyhow!(text.join("; ")))
            }
            result => Ok(result?),
        };
        self.read_new()?;
        result.map(Some)
    }

    /// Games and profiles that showed up are listed, but not read yet.
    fn read_new(&mut self) -> Result<()> {
        let unread: Vec<_> = self
            .library
            .games()
            .filter(|game| {
                game.profiles()
                    .is_none_or(|mut profiles| profiles.any(|profile| !profile.is_read()))
            })
            .map(|game| game.id())
            .collect();
        for game in unread {
            self.read_game(game)?;
        }
        Ok(())
    }

    /// Whether catching up found changes since the last call, and the save
    /// another app loaded meanwhile.
    pub fn take_changes(&mut self) -> (bool, Option<String>) {
        (std::mem::take(&mut self.changed), self.loaded.take())
    }

    fn game(&self) -> Result<GameId> {
        self.library.active_game().context("add a game first")
    }

    fn profile(&self) -> Result<ProfileId> {
        self.library
            .game(self.game()?)?
            .active_profile()
            .context("add a profile first")
    }

    fn game_of(&self, profile: ProfileId) -> Result<GameId> {
        self.library
            .games()
            .find(|game| {
                game.profiles()
                    .is_some_and(|mut profiles| profiles.any(|p| p.id() == profile))
            })
            .map(|game| game.id())
            .context("the profile no longer exists")
    }

    /// Copy a save over the game's. That becomes read-only for a save that's
    /// to stay as it is, and no longer is after such a save; otherwise it
    /// keeps being what it was.
    ///
    /// bawa's own `load` reads again where the game's save is and can't be
    /// told which file is meant. So the copy is made here, to the file that
    /// was checked and kept, whatever another app sets meanwhile.
    pub fn load(&mut self, save: EntryId, mark_active: bool) -> Result<String> {
        let game = self.game_of(save.profile())?;
        let file = self.writable_save_file(game)?;
        self.library.read_profile(save.profile())?;
        let entries = self.library.entries(save.profile())?;
        let entry = entries.get(save).context("the save no longer exists")?;
        let name = entry.name().to_string_lossy().into_owned();
        let stays = Meta::parse(entry.metadata()).read_only;
        let read_only = if stays && self.can_be_read_only(game, &file)? {
            Some(true)
        } else {
            self.was_read_only(game).then_some(false)
        };
        let settings = self.settings(save);
        let lock = self.lock()?;
        let source = self.path(save).context("the save no longer exists")?;
        let source = fs::File::open(source).with_context(|| format!("couldn't read {name}"))?;
        let kept = self.before_load(&file);
        // Until the save is loaded, what the last load replaced stays there.
        let replaced = file.exists().then(|| free_name(&kept));
        if let Some(replaced) = &replaced {
            self.keep(&file, replaced)?;
        }
        let written = write_save(source, &file, replaced.as_deref(), read_only)?;
        self.last_split = None;
        match &replaced {
            Some(replaced) => {
                promote(replaced, &kept)?;
            }
            // What was kept is from an earlier load, not what this one replaced.
            None => {
                let _ = fs::remove_file(&kept);
            }
        }
        let before = Brought::read(&kept).now;
        let brought = Brought {
            now: settings,
            before: if replaced.is_some() {
                before
            } else {
                Vec::new()
            },
        };
        brought.write(&kept);
        // Up to 0.5.5 it was kept under the game's name.
        let _ = fs::remove_file(kept.with_file_name(self.library.game(game)?.name()));
        if self.tell_others(save).is_some() {
            self.told = Some(name.clone());
        }
        drop(lock);
        written?;
        self.was_loaded(save, brought.now);
        if mark_active {
            self.library
                .set_active_save(save)
                .with_context(|| format!("{name} was loaded, but not made the active save"))?;
        }
        Ok(name)
    }

    fn can_be_read_only(&self, game: GameId, file: &Path) -> Result<bool> {
        let name = self.library.game(game)?.name().to_string_lossy();
        Ok(games::identify(&name, Some(file)).is_none_or(|known| known.read_only))
    }

    /// Whether the save that was loaded before is one that made the game's
    /// file read-only.
    fn was_read_only(&self, game: GameId) -> bool {
        let active = self.library.game(game).ok().and_then(|game| {
            let entries = self.library.entries(game.active_profile()?).ok()?;
            let entry = entries.get(entries.active_save()?)?;
            Some(Meta::parse(entry.metadata()).read_only)
        });
        active == Some(true)
    }

    /// Write bawa's load record, so bawa and other windows can say what was
    /// loaded. Only a hint, which nothing depends on.
    fn tell_others(&self, save: EntryId) -> Option<()> {
        let record = self.state_dir.join(LOAD_RECORD);
        let sequence = fs::read(&record)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|previous| previous.get("sequence")?.as_u64())
            .map_or(1, |sequence| sequence.wrapping_add(1));
        let game = self.library.game(self.game_of(save.profile()).ok()?).ok()?;
        let profile = self.library.profile(save.profile()).ok()?;
        let folder = self.state_dir.join(game.name()).join(profile.name());
        let path = self.path(save)?;
        let parts: Option<Vec<_>> = path
            .strip_prefix(folder)
            .ok()?
            .iter()
            .map(|part| part.to_str())
            .collect();
        let content = serde_json::json!({
            "version": { "major": 1, "minor": 0 },
            "sequence": sequence,
            "game": game.name().to_str()?,
            "profile": profile.name().to_str()?,
            "save": parts?.join("/"),
        });
        let staged = record.with_added_extension("new");
        fs::write(&staged, serde_json::to_vec_pretty(&content).ok()?).ok()?;
        fs::rename(&staged, &record).ok()
    }

    pub fn load_active(&mut self) -> Result<(EntryId, String)> {
        let profile = self.profile()?;
        let save = self
            .library
            .entries(profile)?
            .active_save()
            .context("no save is active")?;
        Ok((save, self.load(save, false)?))
    }

    /// Load the save `step` places from the active one, in tree order.
    pub fn load_beside(&mut self, step: isize) -> Result<(EntryId, String)> {
        let entries = self.library.entries(self.profile()?)?;
        let saves: Vec<_> = entries
            .iter()
            .filter(|id| entries.get(*id).is_some_and(|entry| entry.is_file()))
            .collect();
        if saves.is_empty() {
            bail!("the profile has no saves");
        }
        let at = entries
            .active_save()
            .and_then(|active| saves.iter().position(|save| *save == active));
        let next = match at {
            Some(at) => (at as isize + step).rem_euclid(saves.len() as isize) as usize,
            None => 0,
        };
        let save = saves[next];
        Ok((save, self.load(save, true)?))
    }

    /// Load the first save for the split this many after the active save's in
    /// a run, over splits without a save.
    pub fn load_split(&mut self, order: &RunOrder, step: isize) -> Result<(EntryId, String)> {
        let view = self.view();
        let split_of = |id: EntryId| {
            (view.paired.iter())
                .filter(|paired| paired.save == id && paired.pair.run == order.run)
                .find_map(|paired| (order.splits.iter()).position(|key| *key == paired.pair.split))
        };
        let shown: HashSet<_> = view.finder.iter().map(|(id, ..)| *id).collect();
        let first: Vec<_> = (order.splits.iter())
            .map(|split| {
                view.saves_for(&order.run, split)
                    .find(|id| shown.contains(id))
            })
            .collect();
        let count = first.len() as isize;
        let at = match (&self.last_split, view.active_save) {
            (Some((run, save, at)), Some(active))
                if run == &order.run && *save == active && *at < first.len() =>
            {
                Some(*at as isize)
            }
            _ => view.active_save.and_then(split_of).map(|at| at as isize),
        };
        let next = match at {
            Some(at) => (1..=count).find_map(|far| {
                let idx = (at + step * far).rem_euclid(count) as usize;
                first[idx].map(|save| (idx, save))
            }),
            None => first
                .iter()
                .enumerate()
                .find_map(|(idx, save)| Some((idx, (*save)?))),
        };
        let (next_idx, save) = next.context("no save is for a split of this run")?;
        if view.profile != Some(save.profile()) {
            self.set_profile(save.profile())?;
        }
        let name = self.load(save, true)?;
        self.last_split = Some((order.run.clone(), save, next_idx));
        Ok((save, name))
    }

    /// Load the save for the split being played: the active one if it's for
    /// that split, or else the first.
    pub fn load_here(&mut self, order: &RunOrder) -> Result<(EntryId, String)> {
        let at = order.at.context("the run hasn't started")?;
        let split = order.splits.get(at).context("the run is complete")?;
        let view = self.view();
        let saves: Vec<_> = view.saves_for(&order.run, split).collect();
        let save = (view.active_save.filter(|active| saves.contains(active)))
            .or_else(|| saves.first().copied())
            .context("no save is for the current split")?;
        if view.profile != Some(save.profile()) {
            self.set_profile(save.profile())?;
        }
        let name = self.load(save, true)?;
        self.last_split = Some((order.run.clone(), save, at));
        Ok((save, name))
    }

    pub fn load_random(&mut self) -> Result<(EntryId, String)> {
        let entries = self.library.entries(self.profile()?)?;
        let saves = entries
            .iter()
            .filter(|id| entries.get(*id).is_some_and(|entry| entry.is_file()));
        let save =
            fastrand::choice(saves.collect::<Vec<_>>()).context("the profile has no saves")?;
        Ok((save, self.load(save, true)?))
    }

    pub fn mark(&mut self, save: EntryId) -> Result<()> {
        Ok(self.library.set_active_save(save)?)
    }

    /// Copy the game's save in at `at`, or at the end of the active profile.
    pub fn import(
        &mut self,
        at: Option<Position>,
        metadata: Map<String, Value>,
        make_active: bool,
    ) -> Result<EntryId> {
        let at = match at {
            Some(at) => at,
            None => Position::Last(Parent::Profile(self.profile()?)),
        };
        let save = self
            .library
            .import_save_with(at, ImportOptions::new().metadata(metadata))?;
        if make_active {
            self.library.set_active_save(save)?;
        }
        Ok(save)
    }

    pub fn replace(
        &mut self,
        save: EntryId,
        snapshot: Option<&crate::meta::Snapshot>,
    ) -> Result<()> {
        self.library.replace_save(save)?;
        // Facts about the old contents would be wrong now.
        self.library.update_metadata(save, |map| {
            map.remove(crate::meta::FOUGHT);
            match snapshot {
                Some(snapshot) => crate::meta::set_snapshot(map, snapshot),
                None => {
                    map.remove(crate::meta::SNAPSHOT);
                }
            }
        })?;
        Ok(())
    }

    pub fn rename(&mut self, entry: EntryId, name: &str) -> Result<()> {
        Ok(self.library.rename_entry(entry, name.trim())?)
    }

    pub fn delete(&mut self, entries: Vec<EntryId>) -> Result<()> {
        self.library.delete_entries(entries).map_err(explain)
    }

    pub fn create_folder(&mut self, at: Parent, name: &str) -> Result<EntryId> {
        Ok(self
            .library
            .create_folder(Position::Last(at), name.trim())?)
    }

    /// Move entries, each under a free name if there's one of its name already:
    /// imports are all called after the game's save.
    pub fn move_entries(&mut self, entries: Vec<EntryId>, to: Position) -> Result<()> {
        for (entry, name) in new_names(&self.view(), &entries, to) {
            self.rename(entry, &name)?;
        }
        self.library.move_entries(entries, to).map_err(explain)
    }

    pub fn update_metadata(
        &mut self,
        entry: EntryId,
        change: impl FnOnce(&mut Map<String, Value>),
    ) -> Result<StoredEntryId> {
        Ok(self.library.update_metadata(entry, change)?)
    }

    pub fn set_game(&mut self, game: GameId) -> Result<()> {
        Ok(self.library.set_active_game(game)?)
    }

    /// Show a profile, and its game.
    pub fn set_profile(&mut self, profile: ProfileId) -> Result<()> {
        let game = self.game_of(profile)?;
        if self.library.active_game() != Some(game) {
            self.library.set_active_game(game)?;
        }
        if self.library.game(game)?.active_profile() != Some(profile) {
            self.library.set_active_profile(profile)?;
        }
        Ok(())
    }

    /// Add a game with a first profile, so saves can be imported right away.
    pub fn create_game(&mut self, name: &str, save_file: &Path) -> Result<GameId> {
        let game = self.library.create_game(name.trim(), save_file)?;
        self.library.set_active_game(game)?;
        let profile = self.library.create_profile(game, "Main")?;
        self.library.set_active_profile(profile)?;
        Ok(game)
    }

    pub fn rename_game(&mut self, game: GameId, name: &str) -> Result<()> {
        Ok(self.library.rename_game(game, name.trim())?)
    }

    /// Delete a game with every save in it.
    pub fn delete_game(&mut self, game: GameId) -> Result<()> {
        self.library.delete_game(game)?;
        let next = self.library.games().next().map(|game| game.id());
        if let (None, Some(next)) = (self.library.active_game(), next) {
            self.library.set_active_game(next)?;
        }
        Ok(())
    }

    /// Whether it's known where the game keeps its save.
    pub fn has_save_file(&self, game: GameId) -> bool {
        let game = self.library.game(game).ok();
        game.is_some_and(|game| game.save_file_path().is_some())
    }

    pub fn set_save_file(&mut self, game: GameId, file: &Path) -> Result<()> {
        Ok(self.library.set_save_file_path(game, file)?)
    }

    pub fn create_profile(&mut self, name: &str) -> Result<ProfileId> {
        let profile = self.library.create_profile(self.game()?, name.trim())?;
        self.library.set_active_profile(profile)?;
        Ok(profile)
    }

    pub fn rename_profile(&mut self, profile: ProfileId, name: &str) -> Result<()> {
        Ok(self.library.rename_profile(profile, name.trim())?)
    }

    /// Delete a profile with every save in it.
    pub fn delete_profile(&mut self, profile: ProfileId) -> Result<()> {
        let game = self.game_of(profile)?;
        self.library.delete_profile(profile)?;
        self.activate_first_profile(game)
    }

    fn activate_first_profile(&mut self, game: GameId) -> Result<()> {
        let row = self.library.game(game)?;
        let first = row
            .profiles()
            .and_then(|mut profiles| profiles.next())
            .map(|profile| profile.id());
        if let (None, Some(first)) = (row.active_profile(), first) {
            self.library.set_active_profile(first)?;
        }
        Ok(())
    }

    /// Keep the game from saving over its save file, or let it again.
    pub fn set_read_only(&mut self, read_only: bool) -> Result<()> {
        let game = self.game()?;
        let file = &self.writable_save_file(game)?;
        let game = self.library.game(game)?;
        let known = games::identify(&game.name().to_string_lossy(), Some(file));
        if let Some(known) = known.filter(|known| read_only && !known.read_only) {
            bail!("{} doesn't run with a read-only save", known.name);
        }
        set_read_only(file, read_only)
    }

    /// Import several sources, each as far as it goes, calling `progress` with
    /// the number of saves done and how many there are. A library without
    /// games opens the one that was selected in the other organizer.
    pub fn import_sources(
        &mut self,
        sources: &mut [Source],
        stop: &AtomicBool,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<Vec<Result<Imported>>> {
        let is_new = self.library.active_game().is_none();
        // They may have changed since they were found.
        sources.iter_mut().for_each(Source::read);
        let total = sources.iter().map(Source::saves).sum();
        let mut done = 0;
        let mut results: Vec<Result<Imported>> = Vec::new();
        progress(done, total);
        for source in &*sources {
            let result = match &source.problem {
                _ if stop.load(Ordering::Relaxed) => Err(stopped()),
                Some(problem) => Err(anyhow::anyhow!(problem.clone())),
                None => self.import_source(source, stop, |saves| progress(done + saves, total)),
            };
            done += source.saves();
            if !stop.load(Ordering::Relaxed) {
                progress(done, total);
            }
            results.push(result);
        }
        let games = sources.iter().zip(&results);
        let opened = games
            .filter_map(|(source, result)| Some((source.selected, result.as_ref().ok()?.game)))
            .reduce(|first, next| if next.0 && !first.0 { next } else { first });
        if let (true, Some((_, game))) = (is_new, opened) {
            self.set_game(game)?;
        }
        Ok(results)
    }

    /// Import another organizer's saves, calling `progress` with the number of
    /// saves done. What can't be read is left out; an error that would keep
    /// any other save from being copied ends it.
    pub fn import_source(
        &mut self,
        source: &Source,
        stop: &AtomicBool,
        mut progress: impl FnMut(usize),
    ) -> Result<Imported> {
        let game = self.game_for(source)?;
        let folder = self.state_dir.join(self.library.game(game)?.name());
        let mut done = Imported {
            game,
            copied: 0,
            there: 0,
            failed: Vec::new(),
        };
        let mut result = Ok(());
        'profiles: for profile in &source.profiles {
            if stop.load(Ordering::Relaxed) {
                result = Err(stopped());
                break;
            }
            let name = match self.profile_called(game, &profile.name)? {
                Some(profile) => self.library.profile(profile)?.name().to_owned(),
                None => {
                    self.library.create_profile(game, &profile.name)?;
                    profile.name.clone().into()
                }
            };
            let folder = folder.join(name);
            import::remove_cut_off(profile, &folder);
            for file in &profile.files {
                if stop.load(Ordering::Relaxed) {
                    result = Err(stopped());
                    break 'profiles;
                }
                match import::copy(file, &folder) {
                    Ok(true) => done.copied += 1,
                    Ok(false) => done.there += 1,
                    // What was copied so far stays, and importing again
                    // carries on from there.
                    Err(error) if import::is_final(&error) || !folder.is_dir() => {
                        let here = done.copied + done.there;
                        result = Err(match import::is_full(&error) {
                            true => anyhow::anyhow!(
                                "the disk is full, {here} of {} saves are here",
                                source.saves()
                            ),
                            false => error,
                        });
                        break 'profiles;
                    }
                    Err(error) => done.failed.push((file.from.clone(), format!("{error:#}"))),
                }
                progress(done.copied + done.there + done.failed.len());
            }
        }
        self.finish_import(source, game)?;
        result.map(|()| done)
    }

    /// The profile with this name, as the file system tells names apart.
    fn profile_called(&self, game: GameId, name: &str) -> Result<Option<ProfileId>> {
        let mut profiles = self.library.game(game)?.profiles().into_iter().flatten();
        Ok(profiles
            .find(|profile| same_name(&profile.name().to_string_lossy(), name))
            .map(|profile| profile.id()))
    }

    /// The game to import into, which is added if it isn't there.
    fn game_for(&mut self, source: &Source) -> Result<GameId> {
        // A game named by the user keeps its name, whatever its save file.
        let known = games::identify(&source.game, None);
        let name = import::clean(&known.map_or_else(|| source.game.clone(), Known::folder_name));
        let rows = || {
            (self.library.games()).map(|game| (game, game.name().to_string_lossy().into_owned()))
        };
        let mut found: Vec<_> = rows()
            .filter(|(_, other)| {
                !source.game.is_empty()
                    && (same_name(other, &name) || same_name(other, &source.game))
            })
            .map(|(game, _)| game)
            .collect();
        if found.is_empty() {
            found = rows()
                .filter_map(|(game, name)| {
                    let other = games::identify(&name, game.save_file_path())?.name;
                    let fits = known.is_some_and(|known| known.name == other)
                        || source.fits.contains(&other);
                    fits.then_some(game)
                })
                .collect();
        }
        let is_open = |game: &&&bawa_core::Game| Some(game.id()) == self.library.active_game();
        if let Some(game) = found.iter().find(is_open).or(found.first()) {
            let (id, has_file) = (game.id(), game.save_file_path().is_some());
            if let (false, Some(file)) = (has_file, &source.save_file) {
                self.library.set_save_file_path(id, file)?;
            }
            return Ok(id);
        }
        if source.game.is_empty() {
            bail!("choose the game these saves are for");
        }
        match &source.save_file {
            Some(file) if file.is_absolute() => Ok(self.library.create_game(&name, file)?),
            // The saves are here all the same, and it can be chosen later.
            _ => {
                bawa_core::validate_name(&name)?;
                fs::create_dir(self.state_dir.join(&name))
                    .with_context(|| format!("couldn't create {name}"))?;
                self.library.read_games()?;
                let game = (self.library.games())
                    .find(|game| game.name().to_string_lossy() == name)
                    .map(|game| game.id())
                    .with_context(|| format!("couldn't add {name}"))?;
                self.read_game(game)?;
                Ok(game)
            }
        }
    }

    fn finish_import(&mut self, source: &Source, game: GameId) -> Result<()> {
        self.library.read_game(game)?;
        let named =
            |name: &str| (source.profiles.iter()).any(|profile| same_name(&profile.name, name));
        let profiles: Vec<_> = (self.library.game(game)?.profiles().into_iter().flatten())
            .filter(|profile| named(&profile.name().to_string_lossy()))
            .map(|profile| profile.id())
            .collect();
        for profile in profiles {
            self.library.read_profile(profile)?;
            self.folders_first(profile)?;
        }
        let selected = match &source.selected_profile {
            Some(name) => self.profile_called(game, name)?,
            None => None,
        };
        let row = self.library.game(game)?;
        if let (None, Some(selected)) = (row.active_profile(), selected) {
            self.library.set_active_profile(selected)?;
        }
        self.activate_first_profile(game)?;
        if self.library.active_game().is_none() {
            self.library.set_active_game(game)?;
        }
        Ok(())
    }

    /// Other organizers list folders before saves. Folders only move within a
    /// profile nobody has ordered yet.
    fn folders_first(&mut self, profile: ProfileId) -> Result<()> {
        let entries = self.library.entries(profile)?;
        if entries
            .iter()
            .any(|id| entries.get(id).is_some_and(|e| e.stored_id().is_some()))
        {
            return Ok(());
        }
        let parents = std::iter::once(None).chain(
            entries
                .iter()
                .filter(|id| entries.get(*id).is_some_and(|entry| entry.is_folder()))
                .map(Some),
        );
        let mut moves = Vec::new();
        for parent in parents {
            let children: Vec<_> = match parent {
                Some(folder) => entries.children(folder).collect(),
                None => entries.top_level().collect(),
            };
            let is_folder = |id: &EntryId| entries.get(*id).is_some_and(|e| e.is_folder());
            if children.is_sorted_by_key(|id| !is_folder(id)) {
                continue;
            }
            let parent = parent.map_or(Parent::Profile(profile), Parent::Folder);
            let folders: Vec<_> = children.into_iter().filter(is_folder).collect();
            moves.push((folders, Position::First(parent)));
        }
        for (folders, to) in moves {
            self.library.move_entries(folders, to)?;
        }
        Ok(())
    }
}

fn stopped() -> anyhow::Error {
    anyhow::anyhow!("the import was stopped")
}

fn same_name(a: &str, b: &str) -> bool {
    a == b || cfg!(windows) && a.to_lowercase() == b.to_lowercase()
}

/// Write `source` into the game's save `file`, which stays the same file for
/// the game and as read-only as it was, unless `read_only` says what it
/// becomes. `good` is a copy of what it holds.
///
/// Fails when `file` still, or again, holds what it did, or `good` was kept
/// for the user; the outer result says so. The inner one fails when `file`
/// was written but isn't read-only again.
fn write_save(
    mut source: fs::File,
    file: &Path,
    good: Option<&Path>,
    read_only: Option<bool>,
) -> Result<Result<()>> {
    let locked = is_read_only(file) == Some(true);
    let lock = |read_only| {
        if locked {
            set_read_only(file, read_only)
        } else {
            Ok(())
        }
    };
    if let Err(error) = lock(false) {
        if let Some(good) = good {
            let _ = fs::remove_file(good);
        }
        return Err(error);
    }
    let written = overwrite(&mut source, file).map_err(|error| match good {
        Some(good) => put_back(error, good, file),
        None => {
            let _ = fs::remove_file(file);
            error
        }
    });
    let locked = match read_only {
        Some(read_only) if written.is_ok() => set_read_only(file, read_only),
        _ => lock(true),
    };
    written.map(|()| locked)
}

fn overwrite(source: &mut fs::File, to: &Path) -> Result<()> {
    let mut copy = || {
        let mut target = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(to)?;
        std::io::copy(source, &mut target)?;
        target.sync_all()
    };
    copy().with_context(|| format!("couldn't write {}", to.display()))
}

/// A name next to `kept` for a copy that isn't in its place yet. It is never
/// one that is in use: a copy that couldn't be put back stays under its name.
fn free_name(kept: &Path) -> PathBuf {
    (1..)
        .map(|number| kept.with_added_extension(format!("replaced-{number}")))
        .find(|path| !path.exists())
        .expect("some number is free")
}

/// Make `copy` what undoing the load brings back.
fn promote(copy: &Path, kept: &Path) -> Result<()> {
    fs::rename(copy, kept).with_context(|| {
        format!(
            "the save was loaded, but undoing that won't work; what it replaced is kept in {}",
            copy.display()
        )
    })
}

/// Write `good` over the game's save again after `error` left it unfinished,
/// and remove it. If that fails too, it stays where it is.
fn put_back(error: anyhow::Error, good: &Path, file: &Path) -> anyhow::Error {
    let restored = fs::File::open(good)
        .map_err(anyhow::Error::from)
        .and_then(|mut good| overwrite(&mut good, file));
    if restored.is_ok() {
        let _ = fs::remove_file(good);
        return error.context("the game's save was put back");
    }
    error.context(format!("the game's save is kept in {}", good.display()))
}

/// Where a write to `path` ends up, also when the file isn't there yet.
fn real_path(path: &Path) -> Result<PathBuf> {
    let mut path = path.to_owned();
    // As many links as Linux follows.
    for _ in 0..40 {
        if let Ok(real) = path.canonicalize() {
            return Ok(real);
        }
        // Writing to a link that leads nowhere makes what it points to.
        if let Ok(target) = fs::read_link(&path) {
            path = path.parent().unwrap_or(Path::new("/")).join(target);
            continue;
        }
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            break;
        };
        return Ok(real_path(folder)?.join(name));
    }
    bail!("can't tell where {} is", path.display())
}

/// FNV-1a, the same in every version.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn set_writable(file: &Path) -> std::io::Result<()> {
    if is_read_only(file) == Some(true) {
        set_read_only(file, false).map_err(std::io::Error::other)?;
    }
    Ok(())
}

fn is_read_only(file: &Path) -> Option<bool> {
    Some(file.metadata().ok()?.permissions().readonly())
}

fn set_read_only(file: &Path, read_only: bool) -> Result<()> {
    let change = || {
        let mut permissions = file.metadata()?.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = permissions.mode();
            permissions.set_mode(if read_only {
                mode & !0o222
            } else {
                mode | 0o200
            });
        }
        #[cfg(not(unix))]
        permissions.set_readonly(read_only);
        fs::set_permissions(file, permissions)
    };
    change().with_context(|| format!("couldn't change {}", file.display()))
}

/// Say what kept each entry from being changed.
/// The entries that need another name to be moved there, and which.
fn new_names(view: &View, entries: &[EntryId], to: Position) -> Vec<(EntryId, String)> {
    let folder = match to {
        Position::First(Parent::Profile(_)) | Position::Last(Parent::Profile(_)) => None,
        Position::First(Parent::Folder(folder)) | Position::Last(Parent::Folder(folder)) => {
            view.position(folder)
        }
        Position::Before(entry) | Position::After(entry) => {
            view.node(entry).and_then(|node| node.parent)
        }
    };
    // Names that only differ in case are one on some disks.
    let taken_in = |folder: Option<usize>| {
        (view.nodes.iter())
            .filter(move |node| node.parent == folder)
            .map(|node| node.name.to_lowercase())
    };
    let mut taken: HashSet<String> = taken_in(folder).collect();
    let mut renamed = Vec::new();
    for entry in entries {
        let Some(node) = view.node(*entry).filter(|node| node.parent != folder) else {
            continue;
        };
        let mut above = node.parent;
        let goes_along = std::iter::from_fn(|| {
            let node = &view.nodes[above?];
            above = node.parent;
            Some(node.id)
        })
        .any(|above| entries.contains(&above));
        if goes_along || taken.insert(node.name.to_lowercase()) {
            continue;
        }
        let (stem, extension) = match node.name.rfind('.') {
            Some(dot) if dot > 0 && !node.is_folder => node.name.split_at(dot),
            _ => (node.name.as_str(), ""),
        };
        // `a (2)` goes on with `a (3)`, not with `a (2) (2)`.
        let stem = (stem.strip_suffix(')'))
            .and_then(|stem| stem.rsplit_once(" ("))
            .filter(|(_, number)| {
                !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
            })
            .map_or(stem, |(stem, _)| stem);
        // It's still where it was when it's renamed.
        let beside: HashSet<String> = taken_in(node.parent).collect();
        let free = (2..)
            .map(|number| format!("{stem} ({number}){extension}"))
            .find(|name| {
                let name = name.to_lowercase();
                !beside.contains(&name) && !taken.contains(&name)
            });
        if let Some(name) = free {
            taken.insert(name.to_lowercase());
            renamed.push((*entry, name));
        }
    }
    renamed
}

fn explain(error: Error) -> anyhow::Error {
    match &error {
        Error::EntriesFailed { failed } => {
            let mut reasons: Vec<_> = failed.iter().map(|(_, error)| describe(error)).collect();
            reasons.dedup();
            anyhow::anyhow!("{error}: {}", reasons.join("; "))
        }
        _ => error.into(),
    }
}

fn describe(error: &(dyn std::error::Error + 'static)) -> String {
    std::iter::successors(Some(error), |error| error.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

pub(crate) fn describe_problem(problem: &Problem) -> String {
    let file = problem.file.display();
    match &problem.kind {
        ProblemKind::Unreadable(error) => describe(&**error),
        ProblemKind::NewerVersion { .. } => {
            format!("{file} was written by a newer version of bawa")
        }
        ProblemKind::MigrationSkipped => {
            format!("{file}: bawa 0.1's state couldn't be read, so its order is lost")
        }
        ProblemKind::LockingUnavailable => {
            format!("{file} can't be locked; don't use bawa at the same time")
        }
        _ => format!("{file} can't be used"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_that_cannot_be_put_back_stays_and_keeps_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join("save.sl2");
        // A folder where the file goes can't be written.
        let file = dir.path().join("game");
        fs::create_dir(&file).unwrap();
        for number in 1..3 {
            let good = free_name(&kept);
            assert!(good.ends_with(format!("save.sl2.replaced-{number}")));
            fs::write(&good, format!("progress {number}")).unwrap();
            let error = put_back(anyhow::anyhow!("disk full"), &good, &file);
            assert!(error.to_string().contains(&*good.to_string_lossy()));
            assert_eq!(
                fs::read_to_string(good).unwrap(),
                format!("progress {number}")
            );
        }
    }

    #[test]
    fn a_save_that_was_put_back_leaves_no_copy() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("save.sl2");
        let file = dir.path().join("game.sl2");
        fs::write(&good, "progress").unwrap();
        fs::write(&file, "half of ano").unwrap();
        let error = put_back(anyhow::anyhow!("disk full"), &good, &file);
        assert!(error.to_string().contains("put back"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "progress");
        assert!(!good.exists());
    }

    #[test]
    fn a_copy_that_cannot_be_promoted_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("save.sl2.replaced-1");
        fs::write(&copy, "progress").unwrap();
        let error = promote(&copy, &dir.path().join("none/save.sl2")).unwrap_err();
        assert!(error.to_string().contains(&*copy.to_string_lossy()));
        assert_eq!(fs::read_to_string(&copy).unwrap(), "progress");
    }

    #[cfg(unix)]
    #[test]
    fn files_that_are_not_there_yet_have_a_real_place() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        fs::create_dir(dir.join("mock")).unwrap();
        fs::create_dir(dir.join("real")).unwrap();
        let real = |path: &str| real_path(&dir.join(path)).unwrap();
        assert_eq!(real("mock/new.sl2"), dir.join("mock/new.sl2"));
        assert_eq!(real("mock/../real/new.sl2"), dir.join("real/new.sl2"));
        std::os::unix::fs::symlink("../real", dir.join("mock/link")).unwrap();
        assert_eq!(real("mock/link/new.sl2"), dir.join("real/new.sl2"));
        std::os::unix::fs::symlink("../real/new.sl2", dir.join("mock/file")).unwrap();
        assert_eq!(real("mock/file"), dir.join("real/new.sl2"));
        std::os::unix::fs::symlink("loop", dir.join("mock/loop")).unwrap();
        assert!(real_path(&dir.join("mock/loop")).is_err());
        assert!(real_path(&dir.join("mock/none/../..")).is_err());
    }
}
