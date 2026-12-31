//! The Saves tab: bawa's tree and keys on bawa's library, with each save bound
//! to places, items and the character it was made with.
mod about;
mod commands;
mod details;
mod drag;
pub(super) use drag::Dragged;
pub(super) mod fought;
mod game_file;
pub(super) mod import;
mod keys;
mod linking;
mod list;
mod prompt;
mod quick;
pub(super) mod runs;
mod sidebar;
mod switches;
mod view;
mod windows;

use super::wizard::News;
pub(super) use details::link_glyph;
pub(super) use keys::is_app_key;
use prompt::PathFor;
use prompt::Place;
pub(super) use prompt::Prompt;
use windows::ReturnTo;

use super::*;
use gpui::component::input::TextareaState;
use std::{
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, SystemTime},
};
use veyveytool_core::{
    custom::GAMES as LINK_GAMES,
    game::Command as Control,
    maps::{GameEdition, links},
    route::game_id,
};
use veyveytool_saves::{
    EntryId, Event, GameId, Parent, Position, ProfileId, View, Worker,
    games::Known,
    import::Source,
    keys::{
        Chord, Command, Config, Count, Extra, HelpCommand, RenameCursor, Window as Picker,
        WindowCommand,
    },
    meta::{Edit, Link, Snapshot as Taken},
    tree::Tree,
};

/// What can be opened from the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum List {
    Games,
    Profiles,
    Runs,
}

impl List {
    const ALL: [Self; 3] = [Self::Games, Self::Profiles, Self::Runs];
}

#[derive(Clone, Debug)]
pub(super) enum SavesAction {
    /// A command of bawa's, from a key or a menu.
    Run(Command),
    Load(EntryId),
    /// Show the entry, switching to its game and profile.
    Reveal(EntryId),
    /// Search a list that's too long for a menu.
    Search(List),
    /// The command, from the details, which ask there if anything.
    InDetails(Command),
    /// Whether the game may save over these once they're loaded.
    LockSaves(Rc<[EntryId]>, bool),
    /// Show the entry's file in the file manager.
    ShowFile,
    Game(GameId),
    Profile(ProfileId),
    AddGame(String, PathBuf),
    /// Choose a save file, for a new game if it's `None`.
    ChooseFile(Option<GameId>),
    /// Use this save file for the game.
    UseFile(GameId, PathBuf),
    /// Don't ask about this file again.
    HideFile(PathBuf),
    RenameGame(GameId),
    DeleteGame(GameId),
    NewProfile,
    RenameProfile(ProfileId),
    DeleteProfile(ProfileId),
    ChangeIcon(veyveytool_icons::Thing),
    Upgrade,
    Import(ImportAction),
    ReadOnly(bool),
    Confirm,
    Cancel,
    PickLink,
    /// Choose what the edited entries turn on when they're loaded.
    PickSwitch,
    Edit(Rc<[EntryId]>, Rc<[Edit]>),
    OpenLink(Link),
    /// Insert a `[[link]]` into the note.
    PickNoteLink,
    InsertNoteLink(EntryId, String),
    UndoLoad,
    /// Tag, set a detail of or pair the selected or marked entries.
    About(Extra),
    PickValue(String),
    PickFilter,
    AddFilter(String),
    ClearFilter,
    /// Read what the save is about from the game again.
    Reread(EntryId),
    /// Show the splits of a run, or every save.
    ShowRun(Option<String>),
    NewRun,
    AddRuns(Rc<[veyveytool_runs::Run]>),
    ImportSplits,
    RenameRun(String),
    DeleteRun(String),
    EditSplits(bool),
    PickForSplit,
    LoadSplit(isize),
    /// Change bawa's config, which this tab follows too.
    Setting(veyveytool_saves::settings::Change),
    OpenConfig,
    ShowLibrary,
    Preferences(veyveytool_core::saves::Preferences),
}

/// About the saves of other organizers, by the ids of their sources.
#[derive(Clone, Debug)]
pub(super) enum ImportAction {
    Start(Rc<[String]>),
    /// Import the source's saves as this game's.
    Game(String, String),
    /// Use this save file for the source's game.
    Account(String, PathBuf),
    /// Choose where the source's saves are now.
    Relocate(String),
    Folder,
    Dismiss(Rc<[String]>),
    Stop,
}

/// A save for a split of a run.
pub(super) struct SplitSave {
    pub(super) entry: EntryId,
    /// What the split was set on: the save, or a folder it's in.
    pub(super) holder: EntryId,
    pub(super) pair: veyveytool_saves::meta::Pair,
    pub(super) name: String,
    /// It's in the library's open game.
    pub(super) is_here: bool,
}

struct NoteEditor {
    entry: EntryId,
    state: Entity<TextareaState>,
    /// The note as last read from the library.
    stored: String,
    /// Typed but not sent yet.
    unsent: Option<String>,
    _subscription: Subscription,
}

#[derive(Default)]
pub(super) struct Saves {
    worker: Option<Worker>,
    /// The library has been read, or can't be.
    ready: bool,
    /// The save that was last loaded or imported, which lights up for a moment.
    used: Option<(EntryId, std::time::Instant)>,
    /// The next answer is for something chosen in the game.
    pub(in crate::app) is_from_game: bool,
    /// What the saves in the games come with.
    wanted: switches::Wanted,
    /// How big the tab or its pane is.
    room: Rc<std::cell::Cell<gpui::Size<gpui::Pixels>>>,
    /// Whether the keys are for this pane of a workspace.
    pub(super) has_keys: bool,
    /// Typed before a command, like the 5 in `5j`.
    count: Count,
    /// Where what's dragged over the tree or the run would go.
    drop: Option<drag::Drop>,
    pub(super) view: Arc<View>,
    tree: Tree,
    /// The trees of profiles shown before.
    trees: HashMap<ProfileId, Tree>,
    /// Which fights are from which save.
    fought: fought::Fought,
    config: Rc<Config>,
    pub(super) config_path: Option<PathBuf>,
    /// Why bawa's config isn't used.
    pub(super) config_problem: Option<String>,
    pub(super) preferences: veyveytool_core::saves::Preferences,
    prompt: Option<Prompt>,
    /// Where the prompt was asked.
    asked: Place,
    /// The Hits tab asked for the prompt or the file, so it's about its game.
    pub(super) for_hits: bool,
    /// What's typed in the prompt.
    pub(super) text: String,
    searched: String,
    installed: Vec<(&'static Known, PathBuf)>,
    game_file: game_file::GameFile,
    pub(super) sources: import::Sources,
    progress: Option<(usize, usize)>,
    /// Size and age of the save shown.
    info: Option<(EntryId, u64, Option<SystemTime>)>,
    note: Option<NoteEditor>,
    /// Counts edits of the note, so only the last one's timer sends it.
    note_edits: u64,
    help: bool,
    /// What narrows the tree, as typed.
    pub(super) filter: String,
    pub(super) runs: veyveytool_runs::Runs,
    /// The run that's shown instead of the tree.
    pub(super) run: Option<String>,
    run_list: runs::RunList,
    /// The last import that waits for more from the game.
    token: u64,
    /// The window to reopen once a prompt finishes or is cancelled.
    return_to: Option<ReturnTo>,
    /// The window to reopen after the worker publishes the next view.
    reopen_after_view: Option<ReturnTo>,
    /// Entry being revealed via `SavesAction::Reveal`, so hidden filters/runs clear.
    revealing: Option<EntryId>,
    /// Auto-mark the newly selected save after a deliberate profile switch.
    auto_mark_next_profile: bool,
}

impl Saves {
    /// Forgets where a drag that was given up would have dropped its entry.
    pub(super) fn forget_drop(&mut self) {
        self.drop = None;
    }

    pub(super) fn clear_count(&mut self) {
        self.count.take();
    }

    pub(super) fn pending_count(&self) -> Option<usize> {
        self.count.get()
    }

    pub(super) fn is_flashing(&self) -> bool {
        (self.used).is_some_and(|(_, since)| since.elapsed() < LANDING)
    }

    /// What a row lights up in just after its save was loaded or imported.
    fn used_color(&self, entry: EntryId, accent: u32) -> Option<gpui::Rgba> {
        let (used, since) = self.used?;
        let at = since.elapsed().as_secs_f32() / LANDING.as_secs_f32();
        (used == entry && at < 1.).then(|| rgb(accent).opacity(0.15 + 0.6 * (1. - at)))
    }

    pub(super) fn send(&self, request: veyveytool_saves::Request) {
        if let Some(worker) = &self.worker {
            worker.send(request);
        }
    }

    pub(super) fn library(&self) -> &std::path::Path {
        &self.view.state_dir
    }

    pub(super) fn config(&self) -> &Config {
        &self.config
    }

    /// The entries a command is for.
    fn targets(&self) -> Vec<EntryId> {
        match (&self.run, &self.run_list.row) {
            (None, _) => self.tree.targets(&self.view),
            // Marks aren't in sight, and neither may the tree's selection be.
            (Some(_), Some(runs::RunRow::Save { save, .. })) => vec![*save],
            (Some(_), _) => Vec::new(),
        }
    }

    fn selected_changed(&mut self) {
        if let Some(node) = self.tree.node(&self.view)
            && !node.is_folder
            && (self.info).is_none_or(|(entry, ..)| entry != node.id)
        {
            self.send(veyveytool_saves::Request::Info(node.id));
        }
    }

    fn send_note(&mut self) {
        let note = self
            .note
            .as_mut()
            .and_then(|note| Some((note.entry, note.unsent.take()?)));
        if let Some((entry, text)) = note {
            self.send(veyveytool_saves::Request::Note(entry, text));
        }
    }

    /// Finish what's queued, before the app quits.
    pub(super) fn close(&mut self) {
        self.send_note();
        self.worker = None;
    }

    /// The saves for a split.
    pub(super) fn saves_of(&self, run: &str, split: &str) -> Vec<SplitSave> {
        let paired = (self.view.paired.iter())
            .filter(|paired| paired.pair.run == run && paired.pair.split == split);
        paired
            .map(|paired| {
                let found = self.view.finder_entry(paired.save);
                let name = found.map_or("In another game", |(path, _)| path);
                SplitSave {
                    entry: paired.save,
                    holder: paired.holder,
                    pair: paired.pair.clone(),
                    name: name.strip_suffix(".sl2").unwrap_or(name).to_owned(),
                    is_here: found.is_some(),
                }
            })
            .collect()
    }

    pub(super) fn every_note(&self) -> &[veyveytool_saves::Noted] {
        &self.view.notes
    }

    /// Every save of the game: its entry, path and profile.
    pub(super) fn every_save(&self) -> impl Iterator<Item = &(EntryId, String, String)> {
        self.view.finder.iter()
    }

    pub(super) fn has_saves(&self) -> bool {
        !self.view.finder.is_empty()
    }

    /// Whether it's known where the game keeps its save.
    pub(super) fn has_file(&self) -> bool {
        self.view.save_file.is_some()
    }

    /// Saves and folders bound to a map place.
    pub(super) fn linked_to_place(&self, game: Game, place: &str) -> Vec<(String, Action)> {
        self.view
            .linked
            .iter()
            .filter(|linked| {
                let link = &linked.link;
                link.kind == "place" && link.game == game_id(game) && link.id == place
            })
            .map(|linked| {
                (
                    format!("Save · {}", linked.name),
                    Action::Saves(SavesAction::Reveal(linked.entry)),
                )
            })
            .collect()
    }
}

/// The library `--mock` works on, with a made-up game save, so nothing real is
/// loaded over.
fn mock_library() -> anyhow::Result<PathBuf> {
    let dir = veyveytool_storage::data_dir()?.join("mock-saves");
    std::fs::create_dir_all(&dir)?;
    for known in veyveytool_saves::games::KNOWN {
        let file = mock_file(&dir, known);
        if !file.exists() {
            std::fs::create_dir_all(file.parent().expect("it's in the folder"))?;
            if known.game == Some("elden-ring") {
                // The one that plays the invented fights, a bit before them.
                let (name, play_time) = veyveytool_core::fights::sample::TARNISHED;
                let who = [(0, name, 150, play_time / 1000)];
                veyveytool_saves::characters::invent(&file, &who, 0)?;
            } else {
                std::fs::write(file, "a made-up save")?;
            }
        }
    }
    Ok(dir.join("bawa"))
}

fn mock_file(dir: &std::path::Path, known: &Known) -> PathBuf {
    dir.join("games").join(known.folder_name()).join(known.file)
}

impl Desktop {
    /// Read the library, on the first use of anything that shows saves.
    pub(super) fn start_saves(&mut self, cx: &mut Context<Self>) {
        if self.saves.worker.is_some() || self.persistence.quitting {
            return;
        }
        let dir = if self.mock.is_some() {
            mock_library()
        } else {
            veyveytool_saves::default_state_dir()
                .ok_or_else(|| anyhow::anyhow!("no folder for app data"))
        };
        let dir = match dir {
            Ok(dir) => dir,
            Err(error) => {
                if !self.saves.ready {
                    self.saves.ready = true;
                    self.set_status(format!("Open saves: {error:#}"), true);
                }
                return;
            }
        };
        self.read_save_settings();
        match veyveytool_core::saves::Preferences::load() {
            Ok(preferences) => self.saves.preferences = preferences,
            Err(error) => self.set_status(format!("Read save settings: {error:#}"), true),
        }
        let (send, mut events) = tokio::sync::mpsc::unbounded_channel();
        // Whatever gets into the mock library, no real save is written.
        let confined = self.mock.is_some().then(|| dir.with_file_name("games"));
        self.saves.worker = Some(Worker::spawn_confined(dir, confined, move |event| {
            let _ = send.send(event);
        }));
        self.saves.send(veyveytool_saves::Request::Detect);
        self.follow_game_file(cx);
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.recv().await {
                // Draw once for everything that's waiting.
                let mut waiting = vec![event];
                while let Ok(event) = events.try_recv() {
                    waiting.push(event);
                }
                let handled = this.update(cx, |this, cx| {
                    for event in waiting {
                        this.saves_event(event, cx);
                    }
                    cx.notify();
                });
                if handled.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// bawa's config, or a made-up one for the demo.
    pub(super) fn bawa_config(&self) -> Option<PathBuf> {
        if self.mock.is_some() {
            Some(mock_library().ok()?.with_file_name("config.toml"))
        } else {
            Config::path()
        }
    }

    /// Whether the list of saves is on the screen.
    fn saves_shown(&self) -> bool {
        match self.workspaces.open {
            Some(id) => self.has_saves_pane(id),
            None => self.workspace.location.tab == Tab::Saves,
        }
    }

    /// bawa's config may have been edited since it was read.
    pub(super) fn save_settings_shown(&mut self) {
        let in_settings = self.workspace.location.tab == Tab::Settings
            && self.workspaces.open.is_none()
            && (self.settings.page.is_about_saves() || self.settings.is_searched());
        if (self.saves_shown() || in_settings) && self.saves.worker.is_some() {
            self.read_save_settings();
        }
    }

    fn read_save_settings(&mut self) {
        let Some(path) = self.bawa_config() else {
            return;
        };
        let (config, problem) = Config::load(&path);
        self.saves.config_path = Some(path);
        if problem != self.saves.config_problem {
            match (&problem, &self.saves.config_problem) {
                (Some(problem), _) => self.set_status(problem.clone(), true),
                (None, Some(fixed)) if *fixed == self.feedback.status => {
                    self.set_status(String::new(), false);
                }
                _ => {}
            }
        }
        self.saves.config = Rc::new(config);
        self.saves.config_problem = problem;
    }

    fn change_setting(&mut self, change: &veyveytool_saves::settings::Change) {
        use veyveytool_saves::settings::Change;
        let Some(path) = self.bawa_config() else {
            return;
        };
        let before = self.saves.config.clone();
        match change.save_to(&path) {
            Ok(config) => {
                self.saves.config = Rc::new(config);
                self.saves.config_problem = None;
                if let Change::Bind(to, chord) = change
                    && let Some(old) = before.bound_to(*to, chord).filter(|old| old != to)
                {
                    self.set_status(
                        format!("{chord} is now {}, not {}", to.label(), old.label()),
                        false,
                    );
                }
            }
            Err(error) => self.set_status(format!("bawa's settings: {error:#}"), true),
        }
    }

    fn saves_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::View(view) => {
                self.show_library(view, cx);
                self.fill_panel(cx);
            }
            Event::Select(entry) => {
                let from_reveal = self.saves.revealing.take() == Some(entry);
                let view = self.saves.view.clone();
                self.saves.tree.select(&view, entry);
                if from_reveal {
                    if self.saves.tree.row().is_none() && !self.saves.filter.is_empty() {
                        self.filter_saves(String::new());
                        let view = self.saves.view.clone();
                        self.saves.tree.select(&view, entry);
                    }
                    if self.open_run().is_some()
                        && !self.run_rows().iter().any(
                            |row| matches!(row, runs::RunRow::Save { save, .. } if *save == entry),
                        )
                    {
                        self.show_run(None, cx);
                    }
                }
                self.selected_save(cx);
                self.saves.run_list.follow = Some(entry);
                self.follow_save();
            }
            Event::Found { installed, sources } => {
                self.saves.ready = true;
                self.saves.installed = installed;
                self.saves.sources.set(sources);
                if self.mock.is_some() {
                    // Real ones have no place in a demo.
                    self.saves.sources.set(Vec::new());
                    if let Ok(dir) = veyveytool_storage::data_dir() {
                        let dir = dir.join("mock-saves");
                        self.saves.installed = veyveytool_saves::games::KNOWN
                            .iter()
                            .map(|known| (known, mock_file(&dir, known)))
                            .collect();
                    }
                }
                let ready = self.saves.ready_sources().unwrap_or_default();
                self.tell_wizard(News::Found(ready), cx);
            }
            Event::Imported { done, waiting } => {
                self.imported(done, waiting, cx);
                self.tell_wizard(News::Ended, cx);
            }
            Event::Info(entry, bytes, modified) => {
                self.saves.info = Some((entry, bytes, modified));
            }
            Event::Progress(done, total) => {
                self.saves.progress = (done < total).then_some((done, total));
            }
            Event::Message(message) => {
                self.tell_wizard(News::Said(message.clone()), cx);
                if std::mem::take(&mut self.saves.is_from_game) {
                    self.saves_notice(message, false, cx);
                } else {
                    self.set_status(message, false);
                }
            }
            Event::Quick(answer) => {
                let failed = answer.is_err();
                let text = answer.unwrap_or_else(|error| error);
                self.saves_notice(text, failed, cx);
            }
            Event::Used(entry) => {
                self.saves.used = Some((entry, std::time::Instant::now()));
                self.saves.game_file.loaded = Some(SystemTime::now());
                if let Some(place) = self.save_place(entry) {
                    self.used(veyveytool_core::home::Thing::Save(place), cx);
                }
            }
            Event::Loaded(loaded) => self.follow_loaded(loaded, cx),
            Event::Origins(origins) => self.keep_origins(origins, cx),
            Event::Error(error) => {
                self.saves.ready = true;
                self.saves.reopen_after_view = None;
                self.tell_wizard(News::Failed(error.clone()), cx);
                if std::mem::take(&mut self.saves.is_from_game) {
                    self.saves_notice(error, true, cx);
                } else {
                    self.set_status(format!("Saves: {error}"), true);
                }
            }
        }
    }

    fn show_library(&mut self, view: Arc<View>, cx: &mut Context<Self>) {
        let game_changed = view.game != self.saves.view.game;
        let profile_changed = view.profile != self.saves.view.profile;
        let saves = &mut self.saves;
        saves.ready = true;
        if profile_changed {
            let shown = std::mem::take(&mut saves.tree);
            if let Some(profile) = saves.view.profile {
                saves.trees.insert(profile, shown);
            }
            if let Some(profile) = view.profile {
                saves.tree = saves.trees.remove(&profile).unwrap_or_default();
            }
            let profiles = &view.profiles;
            saves
                .trees
                .retain(|id, _| profiles.iter().any(|row| row.id == *id));
        }
        let selected = saves.tree.selected;
        saves.tree.sync(&view);
        // Each profile has a tree of its own, and the filter is for all.
        let filter = veyveytool_saves::filter::Filter::parse(&saves.filter);
        saves.tree.filter(&view, filter);
        // The game or profile may have been switched, also by bawa.
        if saves.prompt.as_ref().is_some_and(|p| !p.applies(&view)) {
            saves.prompt = None;
            self.ui.focus_request = None;
        }
        if veyveytool_saves::icons::follow(&mut self.icons.all, &self.saves.view, &view) {
            self.save_now(saver::SaveTarget::Icons, cx);
        }
        self.saves.view = view;
        if game_changed && self.open_run().is_none() && self.saves.run.is_some() {
            self.finish_splits(cx);
            self.saves.run = None;
            self.saves.run_list = Default::default();
        }
        self.follow_save();
        self.load_wanted_save();
        let saves = &mut self.saves;
        if saves.tree.selected != selected {
            self.selected_save(cx);
        } else if let Some(selected) = selected {
            // It may have been replaced.
            self.saves.send(veyveytool_saves::Request::Info(selected));
        }
        if profile_changed && std::mem::take(&mut self.saves.auto_mark_next_profile) {
            self.auto_mark_selected();
        }
        if let Some(to) = self.saves.reopen_after_view.take() {
            let desktop = cx.entity();
            let window = self.ui.main_window;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    desktop.update(cx, |this, cx| this.reopen_window(to, window, cx));
                });
            });
        }
    }

    /// Honor bawa's "make a save active when it's selected" on deliberate selection changes.
    pub(super) fn auto_mark_selected(&mut self) {
        if !self.saves.config.auto_mark_save_file {
            return;
        }
        if let Some(node) = self.saves.tree.node(&self.saves.view)
            && !node.is_folder
            && self.saves.view.active_save != Some(node.id)
        {
            self.saves.send(veyveytool_saves::Request::Mark(node.id));
        }
    }

    /// Bring the selection into view, and find out about it.
    fn selected_save(&mut self, _: &mut Context<Self>) {
        if let Some(row) = self.saves.tree.row()
            && let Some(scroll) = self.ui.lists.get("saves")
        {
            scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        self.saves.selected_changed();
    }

    /// The practice game of the library's active game.
    fn saves_game(&self) -> Option<Game> {
        let id = self.saves.view.known?.game?;
        LINK_GAMES.into_iter().find(|game| game_id(*game) == id)
    }

    /// What has to be done before the game can tell what is in a save.
    fn why_no_details(&self) -> String {
        let Some(game) = self.saves_game() else {
            return "This game can't be read".into();
        };
        let is_attached = self.snapshot.game == Some(game) && self.snapshot.connection.is_some();
        if is_attached {
            "Load your character first".into()
        } else {
            format!("Attach to {game} first")
        }
    }

    /// What the attached game says right now, if it's the game whose saves are
    /// shown, and the place the player is at.
    fn capture_game(&mut self, game: Option<Game>) -> (Option<Taken>, Vec<Link>) {
        let Some(game) = game.filter(|game| {
            self.snapshot.game == Some(*game)
                && self.snapshot.connection.is_some()
                && self.snapshot.player_loaded
        }) else {
            return (None, Vec::new());
        };
        let values = self
            .snapshot
            .values
            .iter()
            .find(|(section, _)| *section == Section::Player)
            .map(|(_, values)| values.as_slice())
            .unwrap_or_default();
        let stats = (catalog::controls(game, Section::Player).iter().zip(values))
            .filter(|(command, _)| matches!(command, Control::Stat(_)))
            .filter_map(|(command, value)| Some((command.to_string(), value.clone()?)))
            .collect();
        let place = self.place_of_player(game).map(|(id, name)| Link {
            kind: "place".into(),
            game: game_id(game).into(),
            id,
            name,
        });
        let facts = self.known_facts(game, place.as_ref().map(|place| place.id.as_str()));
        let player = self.snapshot.player.as_ref();
        let taken = Taken {
            at_ms: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |time| time.as_millis() as u64),
            game: game_id(game).into(),
            place: place.as_ref().map(|place| place.name.clone()),
            position: player.map(|player| player.coords),
            map: player.map(|player| player.map),
            stats,
            facts,
            // These take longer to read.
            killed: None,
        };
        (Some(taken), place.into_iter().collect())
    }

    /// What an action opens, to show the icon of it.
    pub(super) fn saves_thing(&self, action: &SavesAction) -> Option<veyveytool_icons::Thing> {
        let view = &self.saves.view;
        match action {
            SavesAction::Reveal(save) => veyveytool_saves::icons::entry(view, *save),
            SavesAction::Profile(profile) => veyveytool_saves::icons::profile(view, *profile),
            SavesAction::ShowRun(run) => run.as_deref().map(icons::run),
            _ => None,
        }
    }

    /// The saves of the profile, or of the whole game, to pick one from.
    pub(super) fn save_items(&self, everywhere: bool) -> Vec<PickItem> {
        let view = &self.saves.view;
        view.finder
            .iter()
            .filter(|(id, ..)| everywhere || view.position(*id).is_some())
            .map(|(id, path, profile)| PickItem {
                title: path.clone(),
                // What a save is about finds it too; omit redundant profile name
                // in single-profile search.
                detail: match (everywhere, view.about.get(id)) {
                    (true, Some(about)) => format!("{profile} · {about}"),
                    (true, None) => profile.clone(),
                    (false, Some(about)) => about.clone(),
                    (false, None) => String::new(),
                },
                action: Action::Saves(SavesAction::Reveal(*id)),
                game: None,
            })
            .collect()
    }
}

/// A library on disk for tests, as every id comes from one.
#[cfg(test)]
mod fixture {
    use super::View;
    use veyveytool_saves::{EntryId, Organizer, Parent, Position};

    pub(super) struct Library {
        _dir: tempfile::TempDir,
        pub(super) organizer: Organizer,
    }

    impl Library {
        pub(super) fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let live = dir.path().join("DRAKS0005.sl2");
            std::fs::write(&live, "x").unwrap();
            let mut organizer = Organizer::open(&dir.path().join("bawa")).unwrap();
            organizer.create_game("DSR", &live).unwrap();
            Self {
                _dir: dir,
                organizer,
            }
        }

        pub(super) fn save(&mut self, folder: Option<EntryId>, name: &str) -> EntryId {
            let to = folder.map(|folder| Position::Last(Parent::Folder(folder)));
            let save = (self.organizer.import(to, Default::default(), false)).unwrap();
            self.organizer.rename(save, name).unwrap();
            save
        }

        pub(super) fn folder(&mut self, name: &str) -> EntryId {
            let profile = self.view().profile.unwrap();
            let at = Parent::Profile(profile);
            self.organizer.create_folder(at, name).unwrap()
        }

        pub(super) fn view(&self) -> View {
            self.organizer.view()
        }
    }
}
