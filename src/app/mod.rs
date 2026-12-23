mod actions;
mod app_icon;
mod assets;
mod fields;
mod keyboard;
mod launch;
mod palette;

mod camera;
mod canvas;
mod capture;
mod error_log;
#[cfg(feature = "inspector")]
mod inspector;
mod map;
#[cfg(feature = "viewer3d")]
mod map3d;
mod mock;
mod osd;
mod panes;
mod saver;
mod saves;
mod scope;
mod state;
mod updates;
mod views;
mod widgets;

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::{
    Disableable, Selectable, Sizable, Theme, ThemeMode,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};
use gpui::prelude::*;
use gpui_kit::{self as gpui, *};
pub use launch::run;
use std::{borrow::Cow, collections::HashMap, time::Instant};
#[cfg(feature = "inspector")]
use veyveytool_core::config;
use veyveytool_core::custom::WorkspaceGame as _;
pub use veyveytool_core::domain::Tab;
use veyveytool_core::{
    appearance::Appearance,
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

const BG: u32 = 0x09090b;
const SURFACE: u32 = 0x111114;
const BORDER: u32 = 0x2c2c33;
const TEXT: u32 = 0xf4f1f5;
const MUTED: u32 = 0xb7b3c0;
/// Height of every control row so adjacent panes line up.
const ROW_HEIGHT: f32 = 44.;
/// Hairline between rows inside a pane.
const DIVIDER: u32 = 0x1d1c22;
/// Hover fill for list rows and clickable cards.
const HOVER: u32 = 0x1a191e;
const BORDER_STRONG: u32 = 0x45434d;
/// Height of the top strip on every page and of the sidebar brand row.
const HEADER_HEIGHT: f32 = 52.;
/// Fixed width for feature search fields so they never jump between tabs.
const SEARCH_WIDTH: f32 = 280.;
/// How long a jumped-to control stays highlighted.
const LANDING: std::time::Duration = std::time::Duration::from_millis(900);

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
    #[cfg(feature = "inspector")]
    GameFolder(inspector::FolderAction),
    Go(Destination),
    Pin(PinEdit),
    EditPins,
    /// Show one pane alone in its workspace, or the whole layout again.
    ZoomPane(Option<(panes::Scope, veyveytool_core::custom::Slot)>),
    GamePicker,
    Palette(String),
    ClosePalette,
    ClearSearch(FeatureContext, Field),
    PaletteMove(isize),
    PaletteRun(usize),
    History(usize),
    Scan,
    Attach(u32),
    Detach,
    Control(FeatureContext, usize, bool),
    /// Remove one of the player's special effects by id.
    RemoveEffect(FeatureContext, u32),
    Increment(FeatureContext, usize, i32),
    Library(FeatureContext, Library),
    Select(FeatureContext, usize),
    RunLibrary(FeatureContext, library::Operation),
    CancelSpawn,
    Log(veyveytool_core::events::Action),
    Ds1Practice(veyveytool_core::ds1_practice::Action),
    StartupSpawn(Game, veyveytool_core::startup_spawn::Change),
    /// Elden Ring loadouts and grace presets.
    Preset(panes::presets::PresetAction),
    ConfirmHotkey(bool),
    CancelHotkey,
    EditAct(String, u32),
    ExportActs(Game),
    ImportActs,
    ConfirmAct,
    CancelAct,
    ShowLog(bool),
    EventRead(FeatureContext),
    EventWrite(FeatureContext, bool),
    Tool(veyveytool_core::utility::Tool, usize),
    ErFlask(veyveytool_core::game::eldenring::flask::Action),
    Covenant(u8),
    ResetLayout(FeatureContext),
    ApplyPreset(FeatureContext, String),
    SavePreset,
    ConfirmPreset(FeatureContext),
    CancelPreset,
    DeletePreset(FeatureContext, String),
    ExportLayout(FeatureContext),
    ImportLayout(FeatureContext),
    OpenCustom(u64),
    /// Open a workspace with its name selected for typing.
    RenameCustom(u64),
    /// Switch a note editor between editing and its Markdown preview.
    NoteMode(saver::NoteMode),
    CheckUpdates,
    InstallUpdate(String),
    RestartApp,
    NewCustom,
    DeleteCustom(u64),
    AddSlot(u64, veyveytool_core::custom::Slot),
    RemoveSlot(u64, veyveytool_core::custom::Slot),
    ExportCustom(u64),
    ImportCustom,
    SetGlyph(u64, &'static str),
    EditImage(u64),
    ConfirmImage(u64),
    ClearImage(u64),
    PasteImage(u64),
    ResetAppIcon,
    AddHotkey,
    NewHotkey(Game, String, Option<String>),
    RemoveHotkey(usize),
    ApplyHotkeys(bool),
    OpenShortcutSettings,
    CopyHotkeyCommands,
    ToggleHotkeyGame(usize, Game),
    ToggleHotkeyFlash,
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
    CanvasMode(u64, bool),
    CanvasZoom(u64, f32),
    #[cfg(feature = "inspector")]
    Inspector(inspector::InspectorAction),
}
#[derive(Clone, Copy, Debug)]
enum Field {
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
    ErPresetName(veyveytool_core::library::presets::Kind),
    WorkspaceName(u64),
    HotkeyValue(usize),
    ScopeName,
    ScopeRun,
    ScopeCategory,
    ScopeTags,
    ImagePath(u64),
    /// The bar below the save tree.
    Saves,
    SavesFilter,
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
/// A row the palette can offer besides the search index, such as a custom
/// workspace or a pane to add to one.
#[derive(Clone)]
struct PickItem {
    title: String,
    detail: String,
    action: Action,
    /// Game the row belongs to, for `@game` filtering like Ctrl+K.
    game: Option<Game>,
}
/// Makes a row of typed text, or none if it's of no use.
type Typed = std::rc::Rc<dyn Fn(&str) -> Option<PickItem>>;
/// What a row of the palette does.
enum Chosen {
    /// One of its own rows, which closes it first.
    Item(Action),
    /// A result of the search, or a stop in the jump history.
    Result(Action),
}
struct Palette {
    index: std::sync::Arc<search::Index>,
    query: String,
    matched: Vec<usize>,
    selected: usize,
    history: bool,
    /// Extra rows shown before index results.
    items: Vec<PickItem>,
    picked: Vec<usize>,
    /// Ranks `items`, once something is typed.
    finder: Option<veyveytool_fuzzy::Finder>,
    /// Show only `items` (a focused picker instead of global search).
    only_items: bool,
    placeholder: &'static str,
    /// Offers what was typed as a row of its own, after this many others.
    typed: Option<(usize, Typed)>,
    /// One of bawa's windows, which takes its keys until a search is typed.
    window: Option<veyveytool_saves::keys::Window>,
}
impl Palette {
    fn rows(&self) -> usize {
        self.picked.len()
            + if self.only_items {
                0
            } else {
                self.matched.len()
            }
    }
    /// Move the selection, around the ends if it's by one row.
    fn step(&mut self, amount: isize) {
        let last = self.rows().saturating_sub(1);
        self.selected = match amount {
            1 if self.selected == last => 0,
            -1 if self.selected == 0 => last,
            _ => self.selected.saturating_add_signed(amount).min(last),
        };
    }
    /// What choosing the row at `index` does. The rows of its own come first.
    fn chosen(&self, index: usize) -> Option<Chosen> {
        if let Some(item) = self.picked.get(index) {
            return Some(Chosen::Item(self.items.get(*item)?.action.clone()));
        }
        let entry = *self.matched.get(index - self.picked.len())?;
        Some(Chosen::Result(if self.history {
            Action::History(entry)
        } else {
            Action::Go(self.index.entries.get(entry)?.destination.clone())
        }))
    }
    /// Search a new index, unless it's the one already used or the jump
    /// history is shown.
    fn use_index(&mut self, index: &std::sync::Arc<search::Index>) {
        if !self.history && !std::sync::Arc::ptr_eq(index, &self.index) {
            self.index = index.clone();
            self.matched = self.index.search(&self.query);
        }
    }
    fn pick(&mut self) {
        // `@game` narrows rows to a game, the same syntax as Ctrl+K.
        let typed = self.query.clone();
        let (games, words): (Vec<_>, Vec<_>) = typed
            .split_whitespace()
            .partition(|word| word.starts_with('@'));
        let query = words.join(" ");
        if typed.trim().is_empty() && !self.only_items {
            self.picked = Vec::new();
            return;
        }
        if let Some((count, _)) = &self.typed {
            self.items.truncate(*count);
        }
        self.picked = if query.is_empty() {
            (0..self.items.len()).collect()
        } else {
            self.finder().search(&query)
        };
        if let Some((_, item)) = &self.typed
            && let Some(item) = item(typed.trim())
            && !(self.items.iter()).any(|other| other.title.eq_ignore_ascii_case(typed.trim()))
        {
            self.picked.push(self.items.len());
            self.items.push(item);
            return;
        }
        if games.is_empty() {
            return;
        }
        let games: Vec<_> = games.iter().map(|game| game[1..].to_lowercase()).collect();
        let wanted: Vec<_> = veyveytool_core::custom::GAMES
            .into_iter()
            .filter(|game| {
                let names = format!(
                    "{game} {} {}",
                    veyveytool_core::custom::game_label(*game),
                    veyveytool_core::route::game_id(*game)
                )
                .to_lowercase();
                games
                    .iter()
                    .all(|wanted| wanted.is_empty() || search::fuzzy_matches(&names, wanted))
            })
            .collect();
        let items = &self.items;
        self.picked
            .retain(|item| items[*item].game.is_some_and(|game| wanted.contains(&game)));
    }
    fn finder(&mut self) -> &mut veyveytool_fuzzy::Finder {
        let items = &self.items;
        self.finder.get_or_insert_with(|| {
            let mut finder = veyveytool_fuzzy::Finder::default();
            finder.set_rows(items.iter().map(|item| {
                let game = match item.game {
                    None => "",
                    Some(Game::DarkSouls1) => " ds1 dsr dark souls 1 remastered",
                    Some(Game::DarkSouls2) => " ds2 sotfs dark souls 2 scholar",
                    Some(Game::DarkSouls3) => " ds3 dark souls 3",
                    Some(Game::EldenRing) => " er elden ring",
                    Some(Game::Bloodborne) => " bb bloodborne",
                };
                (&item.title, format!("{}{game}", item.detail))
            }));
            finder
        })
    }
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
    maps: map::MapState,
    saves: saves::Saves,
    #[cfg(feature = "inspector")]
    inspector: inspector::InspectorState,
}

/// Whether the notice from `at` is one the status line should show: later than
/// the one it `shown`, and not what the service already said the last time.
fn is_news(at: Instant, shown: Option<Instant>, previous: Option<Instant>) -> bool {
    shown.is_none_or(|shown| at > shown) && Some(at) != previous
}

fn set_theme(appearance: Appearance, cx: &mut App) {
    Theme::update(cx, |theme| {
        let accent: Hsla = rgb(appearance.accent()).into();
        let mut tokens = theme.semantic_tokens();
        tokens.colors.background = rgb(BG).into();
        tokens.colors.foreground = rgb(TEXT).into();
        tokens.colors.primary = accent;
        tokens.colors.primary_foreground = rgb(BG).into();
        tokens.colors.border = rgb(BORDER).into();
        tokens.colors.muted_foreground = rgb(MUTED).into();
        tokens.colors.ring = accent;
        theme.apply_semantic_tokens(&tokens);
        theme.colors.button_primary = accent;
        theme.colors.button_primary_foreground = rgb(BG).into();
        theme.colors.button_primary_hover = accent.opacity(0.9);
        theme.colors.button_primary_active = accent.opacity(0.8);
        // Scrollbars show while the pointer is over a scroll area, not only
        // mid-scroll, and the thumb stands out from the dark panels.
        theme.scrollbar_mode = gpui::component::scroll::ScrollbarMode::Hover;
        theme.colors.scrollbar_thumb = rgb(0x4b505c).into();
        theme.colors.scrollbar_thumb_hover = rgb(0x6c7280).into();
    });
}

fn icon(name: &str) -> gpui::component::Icon {
    gpui::component::Icon::default()
        .path(format!("material/{name}"))
        .size(px(18.))
}
fn column() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn label(text: impl Into<SharedString>) -> Div {
    div().min_w_0().child(text.into())
}
fn muted(text: impl Into<SharedString>) -> Div {
    label(text).text_color(rgb(MUTED)).text_size(px(13.))
}
fn section_icon(section: Section) -> &'static str {
    match section {
        Section::Player => "person",
        Section::Target => "target",
        Section::Travel => "travel",
        Section::Map => "map",
        Section::Camera => "image",
        Section::Inspector => "flow",
        Section::Items => "items",
        Section::Events => "events",
        _ => "tools",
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
            bindings,
            appearance,
            problems: status,
        } = preferences;
        let mut desktop = Self {
            workspace,
            client,
            snapshot: Snapshot::default(),
            camera: camera::Editor::default(),
            mock: None,
            ui: state::UiState::new(pins, bindings, appearance, focus, main_window),
            feedback: state::FeedbackState::default(),
            panes: state::PaneState::default(),
            workspaces: state::CustomWorkspaceState::default(),
            persistence: state::PersistenceState::default(),
            hotkeys: state::HotkeyState::default(),
            presets: state::PresetState::default(),
            acts: state::ActState::default(),
            settings: state::SettingsState::default(),
            practice: state::PracticeState::default(),
            updates: Default::default(),
            maps: Default::default(),
            saves: Default::default(),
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
            return;
        }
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
                self.set_status("Working…".into(), false);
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
        self.snapshot = snapshot;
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
        self.send_queued_skin();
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
        self.hotkey_flash();
        self.sync_map_watch();
        self.track_player();
        let game = self.context().game;
        if let Some(mock) = &self.mock {
            mock.apply(&mut self.snapshot, game);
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
    fn context(&self) -> FeatureContext {
        self.workspace.location.context
    }
    fn ready(&self) -> bool {
        self.connected()
            && (self.snapshot.game != Some(Game::DarkSouls1) || self.snapshot.ds1_ready)
    }
    fn connected(&self) -> bool {
        self.practice.pending.is_none() && self.snapshot.connection.is_some()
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
        let existed = self
            .workspace
            .features
            .iter()
            .any(|f| f.context == location.context);
        self.workspace.open(location);
        self.save_settings_shown();
        if !existed {
            self.workspace
                .feature_mut()
                .load_layout(&self.panes.layouts);
        }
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
        let hint = if self.ui.modifiers.control || self.ui.modifiers.alt {
            match &action {
                Action::Go(Destination::Tab(tab)) => self.ui.bindings.for_tab(*tab),
                Action::Go(Destination::Feature(section)) => self
                    .ui
                    .pins
                    .pins()
                    .iter()
                    .position(|s| s == section)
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
        .then(|| {
            div()
                .size(px(7.))
                .rounded_full()
                .bg(rgb(self.ui.appearance.accent()))
        });
        if self.ui.pins.is_rail() {
            let color = if selected {
                self.ui.appearance.accent()
            } else {
                TEXT
            };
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
                    .text_color(rgb(if selected {
                        self.ui.appearance.accent()
                    } else {
                        TEXT
                    }))
                    .child(icon(glyph))
                    .child(label(text))
                    .child(div().flex_1())
                    .children(update_dot)
                    .children(hint.map(|hint| muted(hint).text_size(px(11.)))),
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
                .bg(rgb(BG))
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
        if self
            .feedback
            .landing
            .is_some_and(|(_, _, started)| started.elapsed() < LANDING)
            || self.saves.is_flashing()
        {
            window.request_animation_frame();
        }
        window.set_window_title(&if let Some(workspace) = self
            .workspaces
            .open
            .and_then(|id| self.workspaces.store.get(id))
        {
            format!("{} · veyveytool", workspace.name)
        } else if self.workspace.location.tab == Tab::Practice {
            format!(
                "{} · {} · veyveytool",
                self.context().game,
                self.context().section.label()
            )
        } else {
            "veyveytool".into()
        });
        let content = self.main_view(window, cx);
        if let Some(field) = self.ui.focus_request.take() {
            self.focus_field(field, window, cx);
        }
        let palette = self.palette_view(window, cx);
        div()
            .id("workspace")
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(14.))
            .font_family("Inter")
            .track_focus(&self.ui.focus)
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                this.ui.modifiers = event.modifiers;
                cx.notify();
            }))
            .capture_key_down(cx.listener(Self::key))
            .on_key_down(cx.listener(Self::local_key))
            // Pointer tracking for pane drags and divider resizes lives on the
            // window root so it keeps working over the sidebar and headers.
            // Clicking anywhere cancels shortcut recording (the field itself
            // re-arms on click).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.hotkeys.capture.is_some() {
                        this.set_capture(None);
                        this.hotkeys.pad_recorder = None;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if (this.panes.drag.is_some() || this.panes.resize.is_some())
                    && this.pointer(event.position)
                {
                    cx.notify();
                }
                if this.canvas_pointer(event.position) {
                    cx.notify();
                }
                #[cfg(feature = "viewer3d")]
                if this.workspaces.pan.is_none()
                    && this.workspaces.drag.is_none()
                    && this.map3d_drag_move(event)
                {
                    cx.notify();
                }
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
                self.panes.drag.as_ref().is_some_and(|d| d.is_active()),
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
            .child(content)
            .children(palette)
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
    /// Whether a text field or notes area has keyboard focus, so plain-key
    /// shortcuts such as "/" and the arrow keys must not fire.
    fn typing(&self, window: &Window, cx: &App) -> bool {
        self.ui
            .inputs
            .values()
            .any(|entry| entry.state.read(cx).focus_handle(cx).is_focused(window))
            || self
                .workspaces
                .notes
                .values()
                .chain(self.maps.notes.values())
                .any(|entry| entry.state.read(cx).focus_handle(cx).is_focused(window))
            || self.saves.typing(window, cx)
            || self.updates.typing(window, cx)
            || self.inspector_typing(window, cx)
    }
    #[cfg(feature = "inspector")]
    fn inspector_typing(&self, window: &Window, cx: &App) -> bool {
        self.inspector.typing(window, cx)
    }
    #[cfg(not(feature = "inspector"))]
    fn inspector_typing(&self, _: &Window, _: &App) -> bool {
        false
    }
    /// Apply an image file as a workspace icon or (for `APP_ICON`) as the
    /// app icon.
    fn use_image(&mut self, id: u64, path: std::path::PathBuf, cx: &mut Context<Self>) {
        if id == APP_ICON {
            match load_app_icon(&path) {
                Ok((image, stored)) => {
                    self.ui.app_icon = image;
                    self.feedback.status = match install_desktop_icon(&stored) {
                        Some(note) => format!("Updated the app icon; {note}"),
                        None => "Updated the app icon".into(),
                    };
                }
                Err(error) => self.set_status(format!("App icon: {error:#}"), true),
            }
            return;
        }
        if let Some(workspace) = self.workspaces.store.get_mut(id) {
            workspace.image = Some(path.to_string_lossy().into_owned());
        }
        self.save_now(saver::SaveTarget::Workspaces, cx);
        self.feedback.status = "Updated workspace icon".into();
    }
    /// Briefly highlight the control a global hotkey just ran, if enabled.
    fn hotkey_flash(&mut self) {
        let Some((sequence, name)) = self.snapshot.hotkey.clone() else {
            return;
        };
        if self.hotkeys.seen.replace(sequence) == Some(sequence) {
            return;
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
    fn has_local_search(&self) -> bool {
        self.workspace.location.tab == Tab::Practice
            && !matches!(self.context().section, Section::Diagnostics | Section::Help)
            && !(self.context().section == Section::Events
                && self.workspace.feature().show_event_log)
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
            rgb(self.ui.appearance.accent())
                .opacity((1. - t) * (0.4 + 0.6 * (t * std::f32::consts::TAU).cos().powi(2)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Chosen, Destination, Palette, PickItem, Tab, is_news, search};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn index() -> Arc<search::Index> {
        Arc::new(search::Index::new(super::Game::DarkSouls3))
    }

    fn palette(titles: &[&str], index: Arc<search::Index>) -> Palette {
        Palette {
            index,
            query: String::new(),
            matched: Vec::new(),
            selected: 0,
            history: false,
            items: (titles.iter().zip(0..))
                .map(|(title, id)| PickItem {
                    title: (*title).into(),
                    detail: String::new(),
                    action: Action::OpenCustom(id),
                    game: None,
                })
                .collect(),
            picked: Vec::new(),
            finder: None,
            only_items: false,
            placeholder: "",
            typed: None,
            window: None,
        }
    }

    #[test]
    fn the_selection_goes_around_only_by_single_rows() {
        let mut palette = palette(&["a", "b", "c"], index());
        palette.picked = vec![0, 1, 2];
        let mut step = |from, amount| {
            palette.selected = from;
            palette.step(amount);
            palette.selected
        };
        assert_eq!(step(2, 1), 0);
        assert_eq!(step(0, -1), 2);
        assert_eq!(step(1, 7), 2);
        assert_eq!(step(1, -7), 0);
        palette.picked.clear();
        palette.step(-1);
        assert_eq!(palette.selected, 0);
    }

    #[test]
    fn rows_of_its_own_come_before_the_results() {
        let mut palette = palette(&["a", "b"], index());
        palette.picked = vec![1];
        palette.matched = vec![1, 0];
        assert!(matches!(
            palette.chosen(0),
            Some(Chosen::Item(Action::OpenCustom(1)))
        ));
        assert!(matches!(
            palette.chosen(1),
            Some(Chosen::Result(Action::Go(Destination::Tab(Tab::Practice))))
        ));
        assert!(palette.chosen(3).is_none());
        palette.history = true;
        assert!(matches!(
            palette.chosen(2),
            Some(Chosen::Result(Action::History(0)))
        ));
    }

    #[test]
    fn a_new_index_is_searched_for_what_was_typed() {
        let mut palette = palette(&[], Arc::new(search::Index::empty()));
        palette.query = "practice".into();
        let index = index();
        palette.use_index(&index);
        assert!(!palette.matched.is_empty());
        // The same one again keeps the results.
        palette.matched = vec![3];
        palette.use_index(&index);
        assert_eq!(palette.matched, [3]);
        // The rows of the history are stops, not entries of an index.
        palette.history = true;
        palette.use_index(&self::index());
        assert_eq!(palette.matched, [3]);
    }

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
