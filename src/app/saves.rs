//! The Saves tab: bawa's tree and keys on bawa's library, with each save bound
//! to places, items and the character it was made with.
mod about;
mod drag;
pub(super) mod import;
mod runs;
mod view;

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
    /// Show the entry's file in the file manager.
    ShowFile,
    Game(GameId),
    Profile(ProfileId),
    AddGame(String, PathBuf),
    /// Choose a save file, for a new game if it's `None`.
    ChooseFile(Option<GameId>),
    RenameGame(GameId),
    DeleteGame(GameId),
    NewProfile,
    RenameProfile(ProfileId),
    DeleteProfile(ProfileId),
    Upgrade,
    Import(ImportAction),
    ReadOnly(bool),
    Confirm,
    Cancel,
    PickLink,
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

/// What a chosen file or folder is for.
#[derive(Clone, Debug, PartialEq)]
enum PathFor {
    Relocate(String),
    ImportFolder,
    SaveFile(Option<GameId>),
    Splits,
}

impl PathFor {
    fn is_folder(&self) -> bool {
        matches!(self, Self::Relocate(_) | Self::ImportFolder)
    }

    fn answer(&self) -> &'static str {
        match self {
            Self::SaveFile(_) => "Choose",
            _ => "Import",
        }
    }
}

/// What the bar below the tree asks for.
#[derive(Clone, Debug)]
enum Prompt {
    Rename(EntryId),
    NewFolder(Parent),
    Search {
        from: Option<EntryId>,
    },
    NewGame(PathBuf),
    RenameGame(GameId),
    NewProfile(GameId),
    RenameProfile(ProfileId),
    Replace(EntryId),
    Delete(Vec<EntryId>),
    DeleteGame(GameId),
    DeleteProfile(ProfileId),
    NewRun,
    RenameRun(String),
    DeleteRun(String),
    /// Asked if the system has no file dialog.
    Path(PathFor),
}

impl Prompt {
    /// Whether what it's about is still what the tab shows.
    fn applies(&self, view: &View) -> bool {
        match self {
            Self::Rename(entry) | Self::Replace(entry) => view.node(*entry).is_some(),
            Self::Delete(entries) => entries.iter().all(|entry| view.node(*entry).is_some()),
            Self::NewFolder(Parent::Folder(folder)) => view.node(*folder).is_some(),
            Self::NewFolder(Parent::Profile(profile)) => view.profile == Some(*profile),
            // These name what they're about, which needn't be open.
            Self::RenameProfile(profile) | Self::DeleteProfile(profile) => {
                view.profiles.iter().any(|row| row.id == *profile)
            }
            Self::RenameGame(game) | Self::DeleteGame(game) => {
                view.games.iter().any(|row| row.id == *game)
            }
            Self::NewProfile(game) => view.game == Some(*game),
            Self::Search { .. }
            | Self::NewGame(_)
            | Self::NewRun
            | Self::RenameRun(_)
            | Self::DeleteRun(_)
            | Self::Path(_) => true,
        }
    }

    fn is_text(&self) -> bool {
        !matches!(
            self,
            Self::Replace(_)
                | Self::Delete(_)
                | Self::DeleteGame(_)
                | Self::DeleteProfile(_)
                | Self::DeleteRun(_)
        )
    }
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
    /// How big the tab or its pane is.
    room: Rc<std::cell::Cell<gpui::Size<gpui::Pixels>>>,
    /// Whether the keys are for this pane of a workspace.
    pub(super) has_keys: bool,
    /// Typed before a command, like the 5 in `5j`.
    count: Count,
    /// Where what's dragged over the tree or the run would go.
    drop: Option<drag::Drop>,
    view: Arc<View>,
    tree: Tree,
    /// The trees of profiles shown before.
    trees: HashMap<ProfileId, Tree>,
    config: Rc<Config>,
    pub(super) config_path: Option<PathBuf>,
    /// Why bawa's config isn't used.
    pub(super) config_problem: Option<String>,
    pub(super) preferences: veyveytool_core::saves::Preferences,
    prompt: Option<Prompt>,
    /// What's typed in the prompt.
    pub(super) text: String,
    searched: String,
    installed: Vec<(&'static Known, PathBuf)>,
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
    /// The split new saves are for.
    split: Option<String>,
    row: Option<runs::RunRow>,
    /// A save whose row is selected once there is one.
    follow: Option<EntryId>,
    edit_splits: bool,
    splits: Option<runs::SplitsEditor>,
    /// The last import that waits for more from the game.
    token: u64,
    /// Picker window to reopen once a prompt finishes or cancels.
    return_window: Option<(List, Option<String>, String)>,
    /// Reopen this picker window after the worker publishes the next view.
    reopen_after_view: Option<(List, Option<String>, String)>,
    /// Entry being revealed via `SavesAction::Reveal`, so hidden filters/runs clear.
    revealing: Option<EntryId>,
    /// Auto-mark the newly selected save after a deliberate profile switch.
    auto_mark_next_profile: bool,
}

impl Saves {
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

    fn send(&self, request: veyveytool_saves::Request) {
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

    pub(super) fn typing(&self, window: &Window, cx: &App) -> bool {
        let note = self.note.as_ref().map(|note| &note.state);
        let splits = self.splits.as_ref().map(|editor| &editor.state);
        (note.into_iter().chain(splits))
            .any(|state| state.read(cx).focus_handle(cx).is_focused(window))
    }

    /// The entries a command is for.
    fn targets(&self) -> Vec<EntryId> {
        match (&self.run, &self.row) {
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
            std::fs::write(file, "a made-up save")?;
        }
    }
    Ok(dir.join("bawa"))
}

fn mock_file(dir: &std::path::Path, known: &Known) -> PathBuf {
    dir.join("games").join(known.folder_name()).join(known.file)
}

/// The app's own shortcuts keep working whatever bawa's config binds.
pub(super) fn is_app_key(pressed: &gpui::Keystroke) -> bool {
    let (held, key) = (pressed.modifiers, pressed.key.as_str());
    held.platform
        || (held.control && !held.alt && matches!(key, "k" | "b" | "p" | "o" | "i"))
        || ((held.alt || held.control) && key.parse::<u8>().is_ok())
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

    /// bawa's config may have been edited since it was read.
    pub(super) fn save_settings_shown(&mut self) {
        let shown = match self.workspace.location.tab {
            _ if self
                .workspaces
                .open
                .is_some_and(|id| self.has_saves_pane(id)) =>
            {
                true
            }
            Tab::Saves => true,
            Tab::Settings => self.settings.page.is_about_saves(),
            _ => false,
        };
        if shown && self.saves.worker.is_some() {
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
            Event::View(view) => self.show_library(view, cx),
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
                self.saves.follow = Some(entry);
                self.follow_save();
            }
            Event::Found { installed, sources } => {
                self.saves.ready = true;
                self.saves.installed = installed;
                self.saves.sources.set(sources);
                if self.mock.is_some() {
                    // Real ones have no place in a demo.
                    self.saves.sources.set(Vec::new());
                    let Ok(dir) = veyveytool_storage::data_dir() else {
                        return;
                    };
                    let dir = dir.join("mock-saves");
                    self.saves.installed = veyveytool_saves::games::KNOWN
                        .iter()
                        .map(|known| (known, mock_file(&dir, known)))
                        .collect();
                }
            }
            Event::Imported { done, waiting } => self.imported(done, waiting, cx),
            Event::Info(entry, bytes, modified) => {
                self.saves.info = Some((entry, bytes, modified));
            }
            Event::Progress(done, total) => {
                self.saves.progress = (done < total).then_some((done, total));
            }
            Event::Message(message) => self.set_status(message, false),
            Event::Quick(answer) => {
                let failed = answer.is_err();
                let text = answer.unwrap_or_else(|error| error);
                self.saves_notice(text, failed, cx);
            }
            Event::Used(entry) => self.saves.used = Some((entry, std::time::Instant::now())),
            Event::Error(error) => {
                self.saves.ready = true;
                self.set_status(format!("Saves: {error}"), true);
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
        self.saves.view = view;
        if game_changed && self.open_run().is_none() && self.saves.run.is_some() {
            self.finish_splits(cx);
            self.saves.run = None;
            self.saves.row = None;
            self.saves.split = None;
            self.saves.follow = None;
        }
        self.follow_save();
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
        if let Some((list, pick_title, query)) = self.saves.reopen_after_view.take() {
            let desktop = cx.entity();
            let window = self.ui.main_window;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    desktop.update(cx, |this, cx| {
                        this.reopen_window(list, pick_title.as_deref(), &query, window, cx);
                    });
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

    pub(super) fn saves_action(
        &mut self,
        action: SavesAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use veyveytool_saves::Request as Do;
        let view = self.saves.view.clone();
        match action {
            SavesAction::Run(command) => return self.saves_command(command, window, cx),
            SavesAction::Load(save) => self.saves.send(Do::Load {
                save,
                mark_active: true,
            }),
            SavesAction::Reveal(entry) => {
                if let Some(id) = self.workspaces.open
                    && self.has_saves_pane(id)
                {
                    if self.panes.zoomed.is_some_and(|(scope, slot)| {
                        scope == panes::Scope::Custom(id)
                            && slot != veyveytool_core::custom::Slot::Saves
                    }) {
                        self.panes.zoomed = None;
                    }
                    self.saves.has_keys = true;
                } else {
                    self.go(Location {
                        tab: Tab::Saves,
                        context: self.context(),
                    });
                }
                self.saves.revealing = Some(entry);
                window.focus(&self.ui.focus, cx);
                self.saves.send(Do::Reveal(entry));
            }
            SavesAction::ShowFile => {
                let shown = self.saves.tree.selected.and_then(|entry| view.file(entry));
                if let Some(path) = shown.or_else(|| Some(view.state_dir.clone())) {
                    cx.reveal_path(&path);
                }
            }
            SavesAction::Game(game) => self.saves.send(Do::SetGame(game)),
            SavesAction::Profile(profile) => {
                self.saves.auto_mark_next_profile = true;
                self.saves.send(Do::SetProfile(profile));
            }
            SavesAction::AddGame(name, file) => self.saves.send(Do::CreateGame(name, file)),
            SavesAction::ChooseFile(game) => self.choose_save_file(game, cx),
            SavesAction::RenameGame(game) => {
                if let Some(row) = view.games.iter().find(|row| row.id == game) {
                    self.ask(Prompt::RenameGame(game), &row.name, window, cx);
                }
            }
            SavesAction::DeleteGame(game) => {
                self.ask(Prompt::DeleteGame(game), "", window, cx);
            }
            SavesAction::NewProfile => {
                if let Some(game) = view.game {
                    self.ask(Prompt::NewProfile(game), "", window, cx);
                }
            }
            SavesAction::RenameProfile(profile) => {
                if let Some(row) = view.profiles.iter().find(|row| row.id == profile) {
                    self.ask(Prompt::RenameProfile(profile), &row.name, window, cx);
                }
            }
            SavesAction::DeleteProfile(profile) => {
                self.ask(Prompt::DeleteProfile(profile), "", window, cx);
            }
            SavesAction::Upgrade => self.saves.send(Do::Upgrade),
            SavesAction::Import(action) => self.import_action(action, cx),
            SavesAction::ReadOnly(on) => self.saves.send(Do::SetReadOnly(on)),
            SavesAction::Confirm => self.answer(window, cx),
            SavesAction::Cancel => {
                if let Some(Prompt::Search { from }) = self.saves.prompt.take()
                    && let Some(from) = from
                {
                    self.saves.tree.select(&view, from);
                    self.selected_save(cx);
                }
                window.focus(&self.ui.focus, cx);
                if let Some((list, pick_title, query)) = self.saves.return_window.take() {
                    self.reopen_window(list, pick_title.as_deref(), &query, window, cx);
                }
            }
            SavesAction::PickLink => {
                let items = self.link_items();
                self.open_picker(items, "Link a place, item, workspace…", window, cx);
            }
            SavesAction::Edit(entries, edits) => self.edit_entries(&entries, &edits),
            SavesAction::About(extra) => self.saves_extra(extra, window, cx),
            SavesAction::Search(list) => self.open_window(list, true, window, cx),
            SavesAction::PickValue(key) => self.pick_value(&key, window, cx),
            SavesAction::PickFilter => self.pick_filter(window, cx),
            SavesAction::AddFilter(part) => {
                if self.saves.run.is_some() {
                    self.show_run(None, cx);
                }
                self.add_filter(&part);
            }
            SavesAction::ClearFilter => self.filter_saves(String::new()),
            SavesAction::Reread(save) => {
                let describe = self.describe_as(self.saves_game(), false, true, cx);
                if describe.snapshot.is_some() {
                    self.saves.send(Do::Describe(save, describe));
                } else {
                    self.set_status("Attach the game first".into(), true);
                }
            }
            SavesAction::ShowRun(run) => self.show_run(run, cx),
            SavesAction::AddRuns(runs) => {
                self.add_runs(runs.to_vec(), cx);
                self.saves.edit_splits = false;
            }
            SavesAction::NewRun => self.ask(Prompt::NewRun, "", window, cx),
            SavesAction::ImportSplits => self.import_splits(cx),
            SavesAction::RenameRun(key) => {
                if let Some(name) = self.saves.runs.get(&key).map(|run| run.name.clone()) {
                    self.ask(Prompt::RenameRun(key), &name, window, cx);
                }
            }
            SavesAction::DeleteRun(key) => self.ask(Prompt::DeleteRun(key), "", window, cx),
            SavesAction::EditSplits(true) => self.saves.edit_splits = true,
            SavesAction::EditSplits(false) => {
                self.finish_splits(cx);
                window.focus(&self.ui.focus, cx);
            }
            SavesAction::PickForSplit => self.pick_for_split(window, cx),
            SavesAction::LoadSplit(step) => match self.run_order() {
                Some(order) => self.saves.send(Do::LoadSplit(order, step)),
                None => self.set_status(
                    "No run is open, and the active save isn't in one".into(),
                    true,
                ),
            },
            SavesAction::Setting(change) => self.change_setting(&change),
            SavesAction::ShowLibrary => cx.reveal_path(&view.state_dir),
            SavesAction::OpenConfig => {
                let path = self.bawa_config();
                match path.filter(|path| path.exists()) {
                    Some(path) => cx.open_with_system(&path),
                    None => self.set_status("bawa has no config.toml yet".into(), false),
                }
            }
            SavesAction::Preferences(preferences) => match preferences.save() {
                Ok(()) => self.saves.preferences = preferences,
                Err(error) => self.set_status(format!("Save settings: {error:#}"), true),
            },
            SavesAction::OpenLink(link) => self.open_save_link(&link, window, cx),
            SavesAction::UndoLoad => self.saves.send(Do::UndoLoad),
            SavesAction::PickNoteLink => {
                let Some(entry) = self.saves.note.as_ref().map(|note| note.entry) else {
                    return;
                };
                let items = links::catalog(&self.saves_editions())
                    .into_iter()
                    .map(|target| PickItem {
                        title: target.name().to_owned(),
                        detail: kind_of(&target),
                        action: Action::Saves(SavesAction::InsertNoteLink(
                            entry,
                            format!("[[{}]]", target.name()),
                        )),
                        game: Some(target.game()),
                    })
                    .collect();
                self.open_picker(items, "Link a place or item…", window, cx);
            }
            SavesAction::InsertNoteLink(entry, text) => {
                let note = self.saves.note.as_ref();
                let note = note.filter(|note| note.entry == entry);
                if let Some(state) = note.map(|note| note.state.clone()) {
                    state.update(cx, |state, cx| {
                        state.focus(window, cx);
                        state.insert(format!("{text} "), window, cx);
                    });
                }
            }
        }
        cx.notify();
    }

    fn saves_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        use veyveytool_saves::Request as Do;
        let view = self.saves.view.clone();
        let before = self.saves.tree.selected;
        let count = self.saves.count.take();
        if self.saves.run.is_some() && self.run_command(command, count, cx) {
            return;
        }
        // Clears the marks first, then the filter.
        if command == Command::Reset
            && self.saves.tree.marked.is_empty()
            && !self.saves.filter.is_empty()
        {
            self.filter_saves(String::new());
            cx.notify();
            return;
        }
        let tree = &mut self.saves.tree;
        if count.is_some_and(|count| tree.navigate_by(&view, command, count))
            || tree.navigate(&view, command)
        {
            self.selected_save(cx);
            if self.saves.tree.selected != before {
                self.auto_mark_selected();
            }
            cx.notify();
            return;
        }
        // When a run is open, resolve commands from the highlighted run row
        // rather than a stale tree selection in another profile.
        let (selected, save) = if self.open_run().is_some() {
            match &self.saves.row {
                Some(runs::RunRow::Save { save, .. }) => {
                    let node = view.node(*save);
                    if node.is_none()
                        && matches!(
                            command,
                            Command::LoadSaveFile
                                | Command::MarkSaveFile
                                | Command::ReplaceSaveFile
                                | Command::Rename
                                | Command::DeleteFile
                        )
                    {
                        self.saves.send(Do::Reveal(*save));
                        cx.notify();
                        return;
                    }
                    (node, node.filter(|n| !n.is_folder).map(|n| n.id))
                }
                _ => (None, None),
            }
        } else {
            let node = self.saves.tree.node(&view);
            (node, node.filter(|n| !n.is_folder).map(|n| n.id))
        };
        match command {
            Command::LoadSaveFile => {
                if let Some(save) = save {
                    self.saves.send(Do::Load {
                        save,
                        mark_active: true,
                    });
                }
            }
            Command::LoadActiveSaveFile => self.saves.send(Do::LoadActive),
            Command::LoadRandomSaveFile => self.saves.send(Do::LoadRandom),
            Command::MarkSaveFile => {
                if let Some(save) = save {
                    self.saves.send(Do::Mark(save));
                }
            }
            Command::ImportSaveFile | Command::ImportSaveFileTopLevel => {
                let top_level = command == Command::ImportSaveFileTopLevel;
                let describe = self.describe_game(self.saves_game(), true, cx);
                self.saves.send(Do::Import {
                    at: self
                        .saves
                        .tree
                        .context(&view, top_level)
                        .map(Position::Last),
                    describe,
                    make_active: false,
                });
            }
            Command::ReplaceSaveFile => {
                if let Some(save) = save {
                    self.ask(Prompt::Replace(save), "", window, cx);
                }
            }
            Command::Rename => {
                if let Some(node) = selected {
                    let name = self.saves.config.rename_start(&node.name).to_owned();
                    self.ask(Prompt::Rename(node.id), &name, window, cx);
                }
            }
            Command::DeleteFile => {
                let entries = match count {
                    Some(count) if self.saves.run.is_none() => self.saves.tree.from_selected(count),
                    _ => self.saves.targets(),
                };
                if !entries.is_empty() {
                    self.ask(Prompt::Delete(entries), "", window, cx);
                }
            }
            Command::CreateFolder | Command::CreateFolderTopLevel => {
                let top_level = command == Command::CreateFolderTopLevel;
                if let Some(parent) = self.saves.tree.context(&view, top_level) {
                    self.ask(Prompt::NewFolder(parent), "", window, cx);
                }
            }
            Command::MoveEntries | Command::MoveEntriesTopLevel => {
                let top_level = command == Command::MoveEntriesTopLevel;
                let tree = &mut self.saves.tree;
                if !tree.marked.is_empty()
                    && let Some(to) = tree.destination(&view, top_level)
                {
                    let entries = tree.targets(&view);
                    tree.marked.clear();
                    if let Position::First(Parent::Folder(folder)) = to {
                        tree.expanded.insert(folder);
                    }
                    self.saves.send(Do::Move(entries, to));
                }
            }
            Command::MoveUp | Command::MoveDown => {
                let up = command == Command::MoveUp;
                if let Some((entry, to)) = self.saves.tree.shift(&view, up, count) {
                    self.saves.send(Do::Move(vec![entry], to));
                }
            }
            Command::EnterSearch => {
                let from = self.saves.tree.selected;
                self.ask(Prompt::Search { from }, "", window, cx);
            }
            Command::RepeatLastSearch | Command::RepeatLastSearchBackward => {
                let backward = command == Command::RepeatLastSearchBackward;
                let tree = &mut self.saves.tree;
                let mut matched = false;
                for _ in 0..count.unwrap_or(1).min(view.nodes.len()) {
                    let found = tree.search(&view, &self.saves.searched, tree.selected, backward);
                    let Some(found) = found else {
                        break;
                    };
                    matched = true;
                    tree.select(&view, found);
                }
                if matched {
                    self.selected_save(cx);
                    self.auto_mark_selected();
                } else if !self.saves.searched.is_empty() {
                    self.set_status(format!("Pattern not found: {}", self.saves.searched), true);
                }
            }
            Command::OpenFuzzyFinder | Command::OpenFuzzyFinderGlobal => {
                let everywhere = command == Command::OpenFuzzyFinderGlobal;
                let items = self.save_items(everywhere);
                self.open_picker(items, "Find a save…", window, cx);
            }
            Command::OpenGameWindow => self.open_window(List::Games, false, window, cx),
            Command::OpenProfileWindow => self.open_window(List::Profiles, false, window, cx),
            Command::ToggleHelp => self.saves.help = !self.saves.help,
            // The tab isn't a program of its own.
            Command::Quit => {}
            _ => {}
        }
        cx.notify();
    }

    fn ask(&mut self, prompt: Prompt, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Below 80 ms a menu that was just closed would take the focus back.
        let is_text = prompt.is_text();
        self.saves.text = text.to_owned();
        self.saves.prompt = Some(prompt);
        if is_text {
            self.focus_field(Field::Saves, window, cx);
            self.focus_after_menu(Field::Saves, window, cx);
        } else {
            window.focus(&self.ui.focus, cx);
        }
        cx.notify();
    }

    /// Hotkeys the desktop runs as commands of their own come here.
    pub(super) fn listen_for_save_hotkeys(&mut self, cx: &mut Context<Self>) {
        // The demo has no real saves.
        if self.mock.is_some() {
            return;
        }
        let mut calls = self.client.saves_calls();
        cx.spawn(async move |this, cx| {
            while let Some(call) = calls.recv().await {
                let done = this.update(cx, |this, cx| {
                    if call.take() {
                        this.quick_save(call.game, call.value.as_deref(), Some(call.reply), cx);
                    }
                });
                if done.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// A hotkey this window caught by itself.
    pub(super) fn saves_hotkey(
        &mut self,
        targets: &[String],
        value: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let target_games: Vec<Game> = LINK_GAMES
            .into_iter()
            .filter(|game| targets.iter().any(|target| target == game_id(*game)))
            .collect();
        let running: Vec<Game> = self
            .snapshot
            .processes
            .iter()
            .map(|process| process.game)
            .collect();
        let foreground = if running.len() > 1 {
            veyveytool_core::saves::foreground_game()
        } else {
            None
        };
        let game = match veyveytool_core::saves::resolve_target_game(
            &target_games,
            &running,
            foreground,
        ) {
            veyveytool_core::saves::TargetGame::Known(game) => Some(game_id(game).to_owned()),
            veyveytool_core::saves::TargetGame::OpenLibrary => None,
            veyveytool_core::saves::TargetGame::Ambiguous => {
                return self.saves_notice(
                    "Multiple games are running; focus one first".into(),
                    true,
                    cx,
                );
            }
            veyveytool_core::saves::TargetGame::NoneRunning => {
                if let [single] = targets {
                    Some(single.clone())
                } else {
                    return self.saves_notice(
                        "None of the hotkey's games is running".into(),
                        true,
                        cx,
                    );
                }
            }
        };
        self.quick_save(game, value, None, cx);
    }

    /// Do what a hotkey is for, in this game or else the open one.
    fn quick_save(
        &mut self,
        game: Option<String>,
        value: Option<&str>,
        reply: Option<std::sync::mpsc::SyncSender<veyveytool_saves::Answer>>,
        cx: &mut Context<Self>,
    ) {
        use veyveytool_saves::quick::Quick;
        let action = match Quick::parse(value.unwrap_or_default()) {
            Ok(action) => action,
            Err(error) => {
                let text = format!("{error:#}");
                if let Some(reply) = reply {
                    let _ = reply.try_send(Err(text.clone()));
                }
                return self.saves_notice(text, true, cx);
            }
        };
        self.start_saves(cx);
        let describe = if action == Quick::Import {
            let attached = (self.snapshot.game)
                .filter(|_| self.snapshot.connection.is_some())
                .filter(|attached| match &game {
                    Some(game) => game == game_id(*attached),
                    None => self.saves_game() == Some(*attached),
                });
            self.describe_game(attached, true, cx)
        } else {
            Default::default()
        };
        let order = self
            .open_run()
            .filter(|run| {
                game.is_none() || run.game.is_empty() || game.as_deref() == Some(run.game.as_str())
            })
            .map(veyveytool_core::saves::order);
        let runs = if matches!(action, Quick::Split(_)) && order.is_none() {
            self.saves
                .runs
                .entries
                .iter()
                .map(veyveytool_core::saves::order)
                .collect()
        } else {
            Vec::new()
        };
        self.saves.send(veyveytool_saves::Request::Quick {
            game,
            action,
            describe,
            order,
            runs,
            reply,
        });
    }

    /// Say what a hotkey did, also to someone who only sees the game.
    fn saves_notice(&mut self, text: String, is_error: bool, cx: &mut Context<Self>) {
        let mut chars = text.chars();
        let text = (chars.next()).map_or(String::new(), |first| {
            first.to_uppercase().chain(chars).collect()
        });
        self.set_status(text.clone(), is_error);
        if self.saves.preferences.on_screen {
            self.show_osd(text, is_error, cx);
        }
        cx.notify();
    }

    /// Whether a delayed focus is still for the prompt that asked for it.
    pub(super) fn save_prompt_is_text(&self) -> bool {
        self.saves.prompt.as_ref().is_some_and(Prompt::is_text)
    }

    /// The part of a name to select for renaming: all but the extension.
    pub(super) fn save_name_range(&self) -> std::ops::Range<usize> {
        let text = &self.saves.text;
        let is_save = match self.saves.prompt {
            Some(Prompt::Rename(entry)) => {
                (self.saves.view.node(entry)).is_some_and(|node| !node.is_folder)
            }
            _ => false,
        };
        let end = match text.rfind('.') {
            Some(dot) if is_save && dot > 0 => dot,
            _ => text.len(),
        };
        match self.saves.config.rename_cursor {
            RenameCursor::BeforeExt => 0..end,
            RenameCursor::Start if is_save => 0..0,
            RenameCursor::End if is_save => text.len()..text.len(),
            _ => 0..end,
        }
    }

    pub(super) fn save_text_changed(&mut self, text: String) {
        self.saves.text = text;
        if let Some(Prompt::Search { from }) = self.saves.prompt
            && self.saves.config.incremental_search
        {
            let view = self.saves.view.clone();
            let found = self
                .saves
                .tree
                .search(&view, &self.saves.text, from, false)
                .or(from);
            if let Some(found) = found {
                self.saves.tree.select(&view, found);
                if let (Some(row), Some(scroll)) =
                    (self.saves.tree.row(), self.ui.lists.get("saves"))
                {
                    scroll.scroll_to_item(row, ScrollStrategy::Nearest);
                }
            }
        }
    }

    fn answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use veyveytool_saves::Request as Do;
        let Some(prompt) = self.saves.prompt.take() else {
            return;
        };
        let text = std::mem::take(&mut self.saves.text);
        if prompt.is_text()
            && !matches!(prompt, Prompt::Search { .. } | Prompt::Path(_))
            && let Err(error) = veyveytool_saves::validate_name(text.trim())
        {
            self.set_status(error.to_string(), true);
            self.saves.text = text;
            self.saves.prompt = Some(prompt);
            return;
        }
        if let Prompt::Path(wanted) = &prompt {
            let path = veyveytool_saves::paths::typed(&text);
            let there = if wanted.is_folder() {
                path.is_dir()
            } else {
                path.is_file()
            };
            if !there {
                let what = if wanted.is_folder() { "folder" } else { "file" };
                self.set_status(format!("No {what} at {}", path.display()), true);
                self.saves.text = text;
                self.saves.prompt = Some(prompt);
                return;
            }
        }
        let return_window = self.saves.return_window.take();
        window.focus(&self.ui.focus, cx);
        let request = match prompt {
            Prompt::Path(wanted) => {
                return self.path_chosen(wanted, veyveytool_saves::paths::typed(&text), cx);
            }
            Prompt::Search { from } => {
                if !text.is_empty() {
                    let view = self.saves.view.clone();
                    let found = self.saves.tree.search(&view, &text, from, false);
                    if let Some(found) = found {
                        self.saves.tree.select(&view, found);
                        self.saves.searched = text;
                        self.selected_save(cx);
                        self.auto_mark_selected();
                    } else {
                        if let Some(from) = from {
                            self.saves.tree.select(&view, from);
                            self.selected_save(cx);
                        }
                        self.set_status(format!("Pattern not found: {text}"), true);
                    }
                } else {
                    self.selected_save(cx);
                }
                return;
            }
            Prompt::Rename(entry) => Do::Rename(entry, text),
            Prompt::NewFolder(parent) => Do::CreateFolder(parent, text),
            Prompt::NewGame(file) => Do::CreateGame(text, file),
            Prompt::RenameGame(game) => Do::RenameGame(game, text),
            Prompt::NewProfile(_) => Do::CreateProfile(text),
            Prompt::RenameProfile(profile) => Do::RenameProfile(profile, text),
            Prompt::Replace(save) => {
                Do::Replace(save, self.describe_game(self.saves_game(), false, cx))
            }
            Prompt::NewRun => {
                let name = text.trim().to_owned();
                self.add_runs(vec![veyveytool_runs::Run::new(&name, [])], cx);
                if let Some((list, _, query)) = return_window {
                    self.reopen_window(list, Some(&name), &query, window, cx);
                }
                return;
            }
            Prompt::RenameRun(key) => {
                let name = text.trim().to_owned();
                self.rename_run(&key, name.clone(), cx);
                if let Some((list, _, query)) = return_window {
                    self.reopen_window(list, Some(&name), &query, window, cx);
                }
                return;
            }
            Prompt::DeleteRun(key) => {
                self.delete_run(&key, cx);
                if let Some((list, pick_title, query)) = return_window {
                    self.reopen_window(list, pick_title.as_deref(), &query, window, cx);
                }
                return;
            }
            Prompt::Delete(entries) => Do::Delete(entries),
            Prompt::DeleteGame(game) => Do::DeleteGame(game),
            Prompt::DeleteProfile(profile) => Do::DeleteProfile(profile),
        };
        if let Some((list, pick_title, query)) = return_window {
            let pick = match &request {
                Do::CreateGame(name, _)
                | Do::RenameGame(_, name)
                | Do::CreateProfile(name)
                | Do::RenameProfile(_, name) => Some(name.clone()),
                _ => pick_title,
            };
            self.saves.reopen_after_view = Some((list, pick, query));
        }
        self.saves.send(request);
    }

    fn choose_path(&mut self, wanted: PathFor, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: !wanted.is_folder(),
            directories: wanted.is_folder(),
            multiple: false,
            prompt: Some(wanted.answer().into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.path_chosen(wanted, path, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        // The path is typed instead, in the bar of the Saves tab.
                        this.go(Location {
                            tab: Tab::Saves,
                            context: this.context(),
                        });
                        this.saves.text = String::new();
                        this.saves.prompt = Some(Prompt::Path(wanted));
                        this.ui.focus_request = Some(Field::Saves);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn path_chosen(&mut self, wanted: PathFor, path: PathBuf, cx: &mut Context<Self>) {
        use veyveytool_saves::Request as Do;
        match wanted {
            PathFor::Relocate(source) => self.saves.send(Do::Relocate(source, path)),
            PathFor::ImportFolder => self.saves.send(Do::ImportFolder(path)),
            PathFor::Splits => self.splits_chosen(&path, cx),
            PathFor::SaveFile(Some(game)) => self.saves.send(Do::SetSaveFile(game, path)),
            PathFor::SaveFile(None) => {
                // Two games' saves can only be told apart by where they are.
                let known = veyveytool_saves::games::matching(&path);
                let games = &self.saves.view.games;
                match known[..] {
                    [known] if !games.iter().any(|g| g.name == known.folder_name()) => {
                        self.saves.send(Do::CreateGame(known.folder_name(), path));
                    }
                    _ => {
                        self.saves.text = String::new();
                        self.saves.prompt = Some(Prompt::NewGame(path));
                        self.ui.focus_request = Some(Field::Saves);
                    }
                }
            }
        }
    }

    fn choose_save_file(&mut self, game: Option<GameId>, cx: &mut Context<Self>) {
        self.choose_path(PathFor::SaveFile(game), cx);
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

    fn saves_editions(&self) -> Vec<GameEdition> {
        match self.saves_game() {
            Some(game) => vec![game.into()],
            None => map::scope_games(&Default::default(), self.context().game),
        }
    }

    /// Everything a save can be bound to: places and items of its game,
    /// workspaces, loadouts and grace presets.
    fn link_items(&self) -> Vec<PickItem> {
        let editions = self.saves_editions();
        // What's selected now, whatever is by the time one is picked.
        let entries = self.edited();
        let item = |link: Link, detail: String, game: Option<Game>| PickItem {
            title: link.name.clone(),
            detail,
            action: Action::Saves(SavesAction::Edit(
                entries.clone(),
                Rc::new([Edit::Link(link, true)]),
            )),
            game,
        };
        let mut items: Vec<_> = links::catalog(&editions)
            .into_iter()
            .map(|target| {
                let game = target.game();
                let (kind, id) = match &target {
                    links::Target::Place { place, .. } => ("place", place.place_id.clone()),
                    // Catalog positions change between versions, names don't.
                    links::Target::Item { name, .. } => ("item", name.clone()),
                };
                item(
                    Link {
                        kind: kind.into(),
                        game: game_id(game).into(),
                        id,
                        name: target.name().to_owned(),
                    },
                    kind_of(&target),
                    Some(game),
                )
            })
            .collect();
        items.extend(self.workspaces.store.entries.iter().map(|workspace| {
            item(
                Link {
                    kind: "workspace".into(),
                    game: String::new(),
                    id: workspace.id.to_string(),
                    name: workspace.name.clone(),
                },
                "workspace".into(),
                workspace.game(),
            )
        }));
        if editions.contains(&GameEdition::EldenRing) {
            use veyveytool_core::library::presets::Kind;
            for (kind, id) in [(Kind::Loadout, "loadout"), (Kind::Graces, "graces")] {
                items.extend(
                    self.snapshot
                        .er_presets
                        .names(kind)
                        .into_iter()
                        .map(|name| {
                            item(
                                Link {
                                    kind: id.into(),
                                    game: game_id(Game::EldenRing).into(),
                                    id: name.clone(),
                                    name,
                                },
                                kind.noun().into(),
                                Some(Game::EldenRing),
                            )
                        }),
                );
            }
        }
        items
    }

    fn open_save_link(&mut self, link: &Link, window: &mut Window, cx: &mut Context<Self>) {
        let game = LINK_GAMES
            .into_iter()
            .find(|game| game_id(*game) == link.game);
        let gone = format!("{} doesn't exist anymore", link.name);
        match (&*link.kind, game) {
            ("place", Some(_)) => {
                self.open_link(&format!("place|{}|{}", link.game, link.id), window, cx);
            }
            ("item", Some(game)) => {
                let index = library::entries(game, Library::Items)
                    .into_iter()
                    .position(|item| item.name == link.id);
                match index {
                    Some(index) => {
                        self.open_link(&format!("item|{}|{index}", link.game), window, cx);
                    }
                    None => self.set_status(gone, true),
                }
            }
            ("workspace", _) => {
                match link
                    .id
                    .parse()
                    .ok()
                    .filter(|id| self.workspaces.store.get(*id).is_some())
                {
                    Some(id) => self.action(Action::OpenCustom(id), window, cx),
                    None => self.set_status(gone, true),
                }
            }
            ("loadout" | "graces", Some(game)) => {
                use veyveytool_core::library::presets::Kind;
                let (kind, section) = if link.kind == "loadout" {
                    (Kind::Loadout, Section::Items)
                } else {
                    (Kind::Graces, Section::Travel)
                };
                if !self.snapshot.er_presets.names(kind).contains(&link.id) {
                    return self.set_status(gone, true);
                }
                self.presets.er_preset.insert(kind, link.id.clone());
                self.go(Location {
                    tab: Tab::Practice,
                    context: FeatureContext { game, section },
                });
            }
            _ => self.set_status(format!("{} was made by a newer version", link.name), true),
        }
    }

    /// Whether bawa's keys work now: in the tab, or in its pane of the open
    /// workspace while that's in use and not hidden behind another zoomed pane.
    fn saves_has_keys(&self) -> bool {
        match self.workspaces.open {
            Some(id) => {
                if !self.saves.has_keys || !self.has_saves_pane(id) {
                    return false;
                }
                if let Some((panes::Scope::Custom(zoom_id), slot)) = self.panes.zoomed
                    && zoom_id == id
                    && slot != veyveytool_core::custom::Slot::Saves
                {
                    return false;
                }
                true
            }
            None => self.workspace.location.tab == Tab::Saves,
        }
    }

    pub(super) fn has_saves_pane(&self, workspace: u64) -> bool {
        (self.slots_of(workspace)).contains(&veyveytool_core::custom::Slot::Saves)
    }

    /// bawa's keys, while the tab is open and nothing is being typed.
    pub(super) fn saves_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_main = window.window_handle().window_id() == self.ui.main_window.window_id();
        if !is_main || !self.saves_has_keys() {
            return false;
        }
        let picker = match &self.ui.palette {
            // Keys are for the search once it has the focus.
            Some(palette) if palette.window.is_none() || !self.ui.focus.is_focused(window) => {
                return false;
            }
            Some(palette) => palette.window,
            None => None,
        };
        let held = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if key == "escape" && cx.stop_active_drag(window) {
            self.saves.drop = None;
            return true;
        }
        let is_app = is_app_key(&event.keystroke);
        let chord = Chord::new(key, held.control, held.alt, held.shift);
        // Only a command that comes right after it has a count.
        let had_count = self.saves.count.get().is_some();
        if had_count && (key == "escape" || is_app) {
            self.saves.count.take();
            cx.notify();
            if !is_app {
                return true;
            }
        }
        if let Some(picker) = picker {
            if self.saves.config.window_command(picker, &chord).is_none()
                && self.saves.count.push(&self.saves.config, &chord)
            {
                cx.notify();
                return true;
            }
            return !is_app && self.picker_key(picker, &chord, window, cx);
        }
        // Nothing happens behind the list of keys.
        if self.saves.help && !is_app {
            let scroll = self.ui.scrolls.get("saves-keys").cloned();
            let step = |delta: f32| {
                if let Some(scroll) = &scroll {
                    let before = scroll.offset();
                    let to = (before.y + px(delta)).clamp(-scroll.max_offset().y, px(0.));
                    scroll.set_offset(point(before.x, to));
                }
            };
            if key == "escape" || self.saves.config.command(&chord) == Some(Command::ToggleHelp) {
                self.saves.help = false;
                cx.notify();
            } else if key == "pagedown" {
                step(-180.);
            } else if key == "pageup" {
                step(180.);
            } else if let Some(cmd) = self.saves.config.help_command(&chord) {
                match cmd {
                    HelpCommand::Abort => {
                        self.saves.help = false;
                        cx.notify();
                    }
                    HelpCommand::ScrollDown => step(-32.),
                    HelpCommand::ScrollUp => step(32.),
                    HelpCommand::GoToTop => {
                        if let Some(scroll) = &scroll {
                            scroll.set_offset(point(px(0.), px(0.)));
                        }
                    }
                    HelpCommand::GoToBottom => {
                        if let Some(scroll) = &scroll {
                            scroll.set_offset(point(px(0.), -scroll.max_offset().y));
                        }
                    }
                }
            }
            return true;
        }
        if self.saves.prompt.as_ref().is_some_and(Prompt::is_text) {
            if key == "escape" {
                self.saves_action(SavesAction::Cancel, window, cx);
                return true;
            }
            return false;
        }
        if self.typing(window, cx) {
            let in_splits = self
                .saves
                .splits
                .as_ref()
                .is_some_and(|ed| ed.state.read(cx).focus_handle(cx).is_focused(window));
            if in_splits && ((held.control && key == "enter") || key == "escape") {
                self.saves_action(SavesAction::EditSplits(false), window, cx);
                return true;
            }
            if key == "escape" {
                let filter = self.field_key(self.context(), Field::SavesFilter, window);
                if (self.ui.inputs.get(&filter))
                    .is_some_and(|input| input.state.read(cx).focus_handle(cx).is_focused(window))
                {
                    self.filter_saves(String::new());
                }
                self.saves.send_note();
                window.focus(&self.ui.focus, cx);
                cx.notify();
                return true;
            }
            return false;
        }
        if self.saves.prompt.is_some() {
            // The buttons take Enter and Space when they have the focus.
            if matches!(key, "space" | "enter") && !self.ui.focus.is_focused(window) {
                return false;
            }
            if !is_app {
                match self.saves.config.answer(&chord) {
                    Some(true) => self.saves_action(SavesAction::Confirm, window, cx),
                    Some(false) => self.saves_action(SavesAction::Cancel, window, cx),
                    None => {}
                }
                return true;
            }
        }
        // Space and Enter press the focused button, if it's one.
        let is_press = matches!(key, "space" | "enter") && !self.ui.focus.is_focused(window);
        if is_app || is_press {
            return false;
        }
        if self.saves.count.push(&self.saves.config, &chord) {
            cx.notify();
            return true;
        }
        match self.saves.config.command(&chord) {
            Some(command) => {
                self.saves_command(command, window, cx);
                true
            }
            // A modifier by itself comes before the key it's for.
            None if matches!(key, "shift" | "control" | "alt" | "platform") => false,
            None => match self.saves.config.extra(&chord) {
                Some(extra) => {
                    self.saves.count.take();
                    self.saves_extra(extra, window, cx);
                    true
                }
                None => {
                    if self.saves.count.take().is_some() {
                        cx.notify();
                    }
                    false
                }
            },
        }
    }
}

impl Desktop {
    /// One of bawa's windows, as a picker that takes bawa's keys until a search
    /// is typed. With `search`, that's right away, and what the list's menu
    /// would have comes after the list.
    fn open_window(
        &mut self,
        list: List,
        search: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.saves.view.clone();
        let item = |title: &str, active: bool, saves: Option<usize>, action| {
            let mut detail = saves.map_or(String::new(), |count| {
                format!("{count} {}", if count == 1 { "save" } else { "saves" })
            });
            if active {
                detail = if detail.is_empty() {
                    "Active".into()
                } else {
                    format!("Active · {detail}")
                };
            }
            PickItem {
                title: title.to_owned(),
                detail,
                action: Action::Saves(action),
                game: None,
            }
        };
        let (mut items, selected, placeholder): (Vec<_>, _, _) = match list {
            List::Games => (
                view.games
                    .iter()
                    .map(|game| {
                        let active = Some(game.id) == view.game;
                        item(&game.name, active, None, SavesAction::Game(game.id))
                    })
                    .collect(),
                view.games.iter().position(|row| Some(row.id) == view.game),
                "Open a game…",
            ),
            List::Profiles => (
                view.profiles
                    .iter()
                    .map(|profile| {
                        item(
                            &profile.name,
                            Some(profile.id) == view.profile,
                            Some(view.saves_in(profile.id)),
                            SavesAction::Profile(profile.id),
                        )
                    })
                    .collect(),
                view.profiles
                    .iter()
                    .position(|row| Some(row.id) == view.profile),
                "Open a profile…",
            ),
            List::Runs => {
                let open = self.open_run().map(|run| run.key.clone());
                let runs = self.listed_runs();
                let selected = (runs.iter()).position(|(run, _)| Some(&run.key) == open.as_ref());
                let all = SavesAction::ShowRun(None);
                let all = item("All saves", open.is_none(), Some(view.save_count()), all);
                let runs = runs.into_iter().map(|(run, saves)| {
                    let active = Some(&run.key) == open.as_ref();
                    let action = SavesAction::ShowRun(Some(run.key.clone()));
                    let mut item = item(&run.name, active, (saves > 0).then_some(saves), action);
                    let splits = view::counted(run.splits.len(), "split", "splits");
                    item.detail = match item.detail.as_str() {
                        "" => splits,
                        detail => format!("{detail} · {splits}"),
                    };
                    item
                });
                (
                    std::iter::once(all).chain(runs).collect(),
                    selected.map(|row| row + 1),
                    "Open a run…",
                )
            }
        };
        if search {
            let extras = self.list_actions(list);
            items.extend(
                (extras.into_iter()).map(|(text, action)| item(&text, false, None, action)),
            );
        }
        self.open_picker(items, placeholder, window, cx);
        if let Some(palette) = &mut self.ui.palette {
            palette.window = Some(match list {
                List::Games => Picker::Games,
                // bawa has no runs. Their window has the keys of the profiles'.
                List::Profiles | List::Runs => Picker::Profiles,
            });
            palette.selected = selected.unwrap_or_default();
        }
        self.show_picked(ScrollStrategy::Nearest);
        if !search {
            window.focus(&self.ui.focus, cx);
        }
    }

    fn reopen_window(
        &mut self,
        list: List,
        select_title: Option<&str>,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_window(list, false, window, cx);
        if let Some(palette) = &mut self.ui.palette {
            if !query.is_empty() {
                palette.query = query.to_owned();
                palette.pick();
            }
            if let Some(title) = select_title
                && let Some(pos) = palette.picked.iter().position(|idx| {
                    palette
                        .items
                        .get(*idx)
                        .is_some_and(|item| item.title == title)
                })
            {
                palette.selected = pos;
            }
        }
        self.show_picked(ScrollStrategy::Nearest);
    }

    /// `false` if the key does nothing in the window.
    fn picker_key(
        &mut self,
        picker: Picker,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let count = self.saves.count.take();
        let Some(palette) = &self.ui.palette else {
            return false;
        };
        let (selected, rows) = (palette.selected, palette.rows());
        let picked_item = (palette.picked.get(selected)).and_then(|item| palette.items.get(*item));
        let selected_title = picked_item.map(|item| item.title.clone());
        let query = palette.query.clone();
        let target = picked_item.map(|item| item.action.clone());
        let target = match target {
            Some(Action::Saves(action)) => Some(action),
            _ => None,
        };
        let is_runs = (palette.items.first())
            .is_some_and(|item| matches!(item.action, Action::Saves(SavesAction::ShowRun(_))));
        let list_kind = if is_runs {
            List::Runs
        } else if picker == Picker::Games {
            List::Games
        } else {
            List::Profiles
        };
        let config = self.saves.config.clone();
        if let Some(command) = config.window_command(picker, chord) {
            let returns = matches!(
                command,
                WindowCommand::Create
                    | WindowCommand::Rename
                    | WindowCommand::Delete
                    | WindowCommand::SetSaveFile
            );
            let action = match (command, target) {
                (WindowCommand::Abort, _) => None,
                (WindowCommand::Create, _) if is_runs => Some(SavesAction::NewRun),
                (WindowCommand::Create, _) => Some(match picker {
                    Picker::Games => SavesAction::ChooseFile(None),
                    Picker::Profiles => SavesAction::NewProfile,
                }),
                (WindowCommand::Select, Some(target)) => Some(target),
                (WindowCommand::Rename, Some(SavesAction::Game(game))) => {
                    Some(SavesAction::RenameGame(game))
                }
                (WindowCommand::Delete, Some(SavesAction::Game(game))) => {
                    Some(SavesAction::DeleteGame(game))
                }
                (WindowCommand::SetSaveFile, Some(SavesAction::Game(game))) => {
                    Some(SavesAction::ChooseFile(Some(game)))
                }
                (WindowCommand::Rename, Some(SavesAction::Profile(profile))) => {
                    Some(SavesAction::RenameProfile(profile))
                }
                (WindowCommand::Delete, Some(SavesAction::Profile(profile))) => {
                    Some(SavesAction::DeleteProfile(profile))
                }
                (WindowCommand::Rename, Some(SavesAction::ShowRun(Some(run)))) => {
                    Some(SavesAction::RenameRun(run))
                }
                (WindowCommand::Delete, Some(SavesAction::ShowRun(Some(run)))) => {
                    Some(SavesAction::DeleteRun(run))
                }
                // Nothing is selected.
                _ => return true,
            };
            self.ui.palette = None;
            if returns && action.is_some() {
                self.saves.return_window = Some((list_kind, selected_title, query));
            }
            if let Some(action) = action {
                self.saves_action(action, window, cx);
            }
            cx.notify();
            return true;
        }
        if is_runs && *chord == Chord::new("i", false, false, false) {
            self.ui.palette = None;
            self.saves_action(SavesAction::ImportSplits, window, cx);
            cx.notify();
            return true;
        }
        let to = match config.command(chord) {
            Some(Command::OnDown) => {
                count.map_or(1, |count| count.min(rows.saturating_sub(selected + 1))) as isize
            }
            Some(Command::OnUp) => -(count.map_or(1, |count| count.min(selected)) as isize),
            Some(Command::SelectFirst | Command::SelectLast) if count.is_some() => {
                let to = count.unwrap_or(1).min(rows.max(1)) - 1;
                to as isize - selected as isize
            }
            Some(Command::SelectFirst) => -(rows as isize),
            Some(Command::SelectLast) => rows as isize,
            Some(Command::EnterSearch) => {
                self.focus_field(Field::Palette, window, cx);
                return true;
            }
            Some(Command::OpenGameWindow) => {
                self.open_window(List::Games, false, window, cx);
                return true;
            }
            Some(Command::OpenProfileWindow) => {
                self.open_window(List::Profiles, false, window, cx);
                return true;
            }
            // Nothing happens behind the window.
            _ => return !matches!(chord.key.as_str(), "pageup" | "pagedown" | "tab"),
        };
        if let Some(palette) = &mut self.ui.palette {
            palette.step(to);
        }
        self.show_picked(ScrollStrategy::Nearest);
        cx.notify();
        true
    }
}

fn kind_of(target: &links::Target) -> String {
    match target {
        links::Target::Place { kind, .. } => kind.clone(),
        links::Target::Item { .. } => "item".into(),
    }
}
