mod actions;
mod fields;
mod keyboard;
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
use std::{borrow::Cow, collections::HashMap};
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
#[derive(Clone, Copy)]
enum LogRow {
    Event(usize),
    Error(usize),
}

struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path.strip_prefix("material/") {
            let data: &'static [u8] = match name {
                "home" => include_bytes!("../../assets/icons/home.svg"),
                "settings" => include_bytes!("../../assets/icons/settings.svg"),
                "search" => include_bytes!("../../assets/icons/search.svg"),
                "refresh" => include_bytes!("../../assets/icons/refresh.svg"),
                "open" => include_bytes!("../../assets/icons/open.svg"),
                "more" => include_bytes!("../../assets/icons/more.svg"),
                "person" => include_bytes!("../../assets/icons/person.svg"),
                "target" => include_bytes!("../../assets/icons/target.svg"),
                "travel" => include_bytes!("../../assets/icons/travel.svg"),
                "items" => include_bytes!("../../assets/icons/items.svg"),
                "events" => include_bytes!("../../assets/icons/events.svg"),
                "tools" => include_bytes!("../../assets/icons/tools.svg"),
                "saves" => include_bytes!("../../assets/icons/saves.svg"),
                "folder" => include_bytes!("../../assets/icons/folder.svg"),
                "edit" => include_bytes!("../../assets/icons/edit.svg"),
                "lock" => include_bytes!("../../assets/icons/lock.svg"),
                "lock-open" => include_bytes!("../../assets/icons/lock-open.svg"),
                "pin" => include_bytes!("../../assets/icons/pin.svg"),
                "close" => include_bytes!("../../assets/icons/close.svg"),
                "grip" => include_bytes!("../../assets/icons/grip.svg"),
                "pan" => include_bytes!("../../assets/icons/pan.svg"),
                "keyboard" => include_bytes!("../../assets/icons/keyboard.svg"),
                "gamepad" => include_bytes!("../../assets/icons/gamepad.svg"),
                "terminal" => include_bytes!("../../assets/icons/terminal.svg"),
                "check" => include_bytes!("../../assets/icons/check.svg"),
                "expand" => include_bytes!("../../assets/icons/expand.svg"),
                "chevron" => include_bytes!("../../assets/icons/chevron.svg"),
                "remove" => include_bytes!("../../assets/icons/remove.svg"),
                "dashboard" => include_bytes!("../../assets/icons/dashboard.svg"),
                "add" => include_bytes!("../../assets/icons/add.svg"),
                "play" => include_bytes!("../../assets/icons/play.svg"),
                "pause" => include_bytes!("../../assets/icons/pause.svg"),
                "stop" => include_bytes!("../../assets/icons/stop.svg"),
                "repeat" => include_bytes!("../../assets/icons/repeat.svg"),
                "undo" => include_bytes!("../../assets/icons/undo.svg"),
                "skip-next" => include_bytes!("../../assets/icons/skip-next.svg"),
                "videocam" => include_bytes!("../../assets/icons/videocam.svg"),
                "sun" => include_bytes!("../../assets/icons/sun.svg"),
                "copy" => include_bytes!("../../assets/icons/copy.svg"),
                "paste" => include_bytes!("../../assets/icons/paste.svg"),
                "delete" => include_bytes!("../../assets/icons/delete.svg"),
                "image" => include_bytes!("../../assets/icons/image.svg"),
                "arrow-up" => include_bytes!("../../assets/icons/arrow-up.svg"),
                "arrow-down" => include_bytes!("../../assets/icons/arrow-down.svg"),
                "map" => include_bytes!("../../assets/icons/map.svg"),
                "flow" => include_bytes!("../../assets/icons/flow.svg"),
                "sidebar-close" => include_bytes!("../../assets/icons/sidebar-close.svg"),
                "fullscreen" => include_bytes!("../../assets/icons/fullscreen.svg"),
                "fullscreen-exit" => include_bytes!("../../assets/icons/fullscreen-exit.svg"),
                "sidebar-open" => include_bytes!("../../assets/icons/sidebar-open.svg"),
                _ => return Ok(None),
            };
            return Ok(Some(Cow::Borrowed(data)));
        }
        if let Some(name) = path
            .strip_prefix("map-icons/")
            .and_then(|n| n.strip_suffix(".svg"))
        {
            return Ok(veyveytool_core::maps::MarkerIcon::ALL
                .into_iter()
                .find(|i| map::icon_name(*i) == name)
                .map(|i| Cow::Borrowed(i.svg().as_bytes())));
        }
        gpui::assets::Assets.load(path)
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui::assets::Assets.list(path)
    }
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
    pending: Option<u64>,
    pins: Sidebar,
    bindings: Bindings,
    appearance: Appearance,
    // Inbox retained for view modules that write local messages directly.
    status: String,
    observed_status: String,
    notification: Option<service::Notification>,
    notification_timer: Option<std::time::Instant>,
    confirm_progression: Option<(FeatureContext, Library)>,
    editing_pins: bool,
    palette: Option<Palette>,
    inputs: HashMap<String, InputEntry>,
    selects: HashMap<String, widgets::SelectEntry>,
    bounds: HashMap<String, std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>>,
    focus: FocusHandle,
    main_window: AnyWindowHandle,
    focus_request: Option<Field>,
    tools: HashMap<String, usize>,
    skin_picker: panes::skin::SkinPicker,
    scrolls: HashMap<String, ScrollHandle>,
    lists: HashMap<String, UniformListScrollHandle>,
    detached: Vec<panes::Detached>,
    drag: Option<panes::Drag>,
    resize: Option<panes::Resize>,
    modifiers: gpui::Modifiers,
    pending_control: Option<(FeatureContext, usize)>,
    settings_target: Option<&'static str>,
    settings_page: views::SettingsPage,
    hotkey_edit: Option<(usize, String, bool)>,
    act_edit: Option<(String, u32, String)>,
    acts: veyveytool_core::acts::ActBook,
    /// Act names arrived from storage (edits wait for them).
    acts_loaded: bool,
    /// Storage could not be opened, so act names never arrive.
    acts_failed: bool,
    custom: veyveytool_core::custom::Workspaces,
    open_custom: Option<u64>,
    /// When the last zoom toggle happened (timing log, `VEYVEYTOOL_3D_TIMING`).
    zoom_timer: std::rc::Rc<std::cell::Cell<Option<std::time::Instant>>>,
    /// The pane shown alone in its workspace (Ctrl+Space).
    zoomed: Option<(panes::Scope, veyveytool_core::custom::Slot)>,
    /// The pane under the pointer, updated without re-rendering.
    hovered_pane:
        std::rc::Rc<std::cell::Cell<Option<(panes::Scope, veyveytool_core::custom::Slot)>>>,
    notes: HashMap<u64, NotesEntry>,
    savers: std::collections::HashMap<saver::SaveTarget, saver::Saver>,
    /// Event log rows to show, newest first, for a history, error log and
    /// filter.
    event_matches: Option<(EventMatchKey, std::rc::Rc<Vec<LogRow>>)>,
    /// Errors the status line showed this session.
    errors: std::sync::Arc<Vec<error_log::LoggedError>>,
    /// How every notes editor shows Markdown (Obsidian-style).
    note_mode: saver::NoteMode,
    /// The window asked to close and waits for pending saves before quitting.
    quitting: bool,
    updates: updates::Updates,
    /// Set by Restart: started right before this instance quits.
    restart_into: Option<std::path::PathBuf>,
    /// A close request already warned about changes that failed to save.
    discard_on_close: bool,
    confirm_delete: Option<u64>,
    image_edit: Option<(u64, String)>,
    presets: veyveytool_core::presets::Presets,
    /// The last pane layout of every feature, as stored.
    layouts: veyveytool_core::workspace::SavedLayouts,
    /// Stores that failed to load: saving them would drop what's stored.
    load_failed: std::collections::HashSet<saver::SaveTarget>,
    /// Workspaces, layouts and map notes arrived from storage; until then the
    /// window shows no content, so nothing can be edited before it loads.
    stores_loaded: bool,
    preset_name: Option<String>,
    /// The Elden Ring loadout / grace preset shown in each preset pane.
    er_preset: HashMap<veyveytool_core::library::presets::Kind, String>,
    /// A new preset's name while it is typed.
    er_preset_draft: Option<(veyveytool_core::library::presets::Kind, String)>,
    /// The preset waiting for a second click to delete it.
    er_preset_delete: Option<(veyveytool_core::library::presets::Kind, String)>,
    hotkeys: veyveytool_core::desktop_hotkeys::Hotkeys,
    desktop_kind: veyveytool_core::desktop_hotkeys::Desktop,
    hotkey_seen: Option<u64>,
    landing: Option<(FeatureContext, Option<usize>, std::time::Instant)>,
    mock: Option<mock::Mock>,
    app_icon: std::sync::Arc<Image>,
    maps: map::MapState,
    saves: saves::Saves,
    #[cfg(feature = "inspector")]
    inspector: inspector::InspectorState,
    scope_edit: Option<scope::ScopeEdit>,
    capture: Option<capture::Capture>,
    capture_fields: HashMap<capture::Capture, FocusHandle>,
    capture_error: Option<(capture::Capture, String)>,
    /// Where each canvas workspace's view is (not saved).
    canvas_cameras: HashMap<u64, canvas::Camera>,
    canvas_drag: Option<canvas::CanvasDrag>,
    canvas_jump: Option<canvas::CanvasJump>,
    canvas_selection: Option<canvas::CanvasSelection>,
    /// Reads controllers for controller hotkeys while the window is open.
    pad_listener: Option<veyveytool_controller::Listener>,
    /// Bumped on every listener restart so stale signals are dropped.
    pad_generation: u64,
    /// Recording a controller gesture into a hotkey row.
    pad_recorder: Option<veyveytool_controller::Recorder>,
    canvas_pan: Option<canvas::CanvasPan>,
    /// Windows: global hotkeys are on (Apply) or paused (Remove).
    #[cfg_attr(not(windows), allow(dead_code))]
    hotkeys_active: bool,
    /// An Apply/Remove of global hotkeys is running in the background.
    hotkeys_applying: bool,
    /// Apply once more when that's done, or remove them.
    hotkeys_apply_again: Option<bool>,
    osd: Option<osd::Osd>,
    #[cfg(windows)]
    hotkey_listener: Option<veyveytool_core::desktop_hotkeys::Listener>,
    /// Bumped on every listener restart so stale queued presses are dropped.
    #[cfg_attr(not(windows), allow(dead_code))]
    hotkey_generation: u64,
}

pub fn run(
    tab: Tab,
    game: Option<Game>,
    section: Option<Section>,
    mock: bool,
    enemy: Option<String>,
) -> anyhow::Result<()> {
    // Begin opening SQLite storage and loading user stores immediately on a
    // dedicated thread so all database I/O finishes in parallel with GPUI
    // platform and GPU/window initialization (ready before frame #0).
    let (stored_tx, stored_rx) = std::sync::mpsc::sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("veyveytool-startup".into())
        .spawn(move || {
            let _ = stored_tx.send(saver::load_stored());
        });

    let mock = mock || std::env::var_os("VEYVEYTOOL_MOCK").is_some_and(|v| v != "0");
    let game = game.unwrap_or(Game::EldenRing);
    let (client, mut updates) = service::start(game)?;
    let mut errors = Vec::new();
    let pins = Sidebar::load().unwrap_or_else(|error| {
        errors.push(format!("Load pins: {error:#}"));
        Sidebar::default()
    });
    let bindings = Bindings::load().unwrap_or_else(|error| {
        errors.push(format!("Load shortcuts: {error:#}"));
        Bindings::default()
    });
    let appearance = Appearance::load().unwrap_or_else(|error| {
        errors.push(format!("Load appearance: {error:#}"));
        Appearance::default()
    });
    let initial_status = errors.join("; ");
    let geometry = (game == Game::DarkSouls1)
        .then(veyveytool_core::ds1_practice::WindowGeometry::load)
        .transpose()?
        .unwrap_or_default();
    let failure = std::rc::Rc::new(std::cell::RefCell::new(None));
    let report = failure.clone();
    let stored_rx = std::sync::Arc::new(std::sync::Mutex::new(Some(stored_rx)));
    gpui::application().with_assets(Assets).run(move |cx| {
        gpui::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        set_theme(appearance, cx);
        let (width, height) = geometry.dimensions();
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let result = gpui::open_window(
            WindowOptions {
                app_id: Some("veyveytool".into()),
                window_bounds: Some(if geometry.maximized {
                    WindowBounds::Maximized(bounds)
                } else {
                    WindowBounds::Windowed(bounds)
                }),
                window_min_size: Some(size(px(680.), px(440.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("veyveytool".into()),
                    ..Default::default()
                }),
                // GPUI caps unfocused and low-power windows at 30 fps; the 3D
                // view plays beside the game, and frames only run while
                // something animates.
                inactive_frame_interval: None,
                low_power_frame_interval: None,
                ..Default::default()
            },
            cx,
            move |window, cx| {
                cx.new(|cx: &mut Context<Desktop>| {
                    let workspace = Workspace::new(tab, game, section.unwrap_or_default());
                    let status = initial_status;
                    let close = cx.weak_entity();
                    window.on_window_should_close(cx, move |window, cx| {
                        let _ = close.update(cx, |this: &mut Desktop, _cx| {
                            this.persist_before_close(window);
                        });
                        // Waits for pending note and workspace saves; quits when they land.
                        close
                            .update(cx, |this: &mut Desktop, cx| this.close_requested(cx))
                            .unwrap_or(true)
                    });
                    let _ = updates::launch_path();
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    // Seed/load DB-backed readable names in the background (the
                    // bundled Smithbox tables are already active immediately).
                    cx.spawn(async move |this, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(async move { saver::load_names_background() })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if let Err(error) = result {
                                this.set_status(format!("Readable names: {error:#}"), true);
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                    if !mock {
                        updates::schedule_checks(window, cx);
                    }
                    cx.spawn(async move |this, cx| {
                        while updates.changed().await.is_ok() {
                            let snapshot = updates.borrow_and_update().clone();
                            if this
                                .update(cx, |this, cx| {
                                    if this
                                        .pending
                                        .is_some_and(|revision| snapshot.revision > revision)
                                    {
                                        this.pending = None;
                                        if let Some((context, index)) = this.pending_control.take()
                                            && snapshot
                                                .notification
                                                .as_ref()
                                                .is_none_or(|notice| !notice.error)
                                            && let Some(input) =
                                                this.workspace.ensure(context).inputs.get_mut(index)
                                        {
                                            input.clear();
                                        }
                                    }
                                    if let Some(palette) = &mut this.palette
                                        && !palette.history
                                        && let Some(index) = &snapshot.search
                                        && !std::sync::Arc::ptr_eq(index, &palette.index)
                                    {
                                        palette.index = index.clone();
                                        palette.matched = palette.index.search(&palette.query);
                                    }
                                    this.sync_status();
                                    let previous =
                                        this.snapshot.notification.as_ref().map(|n| n.at);
                                    this.snapshot = snapshot;
                                    if let Some(notice) = &this.snapshot.notification
                                        && this
                                            .notification
                                            .as_ref()
                                            .is_none_or(|current| notice.at > current.at)
                                        && Some(notice.at) != previous
                                    {
                                        let notice = notice.clone();
                                        this.set_status(notice.message.clone(), notice.error);
                                        this.notification = Some(notice);
                                    }
                                    this.send_queued_skin();
                                    // Older DS1 builds kept act names in the
                                    // practice settings; fold them into the
                                    // shared act book once.
                                    if this.acts_loaded
                                        && !this.snapshot.ds1_settings.act_names.is_empty()
                                        && this
                                            .acts
                                            .merge_legacy_ds1(&this.snapshot.ds1_settings.act_names)
                                    {
                                        this.save_now(saver::SaveTarget::ActNames, cx);
                                    }
                                    this.hotkey_flash();
                                    this.sync_map_watch();
                                    this.track_player();
                                    let game = this.context().game;
                                    if let Some(mock) = &this.mock {
                                        mock.apply(&mut this.snapshot, game);
                                    }
                                    cx.notify();
                                    // Detached pane windows read the desktop from their own
                                    // window; a full refresh is only needed when one is open.
                                    if !this.detached.is_empty() {
                                        cx.refresh_windows();
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    let mut desktop = Desktop::new(
                        workspace,
                        client,
                        pins,
                        bindings,
                        appearance,
                        status,
                        (focus, window.window_handle()),
                    );
                    #[cfg(feature = "inspector")]
                    {
                        desktop.inspector.pending = enemy.clone();
                    }
                    #[cfg(not(feature = "inspector"))]
                    let _ = &enemy;

                    cx.observe_window_activation(window, |this, window, cx| {
                        if window.is_window_active() {
                            this.save_settings_shown();
                            cx.notify();
                        }
                    })
                    .detach();
                    desktop.restart_hotkey_listener(cx);
                    if mock {
                        let state = mock::Mock::new();
                        state.apply(&mut desktop.snapshot, game);
                        desktop.mock = Some(state);
                        desktop.status =
                            "Mock mode: simulated attachment, no game memory is touched".into();
                    }
                    desktop.listen_for_save_hotkeys(cx);
                    // Consume the pre-warmed storage load immediately if it
                    // finished during GPU/window init (zero blank frames);
                    // otherwise await it off the UI thread.
                    if let Some(rx) = stored_rx.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        match rx.try_recv() {
                            Ok(result) => desktop.storage_opened(result, cx),
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                cx.spawn(async move |this, cx| {
                                    let result = cx
                                        .background_executor()
                                        .spawn(async move {
                                            rx.recv().unwrap_or_else(|_| saver::load_stored())
                                        })
                                        .await;
                                    let _ =
                                        this.update(cx, |this, cx| this.storage_opened(result, cx));
                                })
                                .detach();
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                cx.spawn(async move |this, cx| {
                                    let result = cx
                                        .background_executor()
                                        .spawn(async move { saver::load_stored() })
                                        .await;
                                    let _ =
                                        this.update(cx, |this, cx| this.storage_opened(result, cx));
                                })
                                .detach();
                            }
                        }
                    }
                    desktop
                })
            },
        );
        match result {
            // Detached panes come back once stored layouts have loaded
            // (`storage_opened`).
            Ok(_) => {}
            Err(error) => {
                *report.borrow_mut() = Some(error.context("Open workspace"));
                cx.quit();
            }
        }
    });
    if let Some(error) = failure.borrow_mut().take() {
        return Err(error);
    }
    Ok(())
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
        pins: Sidebar,
        bindings: Bindings,
        appearance: Appearance,
        status: String,
        window_state: (FocusHandle, AnyWindowHandle),
    ) -> Self {
        let (focus, main_window) = window_state;
        let mut desktop = Self {
            workspace,
            client,
            snapshot: Snapshot::default(),
            camera: camera::Editor::default(),
            pending: None,
            pins,
            bindings,
            appearance,
            notification: None,
            observed_status: String::new(),
            status: String::new(),
            notification_timer: None,
            confirm_progression: None,
            editing_pins: false,
            palette: None,
            inputs: HashMap::new(),
            selects: HashMap::new(),
            bounds: HashMap::new(),
            focus,
            main_window,
            focus_request: None,
            tools: HashMap::new(),
            skin_picker: Default::default(),
            scrolls: HashMap::new(),
            lists: HashMap::new(),
            detached: Vec::new(),
            drag: None,
            resize: None,
            modifiers: gpui::Modifiers::default(),
            pending_control: None,
            settings_target: None,
            settings_page: Default::default(),
            hotkey_edit: None,
            act_edit: None,
            acts: Default::default(),
            acts_loaded: false,
            acts_failed: false,
            custom: Default::default(),
            open_custom: None,
            zoomed: None,
            hovered_pane: std::rc::Rc::new(std::cell::Cell::new(None)),
            zoom_timer: std::rc::Rc::new(std::cell::Cell::new(None)),
            notes: HashMap::new(),
            savers: Default::default(),
            note_mode: Default::default(),
            event_matches: None,
            errors: Default::default(),
            quitting: false,
            updates: Default::default(),
            restart_into: None,
            discard_on_close: false,
            confirm_delete: None,
            image_edit: None,
            presets: Default::default(),
            layouts: Default::default(),
            load_failed: Default::default(),
            stores_loaded: false,
            preset_name: None,
            er_preset: HashMap::new(),
            er_preset_draft: None,
            er_preset_delete: None,
            hotkeys: Default::default(),
            desktop_kind: veyveytool_core::desktop_hotkeys::Desktop::detect(),
            hotkey_seen: None,
            landing: None,
            mock: None,
            app_icon: stored_app_icon().unwrap_or_else(default_app_icon),
            maps: Default::default(),
            saves: Default::default(),
            #[cfg(feature = "inspector")]
            inspector: Default::default(),
            scope_edit: None,
            capture: None,
            capture_fields: HashMap::new(),
            capture_error: None,
            canvas_cameras: HashMap::new(),
            canvas_drag: None,
            canvas_jump: None,
            canvas_selection: None,
            pad_listener: None,
            pad_generation: 0,
            pad_recorder: None,
            canvas_pan: None,
            hotkeys_active: true,
            hotkeys_applying: false,
            hotkeys_apply_again: None,
            osd: None,
            #[cfg(windows)]
            hotkey_listener: None,
            hotkey_generation: 0,
        };
        if !status.is_empty() {
            desktop.set_status(status, true);
        }
        desktop.with_stored_state()
    }
    /// Load hotkeys; an unreadable file is set aside, not lost.
    fn with_stored_state(mut self) -> Self {
        let (hotkeys, hotkey_error) = veyveytool_core::desktop_hotkeys::Hotkeys::load_or_backup();
        self.hotkeys = hotkeys;
        if let Some(error) = hotkey_error {
            self.set_status(error, true);
        }
        self
    }
    fn request(&mut self, request: Request) {
        if self.pending.is_some() {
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
                self.pending = Some(self.snapshot.revision);
                self.set_status("Working…".into(), false);
            }
            Err(error) => self.set_status(error.to_string(), true),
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
        self.pending.is_none() && self.snapshot.connection.is_some()
    }
    fn go(&mut self, mut location: Location) {
        self.open_custom = None;
        if location.context.game != self.context().game {
            if self.snapshot.connection.is_some() || self.pending.is_some() {
                self.status = "Detach before switching games".into();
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
            self.workspace.feature_mut().load_layout(&self.layouts);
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
        let hint = if self.modifiers.control || self.modifiers.alt {
            match &action {
                Action::Go(Destination::Tab(tab)) => self.bindings.for_tab(*tab),
                Action::Go(Destination::Feature(section)) => self
                    .pins
                    .pins()
                    .iter()
                    .position(|s| s == section)
                    .and_then(|i| self.bindings.pin(i)),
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
                .bg(rgb(self.appearance.accent()))
        });
        if self.pins.is_rail() {
            let color = if selected {
                self.appearance.accent()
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
                        self.appearance.accent()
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
        if !self.stores_loaded {
            return div()
                .size_full()
                .bg(rgb(BG))
                .track_focus(&self.focus)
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
            .landing
            .is_some_and(|(_, _, started)| started.elapsed() < LANDING)
            || self.saves.is_flashing()
        {
            window.request_animation_frame();
        }
        window.set_window_title(&if let Some(workspace) =
            self.open_custom.and_then(|id| self.custom.get(id))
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
        if let Some(field) = self.focus_request.take() {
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
            .track_focus(&self.focus)
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                this.modifiers = event.modifiers;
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
                    if this.capture.is_some() {
                        this.set_capture(None);
                        this.pad_recorder = None;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if (this.drag.is_some() || this.resize.is_some()) && this.pointer(event.position) {
                    cx.notify();
                }
                if this.canvas_pointer(event.position) {
                    cx.notify();
                }
                #[cfg(feature = "viewer3d")]
                if this.canvas_pan.is_none()
                    && this.canvas_drag.is_none()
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
                self.canvas_pan.is_some()
                    || matches!(
                        self.canvas_drag,
                        Some(canvas::CanvasDrag::Move { moved: true, .. })
                    ),
                |s| s.cursor_grabbing(),
            )
            .when(self.drag.as_ref().is_some_and(|d| d.is_active()), |s| {
                s.cursor_grabbing()
            })
            .when_some(
                self.resize.as_ref().map(|r| r.horizontal()),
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
        if !self.stores_loaded {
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
        let before = serde_json::to_value(&self.layouts).ok();
        for feature in &self.workspace.features {
            feature.save_layout(&mut self.layouts);
        }
        if serde_json::to_value(&self.layouts).ok() != before {
            self.mark_unsaved(saver::SaveTarget::Layouts);
        }
        self.save_windows();
    }
    /// Record `context`'s layout and save it in the background.
    pub(super) fn store_layout(&mut self, context: FeatureContext, cx: &mut Context<Self>) {
        self.workspace
            .ensure(context)
            .save_layout(&mut self.layouts);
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
                let focused = this
                    .inputs
                    .get(&key)
                    .is_some_and(|input| input.state.read(cx).focus_handle(cx).is_focused(window));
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
        self.inputs
            .values()
            .any(|entry| entry.state.read(cx).focus_handle(cx).is_focused(window))
            || self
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
                    self.app_icon = image;
                    self.status = match install_desktop_icon(&stored) {
                        Some(note) => format!("Updated the app icon; {note}"),
                        None => "Updated the app icon".into(),
                    };
                }
                Err(error) => self.set_status(format!("App icon: {error:#}"), true),
            }
            return;
        }
        if let Some(workspace) = self.custom.get_mut(id) {
            workspace.image = Some(path.to_string_lossy().into_owned());
        }
        self.save_now(saver::SaveTarget::Workspaces, cx);
        self.status = "Updated workspace icon".into();
    }
    /// Briefly highlight the control a global hotkey just ran, if enabled.
    fn hotkey_flash(&mut self) {
        let Some((sequence, name)) = self.snapshot.hotkey.clone() else {
            return;
        };
        if self.hotkey_seen.replace(sequence) == Some(sequence) {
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
        self.status = format!("Hotkey · {name}");
        if self.hotkeys.flash
            && let Some((section, index)) = found
        {
            self.landing = Some((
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
            if self.snapshot.connection.is_some() || self.pending.is_some() {
                self.status = "Detach before switching games".into();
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
        self.landing = stop
            .focused_field
            .map(|field| (location.context, Some(field), std::time::Instant::now()));
        self.palette = None;
    }

    /// Saved name for an act, from the shared act book (falling back to
    /// names still stored in older DS1 settings).
    fn act_name(&self, game: Game, enemy: &str, act: u32) -> Option<&str> {
        #[cfg(feature = "inspector")]
        for key in self.inspector_act_keys(game, enemy) {
            if let Some(name) = self.acts.name(game, &key, act) {
                return Some(name);
            }
        }
        self.acts.name(game, enemy, act).or_else(|| {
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
        let (target, target_field, started) = self.landing?;
        let t = started.elapsed().as_secs_f32() / LANDING.as_secs_f32();
        (target == context && target_field == field && t < 1.).then(|| {
            rgb(self.appearance.accent())
                .opacity((1. - t) * (0.4 + 0.6 * (t * std::f32::consts::TAU).cos().powi(2)))
        })
    }
}

/// Image-target id that means "the app icon" rather than a workspace.
const APP_ICON: u64 = u64::MAX;

fn default_app_icon() -> std::sync::Arc<Image> {
    std::sync::Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../../assets/app-icon-64.png").to_vec(),
    ))
}

fn image_format(path: &std::path::Path) -> Option<ImageFormat> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::Webp,
        "gif" => ImageFormat::Gif,
        "svg" => ImageFormat::Svg,
        "bmp" => ImageFormat::Bmp,
        _ => return None,
    })
}

/// A custom app icon previously chosen in Settings.
fn stored_app_icon() -> Option<std::sync::Arc<Image>> {
    let dir = veyveytool_core::config::dir().ok()?.join("icons");
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        let name = path.file_stem()?.to_str()?;
        (name == "app-icon")
            .then(|| image_format(&path))
            .flatten()
            .and_then(|format| {
                Some(std::sync::Arc::new(Image::from_bytes(
                    format,
                    std::fs::read(&path).ok()?,
                )))
            })
    })
}

/// Copy `source` into the config directory as the app icon and load it.
fn load_app_icon(
    source: &std::path::Path,
) -> anyhow::Result<(std::sync::Arc<Image>, std::path::PathBuf)> {
    let format = image_format(source)
        .ok_or_else(|| anyhow::anyhow!("Use a PNG, JPG, WebP, GIF, SVG or BMP image"))?;
    let bytes = std::fs::read(source)?;
    let dir = veyveytool_core::config::dir()?.join("icons");
    std::fs::create_dir_all(&dir)?;
    for entry in std::fs::read_dir(&dir)?.flatten() {
        if entry.file_name().to_string_lossy().starts_with("app-icon.") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let stored = dir.join(format!("app-icon.{}", format.extension()));
    if stored != source {
        std::fs::write(&stored, &bytes)?;
    }
    Ok((
        std::sync::Arc::new(Image::from_bytes(format, bytes)),
        stored,
    ))
}

/// Refresh the installed desktop icon when it is a PNG or SVG, so launchers
/// match the in-app icon. Returns a note for the status bar.
fn install_desktop_icon(path: &std::path::Path) -> Option<String> {
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    let entry = home.join(".local/share/applications/veyveytool.desktop");
    if !entry.is_file() {
        return Some("run `mise run install:desktop` to use it in launchers".into());
    }
    let target = match image_format(path)? {
        ImageFormat::Png => home.join(".local/share/icons/hicolor/256x256/apps/veyveytool.png"),
        ImageFormat::Svg => home.join(".local/share/icons/hicolor/scalable/apps/veyveytool.svg"),
        _ => return Some("launchers keep the old icon (use a PNG or SVG for those)".into()),
    };
    std::fs::create_dir_all(target.parent()?).ok()?;
    std::fs::copy(path, &target).ok()?;
    Some("launchers update after their icon cache refreshes".into())
}
