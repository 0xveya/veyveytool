//! The organizer on its own thread, so a slow disk or a large save never
//! holds up the UI.
use crate::{
    Organizer, RunOrder, View,
    games::{KNOWN, Known},
    import::{self, Source},
    is_v0,
    meta::{self, Edit, Link, Pair, Snapshot},
    quick::{self, Quick},
};
use anyhow::{Context, Result, ensure};
use bawa_core::{EntryId, GameId, Parent, Position, ProfileId};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    thread::JoinHandle,
    time::{Duration, SystemTime},
};

/// What's known about the save an import copies.
#[derive(Clone, Debug, Default)]
pub struct Describe {
    /// Names the entry in a later [`Request::Detected`]; 0 if none follows.
    pub token: u64,
    pub snapshot: Option<Snapshot>,
    pub links: Vec<Link>,
    pub pairs: Vec<Pair>,
}

#[derive(Debug)]
pub enum Request {
    /// Open the library, which the worker otherwise only does if it exists.
    Open,
    /// Upgrade a bawa 0.1 library and open it.
    Upgrade,
    Load {
        save: EntryId,
        mark_active: bool,
    },
    LoadActive,
    LoadRandom,
    /// Load the save this many places from the active one.
    LoadBeside(isize),
    /// Put back what the last load replaced.
    UndoLoad,
    /// A hotkey for the game with this id or else the open one, and what an
    /// import should know. Always answered with [`Event::Quick`].
    Quick {
        game: Option<String>,
        action: Quick,
        describe: Describe,
        order: Option<RunOrder>,
        /// Fallback runs used after switching games if `order` wasn't set.
        runs: Vec<RunOrder>,
        /// Who else waits for the answer.
        reply: Option<SyncSender<Answer>>,
    },
    LoadSplit(RunOrder, isize),
    Mark(EntryId),
    Import {
        at: Option<Position>,
        describe: Describe,
        make_active: bool,
    },
    Replace(EntryId, Describe),
    /// Take what the game says now for what the save is, without copying it.
    Describe(EntryId, Describe),
    /// What took longer to read from the game than the import.
    Detected {
        token: u64,
        facts: BTreeMap<String, String>,
        killed: Option<Vec<String>>,
        pair: Option<Pair>,
    },
    Rename(EntryId, String),
    Delete(Vec<EntryId>),
    CreateFolder(Parent, String),
    Move(Vec<EntryId>, Position),
    Note(EntryId, String),
    Edit(Vec<EntryId>, Vec<Edit>),
    SetGame(GameId),
    SetProfile(ProfileId),
    CreateGame(String, PathBuf),
    RenameGame(GameId, String),
    DeleteGame(GameId),
    SetSaveFile(GameId, PathBuf),
    CreateProfile(String),
    RenameProfile(ProfileId, String),
    DeleteProfile(ProfileId),
    SetReadOnly(bool),
    /// Switch to the entry's game and profile and select it.
    Reveal(EntryId),
    /// Look for installed games and other organizers.
    Detect,
    /// Ask for a save's size and age.
    Info(EntryId),
    ImportSources(Vec<Source>),
    /// Import the saves in a folder, or answer with what has to be asked.
    ImportFolder(PathBuf),
    /// The saves of the source with this id are in this folder now; import
    /// them.
    Relocate(String, PathBuf),
}

/// What a hotkey did, or why it couldn't.
pub type Answer = std::result::Result<String, String>;

pub enum Event {
    /// The library changed.
    View(Arc<View>),
    /// Select this entry, which is in the last [`View`].
    Select(EntryId),
    /// Save files of installed games, and saves other organizers have.
    Found {
        installed: Vec<(&'static Known, PathBuf)>,
        sources: Vec<Source>,
    },
    /// A save's size in bytes and when it was last written.
    Info(EntryId, u64, Option<SystemTime>),
    /// The sources with these ids are imported. The others are new or changed,
    /// and wait for something.
    Imported {
        done: Vec<String>,
        waiting: Vec<Source>,
    },
    /// What a hotkey did.
    Quick(Answer),
    /// This entry was just loaded, imported or replaced.
    Used(EntryId),
    /// Saves imported so far, and how many there are.
    Progress(usize, usize),
    Message(String),
    Error(String),
}

enum Message {
    Do(Box<Request>),
    /// The watch found changes.
    Changed,
    Found {
        installed: Vec<(&'static Known, PathBuf)>,
        sources: Vec<Source>,
    },
    Quit,
}

pub struct Worker {
    send: Sender<Message>,
    stop: Arc<Stop>,
    thread: Option<JoinHandle<()>>,
}

/// Ends an import early.
#[derive(Default)]
struct Stop {
    import: AtomicBool,
    /// Also every one after it.
    quit: AtomicBool,
}

impl Worker {
    /// Starts the worker on `state_dir`. `emit` runs on the worker's thread.
    pub fn spawn(state_dir: PathBuf, emit: impl FnMut(Event) + Send + 'static) -> Self {
        Self::spawn_confined(state_dir, None, emit)
    }

    /// [`spawn`](Self::spawn), writing save files only in `folder`; see
    /// [`Organizer::confine`].
    pub fn spawn_confined(
        state_dir: PathBuf,
        folder: Option<PathBuf>,
        emit: impl FnMut(Event) + Send + 'static,
    ) -> Self {
        let (send, receive) = mpsc::channel();
        let stop = Arc::new(Stop::default());
        let state = State {
            state_dir,
            confined: folder,
            notes: Vec::new(),
            organizer: None,
            send: send.clone(),
            stop: stop.clone(),
            found: Vec::new(),
            emit: Box::new(emit),
            stale: false,
            last_view: None,
            mark_only: None,
            select: None,
            used: None,
            awaited: Vec::new(),
        };
        let thread = std::thread::Builder::new()
            .name("saves".into())
            .spawn(move || state.run(&receive))
            .expect("threads can be started");
        Self {
            send,
            stop,
            thread: Some(thread),
        }
    }

    pub fn send(&self, request: Request) {
        // The thread only ends when this is dropped, or if it panicked.
        let _ = self.send.send(Message::Do(Box::new(request)));
    }

    /// End the import that's running at the next save. What was copied stays.
    pub fn stop_import(&self) {
        self.stop.import.store(true, Ordering::SeqCst);
    }
}

impl Drop for Worker {
    /// Finishes what was asked for, except for an import, which stops at the
    /// next save.
    fn drop(&mut self) {
        self.stop.quit.store(true, Ordering::SeqCst);
        self.stop_import();
        let _ = self.send.send(Message::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct State {
    state_dir: PathBuf,
    confined: Option<PathBuf>,
    /// Notes that couldn't be written yet, newest text per entry.
    notes: Vec<(EntryId, String)>,
    organizer: Option<Organizer>,
    send: Sender<Message>,
    stop: Arc<Stop>,
    /// What other organizers have.
    found: Vec<Source>,
    emit: Box<dyn FnMut(Event) + Send>,
    /// Whether the view must be published whatever the library reports.
    stale: bool,
    /// Last published view, reused for lightweight active-save updates.
    last_view: Option<Arc<View>>,
    mark_only: Option<EntryId>,
    select: Option<EntryId>,
    used: Option<EntryId>,
    /// The entries more will be found out about, by their token.
    awaited: Vec<(u64, EntryId)>,
}

/// More imports at once than anyone makes; older ones were given up on.
const AWAITED: usize = 32;
const RETRY: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(30);

impl State {
    fn run(mut self, receive: &Receiver<Message>) {
        if is_v0(&self.state_dir) {
            self.publish_v0();
        } else if self.state_dir.is_dir() {
            self.open();
        }
        self.publish();
        // How long to wait before catching up again, after another process
        // kept the library locked.
        let mut retry: Option<Duration> = None;
        loop {
            let mut next = match retry {
                Some(wait) => receive.recv_timeout(wait),
                None => receive.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            // Publish once for everything that's waiting.
            let mut catch_up = false;
            loop {
                match next {
                    Ok(Message::Do(request)) => self.handle(*request),
                    Ok(Message::Changed) | Err(RecvTimeoutError::Timeout) => catch_up = true,
                    Ok(Message::Found { installed, sources }) => {
                        self.found.clone_from(&sources);
                        self.emit(Event::Found { installed, sources });
                    }
                    Ok(Message::Quit) | Err(RecvTimeoutError::Disconnected) => {
                        self.write_notes();
                        return;
                    }
                }
                match receive.try_recv() {
                    Ok(message) => next = Ok(message),
                    Err(_) => break,
                }
            }
            if catch_up || !self.notes.is_empty() {
                let written = self.write_notes();
                retry = if self.catch_up() && written {
                    None
                } else {
                    Some(retry.map_or(RETRY, |wait| (wait * 2).min(RETRY_MAX)))
                };
            }
            self.publish();
        }
    }

    /// `false` if some note still has to wait.
    fn write_notes(&mut self) -> bool {
        let Some(organizer) = &mut self.organizer else {
            return true;
        };
        self.stale |= !self.notes.is_empty();
        self.notes.retain(|(entry, note)| {
            organizer.path(*entry).is_some()
                && organizer
                    .update_metadata(*entry, |map| meta::set_note(map, note))
                    .is_err()
        });
        self.notes.is_empty()
    }

    fn emit(&mut self, event: Event) {
        (self.emit)(event);
    }

    fn error(&mut self, error: &anyhow::Error) {
        let text = self.text_of(error);
        self.emit(Event::Error(text));
    }

    fn text_of(&self, error: &anyhow::Error) -> String {
        // Paths in the library say enough without where that is.
        let folder = format!("{}{}", self.state_dir.display(), std::path::MAIN_SEPARATOR);
        format!("{error:#}").replace(&folder, "")
    }

    fn publish_v0(&mut self) {
        let view = View {
            needs_upgrade: true,
            state_dir: self.state_dir.clone(),
            ..View::default()
        };
        self.emit(Event::View(Arc::new(view)));
    }

    fn open(&mut self) {
        let send = self.send.clone();
        match Organizer::open(&self.state_dir) {
            Ok(mut organizer) => {
                if let Some(folder) = &self.confined {
                    organizer.confine(folder.clone());
                }
                if let Err(error) = organizer.watch(move || {
                    let _ = send.send(Message::Changed);
                }) {
                    self.error(&error);
                }
                self.organizer = Some(organizer);
                self.stale = true;
            }
            Err(error) => self.error(&error),
        }
    }

    /// `false` if another process is busy with the library.
    fn catch_up(&mut self) -> bool {
        let Some(organizer) = &mut self.organizer else {
            return true;
        };
        match organizer.catch_up() {
            Ok(done) => done.is_some(),
            Err(error) => {
                self.error(&error);
                true
            }
        }
    }

    fn publish(&mut self) {
        let Some(organizer) = &mut self.organizer else {
            return;
        };
        let (changed, loaded) = organizer.take_changes();
        if changed || self.stale {
            let view = Arc::new(organizer.view());
            self.last_view = Some(view.clone());
            self.stale = false;
            self.mark_only = None;
            self.emit(Event::View(view));
        } else if let Some(save) = self.mark_only.take() {
            let updated = if let Some(last) = &mut self.last_view
                && last.profile == Some(save.profile())
            {
                Arc::make_mut(last).active_save = Some(save);
                Some(last.clone())
            } else {
                None
            };
            let view = match updated {
                Some(view) => view,
                None => {
                    let view = Arc::new(organizer.view());
                    self.last_view = Some(view.clone());
                    view
                }
            };
            self.emit(Event::View(view));
        }
        if let Some(name) = loaded {
            self.emit(Event::Message(format!("Another app loaded {name}")));
        }
        if let Some(select) = self.select.take() {
            self.emit(Event::Select(select));
        }
        if let Some(used) = self.used.take() {
            self.emit(Event::Used(used));
        }
    }

    fn handle(&mut self, request: Request) {
        let request = match request {
            Request::Quick {
                game,
                action,
                describe,
                order,
                runs,
                reply,
            } => {
                let answer = (self.quick(game.as_deref(), action, describe, order.as_ref(), &runs))
                    .map_err(|error| self.text_of(&error));
                if let Some(reply) = reply {
                    let _ = reply.try_send(answer.clone());
                }
                return self.emit(Event::Quick(answer));
            }
            request => request,
        };
        match request {
            Request::Open if is_v0(&self.state_dir) && self.organizer.is_none() => {
                return self.publish_v0();
            }
            Request::Detect => {
                // Loading a save doesn't wait for folders on a slow disk.
                let send = self.send.clone();
                let detect = move || {
                    let installed = (KNOWN.iter())
                        .flat_map(|known| {
                            (known.save_files().into_iter()).map(move |file| (known, file))
                        })
                        .collect();
                    let sources = import::detect();
                    let _ = send.send(Message::Found { installed, sources });
                };
                let started = std::thread::Builder::new()
                    .name("saves-detect".into())
                    .spawn(detect);
                if let Err(error) = started {
                    self.error(&error.into());
                }
                return;
            }
            _ => {}
        }
        // Everything else may change the library, even if it fails halfway.
        let lightweight_mark = matches!(request, Request::Mark(_)) && self.last_view.is_some();
        self.stale |= !matches!(request, Request::Info(_)) && !lightweight_mark;
        if self.organizer.is_none() {
            // Only an upgrade that was asked for may convert the library.
            if is_v0(&self.state_dir) && !matches!(request, Request::Upgrade) {
                return self.publish_v0();
            }
            self.open();
        }
        if let Err(error) = self.run_request(request) {
            self.error(&error);
        }
    }

    fn quick(
        &mut self,
        game: Option<&str>,
        action: Quick,
        describe: Describe,
        order: Option<&RunOrder>,
        runs: &[RunOrder],
    ) -> Result<String> {
        if self.organizer.is_none() {
            ensure!(!is_v0(&self.state_dir), "upgrade the library first");
            self.open();
        }
        self.stale = true;
        let organizer = self.organizer.as_mut().context("the library isn't open")?;
        if let Some(game) = game {
            quick::choose_game(organizer, game)?;
        }
        let resolved;
        let order = match (action, order) {
            (Quick::Split(_), None) => {
                let view = organizer.view();
                resolved = view
                    .active_run()
                    .and_then(|pair| runs.iter().find(|run| run.run == pair.run))
                    .cloned();
                resolved.as_ref()
            }
            (_, order) => order,
        };
        let done = if action == Quick::Import {
            Quick::import(organizer, describe_import(&describe))?
        } else {
            action.run(organizer, order)?
        };
        if let Some(save) = done.save {
            if action == Quick::Import {
                self.await_more(describe.token, save);
            }
            self.used(save);
        }
        Ok(done.said)
    }

    /// Show the save that was just loaded or imported.
    fn used(&mut self, save: EntryId) {
        self.select = Some(save);
        self.used = Some(save);
    }

    fn run_request(&mut self, request: Request) -> Result<()> {
        let Some(organizer) = &mut self.organizer else {
            return Ok(());
        };
        let mut message = None;
        match request {
            Request::Open | Request::Upgrade | Request::Detect | Request::Quick { .. } => {}
            Request::Info(save) => {
                // It may just have been deleted, which needs no error.
                let file = organizer.path(save).and_then(|path| path.metadata().ok());
                if let Some(file) = file {
                    self.emit(Event::Info(save, file.len(), file.modified().ok()));
                }
            }
            Request::Load { save, mark_active } => {
                message = Some(format!("Loaded {}", organizer.load(save, mark_active)?));
                self.used = Some(save);
            }
            Request::LoadActive => {
                let (save, name) = organizer.load_active()?;
                self.used = Some(save);
                message = Some(format!("Loaded {name}"));
            }
            Request::LoadRandom => {
                let (save, name) = organizer.load_random()?;
                self.used(save);
                message = Some(format!("Loaded {name}"));
            }
            Request::LoadBeside(step) => {
                let (save, name) = organizer.load_beside(step)?;
                self.used(save);
                message = Some(format!("Loaded {name}"));
            }
            Request::UndoLoad => {
                organizer.undo_load()?;
                message = Some("Put back the save from before the last load".into());
            }
            Request::LoadSplit(order, step) => {
                let (save, name) = organizer.load_split(&order, step)?;
                self.used(save);
                message = Some(format!("Loaded {name}"));
            }
            Request::Mark(save) => {
                organizer.mark(save)?;
                if !self.stale {
                    self.mark_only = Some(save);
                }
            }
            Request::Import {
                at,
                describe,
                make_active,
            } => {
                let save = organizer.import(at, describe_import(&describe), make_active)?;
                self.await_more(describe.token, save);
                self.used(save);
            }
            Request::Replace(save, describe) => {
                organizer.replace(save, describe.snapshot.as_ref())?;
                self.await_more(describe.token, save);
                self.used = Some(save);
                message = Some("Replaced with the game's save".into());
            }
            Request::Describe(save, describe) => {
                organizer.update_metadata(save, |map| {
                    if let Some(snapshot) = &describe.snapshot {
                        meta::set_snapshot(map, snapshot);
                    }
                })?;
                self.await_more(describe.token, save);
            }
            Request::Detected {
                token,
                facts,
                killed,
                pair,
            } => {
                let found = self.awaited.iter().position(|(other, _)| *other == token);
                let Some((_, save)) = found.map(|at| self.awaited.remove(at)) else {
                    return Ok(());
                };
                // It may have been deleted since.
                if organizer.path(save).is_none() {
                    return Ok(());
                }
                organizer.update_metadata(save, |map| {
                    let Some(mut snapshot) = meta::Meta::parse(map).snapshot else {
                        return;
                    };
                    snapshot.facts.extend(facts);
                    snapshot.killed = killed;
                    meta::set_snapshot(map, &snapshot);
                    if let Some(pair) = pair {
                        meta::set_pair(map, &pair, true);
                    }
                })?;
            }
            Request::Rename(entry, name) => organizer.rename(entry, &name)?,
            Request::Delete(entries) => organizer.delete(entries)?,
            Request::CreateFolder(at, name) => {
                self.select = Some(organizer.create_folder(at, &name)?);
            }
            Request::Move(entries, to) => {
                let first = entries.first().copied();
                organizer.move_entries(entries, to)?;
                self.select = first;
            }
            Request::Note(entry, note) => {
                self.notes.retain(|(waiting, _)| *waiting != entry);
                let written = organizer.update_metadata(entry, |map| meta::set_note(map, &note));
                if written.is_err() && organizer.path(entry).is_some() {
                    // Tried again until it works.
                    self.notes.push((entry, note));
                }
                written?;
            }
            Request::Edit(entries, edits) => {
                for entry in entries {
                    organizer.update_metadata(entry, |map| {
                        for edit in &edits {
                            edit.apply(map);
                        }
                    })?;
                }
            }
            Request::SetGame(game) => organizer.set_game(game)?,
            Request::SetProfile(profile) => organizer.set_profile(profile)?,
            Request::CreateGame(name, file) => {
                organizer.create_game(&name, &file)?;
            }
            Request::RenameGame(game, name) => organizer.rename_game(game, &name)?,
            Request::DeleteGame(game) => organizer.delete_game(game)?,
            Request::SetSaveFile(game, file) => organizer.set_save_file(game, &file)?,
            Request::CreateProfile(name) => {
                organizer.create_profile(&name)?;
            }
            Request::RenameProfile(profile, name) => organizer.rename_profile(profile, &name)?,
            Request::DeleteProfile(profile) => organizer.delete_profile(profile)?,
            Request::SetReadOnly(read_only) => organizer.set_read_only(read_only)?,
            Request::Reveal(entry) => {
                organizer.set_profile(entry.profile())?;
                self.select = Some(entry);
            }
            Request::ImportSources(sources) => return self.import_sources(sources),
            Request::ImportFolder(folder) => {
                let sources = import::folder(&folder, &self.found)?;
                return self.import_sources(sources);
            }
            Request::Relocate(id, folder) => {
                let found = self.found.iter().position(|source| source.id == id);
                let Some(index) = found else {
                    return Ok(());
                };
                let from = self.found[index].folder.clone();
                self.found[index].relocate(&folder)?;
                let source = self.found[index].clone();
                // What was beside it is likely to have moved along.
                let moved = (self.found.iter_mut())
                    .filter(|other| other.problem.is_some())
                    .filter_map(|other| {
                        let moved = other.move_along(&from, &source.folder);
                        moved.then(|| other.clone())
                    })
                    .collect();
                self.emit(Event::Imported {
                    done: Vec::new(),
                    waiting: moved,
                });
                return self.import_sources(vec![source]);
            }
        }
        if let Some(message) = message {
            self.emit(Event::Message(message));
        }
        Ok(())
    }

    fn await_more(&mut self, token: u64, save: EntryId) {
        if token != 0 {
            if self.awaited.len() == AWAITED {
                self.awaited.remove(0);
            }
            self.awaited.push((token, save));
        }
    }

    /// Imports the sources nothing has to be asked about.
    fn import_sources(&mut self, sources: Vec<Source>) -> Result<()> {
        let organizer = self.organizer.as_mut().expect("it was opened");
        let (mut ready, mut waiting): (Vec<_>, Vec<_>) =
            sources.into_iter().partition(Source::is_ready);
        self.stop.import.store(false, Ordering::SeqCst);
        if self.stop.quit.load(Ordering::SeqCst) {
            return Ok(());
        }
        let emit = &mut self.emit;
        let results = organizer.import_sources(&mut ready, &self.stop.import, |done, total| {
            emit(Event::Progress(done, total));
        })?;
        let mut done = Vec::new();
        let (mut copied, mut there, mut games) = (0, 0, Vec::new());
        let mut unread: Vec<PathBuf> = Vec::new();
        let mut errors = Vec::new();
        for (mut source, result) in ready.into_iter().zip(results) {
            match result {
                Ok(imported) => {
                    copied += imported.copied;
                    there += imported.there;
                    unread.append(&mut source.unread);
                    unread.extend(imported.failed.into_iter().map(|(file, _)| file));
                    games.push((source.game, organizer.has_save_file(imported.game)));
                    done.push(source.id);
                }
                Err(error) => {
                    errors.push(format!("{}: {error:#}", source.game));
                    source.problem = Some(format!("{error:#}"));
                    waiting.push(source);
                }
            }
        }
        if !done.is_empty() {
            self.emit(Event::Message(summary(copied, there, &games, &unread)));
        }
        self.emit(Event::Imported { done, waiting });
        if !errors.is_empty() {
            anyhow::bail!(errors.join("; "));
        }
        Ok(())
    }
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
    if !missing.is_empty() {
        text += &format!(" · Choose the save file of {}", missing.join(" and "));
    }
    text
}

fn describe_import(describe: &Describe) -> Map<String, Value> {
    let mut metadata = Map::new();
    if let Some(snapshot) = &describe.snapshot {
        meta::set_snapshot(&mut metadata, snapshot);
    }
    for link in &describe.links {
        meta::set_link(&mut metadata, link, true);
    }
    for pair in &describe.pairs {
        meta::set_pair(&mut metadata, pair, true);
    }
    metadata
}
