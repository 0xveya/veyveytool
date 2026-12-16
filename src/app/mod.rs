mod canvas;
mod capture;
#[cfg(feature = "inspector")]
mod inspector;
mod map;
#[cfg(feature = "viewer3d")]
mod map3d;
mod mock;
mod panes;
mod saver;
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
use veyveytool_core::custom::WorkspaceGame as _;
pub use veyveytool_core::domain::Tab;
use veyveytool_core::{
    appearance::Appearance,
    catalog, config,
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

/// What filtered event rows were computed for: (history pointer, length, filter).
type EventMatchKey = (usize, usize, String);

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
                "person" => include_bytes!("../../assets/icons/person.svg"),
                "target" => include_bytes!("../../assets/icons/target.svg"),
                "travel" => include_bytes!("../../assets/icons/travel.svg"),
                "items" => include_bytes!("../../assets/icons/items.svg"),
                "events" => include_bytes!("../../assets/icons/events.svg"),
                "tools" => include_bytes!("../../assets/icons/tools.svg"),
                "saves" => include_bytes!("../../assets/icons/saves.svg"),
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
    Increment(FeatureContext, usize, i32),
    Library(FeatureContext, Library),
    Select(FeatureContext, usize),
    RunLibrary(FeatureContext, library::Operation),
    CancelSpawn,
    Log(veyveytool_core::events::Action),
    Ds1Practice(veyveytool_core::ds1_practice::Action),
    StartupSpawn(Game, veyveytool_core::startup_spawn::Change),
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
    /// First click on "Restart to update".
    ConfirmRestart,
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
    CanvasMode(u64, bool),
    CanvasZoom(u64, f32),
    #[cfg(feature = "inspector")]
    Inspector(inspector::InspectorAction),
}
#[derive(Clone, Copy, Debug)]
enum Field {
    Palette,
    Filter,
    Control(usize),
    Quantity,
    Upgrade,
    EventId,
    Hotkey,
    ActName,
    PresetName,
    WorkspaceName(u64),
    HotkeyValue(usize),
    ScopeName,
    ScopeRun,
    ScopeCategory,
    ScopeTags,
    ImagePath(u64),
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
struct Palette {
    index: std::sync::Arc<search::Index>,
    query: String,
    matched: Vec<usize>,
    selected: usize,
    history: bool,
    first_visible: usize,
    /// Extra rows shown before index results.
    items: Vec<PickItem>,
    picked: Vec<usize>,
    /// Show only `items` (a focused picker instead of global search).
    only_items: bool,
    placeholder: &'static str,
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
    fn pick(&mut self) {
        // `@game` narrows rows to a game, the same syntax as Ctrl+K.
        let mut games = Vec::new();
        let mut words = Vec::new();
        for word in self.query.split_whitespace() {
            match word.strip_prefix('@') {
                Some(game) => games.push(game.to_lowercase()),
                None => words.push(word),
            }
        }
        let game_ok = |item: &PickItem| {
            games.iter().all(|wanted| {
                item.game.is_some_and(|game| {
                    let names = format!(
                        "{} {} {}",
                        game,
                        veyveytool_core::custom::game_label(game),
                        veyveytool_core::route::game_id(game)
                    )
                    .to_lowercase();
                    wanted.is_empty() || search::fuzzy_matches(&names, wanted)
                })
            })
        };
        if self.query.trim().is_empty() && !self.only_items {
            self.picked = Vec::new();
            return;
        }
        let tokens: Vec<String> = words
            .iter()
            .map(|w| w.to_ascii_lowercase())
            .filter(|w| !w.is_empty())
            .collect();
        let mut scored: Vec<(i32, usize)> = Vec::new();
        for (index, item) in self.items.iter().enumerate() {
            if !game_ok(item) {
                continue;
            }
            if tokens.is_empty() {
                scored.push((0, index));
                continue;
            }
            let title_l = item.title.to_ascii_lowercase();
            let detail_l = item.detail.to_ascii_lowercase();
            let game_alias = item.game.map_or("", |g| match g {
                Game::DarkSouls1 => "ds1 dsr dark souls 1 remastered",
                Game::DarkSouls2 => "ds2 sotfs dark souls 2 scholar",
                Game::DarkSouls3 => "ds3 dark souls 3",
                Game::EldenRing => "er elden ring",
                Game::Bloodborne => "bb bloodborne",
            });
            let combined = if game_alias.is_empty() {
                format!("{title_l} {detail_l}")
            } else {
                format!("{title_l} {detail_l} {game_alias}")
            };
            let mut total = 0i32;
            let mut ok = true;
            for tok in &tokens {
                let best = [
                    fuzzy_score_field(&title_l, tok).map(|s| s + 60),
                    fuzzy_score_field(&detail_l, tok),
                    fuzzy_score_field(&combined, tok),
                ]
                .into_iter()
                .flatten()
                .max();
                if let Some(s) = best {
                    total += s;
                } else {
                    ok = false;
                    break;
                }
            }
            if ok {
                scored.push((total, index));
            }
        }
        if !tokens.is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        }
        self.picked = scored.into_iter().map(|(_, index)| index).collect();
    }
}

/// Rank a single lowercase query token against a lowercase field (exact > prefix
/// > word-start > substring > subsequence).
fn fuzzy_score_field(haystack: &str, needle: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(0);
    }
    if haystack == needle {
        return Some(1000);
    }
    if haystack.starts_with(needle) {
        let extra = (haystack.len().saturating_sub(needle.len()) as i32).min(100);
        return Some(500 - extra);
    }
    if let Some(pos) = haystack.find(needle) {
        let boundary = pos == 0
            || haystack[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| matches!(c, ' ' | '_' | '-' | '/' | '·'));
        let base = if boundary { 350 } else { 200 };
        return Some(base - (pos as i32).min(80));
    }
    let mut need = needle.chars().peekable();
    let mut score = 40i32;
    let mut consecutive = 0i32;
    let mut prev_sep = true;
    let mut gap = 0i32;
    let mut started = false;
    for ch in haystack.chars() {
        let is_sep = matches!(ch, ' ' | '_' | '-' | '/' | '·');
        if need.peek() == Some(&ch) {
            need.next();
            score += 20 + consecutive * 14;
            if prev_sep {
                score += 18;
            }
            if started {
                score -= (gap * 2).min(16);
            }
            started = true;
            consecutive += 1;
            gap = 0;
        } else {
            consecutive = 0;
            if started {
                gap += 1;
            }
        }
        prev_sep = is_sep;
    }
    if need.peek().is_none() {
        Some(score.max(10))
    } else {
        None
    }
}

pub(super) struct Desktop {
    workspace: Workspace,
    client: Client,
    snapshot: Snapshot,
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
    scrolls: HashMap<String, ScrollHandle>,
    lists: HashMap<String, UniformListScrollHandle>,
    detached: Vec<panes::Detached>,
    drag: Option<panes::Drag>,
    resize: Option<panes::Resize>,
    modifiers: gpui::Modifiers,
    pending_control: Option<(FeatureContext, usize)>,
    settings_target: Option<&'static str>,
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
    /// Event log rows matching the filter: ((history ptr, len, filter), rows).
    event_matches: Option<(EventMatchKey, std::rc::Rc<Vec<usize>>)>,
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
    hotkeys: veyveytool_core::desktop_hotkeys::Hotkeys,
    desktop_kind: veyveytool_core::desktop_hotkeys::Desktop,
    hotkey_seen: Option<u64>,
    landing: Option<(FeatureContext, Option<usize>, std::time::Instant)>,
    mock: Option<mock::Mock>,
    app_icon: std::sync::Arc<Image>,
    maps: map::MapState,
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
                    // A quick look for updates once the window is up (head only;
                    // Settings → Updates fetches the changelog).
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(3))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if this.mock.is_none() {
                                this.check_updates(false, cx);
                            }
                        });
                    })
                    .detach();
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
                                    if let Some(notice) = &snapshot.notification
                                        && this
                                            .notification
                                            .as_ref()
                                            .is_none_or(|current| notice.at > current.at)
                                        && this
                                            .snapshot
                                            .notification
                                            .as_ref()
                                            .is_none_or(|previous| notice.at != previous.at)
                                    {
                                        this.set_status(notice.message.clone(), notice.error);
                                        this.notification = Some(notice.clone());
                                    }
                                    this.snapshot = snapshot;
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
                                    cx.refresh_windows();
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

                    desktop.restart_hotkey_listener(cx);
                    if mock {
                        let state = mock::Mock::new();
                        state.apply(&mut desktop.snapshot, game);
                        desktop.mock = Some(state);
                        desktop.status =
                            "Mock mode: simulated attachment, no game memory is touched".into();
                    }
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
        Self {
            workspace,
            client,
            snapshot: Snapshot::default(),
            pending: None,
            pins,
            bindings,
            appearance,
            notification: (!status.is_empty())
                .then(|| service::Notification::new(status.clone(), true)),
            observed_status: status.clone(),
            status,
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
            scrolls: HashMap::new(),
            lists: HashMap::new(),
            detached: Vec::new(),
            drag: None,
            resize: None,
            modifiers: gpui::Modifiers::default(),
            pending_control: None,
            settings_target: None,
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
            hotkeys: Default::default(),
            desktop_kind: veyveytool_core::desktop_hotkeys::Desktop::detect(),
            hotkey_seen: None,
            landing: None,
            mock: None,
            app_icon: stored_app_icon().unwrap_or_else(default_app_icon),
            maps: Default::default(),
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
            #[cfg(windows)]
            hotkey_listener: None,
            hotkey_generation: 0,
        }
        .with_stored_state()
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
        if !existed {
            self.workspace.feature_mut().load_layout(&self.layouts);
        }
    }
    fn action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(action, Action::RunLibrary(_, library::Operation::UnlockAll)) {
            self.confirm_progression = None;
        }
        match action {
            Action::Go(destination) => {
                let global_navigation = matches!(
                    destination,
                    Destination::Tab(_)
                        | Destination::Feature(_)
                        | Destination::Game(_)
                        | Destination::Control(..)
                        | Destination::Resource(..)
                        | Destination::Settings(_)
                        | Destination::EventLog
                );
                let focus_control = matches!(destination, Destination::Control(..));
                self.palette = None;
                match destination {
                    Destination::Tab(tab) => self.go(Location {
                        tab,
                        context: self.context(),
                    }),
                    Destination::Feature(section) => self.go(Location {
                        tab: Tab::Practice,
                        context: FeatureContext {
                            section,
                            ..self.context()
                        },
                    }),
                    Destination::Game(game) => self.go(Location {
                        context: FeatureContext {
                            game,
                            ..self.context()
                        },
                        ..self.workspace.location
                    }),
                    Destination::Control(section, index) => {
                        self.go(Location {
                            tab: Tab::Practice,
                            context: FeatureContext {
                                section,
                                ..self.context()
                            },
                        });
                        let feature = self.workspace.feature_mut();
                        feature.filter =
                            catalog::controls(feature.context.game, section)[index].to_string();
                        feature.focused_field = Some(index);
                        self.workspace.history[self.workspace.cursor].focused_field = Some(index);
                        if window.window_handle().window_id() == self.main_window.window_id() {
                            self.focus_field(Field::Control(index), window, cx);
                        } else {
                            self.focus_request = Some(Field::Control(index));
                        }
                    }
                    Destination::Resource(library, index) => {
                        let section = if matches!(library, Library::Items | Library::Categories) {
                            Section::Items
                        } else {
                            Section::Travel
                        };
                        self.go(Location {
                            tab: Tab::Practice,
                            context: FeatureContext {
                                section,
                                ..self.context()
                            },
                        });
                        let feature = self.workspace.feature_mut();
                        feature.reveal(library, index);
                        if section == Section::Travel {
                            self.request(Request::SelectDestination {
                                game: self.context().game,
                                library,
                                index,
                            });
                        }
                        if let Some(scroll) = self.lists.get(&format!("{:?}", self.context())) {
                            scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                    }
                    Destination::Scan => self.request(Request::Scan),
                    Destination::Detach => self.request(Request::Detach),
                    Destination::Theme(appearance) => match appearance.save() {
                        Ok(()) => {
                            self.appearance = appearance;
                            set_theme(appearance, cx);
                        }
                        Err(error) => self.set_status(error.to_string(), true),
                    },
                    Destination::Copy(text) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        self.set_status("Copied CLI command".into(), false);
                    }
                    Destination::Settings(section) => {
                        self.go(Location {
                            tab: Tab::Settings,
                            context: self.context(),
                        });
                        self.settings_target = Some(section);
                    }
                    Destination::EventLog => {
                        self.go(Location {
                            tab: Tab::Practice,
                            context: FeatureContext {
                                section: Section::Events,
                                ..self.context()
                            },
                        });
                        self.workspace.feature_mut().show_event_log = true;
                    }
                }
                if global_navigation
                    && window.window_handle().window_id() != self.main_window.window_id()
                {
                    if let Err(error) = self
                        .main_window
                        .update(cx, |_, window, _| window.activate_window())
                    {
                        self.set_status(format!("Show workspace: {error:#}"), true);
                    }
                } else if !focus_control {
                    window.focus(&self.focus, cx);
                }
                // Only flash when jumping to a specific control; plain tab
                // navigation is self-evident and the pulse costs a full
                // re-render every frame while it runs.
                if focus_control {
                    self.landing = self
                        .workspace
                        .feature()
                        .focused_field
                        .map(|field| (self.context(), Some(field), std::time::Instant::now()));
                }
            }
            Action::Pin(edit) => match self.pins.edited(edit) {
                Ok(pins) => self.pins = pins,
                Err(error) => self.set_status(error.to_string(), true),
            },
            Action::EditPins => self.editing_pins = !self.editing_pins,
            Action::ZoomPane(target) => {
                if std::env::var_os("VEYVEYTOOL_3D_TIMING").is_some() {
                    eprintln!("zoom {target:?}");
                    self.zoom_timer.set(Some(std::time::Instant::now()));
                }
                self.zoomed = target;
            }
            Action::ClearSearch(context, field) => {
                if matches!(field, Field::Filter) {
                    self.workspace.ensure(context).category = None;
                }
                self.edit(context, field, String::new());
                self.focus_field(field, window, cx);
            }
            Action::GamePicker => self.open_palette("@", false, window, cx),
            Action::Palette(query) => self.open_palette(&query, false, window, cx),
            Action::ClosePalette => {
                self.palette = None;
                window.focus(&self.focus, cx);
            }
            Action::PaletteMove(amount) => {
                if let Some(palette) = &mut self.palette {
                    palette.selected = palette
                        .selected
                        .saturating_add_signed(amount)
                        .min(palette.rows().saturating_sub(1));
                    if palette.selected < palette.first_visible {
                        palette.first_visible = palette.selected;
                    } else if palette.selected >= palette.first_visible + 6 {
                        palette.first_visible = palette.selected - 5;
                    }
                    if let Some(scroll) = self.scrolls.get("palette") {
                        scroll.set_offset(point(px(0.), px(-(palette.first_visible as f32) * 48.)));
                    }
                }
            }
            Action::PaletteRun(index) => {
                let item = self.palette.as_ref().and_then(|p| {
                    p.picked
                        .get(index)
                        .and_then(|i| p.items.get(*i))
                        .map(|i| i.action.clone())
                });
                if let Some(action) = item {
                    self.palette = None;
                    window.focus(&self.focus, cx);
                    self.action(action, window, cx);
                    return;
                }
                let index = index
                    - self
                        .palette
                        .as_ref()
                        .map(|p| p.picked.len())
                        .unwrap_or_default();
                let selected = self.palette.as_ref().and_then(|p| {
                    p.matched.get(index).map(|i| {
                        (
                            p.history,
                            *i,
                            p.index.entries.get(*i).map(|e| e.destination.clone()),
                        )
                    })
                });
                if let Some((history, index, destination)) = selected {
                    if history {
                        self.action(Action::History(index), window, cx);
                    } else if let Some(destination) = destination {
                        self.action(Action::Go(destination), window, cx);
                    }
                }
            }
            Action::History(index) => {
                self.open_history(index);
                if let Some(index) = self.workspace.feature().focused_field {
                    self.focus_field(Field::Control(index), window, cx);
                } else {
                    window.focus(&self.focus, cx);
                }
            }
            Action::Scan => self.request(Request::Scan),
            Action::Attach(pid) => {
                if self.mock.is_some() || !cfg!(target_os = "linux") {
                    self.request(Request::Attach(pid));
                } else {
                    // Under Proton the game runs injected bootstrap code only
                    // while its window is in front: bring it forward, attach,
                    // then come back here.
                    let game = self.context().game;
                    self.status = format!("Attaching to {game}…");
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .spawn(async move {
                                let _ = veyveytool_core::agent::focus_game(game);
                                std::thread::sleep(std::time::Duration::from_millis(250));
                            })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            this.request(Request::Attach(pid));
                            cx.notify();
                        });
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(4))
                            .await;
                        cx.background_executor()
                            .spawn(async move {
                                let _ = veyveytool_core::agent::focus_self();
                            })
                            .await;
                    })
                    .detach();
                }
            }
            Action::Detach => self.request(Request::Detach),
            #[cfg(feature = "inspector")]
            Action::Inspector(action) => self.inspector_action(action, window, cx),
            Action::Control(context, index, clear) => {
                let input = self
                    .workspace
                    .ensure(context)
                    .inputs
                    .get(index)
                    .cloned()
                    .unwrap_or_default();
                if self.snapshot.game != Some(context.game) {
                    self.status = "Attach to this game first".into();
                    return;
                }
                let free = self.pending.is_none();
                self.request(Request::Control {
                    section: context.section,
                    index,
                    input,
                    clear,
                });
                if free && self.pending.is_some() {
                    self.pending_control = Some((context, index));
                }
            }
            Action::Increment(context, index, amount) => {
                if self.snapshot.game == Some(context.game) {
                    self.request(Request::Increment {
                        section: context.section,
                        index,
                        amount,
                    });
                }
            }
            Action::Library(context, library) => {
                self.workspace.ensure(context).set_library(library);
                if let Some(scroll) = self.lists.get(&format!("{context:?}")) {
                    scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
            }
            Action::Select(context, index) => {
                let feature = self.workspace.ensure(context);
                feature.selected = Some(index);
                feature.focused =
                    Some(Pane::Browser(veyveytool_core::workspace::BrowserPane::List));
                window.focus(&self.focus, cx);
                let destination = (feature.context.game, feature.library, index);
                feature.modifier = None;
                feature.affinity = None;
                if matches!(destination.1, Library::Bosses | Library::Checkpoints) {
                    self.request(Request::SelectDestination {
                        game: destination.0,
                        library: destination.1,
                        index: destination.2,
                    });
                }
            }
            Action::CancelSpawn => self.request(Request::CancelSpawn),
            Action::RunLibrary(context, operation) => {
                let library = self.workspace.ensure(context).library;
                if operation == library::Operation::UnlockAll {
                    if self.confirm_progression != Some((context, library)) {
                        self.confirm_progression = Some((context, library));
                        cx.notify();
                        return;
                    }
                    self.confirm_progression = None;
                }
                let feature = self.workspace.ensure(context);
                if let Some(index) = feature.selected {
                    let action = library::Action {
                        game: context.game,
                        library: feature.library,
                        index,
                        operation,
                        quantity: feature.quantity.clone(),
                        upgrade: feature.upgrade.clone(),
                        modifier: feature.modifier,
                        affinity: feature.affinity,
                    };
                    self.request(Request::Library(action));
                }
            }
            Action::EventRead(context) => self.event_action(context, None),
            Action::EventWrite(context, value) => self.event_action(context, Some(value)),
            Action::Log(action) => self.request(Request::Event(action)),
            Action::Ds1Practice(action) => self.request(Request::Ds1Practice(action)),
            Action::StartupSpawn(game, change) => self.request(Request::StartupSpawn(game, change)),
            Action::EditAct(_, _) if !self.acts_loaded => {
                self.set_status(self.acts_not_ready().into(), true);
            }
            Action::EditAct(enemy, act) => {
                let name = self
                    .act_name(self.context().game, &enemy, act)
                    .unwrap_or_default()
                    .to_owned();
                let enemy = self.act_identity(self.context().game, &enemy);
                self.act_edit = Some((enemy, act, name));
                self.focus_field(Field::ActName, window, cx);
            }
            Action::CancelAct => self.act_edit = None,
            Action::ConfirmAct => {
                if !self.acts_loaded {
                    self.set_status(self.acts_not_ready().into(), true);
                } else if let Some((enemy, act, name)) = self.act_edit.clone() {
                    let game = self.context().game;
                    match self.acts.set(game, &enemy, act, &name) {
                        Ok(()) => {
                            self.save_now(saver::SaveTarget::ActNames, cx);
                            self.status = if name.trim().is_empty() {
                                format!("Cleared the name of act {act}")
                            } else {
                                format!("Named act {act} “{}”", name.trim())
                            };
                            self.act_edit = None;
                        }
                        Err(error) => self.set_status(format!("{error:#}"), true),
                    }
                }
            }
            Action::ExportActs(game) => match self.acts.export(game) {
                Ok(code) => {
                    let count = self.acts.count(game);
                    self.status = format!(
                        "Copied {count} act name{} for {game} · {}",
                        if count == 1 { "" } else { "s" },
                        veyveytool_core::share::size_note(&code)
                    );
                    cx.write_to_clipboard(ClipboardItem::new_string(code));
                }
                Err(error) => self.set_status(format!("Export act names: {error:#}"), true),
            },
            Action::ImportActs => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                let (message, error) = if !self.acts_loaded {
                    (self.acts_not_ready().into(), true)
                } else {
                    match self.acts.import(&text) {
                        Ok((game, added)) => {
                            self.save_now(saver::SaveTarget::ActNames, cx);
                            (
                                format!(
                                    "Imported {added} new act name{} for {game}",
                                    if added == 1 { "" } else { "s" }
                                ),
                                false,
                            )
                        }
                        Err(error) => (format!("Import act names: {error:#}"), true),
                    }
                };
                self.set_status(message, error);
            }
            Action::CancelHotkey => self.hotkey_edit = None,
            Action::ConfirmHotkey(replace) => {
                if let Some((index, value, _)) = self.hotkey_edit.clone() {
                    let mut bindings = self.snapshot.ds1_settings.hotkeys.clone();
                    let duplicate = veyveytool_core::ds1_hotkeys::combination(&value)
                        .ok()
                        .flatten()
                        .is_some_and(|combo| {
                            bindings.iter().any(|(name, binding)| {
                                name != veyveytool_core::hotkey::SHORTCUTS[index].0
                                    && *binding == combo
                            })
                        });
                    match veyveytool_core::ds1_hotkeys::set(&mut bindings, index, &value, replace) {
                        Ok(()) => {
                            self.request(Request::Ds1Practice(
                                veyveytool_core::ds1_practice::Action::SetHotkey {
                                    index,
                                    combination: value,
                                    replace,
                                },
                            ));
                            self.hotkey_edit = None;
                        }
                        Err(error) => {
                            self.set_status(error.to_string(), true);
                            if let Some((_, _, conflict)) = &mut self.hotkey_edit {
                                *conflict = duplicate;
                            }
                        }
                    }
                }
            }
            Action::ShowLog(show) => self.workspace.feature_mut().show_event_log = show,
            Action::Tool(tool, index) => self.request(Request::Utility(tool, index)),
            Action::Covenant(index) => self.request(Request::Covenant(index)),
            Action::SavePreset => {
                self.preset_name = Some(String::new());
                self.focus_after_menu(Field::PresetName, window, cx);
            }
            Action::CancelPreset => self.preset_name = None,
            Action::ConfirmPreset(context) => {
                let name = self.preset_name.clone().unwrap_or_default();
                let layout = self.workspace.ensure(context).layout.clone();
                let (message, error) = match layout
                    .ok_or_else(|| anyhow::anyhow!("Dock popped-out panes before saving"))
                    .and_then(|layout| self.presets.store(context, &name, layout))
                {
                    Ok(()) => {
                        self.preset_name = None;
                        (format!("Saved layout “{}”", name.trim()), false)
                    }
                    Err(error) => (format!("{error:#}"), true),
                };
                self.set_status(message, error);
                // After the status, so a blocked save's error stays visible.
                if !error {
                    self.save_now(saver::SaveTarget::Presets, cx);
                }
            }
            Action::ApplyPreset(context, name) => {
                let feature = self.workspace.ensure(context);
                let result = match &feature.layout {
                    Some(current) => self.presets.resolve(context, &name, current),
                    None => Err(anyhow::anyhow!("Dock popped-out panes first")),
                };
                let (message, error) = match result {
                    Ok(layout) => {
                        self.workspace.ensure(context).layout = Some(layout);
                        (format!("Applied layout “{name}”"), false)
                    }
                    Err(error) => (format!("{error:#}"), true),
                };
                self.set_status(message, error);
                if !error {
                    self.store_layout(context, cx);
                }
            }
            Action::DeletePreset(context, name) => {
                self.presets.remove(context, &name);
                self.set_status(format!("Deleted layout “{name}”"), false);
                self.save_now(saver::SaveTarget::Presets, cx);
            }
            Action::ExportLayout(context) => {
                let layout = self.workspace.ensure(context).layout.clone();
                let (message, error) = match layout.map(|layout| {
                    veyveytool_core::presets::Presets::export(
                        context,
                        &format!("{} layout", context.section.label()),
                        &layout,
                    )
                }) {
                    Some(Ok(code)) => {
                        let note = veyveytool_core::share::size_note(&code);
                        cx.write_to_clipboard(ClipboardItem::new_string(code));
                        (format!("Copied layout share code · {note}"), false)
                    }
                    Some(Err(error)) => (format!("{error:#}"), true),
                    None => ("Dock popped-out panes before sharing".into(), true),
                };
                self.set_status(message, error);
            }
            Action::ImportLayout(context) => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                let current = self.workspace.ensure(context).layout.clone();
                let (message, error) = match current
                    .ok_or_else(|| anyhow::anyhow!("Dock popped-out panes first"))
                    .and_then(|current| self.presets.import(context, &text, &current))
                {
                    Ok(name) => (
                        format!("Imported layout “{name}”; pick it from Layouts"),
                        false,
                    ),
                    Err(error) => (format!("Import layout: {error:#}"), true),
                };
                self.set_status(message, error);
                if !error {
                    self.save_now(saver::SaveTarget::Presets, cx);
                }
            }
            Action::OpenCustom(id) => {
                self.palette = None;
                self.open_custom = Some(id);
                self.confirm_delete = None;
                self.image_edit = None;
            }
            Action::CheckUpdates => self.check_updates(true, cx),
            Action::InstallUpdate(commit) => self.install_update(commit, cx),
            Action::RestartApp => self.restart(window, cx),
            Action::ConfirmRestart => {
                self.updates.confirm_restart = true;
                // Back to "Restart to update" if the second click doesn't come.
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(4))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.updates.confirm_restart = false;
                        cx.notify();
                    });
                })
                .detach();
            }
            Action::NoteMode(mode) => self.note_mode = mode,
            Action::RenameCustom(id) => {
                self.action(Action::OpenCustom(id), window, cx);
                self.focus_field(Field::WorkspaceName(id), window, cx);
            }
            Action::NewCustom => {
                let id = self.custom.create(Some(
                    veyveytool_core::route::game_id(self.context().game).into(),
                ));
                self.open_custom = Some(id);
                self.save_now(saver::SaveTarget::Workspaces, cx);
                self.focus_field(Field::WorkspaceName(id), window, cx);
            }
            Action::DeleteCustom(id) => {
                if self.open_custom != Some(id) {
                    // From the sidebar menu: show the workspace being deleted first.
                    self.action(Action::OpenCustom(id), window, cx);
                }
                if self.confirm_delete == Some(id) {
                    self.custom.remove(id);
                    self.notes.remove(&id);
                    self.open_custom = None;
                    self.confirm_delete = None;
                    self.save_now(saver::SaveTarget::Workspaces, cx);
                    self.status = "Deleted workspace".into();
                } else {
                    self.confirm_delete = Some(id);
                    self.status = "Click delete again to remove this workspace".into();
                }
            }
            Action::AddSlot(id, slot) => {
                if self.custom.add(id, slot) {
                    if self.custom.get(id).is_some_and(|w| w.canvas.enabled) {
                        self.place_new_pane(id, slot);
                    }
                    self.save_now(saver::SaveTarget::Workspaces, cx);
                } else {
                    self.status = "That pane is already in this workspace".into();
                }
            }
            Action::RemoveSlot(id, slot) => {
                self.custom.remove_slot(id, slot);
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::ExportCustom(id) => {
                let (message, error) = match self.custom.export(id) {
                    Ok(code) => {
                        let note = veyveytool_core::share::size_note(&code);
                        cx.write_to_clipboard(ClipboardItem::new_string(code));
                        (format!("Copied workspace share code · {note}"), false)
                    }
                    Err(error) => (format!("{error:#}"), true),
                };
                self.set_status(message, error);
            }
            Action::ImportCustom => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                match self.custom.import(&text) {
                    Ok(id) => {
                        self.open_custom = Some(id);
                        self.save_now(saver::SaveTarget::Workspaces, cx);
                        self.status = "Imported workspace".into();
                    }
                    Err(error) => self.set_status(format!("Import workspace: {error:#}"), true),
                }
            }
            Action::SetGlyph(id, glyph) => {
                if let Some(workspace) = self.custom.get_mut(id) {
                    workspace.glyph = Some(glyph.into());
                    workspace.image = None;
                }
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::EditImage(id) => {
                let current = self
                    .custom
                    .get(id)
                    .and_then(|w| w.image.clone())
                    .unwrap_or_default();
                self.image_edit = Some((id, current));
                self.focus_after_menu(Field::ImagePath(id), window, cx);
            }
            Action::ConfirmImage(id) => {
                if let Some((_, path)) = self.image_edit.take() {
                    let path = path.trim().trim_matches('"').to_owned();
                    let expanded = match path.strip_prefix("~/") {
                        Some(rest) => std::env::var_os("HOME")
                            .map(|home| std::path::Path::new(&home).join(rest))
                            .unwrap_or_else(|| path.clone().into()),
                        None => path.clone().into(),
                    };
                    if path.is_empty() {
                        self.status = "Enter the path to an image file".into();
                    } else if !expanded.is_file() {
                        self.set_status(format!("No image at {}", expanded.display()), true);
                        self.image_edit = Some((id, path));
                    } else {
                        self.use_image(id, expanded, cx);
                    }
                }
            }
            Action::PasteImage(id) => {
                let item = cx.read_from_clipboard();
                let image = item.as_ref().and_then(|item| {
                    item.entries().iter().find_map(|entry| match entry {
                        ClipboardEntry::Image(image) => Some(image.clone()),
                        _ => None,
                    })
                });
                let text = item.as_ref().and_then(|item| item.text());
                let saved = match (image, text) {
                    (Some(image), _) => veyveytool_core::config::dir().and_then(|dir| {
                        let name = if id == APP_ICON {
                            "app-icon".into()
                        } else {
                            format!("workspace-{id}")
                        };
                        let path = dir
                            .join("icons")
                            .join(format!("{name}.{}", image.format().extension()));
                        std::fs::create_dir_all(dir.join("icons"))?;
                        std::fs::write(&path, image.bytes())?;
                        Ok(path)
                    }),
                    (None, Some(text)) => {
                        let path = std::path::PathBuf::from(text.trim().trim_matches('"'));
                        if path.is_file() {
                            Ok(path)
                        } else {
                            Err(anyhow::anyhow!("Copy an image or an image file path first"))
                        }
                    }
                    (None, None) => {
                        Err(anyhow::anyhow!("Copy an image or an image file path first"))
                    }
                };
                match saved {
                    Ok(path) => {
                        self.image_edit = None;
                        self.use_image(id, path, cx);
                    }
                    Err(error) => self.set_status(format!("{error:#}"), true),
                }
            }
            Action::AddHotkey => {
                let game = self.context().game;
                let items = veyveytool_core::desktop_hotkeys::commands(game)
                    .into_iter()
                    .map(|(name, value, description)| PickItem {
                        title: description,
                        detail: format!("{game} · {name}"),
                        action: Action::NewHotkey(game, name, value),
                        game: Some(game),
                    })
                    .collect();
                self.open_picker(items, "Pick a command to bind…", window, cx);
            }
            Action::NewHotkey(game, command, value) => {
                // Default to every game that has the command; the row's game
                // chips narrow it down.
                let games = veyveytool_core::desktop_hotkeys::games_with(&command);
                self.hotkeys
                    .entries
                    .push(veyveytool_core::desktop_hotkeys::Hotkey {
                        game: veyveytool_core::route::game_id(game).into(),
                        games,
                        command,
                        value,
                        combo: String::new(),
                        pad: String::new(),
                    });
                let index = self.hotkeys.entries.len() - 1;
                if let Err(error) = self.hotkeys.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
                // Start recording right away: the next key press is the shortcut.
                self.capture_error = None;
                self.set_capture(Some(capture::Capture::Global(index)));
                window.focus(&self.focus, cx);
            }
            Action::RemoveHotkey(index) => {
                if index < self.hotkeys.entries.len() {
                    self.hotkeys.entries.remove(index);
                    // Field states are keyed by row; rebuild them.
                    self.inputs.retain(|key, _| !key.contains("Hotkey"));
                }
                self.set_capture(None);
                if let Err(error) = self.hotkeys.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
                self.restart_hotkey_listener(cx);
            }
            Action::ApplyHotkeys(remove) => {
                // Writing desktop configs and running gsettings/KDE tools can
                // take a while: do it in the background, one at a time, and
                // only change the active state when it worked.
                if self.hotkeys_applying {
                    return;
                }
                self.hotkeys_applying = true;
                self.status = if remove {
                    "Removing hotkeys…".into()
                } else {
                    "Applying hotkeys…".into()
                };
                let hotkeys = self.hotkeys.clone();
                let desktop = self.desktop_kind;
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { hotkeys.apply(desktop, remove) })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.hotkeys_applying = false;
                        match result {
                            Ok(message) => {
                                this.hotkeys_active = !remove;
                                this.set_status(message, false);
                            }
                            Err(error) => this.set_status(
                                format!(
                                    "{} hotkeys: {error:#}",
                                    if remove { "Remove" } else { "Apply" }
                                ),
                                true,
                            ),
                        }
                        this.restart_hotkey_listener(cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            #[cfg(feature = "inspector")]
            Action::GameFolder(action) => self.folder_action(action, window, cx),
            Action::OpenShortcutSettings => {
                if let Err(error) =
                    veyveytool_core::desktop_hotkeys::open_settings(self.desktop_kind)
                {
                    self.set_status(format!("{error:#}"), true);
                }
            }
            Action::CopyHotkeyCommands => match std::env::current_exe() {
                Ok(executable) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.hotkeys.commands_text(&executable),
                    ));
                    self.status = "Copied hotkey commands (combination, tab, command)".into();
                }
                Err(error) => self.set_status(format!("{error:#}"), true),
            },
            Action::ToggleHotkeyGame(index, game) => {
                if let Some(hotkey) = self.hotkeys.entries.get_mut(index) {
                    let id = veyveytool_core::route::game_id(game).to_owned();
                    let mut games = hotkey.targets();
                    if games.contains(&id) {
                        if games.len() > 1 {
                            games.retain(|g| *g != id);
                        }
                    } else {
                        games.push(id);
                    }
                    hotkey.games = games;
                }
                if let Err(error) = self.hotkeys.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
            }
            Action::ToggleHotkeyFlash => {
                self.hotkeys.flash = !self.hotkeys.flash;
                if let Err(error) = self.hotkeys.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
            }
            Action::Map(action) => return self.map_action(action, window, cx),
            #[cfg(feature = "viewer3d")]
            Action::Map3d(action) => return self.map3d_action(action, cx),
            Action::PickLink(target) => self.pick_link(target, window, cx),
            Action::InsertLink(target, text) => self.insert_link(target, text, window, cx),
            Action::EditScope(target) => self.begin_scope_edit(target),
            Action::ScopeGame(game) => self.toggle_scope_game(game),
            Action::SaveScope => self.save_scope_edit(cx),
            Action::CancelScope => self.scope_edit = None,
            Action::CanvasMode(id, on) => {
                if let Some(workspace) = self.custom.get_mut(id) {
                    workspace.canvas.enabled = on;
                }
                self.schedule_custom_save(cx);
            }
            Action::CanvasZoom(id, factor) => {
                if factor <= 0. {
                    // Reset to natural size.
                    let zoom = self.custom.get(id).map_or(1., |w| w.canvas.zoom);
                    self.canvas_zoom(id, 1. / zoom, None);
                } else {
                    self.canvas_zoom(id, factor, None);
                }
                self.schedule_custom_save(cx);
            }
            Action::MoveWorkspace(id, by) => {
                let entries = &mut self.custom.entries;
                if let Some(index) = entries.iter().position(|w| w.id == id)
                    && let Some(target) = index.checked_add_signed(by)
                    && target < entries.len()
                {
                    let entry = entries.remove(index);
                    entries.insert(target, entry);
                    self.save_now(saver::SaveTarget::Workspaces, cx);
                }
            }
            Action::ResetAppIcon => {
                if let Ok(dir) = veyveytool_core::config::dir() {
                    for entry in std::fs::read_dir(dir.join("icons"))
                        .into_iter()
                        .flatten()
                        .flatten()
                    {
                        if entry.file_name().to_string_lossy().starts_with("app-icon.") {
                            let _ = std::fs::remove_file(entry.path());
                        }
                    }
                }
                self.app_icon = default_app_icon();
                self.status = "Restored the default app icon".into();
            }
            Action::PanePicker(id) => {
                let items = self.pane_items(id);
                self.open_picker(items, "Add a pane to this workspace…", window, cx);
            }
            Action::WorkspacePicker => {
                let mut items = self.workspace_items();
                items.push(PickItem {
                    title: "New workspace".into(),
                    detail: format!("For {}", self.context().game),
                    action: Action::NewCustom,
                    game: None,
                });
                self.open_picker(items, "Open a workspace…", window, cx);
            }
            Action::SetWorkspaceGame(id, game) => {
                if let Some(workspace) = self.custom.get_mut(id) {
                    workspace.game = game.map(|g| veyveytool_core::route::game_id(g).into());
                }
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::ClearImage(id) => {
                self.image_edit = None;
                if let Some(workspace) = self.custom.get_mut(id) {
                    workspace.image = None;
                }
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::ResetLayout(context) => {
                let feature = self.workspace.ensure(context);
                feature.layout = Some(feature.default_layout());
                self.store_layout(context, cx);
            }
            Action::PopOut(context, pane) => self.pop_out(context, pane, cx),
            Action::Dock(context, pane) => self.dock(context, pane, window, cx),
        }
        self.sync_status();
        cx.notify();
        cx.refresh_windows();
    }
    fn open_palette(
        &mut self,
        query: &str,
        history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self
            .snapshot
            .search
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(search::Index::empty()));
        let matched = if history {
            (0..self.workspace.history.len()).rev().collect()
        } else {
            index.search(query)
        };
        let items = if history {
            Vec::new()
        } else {
            self.workspace_items()
        };
        let mut palette = Palette {
            index,
            query: query.into(),
            matched,
            selected: 0,
            history,
            first_visible: 0,
            items,
            picked: Vec::new(),
            only_items: false,
            placeholder: "Search features, games, commands, workspaces…",
        };
        palette.pick();
        self.palette = Some(palette);
        self.focus_field(Field::Palette, window, cx);
    }
    /// Open the palette as a focused fuzzy picker over `items`.
    fn open_picker(
        &mut self,
        items: Vec<PickItem>,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut palette = Palette {
            index: std::sync::Arc::new(search::Index::empty()),
            query: String::new(),
            matched: Vec::new(),
            selected: 0,
            history: false,
            first_visible: 0,
            items,
            picked: Vec::new(),
            only_items: true,
            placeholder,
        };
        palette.pick();
        self.palette = Some(palette);
        self.focus_field(Field::Palette, window, cx);
    }
    /// Workspaces for the current game first, then the rest.
    fn workspace_items(&self) -> Vec<PickItem> {
        let game = self.context().game;
        let mut items: Vec<_> = self
            .custom
            .entries
            .iter()
            .map(|w| {
                let scope = w
                    .game()
                    .map(|g| g.to_string())
                    .unwrap_or_else(|| "Any game".into());
                PickItem {
                    title: w.name.clone(),
                    detail: if w.run.is_empty() {
                        format!("Workspace · {scope}")
                    } else {
                        format!("Workspace · {scope} · {}", w.run)
                    },
                    action: Action::OpenCustom(w.id),
                    game: w.game(),
                }
            })
            .collect();
        items.sort_by_key(|item| match item.action {
            Action::OpenCustom(id) => !self.custom.get(id).is_some_and(|w| w.for_game(game)),
            _ => true,
        });
        items
    }
    /// Every pane that can be added to a workspace, current game first.
    fn pane_items(&self, id: u64) -> Vec<PickItem> {
        use veyveytool_core::{custom::Slot, workspace::Feature};
        let current = self.context().game;
        let mut games = vec![current];
        games.extend(
            veyveytool_core::custom::GAMES
                .into_iter()
                .filter(|g| *g != current),
        );
        let mut items = vec![PickItem {
            title: "Notes".into(),
            detail: "Free-form text for this workspace".into(),
            action: Action::AddSlot(id, Slot::Notes),
            game: None,
        }];
        for game in games {
            for section in Section::ALL
                .into_iter()
                .filter(|s| s.available(game) && !matches!(s, Section::Help | Section::Diagnostics))
            {
                let context = FeatureContext { game, section };
                for pane in Feature::new(context).default_layout().values() {
                    items.push(PickItem {
                        title: format!("{} · {}", section.label(), pane.label()),
                        detail: game.to_string(),
                        action: Action::AddSlot(id, Slot::pane(context, pane)),
                        game: Some(game),
                    });
                }
            }
        }
        items
    }
    fn field_key(&self, context: FeatureContext, field: Field, window: &Window) -> String {
        format!(
            "{:?}-{:?}-{:?}-{:?}",
            context.game,
            context.section,
            field,
            window.window_handle().window_id()
        )
    }
    fn input(
        &mut self,
        context: FeatureContext,
        field: Field,
        value: String,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Input {
        let key = self.field_key(context, field, window);
        if !self.inputs.contains_key(&key) {
            let state = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                state.set_value(value.clone(), window, cx);
                state
            });
            let subscription =
                cx.subscribe_in(&state, window, move |this, state, event, window, cx| {
                    match event {
                        InputEvent::Change => {
                            this.edit(context, field, state.read(cx).value().to_string());
                            if matches!(field, Field::WorkspaceName(_)) {
                                this.schedule_custom_save(cx);
                            }
                        }
                        InputEvent::PressEnter { .. } => match field {
                            Field::Palette => {
                                if let Some(palette) = &this.palette {
                                    this.action(Action::PaletteRun(palette.selected), window, cx);
                                }
                            }
                            Field::Filter if context.section == Section::Map => {
                                this.select_first_map_match(context.game, window, cx);
                            }
                            Field::Control(index) => {
                                this.action(Action::Control(context, index, false), window, cx)
                            }
                            Field::Hotkey => this.action(Action::ConfirmHotkey(false), window, cx),
                            Field::ActName => this.action(Action::ConfirmAct, window, cx),
                            Field::PresetName => {
                                this.action(Action::ConfirmPreset(context), window, cx)
                            }
                            Field::ImagePath(id) => {
                                this.action(Action::ConfirmImage(id), window, cx)
                            }
                            _ => {}
                        },
                        InputEvent::Focus => {
                            if matches!(
                                field,
                                Field::Control(_)
                                    | Field::Quantity
                                    | Field::Upgrade
                                    | Field::EventId
                                    | Field::HotkeyValue(_)
                            ) && state.read(cx).value().parse::<f64>().is_ok()
                            {
                                let state = state.clone();
                                cx.defer_in(window, move |_, window, cx| {
                                    state.update(cx, |state, cx| state.select_all(window, cx));
                                });
                            }
                            if let Field::Control(index) = field {
                                this.workspace.ensure(context).focused_field = Some(index);
                                if this.context() == context {
                                    this.workspace.history[this.workspace.cursor].focused_field =
                                        Some(index);
                                }
                            }
                        }
                        _ => {}
                    }
                    cx.notify();
                });
            self.inputs.insert(
                key.clone(),
                InputEntry {
                    state,
                    placeholder: placeholder.into(),
                    _subscription: subscription,
                },
            );
        }
        let state = &self.inputs[&key].state;
        if state.read(cx).value().as_ref() != value {
            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        Input::new(state)
    }
    fn focus_field(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let context = self.context();
        let value = match field {
            Field::ActName => self
                .act_edit
                .as_ref()
                .map(|(_, _, value)| value.clone())
                .unwrap_or_default(),
            Field::Hotkey => self
                .hotkey_edit
                .as_ref()
                .map(|(_, value, _)| value.clone())
                .unwrap_or_default(),
            Field::Palette => self
                .palette
                .as_ref()
                .map(|p| p.query.clone())
                .unwrap_or_default(),
            Field::Control(index) => self
                .workspace
                .feature()
                .inputs
                .get(index)
                .cloned()
                .unwrap_or_default(),
            Field::PresetName => self.preset_name.clone().unwrap_or_default(),
            Field::ImagePath(_) => self
                .image_edit
                .as_ref()
                .map(|(_, path)| path.clone())
                .unwrap_or_default(),
            Field::WorkspaceName(id) => self
                .custom
                .get(id)
                .map(|w| w.name.clone())
                .unwrap_or_default(),
            Field::HotkeyValue(index) => self
                .hotkeys
                .entries
                .get(index)
                .and_then(|h| h.value.clone())
                .unwrap_or_default(),
            _ => self.workspace.feature().filter.clone(),
        };
        let placeholder = match field {
            Field::ActName => "Act name (empty to reset)",
            Field::PresetName => "Layout name",
            Field::ImagePath(_) => "Path to a PNG, JPG, GIF or SVG",
            Field::WorkspaceName(_) => "Workspace name",
            Field::HotkeyValue(_) => "Value",
            Field::Hotkey => "Ctrl+Alt+F1 (empty to unbind)",
            Field::Palette => "Search features, games, commands…",
            Field::Control(_) => "Value",
            _ => "Search",
        };
        let _ = self.input(context, field, value, placeholder, window, cx);
        let key = self.field_key(context, field, window);
        self.inputs[&key].state.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
    }
    fn edit(&mut self, context: FeatureContext, field: Field, value: String) {
        if matches!(field, Field::ActName) {
            if let Some((_, _, draft)) = &mut self.act_edit {
                *draft = value;
            }
            return;
        }
        if matches!(field, Field::Hotkey) {
            if let Some((_, draft, conflict)) = &mut self.hotkey_edit {
                *draft = value;
                *conflict = false;
            }
            return;
        }
        match field {
            Field::PresetName => {
                if let Some(draft) = &mut self.preset_name {
                    *draft = value;
                }
                return;
            }
            Field::ImagePath(_) => {
                if let Some((_, draft)) = &mut self.image_edit {
                    *draft = value;
                }
                return;
            }
            Field::WorkspaceName(id) => {
                if let Some(workspace) = self.custom.get_mut(id) {
                    workspace.name = value.chars().take(60).collect();
                }
                return;
            }
            Field::ScopeName | Field::ScopeRun | Field::ScopeCategory | Field::ScopeTags => {
                if let Some(edit) = &mut self.scope_edit {
                    match field {
                        Field::ScopeName => edit.name = value,
                        Field::ScopeRun => edit.run = value,
                        Field::ScopeCategory => edit.category = value,
                        _ => edit.tags = value,
                    }
                }
                return;
            }
            Field::HotkeyValue(index) => {
                if let Some(hotkey) = self.hotkeys.entries.get_mut(index) {
                    hotkey.value = (!value.trim().is_empty()).then(|| value.trim().into());
                }
                if let Err(error) = self.hotkeys.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
                return;
            }
            _ => {}
        }
        if matches!(field, Field::Palette) {
            if let Some(palette) = &mut self.palette {
                palette.query = value;
                palette.selected = 0;
                palette.first_visible = 0;
                if let Some(scroll) = self.scrolls.get("palette") {
                    scroll.set_offset(point(px(0.), px(0.)));
                }
                palette.pick();
                palette.matched = if palette.only_items {
                    Vec::new()
                } else if palette.history {
                    self.workspace
                        .history
                        .iter()
                        .enumerate()
                        .filter(|(_, l)| search::fuzzy_matches(&l.label(), &palette.query))
                        .map(|(i, _)| i)
                        .rev()
                        .collect()
                } else {
                    palette.index.search(&palette.query)
                };
            }
            return;
        }
        let feature = self.workspace.ensure(context);
        match field {
            Field::Filter => {
                feature.filter = value;
                feature.refilter();
                if let Some(scroll) = self.lists.get(&format!("{context:?}")) {
                    scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
            }
            Field::Control(index) => {
                if let Some(input) = feature.inputs.get_mut(index) {
                    *input = value;
                }
            }
            Field::EventId => feature.event_id = value,
            Field::Quantity => feature.quantity = value,
            Field::Upgrade => feature.upgrade = value,
            _ => {}
        }
    }
    fn event_action(&mut self, context: FeatureContext, value: Option<bool>) {
        match self
            .workspace
            .ensure(context)
            .event_id
            .trim()
            .parse::<u32>()
        {
            Ok(id) => self.request(Request::Ds1Practice(match value {
                Some(state) => veyveytool_core::ds1_practice::Action::WriteEvent(id, state),
                None => veyveytool_core::ds1_practice::Action::ReadEvent(id),
            })),
            Err(error) => self.set_status(format!("Invalid event flag ID: {error}"), true),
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

impl Desktop {
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.capture_key(event, window, cx) {
            return;
        }
        let raw_key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        // GPUI folds Shift into punctuation when it normalizes keystrokes.
        let shifted = match raw_key {
            "!" => Some("1"),
            "@" => Some("2"),
            "#" => Some("3"),
            "$" => Some("4"),
            "%" => Some("5"),
            "^" => Some("6"),
            "&" => Some("7"),
            "*" => Some("8"),
            "(" => Some("9"),
            ")" => Some("0"),
            "<" => Some(","),
            _ => None,
        };
        let key = if held.control || held.alt || held.platform {
            shifted.unwrap_or(raw_key)
        } else {
            raw_key
        };
        let mut modifiers = Modifiers::empty();
        modifiers.set(Modifiers::CTRL, held.control);
        modifiers.set(Modifiers::ALT, held.alt);
        modifiers.set(Modifiers::SHIFT, held.shift || shifted.is_some());
        modifiers.set(Modifiers::LOGO, held.platform);
        if self.palette.is_none() && self.canvas_key(key, modifiers, window, cx) {
            cx.stop_propagation();
            return;
        }
        let action = if modifiers == Modifiers::CTRL && key == "space" {
            // Zoom the pane under the pointer (else the focused one); again
            // to restore the layout.
            Some(Action::ZoomPane(if self.zoomed.is_some() {
                None
            } else {
                self.hovered_pane.get().or_else(|| {
                    let context = self.workspace.location.context;
                    self.workspace.ensure(context).focused.map(|pane| {
                        (
                            panes::Scope::Feature(context),
                            veyveytool_core::custom::Slot::pane(context, pane),
                        )
                    })
                })
            }))
        } else if modifiers == Modifiers::CTRL && key == "b" {
            Some(Action::Pin(PinEdit::ToggleRail))
        } else if modifiers == Modifiers::CTRL && key == "k" {
            Some(if self.palette.is_some() {
                Action::ClosePalette
            } else {
                Action::Palette(String::new())
            })
        } else if modifiers == (Modifiers::CTRL | Modifiers::SHIFT) && key == "k" {
            self.open_palette("", true, window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        } else if let Some(tab) = self
            .bindings
            .find(key, modifiers)
            .filter(|tab| *tab != Tab::Saves)
        {
            Some(Action::Go(Destination::Tab(tab)))
        } else if modifiers == Modifiers::CTRL && matches!(key, "o" | "i") {
            self.palette = None;
            let next = if key == "o" {
                self.workspace.cursor.checked_sub(1)
            } else {
                self.workspace
                    .cursor
                    .checked_add(1)
                    .filter(|i| *i < self.workspace.history.len())
            };
            if let Some(index) = next {
                self.open_history(index);
            }
            if let Some(index) = self.workspace.feature().focused_field {
                self.focus_field(Field::Control(index), window, cx);
            } else {
                window.focus(&self.focus, cx);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        } else if modifiers == Modifiers::CTRL && key == "f" {
            if self.has_local_search() {
                self.focus_field(Field::Filter, window, cx);
                cx.stop_propagation();
                return;
            }
            Some(Action::Palette(String::new()))
        } else if let Some(palette) = &self.palette {
            match key {
                "escape" => Some(Action::ClosePalette),
                "up" => Some(Action::PaletteMove(-1)),
                "down" => Some(Action::PaletteMove(1)),
                "enter" => Some(Action::PaletteRun(palette.selected)),
                _ => None,
            }
        } else if key == "escape" {
            if self.drag.take().is_some() || self.resize.take().is_some() {
                cx.notify();
                cx.stop_propagation();
                return;
            }
            if self.workspace.location.tab == Tab::Settings {
                if self.hotkey_edit.take().is_some()
                    || self
                        .capture_fields
                        .values()
                        .any(|focus| focus.is_focused(window))
                {
                    self.capture_error = None;
                    window.focus(&self.focus, cx);
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                let location = self.workspace.settings_return.take().unwrap_or(Location {
                    tab: Tab::Home,
                    context: self.context(),
                });
                self.go(location);
                cx.notify();
                cx.stop_propagation();
                return;
            }
            None
        } else if modifiers == (Modifiers::ALT | Modifiers::SHIFT) {
            Section::ALL
                .into_iter()
                .find(|s| {
                    s.available(self.context().game)
                        && veyveytool_core::keybind::feature(*s).matches(key, modifiers)
                })
                .map(|s| Action::Go(Destination::Feature(s)))
        } else if modifiers == Modifiers::CTRL && key == "p" {
            Some(Action::WorkspacePicker)
        } else if modifiers == Modifiers::CTRL && key.len() == 1 {
            self.pins
                .pins()
                .iter()
                .copied()
                .enumerate()
                .find(|(i, s)| {
                    s.available(self.context().game)
                        && self
                            .bindings
                            .pin(*i)
                            .is_some_and(|binding| binding.matches(key, modifiers))
                })
                .map(|(_, s)| Action::Go(Destination::Feature(s)))
        } else if self.workspace.location.tab == Tab::Practice
            && modifiers == Modifiers::CTRL
            && matches!(key, "pageup" | "pagedown")
        {
            let sections: Vec<_> = Section::ALL
                .into_iter()
                .filter(|s| s.available(self.context().game))
                .collect();
            let current = sections
                .iter()
                .position(|s| *s == self.context().section)
                .unwrap_or(0);
            let next = if key == "pageup" {
                (current + sections.len() - 1) % sections.len()
            } else {
                (current + 1) % sections.len()
            };
            Some(Action::Go(Destination::Feature(sections[next])))
        } else if self.workspace.location.tab == Tab::Practice
            && (modifiers == Modifiers::CTRL || modifiers == (Modifiers::CTRL | Modifiers::SHIFT))
            && key == "tab"
        {
            let context = self.context();
            match context.section {
                Section::Events => Some(Action::ShowLog(!self.workspace.feature().show_event_log)),
                Section::Travel | Section::Items => {
                    let next = match self.workspace.feature().library {
                        Library::Checkpoints => Library::Bosses,
                        Library::Bosses => Library::Checkpoints,
                        Library::Items => Library::Categories,
                        Library::Categories => Library::Items,
                    };
                    Some(Action::Library(context, next))
                }
                _ => None,
            }
        } else if key == "f6"
            && (held.control || matches!(self.context().section, Section::Travel | Section::Items))
        {
            let panes = self
                .workspace
                .feature()
                .layout
                .as_ref()
                .map(|l| l.values())
                .unwrap_or_default();
            if !panes.is_empty() {
                let feature = self.workspace.feature_mut();
                let current = feature
                    .focused
                    .and_then(|p| panes.iter().position(|v| *v == p))
                    .unwrap_or(0);
                let next = if held.shift {
                    (current + panes.len() - 1) % panes.len()
                } else {
                    (current + 1) % panes.len()
                };
                feature.focused = Some(panes[next]);
                window.focus(&self.focus, cx);
                cx.notify();
                cx.stop_propagation();
                return;
            }
            None
        } else if modifiers == (Modifiers::CTRL | Modifiers::SHIFT) && key == "o" {
            // Pop the focused pane out, or dock it again from its own window.
            if let Some((context, pane)) = self.detached_in(window) {
                Some(Action::Dock(context, pane))
            } else if self.workspace.location.tab == Tab::Practice {
                let feature = self.workspace.feature();
                feature
                    .focused
                    .filter(|p| {
                        feature
                            .layout
                            .as_ref()
                            .is_some_and(|l| l.values().contains(p))
                    })
                    .or_else(|| {
                        feature
                            .layout
                            .as_ref()
                            .and_then(|l| l.values().first().copied())
                    })
                    .map(|pane| Action::PopOut(self.context(), pane))
            } else {
                None
            }
        } else if key == "f1" {
            Some(Action::Go(Destination::Feature(Section::Help)))
        } else if key == "f12" {
            Some(Action::Palette("theme".into()))
        } else {
            None
        };
        if let Some(action) = action {
            self.action(action, window, cx);
            cx.stop_propagation();
        }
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
        {
            window.request_animation_frame();
        }
        window.set_window_title(&if self.workspace.location.tab == Tab::Practice {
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
    fn local_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers != gpui::Modifiers::default() || self.typing(window, cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "/" {
            if self.has_local_search() {
                self.focus_field(Field::Filter, window, cx);
            } else {
                self.open_palette("", false, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        let amount = match key {
            "up" => -1,
            "down" => 1,
            "pageup" => -6,
            "pagedown" => 6,
            _ => return,
        };
        if self.workspace.location.tab != Tab::Practice {
            return;
        }
        let context = self.context();
        let feature = self.workspace.feature_mut();
        if matches!(
            feature.focused,
            Some(Pane::Browser(veyveytool_core::workspace::BrowserPane::List))
        ) {
            if !feature.matched.is_empty() {
                let current = feature
                    .selected
                    .and_then(|i| feature.matched.iter().position(|v| *v == i))
                    .unwrap_or(0);
                let next = current
                    .saturating_add_signed(amount)
                    .min(feature.matched.len() - 1);
                feature.selected = Some(feature.matched[next]);
                if let Some(scroll) = self.lists.get(&format!("{context:?}")) {
                    scroll.scroll_to_item(next, ScrollStrategy::Center);
                }
            }
        } else if feature.focused
            == Some(Pane::Browser(
                veyveytool_core::workspace::BrowserPane::Detail,
            ))
        {
            if let Some(scroll) = self.scrolls.get(&format!("details-{context:?}")) {
                let offset = scroll.offset();
                scroll.set_offset(point(
                    offset.x,
                    (offset.y - px(amount as f32 * 40.)).min(px(0.)),
                ));
            }
        } else if let Some(Pane::Control(pane)) = feature.focused
            && let Some(scroll) = self.scrolls.get(&format!("controls-{context:?}-{pane:?}"))
        {
            let offset = scroll.offset();
            scroll.set_offset(point(
                offset.x,
                (offset.y - px(amount as f32 * 40.)).min(px(0.)),
            ));
        }
        cx.stop_propagation();
        cx.notify();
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
