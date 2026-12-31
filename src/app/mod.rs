mod actions;
mod app_icon;
mod assets;
mod fields;
mod fights;
#[cfg(feature = "launch")]
mod game_launch;
mod game_panel;
mod keyboard;
mod keyhints;
mod launch;
mod looks;
#[cfg(feature = "lua")]
mod lua;
mod palette;

mod camera;
mod canvas;
mod capture;
mod choices;
mod colors;
mod error_log;
mod hits;
mod home;
mod icons;
#[cfg(feature = "inspector")]
mod inspector;
#[cfg(feature = "viewer3d")]
pub(crate) use inspector::paths;
mod map;
#[cfg(feature = "viewer3d")]
mod map3d;
mod mock;
mod notes;
mod osd;
mod panes;
mod saver;
mod saves;
mod scale;
mod scope;
#[cfg(feature = "viewer3d")]
mod stage;
mod state;
mod themes;
#[cfg(feature = "unpacker")]
mod unpack;
mod updates;
mod viewports;
mod views;
mod widgets;
mod wizard;

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::{
    Disableable, Selectable, Sizable, Theme, ThemeMode,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};
use gpui::prelude::*;
use gpui_kit::{self as gpui, *};
#[cfg(feature = "inspector")]
pub(crate) use inspector::Shown as FightsShown;
pub use launch::run;
#[cfg(feature = "lua")]
pub(crate) use lua::{
    check as check_lua, export as export_lua, layer as lua_layer, types as lua_types,
};
#[cfg(feature = "viewer3d")]
pub(crate) use map3d::MapNavigation;
use std::{borrow::Cow, collections::HashMap, time::Instant};
use veyveytool_core::config;
use veyveytool_core::custom::WorkspaceGame as _;
pub use veyveytool_core::domain::Tab;
use veyveytool_core::{
    appearance::Scale,
    catalog,
    domain::Section,
    game::{GAMES, Game},
    keybind::{Bindings, Modifiers},
    library::{self, Library},
    search::{self, Destination},
    service::{self, Client, Request, Snapshot},
    sidebar::{Edit as PinEdit, Sidebar},
    workspace::{Context as FeatureContext, Location, Pane, Workspace},
};

use app_icon::{APP_ICON, default_app_icon, install_desktop_icon, load_app_icon, stored_app_icon};
use choices::Choice;
use colors::*;
use notes::{About, EditorSize, NoteKey};
use palette::{Chosen, Palette, PickItem};
use scale::dp;

/// What windows are called. A dev run can be told from the user's own.
fn app_name() -> &'static str {
    static IS_DEV: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| veyveytool_folders::home().is_some());
    if *IS_DEV {
        "veyveytool dev"
    } else {
        "veyveytool"
    }
}

/// Height of every control row so adjacent panes line up.
const ROW_HEIGHT: f32 = 44.;
/// Height of the top strip on every page and of the sidebar brand row.
const HEADER_HEIGHT: f32 = 52.;
/// Fixed width for feature search fields so they never jump between tabs.
const SEARCH_WIDTH: f32 = 280.;
/// How long a jumped-to control stays highlighted.
const LANDING: std::time::Duration = std::time::Duration::from_millis(900);
/// How many presses wait for a quick request; more are a stuck key.
const MAX_QUEUED: usize = 8;

/// The weak reference keeps the history identity unique without copying its rows.
type EventMatchKey = (
    std::sync::Weak<Vec<veyveytool_core::events::EventRow>>,
    String,
);

/// One row of the event log: an event flag change or an error.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LogRow {
    Event(usize),
    Error(usize),
}

#[derive(Clone)]
enum Action {
    SettingsPage(views::SettingsPage),
    Camera(camera::Edit),
    Fights(fights::Edit),
    #[cfg(feature = "inspector")]
    GameFolder(inspector::FolderAction),
    Go(Destination),
    Pin(PinEdit),
    /// Show one pane alone in its workspace, or the whole layout again.
    ZoomPane(Option<(panes::Scope, veyveytool_core::custom::Slot)>),
    GamePicker,
    Palette(String),
    ClosePalette,
    ClearSearch(FeatureContext, Field),
    PaletteMove(isize),
    PaletteRun(usize),
    History(usize),
    /// Attach to the game, after a choice when it runs more than once.
    AttachRunning,
    Attach(u32),
    Detach,
    Control(FeatureContext, usize, bool),
    /// Remove one of the player's special effects by id.
    RemoveEffect(FeatureContext, u32),
    Increment(FeatureContext, usize, i32),
    /// Set a number of the game.
    SetNumber(FeatureContext, usize, f32),
    Library(FeatureContext, Library),
    Select(FeatureContext, usize),
    RunLibrary(FeatureContext, library::Operation),
    CancelSpawn,
    Log(veyveytool_core::events::Action),
    Ds1Practice(veyveytool_core::ds1_practice::Action),
    StartupSpawn(Game, veyveytool_core::startup_spawn::Change),
    /// Item loadouts and grace or bonfire presets.
    Preset(panes::presets::PresetAction),
    ConfirmHotkey(bool),
    CancelHotkey,
    EditAct(Game, String, u32),
    ExportActs(Game),
    ImportActs,
    ConfirmAct,
    CancelAct,
    /// Move a 3D view to this pane.
    #[cfg(feature = "viewer3d")]
    ShowHere(viewports::Place),
    EventRead(FeatureContext),
    EventWrite(FeatureContext, bool),
    Tool(veyveytool_core::utility::Tool, usize),
    ErFlask(veyveytool_core::game::eldenring::flask::Action),
    Covenant(u8),
    /// Make the enemy you target repeat an act, or pick by itself again.
    #[cfg(feature = "inspector")]
    RepeatAct(Option<u32>),
    ForcePhase(&'static str),
    Arrange(panes::arrange::Arrange),
    ResetLayout(FeatureContext),
    ApplyPreset(FeatureContext, String),
    SavePreset,
    /// Take a choice of a list, by its place in it and its name.
    Choose(FeatureContext, widgets::Selection, usize, String),
    ConfirmPreset(FeatureContext),
    CancelPreset,
    DeletePreset(FeatureContext, String),
    ExportLayout(FeatureContext),
    ImportLayout(FeatureContext),
    OpenCustom(u64),
    OpenNote(NoteKey, Option<std::ops::Range<usize>>),
    /// Find a note by its name, or by what's in it.
    FindNote {
        in_text: bool,
    },
    OpenRun(String),
    /// Open a workspace with its name selected for typing.
    RenameCustom(u64),
    /// Switch a note editor between editing and its Markdown preview.
    NoteMode(saver::NoteMode),
    NoteFile(notes::files::FileAction),
    NoteVim(bool),
    /// How the fights of the bosses are shown.
    #[cfg(feature = "inspector")]
    FightLook(inspector::Setting),
    Theme(themes::ThemeEdit),
    Looks(looks::Edit),
    /// Changes the controls of the open page.
    EditPage(panes::edit::Edit),
    /// What a row of `init.lua` in Ctrl+K does.
    #[cfg(feature = "lua")]
    Lua(veyveytool_lua_config::Does),
    /// Opens `init.lua`.
    #[cfg(feature = "lua")]
    EditLua,
    #[cfg(feature = "lua")]
    CopyAsLua,
    /// Opens `notes.lua`.
    #[cfg(feature = "lua")]
    EditNoteKeys,
    CheckUpdates,
    InstallUpdate(String),
    RestartApp,
    NewCustom,
    DeleteCustom(u64),
    AddSlot(u64, veyveytool_core::custom::Slot),
    /// Add a pane to a workspace, or to a new one if it's `None`, and take it
    /// out of the one it's in if that's the first.
    SendSlot(Option<u64>, veyveytool_core::custom::Slot, Option<u64>),
    /// Add the second pane to the workspace, beside the first.
    AddBeside(
        u64,
        veyveytool_core::custom::Slot,
        veyveytool_core::custom::Slot,
    ),
    RemoveSlot(u64, veyveytool_core::custom::Slot),
    ExportCustom(u64),
    ImportCustom,
    EditImage(u64),
    ConfirmImage(u64),
    ClearImage(u64),
    PasteImage(u64),
    ResetAppIcon,
    /// Pick another icon for these.
    ChangeIcon(std::rc::Rc<[veyveytool_icons::Thing]>),
    SetIcon(std::rc::Rc<[veyveytool_icons::Thing]>, icons::Choice),
    AddHotkey,
    NewHotkey(Game, String, Option<String>),
    RemoveHotkey(usize),
    ApplyHotkeys(bool),
    OpenShortcutSettings,
    CopyHotkeyCommands,
    ToggleHotkeyGame(usize, Game),
    ToggleHotkeyFlash,
    ToggleHotkeyOnScreen,
    ToggleHotkeyFocus,
    ToggleHotkeyShare,
    MoveWorkspace(u64, isize),
    PanePicker(u64),
    WorkspacePicker,
    SetWorkspaceGame(u64, Option<Game>),
    PopOut(FeatureContext, Pane),
    Dock(FeatureContext, Pane),
    Map(map::MapAction),
    #[cfg(feature = "viewer3d")]
    Map3d(map3d::Map3dAction),
    PickLink(map::LinkTarget),
    InsertLink(map::LinkTarget, String),
    EditScope(map::ScopeTarget),
    ScopeGame(Game),
    SaveScope,
    CancelScope,
    Saves(saves::SavesAction),
    Hits(hits::HitsAction),
    #[cfg(feature = "overlay")]
    MovePanel(veyveytool_core::game_panel::Motion),
    Home(home::HomeAction),
    #[cfg(feature = "launch")]
    Launch(game_launch::LaunchAction),
    CanvasMode(u64, bool),
    CanvasZoom(u64, f32),
    #[cfg(feature = "inspector")]
    Inspector(inspector::InspectorAction),
    #[cfg(feature = "unpacker")]
    Unpack(unpack::UnpackAction),
}
#[derive(Clone, Copy, Debug)]
enum Field {
    ThemeName,
    LookName,
    /// What a control or group of a page is called.
    PartName,
    /// The list of what isn't on a page.
    Drawer,
    Camera(camera::Draft),
    Palette,
    Filter,
    Control(usize),
    Quantity,
    Upgrade,
    EventId,
    Hotkey,
    ActName,
    PresetName,
    ItemPresetName(veyveytool_core::library::presets::Shelf),
    WorkspaceName(u64),
    HotkeyValue(usize),
    ScopeName,
    ScopeRun,
    ScopeCategory,
    ScopeTags,
    /// Of recorded boss fights.
    CategoryName,
    #[cfg(feature = "inspector")]
    StratName,
    ImagePath(u64),
    /// The bar below the save tree.
    Saves,
    SavesFilter,
    /// The list of runs in the Hits tab.
    HitRuns,
    /// The bosses on Home.
    HomeBosses,
    Settings,
    Launcher,
    #[cfg(feature = "launch")]
    LaunchArgs(veyveytool_core::launch::LaunchGame),
    #[cfg(feature = "launch")]
    LaunchEnv(veyveytool_core::launch::LaunchGame),
    #[cfg(all(feature = "launch", target_os = "linux"))]
    LaunchGamescopeArgs(veyveytool_core::launch::LaunchGame),
}
struct NotesEntry {
    state: Entity<gpui::component::input::TextareaState>,
    _subscription: Subscription,
}
struct InputEntry {
    state: Entity<InputState>,
    placeholder: SharedString,
    _subscription: Subscription,
}

pub(super) struct Desktop {
    workspace: Workspace,
    client: Client,
    snapshot: Snapshot,
    camera: camera::Editor,
    mock: Option<mock::Mock>,
    ui: state::UiState,
    feedback: state::FeedbackState,
    panes: state::PaneState,
    workspaces: state::CustomWorkspaceState,
    persistence: state::PersistenceState,
    hotkeys: state::HotkeyState,
    presets: state::PresetState,
    acts: state::ActState,
    settings: state::SettingsState,
    practice: state::PracticeState,
    updates: updates::Updates,
    #[cfg(feature = "lua")]
    lua: lua::Scripts,
    fights: fights::FightsState,
    maps: map::MapState,
    saves: saves::Saves,
    hits: hits::Hits,
    #[cfg(feature = "unpacker")]
    unpack: unpack::Page,
    home: home::HomeState,
    notes: notes::NoteEditors,
    icons: icons::IconState,
    #[cfg(feature = "overlay")]
    game_panel: game_panel::PanelState,
    #[cfg(feature = "launch")]
    game_launch: game_launch::LaunchUiState,
    #[cfg(feature = "inspector")]
    inspector: inspector::InspectorState,
}

/// Whether the notice from `at` is one the status line should show: later than
/// the one it `shown`, and not what the service already said the last time.
fn is_news(at: Instant, shown: Option<Instant>, previous: Option<Instant>) -> bool {
    shown.is_none_or(|shown| at > shown) && Some(at) != previous
}

fn icon(name: &str) -> gpui::component::Icon {
    gpui::component::Icon::default()
        .path(format!("material/{name}"))
        .size(dp(18.))
}
fn column() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
/// How far a press goes before it drags, in window pixels.
const DRAG_STARTS: f32 = 4.;

/// What follows the pointer while it is dragged.
fn lifted() -> Div {
    div()
        .rounded_lg()
        .bg(HOVER.rgb())
        .text_color(TEXT.rgb())
        .shadow_lg()
}

/// The color of the place something dragged goes to.
fn landing(accent: u32) -> Rgba {
    rgba((accent << 8) | 0x2e)
}

fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn label(text: impl Into<SharedString>) -> Div {
    div().min_w_0().child(text.into())
}
fn muted(text: impl Into<SharedString>) -> Div {
    label(text).text_color(MUTED.rgb()).text_size(dp(13.))
}
fn section_icon(section: Section) -> &'static str {
    match section {
        Section::Player => "person",
        Section::Target => "target",
        Section::Travel => "travel",
        Section::Map => "map",
        Section::Camera => "videocam",
        Section::Inspector => "flow",
        Section::Fights => "bars",
        Section::Items => "items",
        Section::Events => "events",
        Section::Utility => "tools",
        Section::AttachOptions => "play",
        Section::Diagnostics => "terminal",
        Section::Help => "keyboard",
    }
}

impl Desktop {
    fn new(
        workspace: Workspace,
        client: Client,
        preferences: launch::Preferences,
        focus: FocusHandle,
        main_window: AnyWindowHandle,
    ) -> Self {
        let launch::Preferences {
            pins,
            pages,
            looks,
            bindings,
            themes,
            scale,
            notes,
            home,
            #[cfg(feature = "lua")]
            mut lua,
            problems: status,
        } = preferences;
        let look = themes::Look::new(themes);
        #[cfg(feature = "lua")]
        let keys = (lua.take_keys()).map_or_else(Default::default, Into::into);
        #[cfg(not(feature = "lua"))]
        let keys = notes::keys::NoteKeys::default();
        #[cfg(feature = "launch")]
        let initial_game = workspace.location.context.game;
        let mut desktop = Self {
            workspace,
            client,
            snapshot: Snapshot::default(),
            camera: camera::Editor::default(),
            mock: None,
            ui: state::UiState::new(pins, bindings, look, scale, focus, main_window),
            feedback: state::FeedbackState::default(),
            panes: state::PaneState {
                pages,
                looks,
                ..Default::default()
            },
            workspaces: state::CustomWorkspaceState::default(),
            persistence: state::PersistenceState::default(),
            hotkeys: state::HotkeyState::default(),
            presets: state::PresetState::default(),
            acts: state::ActState::default(),
            settings: state::SettingsState::default(),
            practice: state::PracticeState::default(),
            updates: Default::default(),
            #[cfg(feature = "lua")]
            lua,
            fights: Default::default(),
            maps: Default::default(),
            saves: Default::default(),
            hits: Default::default(),
            #[cfg(feature = "unpacker")]
            unpack: Default::default(),
            home: home::HomeState::new(home),
            notes: notes::NoteEditors::new(notes, keys),
            icons: Default::default(),
            #[cfg(feature = "overlay")]
            game_panel: game_panel::PanelState::load(),
            #[cfg(feature = "launch")]
            game_launch: game_launch::LaunchUiState::new(initial_game),
            #[cfg(feature = "inspector")]
            inspector: Default::default(),
        };
        if !status.is_empty() {
            desktop.set_status(status, true);
        }
        desktop.with_stored_state()
    }
    /// Load hotkeys; an unreadable file is set aside, not lost.
    fn with_stored_state(mut self) -> Self {
        let (hotkeys, hotkey_error) = veyveytool_core::desktop_hotkeys::Hotkeys::load_or_backup();
        self.hotkeys.config = hotkeys;
        if let Some(error) = hotkey_error {
            self.set_status(error, true);
        }
        self
    }
    fn request(&mut self, request: Request) {
        if self.practice.pending.is_some() {
            if self.practice.is_quick && self.practice.queued.len() < MAX_QUEUED {
                self.practice.queued.push_back(request);
            }
            return;
        }
        let is_quick = request.is_quick();
        let game = self.context().game;
        let acknowledgement = request.acknowledgement(game);
        if let Some(mock) = &mut self.mock
            && let Some(status) = mock.handle(&request, game)
        {
            if let Request::Control { section, index, .. } = &request
                && let Some(input) = self
                    .workspace
                    .ensure(FeatureContext {
                        game,
                        section: *section,
                    })
                    .inputs
                    .get_mut(*index)
            {
                input.clear();
            }
            mock.apply(&mut self.snapshot, game);
            if matches!(request, Request::Detach) && self.snapshot.camera.is_some() {
                if let Err(error) = self.client.send(Request::Detach) {
                    self.set_status(error.to_string(), true);
                    return;
                }
                self.snapshot.camera = None;
            }
            self.set_status(
                if status == "Mock: action simulated" {
                    format!("Mock: {acknowledgement}")
                } else {
                    status
                },
                false,
            );
            return;
        }
        match self.client.send(request) {
            Ok(()) => {
                self.practice.pending = Some(self.snapshot.revision);
                self.practice.is_quick = is_quick;
                if !is_quick {
                    self.set_status("Working…".into(), false);
                }
            }
            Err(error) => self.set_status(error.to_string(), true),
        }
    }
    /// Take in what the service reports, and draw it.
    fn receive(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        self.finish_request(&snapshot);
        if let (Some(palette), Some(index)) = (&mut self.ui.palette, &snapshot.search) {
            palette.use_index(index);
        }
        self.sync_status();
        let previous = self.snapshot.notification.as_ref().map(|n| n.at);
        let told = self.snapshot.save_settings.as_ref().map(|told| told.at);
        let ds1_hotkeys_changed = self.snapshot.ds1_settings.global_hotkeys
            != snapshot.ds1_settings.global_hotkeys
            || self.snapshot.ds1_settings.hotkeys != snapshot.ds1_settings.hotkeys;
        #[cfg(target_os = "linux")]
        let is_new_game = snapshot.pid.is_some() && snapshot.pid != self.snapshot.pid;
        self.snapshot = snapshot;
        veyveytool_core::desktop_hotkeys::set_game(self.snapshot.pid);
        #[cfg(target_os = "linux")]
        if is_new_game {
            self.revive_hotkey_listener(cx);
        }
        if let Some(notice) = &self.snapshot.notification
            && is_news(
                notice.at,
                self.feedback.notification.as_ref().map(|shown| shown.at),
                previous,
            )
        {
            let notice = notice.clone();
            self.set_status(notice.message.clone(), notice.error);
            self.feedback.notification = Some(notice);
        }
        if let Some(changes) = &self.snapshot.save_settings
            && told != Some(changes.at)
        {
            self.saves_notice(changes.message.clone(), changes.error, cx);
        }
        self.send_queued();
        self.send_queued_skin();
        self.send_wanted();
        // A fight ended.
        if self.snapshot.fights.changes > 0 {
            self.follow_fights(cx);
        }
        self.attach_found();
        // Older DS1 builds kept act names in the practice settings; fold them
        // into the shared act book once.
        if self.acts.loaded
            && !self.snapshot.ds1_settings.act_names.is_empty()
            && self
                .acts
                .book
                .merge_legacy_ds1(&self.snapshot.ds1_settings.act_names)
        {
            self.save_now(saver::SaveTarget::ActNames, cx);
        }
        self.hotkey_ran(cx);
        #[cfg(feature = "launch")]
        self.sync_launch_state(cx);
        self.sync_map_watch();
        self.track_player();
        let game = self.context().game;
        if let Some(mock) = &self.mock {
            mock.apply(&mut self.snapshot, game);
        }
        #[cfg(feature = "inspector")]
        self.follow_fight(cx);
        self.follow_hits(cx);
        self.fill_panel(cx);
        #[cfg(feature = "lua")]
        self.tell_lua(cx);
        if ds1_hotkeys_changed {
            self.restart_hotkey_listener(cx);
        }
        cx.notify();
        // Detached pane windows read the desktop from their own window; a
        // full refresh is only needed when one is open.
        if !self.panes.detached.is_empty() {
            cx.refresh_windows();
        }
    }
    /// The service got past the pending request: empty its input if it worked.
    fn finish_request(&mut self, snapshot: &Snapshot) {
        if self
            .practice
            .pending
            .is_none_or(|revision| snapshot.revision <= revision)
        {
            return;
        }
        self.practice.pending = None;
        if let Some((context, index)) = self.practice.pending_control.take()
            && snapshot
                .notification
                .as_ref()
                .is_none_or(|notice| !notice.error)
            && let Some(input) = self.workspace.ensure(context).inputs.get_mut(index)
        {
            input.clear();
        }
    }
    fn send_queued(&mut self) {
        if self.snapshot.connection.is_none() {
            self.practice.queued.clear();
        }
        if self.practice.pending.is_none()
            && let Some(request) = self.practice.queued.pop_front()
        {
            self.request(request);
        }
    }
    /// A request takes long enough that buttons should show it.
    fn is_working(&self) -> bool {
        self.practice.pending.is_some() && !self.practice.is_quick
    }
    fn context(&self) -> FeatureContext {
        self.workspace.location.context
    }
    fn ready(&self) -> bool {
        self.connected()
            && (self.snapshot.game != Some(Game::DarkSouls1) || self.snapshot.ds1_ready)
    }
    fn connected(&self) -> bool {
        !self.is_working() && self.snapshot.connection.is_some()
    }
    fn go(&mut self, mut location: Location) {
        self.workspaces.open = None;
        if location.context.game != self.context().game {
            if self.snapshot.connection.is_some() || self.practice.pending.is_some() {
                self.feedback.status = "Detach before switching games".into();
                return;
            }
            self.request(Request::Game(location.context.game));
        }
        if !location.context.section.available(location.context.game) {
            location.context.section = Section::Player;
        }
        if self.workspace.location != location {
            self.panes.arranging = false;
        }
        self.load_feature(location.context);
        self.workspace.open(location);
        self.save_settings_shown();
    }

    /// Makes the state of a page with its saved layout, if there's none yet.
    fn load_feature(&mut self, context: FeatureContext) {
        if (self.workspace.features.iter()).any(|feature| feature.context == context) {
            return;
        }
        let absent = self.absent_panes(context);
        (self.workspace.ensure(context)).load_layout(&self.panes.layouts, &absent);
    }

    fn button(
        &self,
        id: impl Into<SharedString>,
        text: impl Into<SharedString>,
        action: Action,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Button {
        let text = text.into();
        // An empty label must stay unset so icon buttons render square.
        Button::new(id.into())
            .when(!text.is_empty(), |button| button.label(text))
            .disabled(!enabled)
            .on_click(
                cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
            )
    }
    fn nav(
        &self,
        id: impl Into<SharedString>,
        text: impl Into<SharedString>,
        glyph: &str,
        action: Action,
        selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let text = text.into();
        let hint = if self.ui.hints.shown().is_some() {
            match &action {
                Action::Go(Destination::Tab(tab)) => self.ui.bindings.for_tab(*tab),
                Action::Go(Destination::Feature(section)) => (self.ui.pins)
                    .pages(self.context().game)
                    .position(|page| page == *section)
                    .and_then(|i| self.ui.bindings.pin(i)),
                _ => None,
            }
            .map(|shortcut| shortcut.to_string())
        } else {
            None
        };
        // A dot on Settings when an update is waiting there.
        let update_dot = (matches!(&action, Action::Go(Destination::Tab(Tab::Settings)))
            && self.updates.available())
        .then(|| div().size(dp(7.)).rounded_full().bg(ACCENT.rgb()));
        if self.ui.pins.is_rail() {
            let color = if selected { ACCENT.get() } else { TEXT.get() };
            let tip = match &hint {
                Some(h) => format!("{text} · {h}"),
                None => text.to_string(),
            };
            return Button::new(id.into())
                .ghost()
                .selected(selected)
                .w_full()
                .accessibility_label(text.clone())
                .tooltip(tip)
                .child(
                    row()
                        .w_full()
                        .justify_center()
                        .text_color(rgb(color))
                        .child(icon(glyph))
                        .children(update_dot),
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
                );
        }
        Button::new(id.into())
            .ghost()
            .selected(selected)
            .w_full()
            .accessibility_label(text.clone())
            .child(
                row()
                    .w_full()
                    .gap_3()
                    .text_color(rgb(if selected { ACCENT.get() } else { TEXT.get() }))
                    .child(icon(glyph))
                    .child(label(text).flex_1())
                    .children(update_dot)
                    .children(hint.map(|hint| muted(hint).flex_shrink_0().text_size(dp(11.)))),
            )
            .on_click(
                cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
            )
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.persistence.stores_loaded {
            return div()
                .size_full()
                .bg(BG.rgb())
                .track_focus(&self.ui.focus)
                .into_any_element();
        }
        if std::env::var_os("VEYVEYTOOL_3D_TIMING").is_none() {
            return self.render_loaded(window, cx).into_any_element();
        }
        let started = std::time::Instant::now();
        let element = self.render_loaded(window, cx).into_any_element();
        thread_local! {
            static LAST: std::cell::Cell<Option<std::time::Instant>> =
                const { std::cell::Cell::new(None) };
        }
        let since = LAST.with(|last| last.replace(Some(started)));
        eprintln!(
            "app render {:.1} ms, {:.1} ms since the last",
            started.elapsed().as_secs_f64() * 1000.0,
            since.map_or(0.0, |s| started.duration_since(s).as_secs_f64() * 1000.0)
        );
        element
    }
}

impl Desktop {
    fn render_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.preview_theme(cx);
        if self
            .feedback
            .landing
            .is_some_and(|(_, _, started)| started.elapsed() < LANDING)
            || self.saves.is_flashing()
        {
            window.request_animation_frame();
        }
        let title = if let Some(workspace) = self
            .workspaces
            .open
            .and_then(|id| self.workspaces.store.get(id))
        {
            format!("{} · {}", workspace.name, app_name())
        } else if self.workspace.location.tab == Tab::Practice {
            format!(
                "{} · {} · {}",
                self.context().game,
                self.context().section.label(),
                app_name()
            )
        } else {
            app_name().into()
        };
        // Every call reaches the desktop, changed or not.
        if self.ui.title != title {
            window.set_window_title(&title);
            self.ui.title = title;
        }
        self.begin_views(window, cx);
        let content = self.main_view(window, cx);
        if let Some(field) = self.ui.focus_request.take() {
            self.focus_field(field, window, cx);
        }
        let palette = self.palette_view(window, cx);
        div()
            .id("workspace")
            .size_full()
            .bg(BG.rgb())
            .text_color(TEXT.rgb())
            .text_size(dp(14.))
            .font_family("Inter")
            .track_focus(&self.ui.focus)
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    this.capture_alone(event.modifiers, window, cx);
                    this.hold_modifiers(event.modifiers, cx);
                }),
            )
            .capture_key_down(cx.listener(Self::key))
            .on_key_down(cx.listener(Self::local_key))
            .on_drag_move(cx.listener(
                |this, event: &DragMoveEvent<views::SidebarDrag>, window, cx| {
                    cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
                    this.reorder_to(event.event.position.y, cx);
                },
            ))
            // gpui hovers nothing after a key press, and files dragged in don't count as the mouse:
            // without this they are dropped nowhere.
            .on_drag_move(|event: &DragMoveEvent<ExternalPaths>, window, cx| {
                if window.last_input_was_keyboard() {
                    let event = PlatformInput::MouseMove(event.event.clone());
                    window.defer(cx, move |window, cx| {
                        window.dispatch_event(event, cx);
                    });
                }
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                #[cfg(feature = "unpacker")]
                if this.workspace.location.tab == Tab::Unpack {
                    this.drop_unpack_paths(paths, window, cx);
                    return;
                }
                #[cfg(feature = "launch")]
                {
                    #[cfg(feature = "unpacker")]
                    if this.drop_launch_pictures(paths, window, cx) {
                        return;
                    }
                    #[cfg(not(feature = "unpacker"))]
                    let _ = window;
                    this.drop_mod_paths(paths, cx);
                }
                #[cfg(not(feature = "launch"))]
                let _ = (this, paths, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.canvas_release(cx);
                    this.release(event.position, window, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.canvas_release(cx);
                    this.release(event.position, window, cx)
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.canvas_release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Right,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.canvas_release(cx)),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.canvas_pan_end(cx);
                    #[cfg(feature = "viewer3d")]
                    this.maps.map3d.cancel_drag();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Middle,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.canvas_pan_end(cx);
                    #[cfg(feature = "viewer3d")]
                    this.maps.map3d.cancel_drag();
                }),
            )
            .when(
                self.workspaces.pan.is_some()
                    || matches!(
                        self.workspaces.drag,
                        Some(canvas::CanvasDrag::Move { moved: true, .. })
                    ),
                |s| s.cursor_grabbing(),
            )
            .when(
                self.panes.drag.as_ref().is_some_and(|d| d.is_active())
                    || self.panes.group.as_ref().is_some_and(|d| d.is_active())
                    || self.panes.edit.is_moving(),
                |s| s.cursor_grabbing(),
            )
            .when_some(
                self.panes.resize.as_ref().map(|r| r.horizontal()),
                |s, horizontal| {
                    if horizontal {
                        s.cursor_row_resize()
                    } else {
                        s.cursor_col_resize()
                    }
                },
            )
            .child(pointer_hooks(cx.entity().downgrade()))
            .child(content)
            .children(palette)
            .children(self.ui.wizard.clone())
            .children(self.note_dialog(cx))
    }
}

/// Pointer tracking for drags and divider resizes. It listens to the window,
/// so it goes on over the sidebar and headers, and over panes that keep the
/// pointer from what is below them.
fn pointer_hooks(desktop: WeakEntity<Desktop>) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            let press = desktop.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                    press.update(cx, Desktop::pointer_pressed).ok();
                }
            });
            let moved = desktop.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    moved
                        .update(cx, |this, cx| this.pointer_moved(event, cx))
                        .ok();
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                    desktop
                        .update(cx, |this, cx| this.finish_reorder(window, cx))
                        .ok();
                }
            });
        },
    )
    .absolute()
}

impl Desktop {
    /// Clicking anywhere cancels shortcut recording (the field itself re-arms
    /// on click).
    fn pointer_pressed(&mut self, cx: &mut Context<Self>) {
        if self.hotkeys.capture.is_some() {
            self.set_capture(None, cx);
            self.hotkeys.pad_recorder = None;
            cx.notify();
        }
    }

    fn pointer_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        // Let go outside the window.
        if self.ui.reorder.is_some() && !cx.has_active_drag() {
            self.ui.reorder = None;
            cx.notify();
        }
        let dragging = self.panes.drag.is_some()
            || self.panes.resize.is_some()
            || self.panes.group.is_some()
            || self.panes.edit.is_dragging();
        if dragging && self.pointer(event.position) {
            cx.notify();
        }
        if self.canvas_pointer(event.position) {
            cx.notify();
        }
        #[cfg(feature = "viewer3d")]
        if self.workspaces.pan.is_none()
            && self.workspaces.drag.is_none()
            && self.map3d_drag_move(event)
        {
            cx.notify();
        }
    }
}

impl Desktop {
    /// What closing persists synchronously: DS1 window geometry, layouts and
    /// detached windows (notes and workspaces go through the saver).
    pub(super) fn persist_before_close(&mut self, window: &Window) {
        // Closed before storage loaded: the in-memory layouts and windows are
        // defaults, and saving them would replace what's stored.
        if !self.persistence.stores_loaded {
            return;
        }
        if self.context().game == Game::DarkSouls1 {
            let bounds = window.window_bounds();
            let size = bounds.get_bounds().size;
            if let Err(error) = (veyveytool_core::ds1_practice::WindowGeometry {
                width: size.width.into(),
                height: size.height.into(),
                maximized: matches!(bounds, WindowBounds::Maximized(_)),
            })
            .save()
            {
                eprintln!("Save DS1 window geometry: {error:#}");
            }
        }
        self.flush();
    }
    /// Record every feature's layout; the close path then saves them.
    fn flush(&mut self) {
        let before = serde_json::to_value(&self.panes.layouts).ok();
        for feature in &self.workspace.features {
            feature.save_layout(&mut self.panes.layouts);
        }
        if serde_json::to_value(&self.panes.layouts).ok() != before {
            self.mark_unsaved(saver::SaveTarget::Layouts);
        }
        self.save_windows();
    }
    /// Record `context`'s layout and save it in the background.
    pub(super) fn store_layout(&mut self, context: FeatureContext, cx: &mut Context<Self>) {
        self.workspace
            .ensure(context)
            .save_layout(&mut self.panes.layouts);
        self.remember_page(false);
        self.save_now(saver::SaveTarget::Layouts, cx);
    }
}

impl Desktop {
    /// Popup menus hand focus back to their trigger when they close, so
    /// fields opened from a menu are focused a moment later.
    fn focus_after_menu(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(80))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Focusing selects the text, so typing meanwhile must not be
                // followed by it, and the prompt may be gone by now.
                let key = this.field_key(this.context(), field, window);
                let focused =
                    this.ui.inputs.get(&key).is_some_and(|input| {
                        input.state.read(cx).focus_handle(cx).is_focused(window)
                    });
                if focused || (matches!(field, Field::Saves) && !this.save_prompt_is_text()) {
                    return;
                }
                this.focus_field(field, window, cx);
                cx.notify();
            });
        })
        .detach();
    }
    /// Whether a text field has keyboard focus, any of them, so plain-key
    /// shortcuts such as "/" and the arrow keys must not fire.
    fn typing(window: &Window) -> bool {
        (window.context_stack().iter()).any(|context| context.contains("Input"))
    }
    /// Apply an image file as a workspace icon or (for `APP_ICON`) as the
    /// app icon.
    fn use_image(&mut self, id: u64, path: std::path::PathBuf, cx: &mut Context<Self>) {
        if id == APP_ICON {
            match load_app_icon(&path) {
                Ok((image, stored)) => {
                    self.ui.app_icon = image;
                    match install_desktop_icon(&stored) {
                        Ok(note) => self.set_status(format!("Updated the app icon{note}"), false),
                        Err(error) => self.set_status(
                            format!("Updated the app icon, but not in launchers: {error:#}"),
                            true,
                        ),
                    }
                }
                Err(error) => self.set_status(format!("App icon: {error:#}"), true),
            }
            return;
        }
        if let Some(workspace) = self.workspaces.store.get_mut(id) {
            workspace.image = Some(path.to_string_lossy().into_owned());
        }
        self.forget_icon(&icons::workspace(id), cx);
        self.save_now(saver::SaveTarget::Workspaces, cx);
        self.feedback.status = "Updated workspace icon".into();
    }
    /// Show what a global hotkey just did: highlight its control, or say how
    /// recording fights goes.
    fn hotkey_ran(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.snapshot.hotkey.clone() else {
            return;
        };
        if self.hotkeys.seen.replace(run.sequence) == Some(run.sequence) {
            return;
        }
        let name = run.name;
        if name == veyveytool_core::fights::hotkey::COMMAND {
            return self.announce_recording(run.failed, cx);
        }
        let Some(game) = self.snapshot.game else {
            return;
        };
        let found = Section::ALL.into_iter().find_map(|section| {
            catalog::controls(game, section)
                .iter()
                .position(|command| command.key() == Some(name.as_str()))
                .map(|index| (section, index))
        });
        self.feedback.status = format!("Hotkey · {name}");
        if self.hotkeys.config.flash
            && let Some((section, index)) = found
        {
            self.feedback.landing = Some((
                FeatureContext { game, section },
                Some(index),
                std::time::Instant::now(),
            ));
        }
    }
    /// Debounced save for typing in workspace names and notes.
    pub(super) fn schedule_custom_save(&mut self, cx: &mut Context<Self>) {
        self.schedule_save(saver::SaveTarget::Workspaces, cx);
    }
    /// Save detached windows and canvas views once changes settle.
    pub(super) fn schedule_window_save(&mut self, cx: &mut Context<Self>) {
        self.schedule_save(saver::SaveTarget::Session, cx);
    }
}

impl Desktop {
    /// The search of the page that's open, if it has one.
    fn local_search(&self) -> Option<Field> {
        match self.workspace.location.tab {
            Tab::Settings => Some(Field::Settings),
            Tab::Practice => (!matches!(
                self.context().section,
                Section::Diagnostics | Section::Help | Section::Fights
            ))
            .then_some(Field::Filter),
            _ => None,
        }
    }

    fn open_history(&mut self, index: usize) {
        let Some(stop) = self.workspace.history.get(index).copied() else {
            return;
        };
        let location = stop.location;
        if location.context.game != self.context().game {
            if self.snapshot.connection.is_some() || self.practice.pending.is_some() {
                self.feedback.status = "Detach before switching games".into();
                return;
            }
            self.request(Request::Game(location.context.game));
        }
        self.workspace.cursor = index;
        self.workspace.location = location;
        self.workspace.feature_mut().focused_field = stop.focused_field;
        if let Some(command) = stop.focused_field.and_then(|field| {
            catalog::controls(location.context.game, location.context.section).get(field)
        }) {
            self.workspace.feature_mut().filter = command.to_string();
        }
        self.feedback.landing = stop
            .focused_field
            .map(|field| (location.context, Some(field), std::time::Instant::now()));
        self.ui.palette = None;
    }

    /// Saved name for an act, from the shared act book (falling back to
    /// names still stored in older DS1 settings).
    fn act_name(&self, game: Game, enemy: &str, act: u32) -> Option<&str> {
        #[cfg(feature = "inspector")]
        for key in self.inspector_act_keys(game, enemy) {
            if let Some(name) = self.acts.book.name(game, &key, act) {
                return Some(name);
            }
        }
        self.acts.book.name(game, enemy, act).or_else(|| {
            (game == Game::DarkSouls1)
                .then(|| enemy.parse().ok())
                .flatten()
                .and_then(|battle_id| self.snapshot.ds1_settings.act_name(battle_id, act))
        })
    }
    fn act_identity(&self, game: Game, enemy: &str) -> String {
        #[cfg(feature = "inspector")]
        if let Some(key) = self.inspector_act_keys(game, enemy).into_iter().next() {
            return key;
        }
        let _ = game;
        enemy.into()
    }

    fn landing_color(&self, context: FeatureContext, field: Option<usize>) -> Option<gpui::Rgba> {
        let (target, target_field, started) = self.feedback.landing?;
        let t = started.elapsed().as_secs_f32() / LANDING.as_secs_f32();
        (target == context && target_field == field && t < 1.).then(|| {
            ACCENT
                .rgb()
                .opacity((1. - t) * (0.4 + 0.6 * (t * std::f32::consts::TAU).cos().powi(2)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::is_news;
    use std::time::{Duration, Instant};

    #[test]
    fn a_notice_is_shown_once_and_never_after_a_later_one() {
        let early = Instant::now();
        let late = early + Duration::from_secs(1);
        assert!(is_news(late, None, None));
        assert!(is_news(late, Some(early), Some(early)));
        assert!(!is_news(early, Some(late), None));
        assert!(!is_news(late, Some(late), None));
        assert!(!is_news(late, Some(early), Some(late)));
    }
}
