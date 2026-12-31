//! Feature-scoped state structs owned by [`Desktop`].
use super::*;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// Window chrome, input widgets, handles, and transient UI overlays.
pub(super) struct UiState {
    pub(super) pins: Sidebar,
    pub(super) bindings: Bindings,
    pub(super) look: themes::Look,
    pub(super) looks: looks::Editor,
    pub(super) scale: Scale,
    pub(super) palette: Option<Palette>,
    pub(super) inputs: HashMap<String, InputEntry>,
    pub(super) selects: HashMap<String, widgets::SelectEntry>,
    pub(super) bounds: HashMap<String, Rc<Cell<Bounds<Pixels>>>>,
    /// The sliders of numbers, by their window.
    pub(super) dials: HashMap<(FeatureContext, usize, gpui::WindowId), panes::numbers::Dial>,
    /// Where the groups of switches are.
    pub(super) group_places: panes::arrange::GroupPlaces,
    /// How tall what's in a pane is.
    pub(super) contents:
        HashMap<(FeatureContext, veyveytool_core::workspace::Pane), panes::fit::Measured>,
    /// Counts up when panes need measuring anew.
    pub(super) measure: u32,
    pub(super) focus: FocusHandle,
    pub(super) main_window: AnyWindowHandle,
    pub(super) focus_request: Option<Field>,
    pub(super) tools: HashMap<String, usize>,
    pub(super) scrolls: HashMap<String, ScrollHandle>,
    pub(super) lists: HashMap<String, UniformListScrollHandle>,
    pub(super) hints: keyhints::KeyHints,
    /// What the main window's title was last set to.
    pub(super) title: String,
    pub(super) app_icon: Arc<Image>,
    pub(super) osd: Option<osd::Osd>,
    pub(super) wizard: Option<Entity<wizard::Wizard>>,
    /// The sidebar list being reordered.
    pub(super) reorder: Option<views::Reorder>,
    pub(super) sidebar_bounds: SidebarBounds,
}

/// Where each item of the sidebar was last drawn.
type SidebarBounds = std::cell::RefCell<HashMap<views::SidebarItem, Rc<Cell<Bounds<Pixels>>>>>;

impl UiState {
    pub(super) fn new(
        pins: Sidebar,
        bindings: Bindings,
        look: themes::Look,
        scale: Scale,
        focus: FocusHandle,
        main_window: AnyWindowHandle,
    ) -> Self {
        Self {
            pins,
            bindings,
            look,
            looks: Default::default(),
            scale,
            palette: None,
            inputs: HashMap::new(),
            selects: HashMap::new(),
            bounds: HashMap::new(),
            dials: HashMap::new(),
            group_places: Default::default(),
            contents: HashMap::new(),
            measure: 0,
            focus,
            main_window,
            focus_request: None,
            tools: HashMap::new(),
            scrolls: HashMap::new(),
            lists: HashMap::new(),
            hints: Default::default(),
            title: String::new(),
            app_icon: stored_app_icon().unwrap_or_else(default_app_icon),
            osd: None,
            wizard: None,
            reorder: None,
            sidebar_bounds: Default::default(),
        }
    }
}

/// Status bar text, service notifications, session error log, and focus pulse.
#[derive(Default)]
pub(super) struct FeedbackState {
    pub(super) status: String,
    pub(super) observed_status: String,
    pub(super) notification: Option<service::Notification>,
    pub(super) notification_timer: Option<Instant>,
    /// Event log rows to show, newest first, for a history, error log and filter.
    pub(super) event_matches: Option<(EventMatchKey, Rc<Vec<LogRow>>)>,
    /// Errors the status line showed this session.
    pub(super) errors: Arc<Vec<error_log::LoggedError>>,
    pub(super) landing: Option<(FeatureContext, Option<usize>, Instant)>,
}

/// Pane layout, pop-out windows, drag/resize gestures, and zoom state.
pub(super) struct PaneState {
    pub(super) detached: Vec<panes::Detached>,
    /// The maps and 3D views on screen.
    pub(super) views: viewports::Viewports,
    pub(super) drag: Option<panes::Drag>,
    pub(super) resize: Option<panes::Resize>,
    pub(super) group: Option<panes::arrange::GroupDrag>,
    /// The layout of the open page is being edited.
    pub(super) arranging: bool,
    pub(super) edit: panes::edit::Editing,
    /// How each page was rearranged, besides its layout.
    pub(super) pages: veyveytool_core::arrangement::Arrangements,
    /// How the controls of each page look.
    pub(super) looks: veyveytool_core::looks::Looks,
    /// The pane shown alone in its workspace (Ctrl+Space).
    pub(super) zoomed: Option<(panes::Scope, veyveytool_core::custom::Slot)>,
    /// When the last zoom toggle happened (timing log, `VEYVEYTOOL_3D_TIMING`).
    pub(super) zoom_timer: Rc<Cell<Option<Instant>>>,
    /// The pane last clicked, across pages and workspaces.
    pub(super) in_use: Option<(panes::Scope, veyveytool_core::custom::Slot)>,
    /// The pane under the pointer, updated without re-rendering.
    pub(super) hovered_pane: Rc<Cell<Option<(panes::Scope, veyveytool_core::custom::Slot)>>>,
    /// The last pane layout of every feature, as stored.
    pub(super) layouts: veyveytool_core::workspace::SavedLayouts,
}

impl Default for PaneState {
    fn default() -> Self {
        Self {
            detached: Vec::new(),
            views: Default::default(),
            drag: None,
            resize: None,
            group: None,
            arranging: false,
            edit: Default::default(),
            pages: Default::default(),
            looks: Default::default(),
            zoomed: None,
            zoom_timer: Rc::new(Cell::new(None)),
            in_use: None,
            hovered_pane: Rc::new(Cell::new(None)),
            layouts: Default::default(),
        }
    }
}

/// User-defined custom workspaces, their canvas cameras/interactions, and notes.
#[derive(Default)]
pub(super) struct CustomWorkspaceState {
    pub(super) store: veyveytool_core::custom::Workspaces,
    pub(super) open: Option<u64>,
    pub(super) confirm_delete: Option<u64>,
    pub(super) image_edit: Option<(u64, String)>,
    pub(super) notes: HashMap<u64, NotesEntry>,
    /// Where each canvas workspace's view is (not saved).
    pub(super) cameras: HashMap<u64, canvas::Camera>,
    pub(super) drag: Option<canvas::CanvasDrag>,
    pub(super) jump: Option<canvas::CanvasJump>,
    pub(super) selection: Option<canvas::CanvasSelection>,
    /// Panes just added, which don't have the height of their contents yet.
    pub(super) fresh: Vec<(u64, veyveytool_core::custom::Slot)>,
    pub(super) pan: Option<canvas::CanvasPan>,
}

/// Background SQLite savers, startup load flags, and quit/restart coordination.
#[derive(Default)]
pub(super) struct PersistenceState {
    pub(super) savers: HashMap<saver::SaveTarget, saver::Saver>,
    /// Stores that failed to load: saving them would drop what's stored.
    pub(super) load_failed: HashSet<saver::SaveTarget>,
    /// The run that was open, when the runs couldn't be read.
    pub(super) unread_run: Option<String>,
    /// How fights are shown without what's set in Lua.
    #[cfg(feature = "inspector")]
    pub(super) fights: inspector::Shown,
    /// Workspaces, layouts and map notes arrived from storage.
    pub(super) stores_loaded: bool,
    /// How every notes editor shows Markdown (Obsidian-style).
    pub(super) note_mode: saver::NoteMode,
    /// The window asked to close and waits for pending saves before quitting.
    pub(super) quitting: bool,
    /// Set by Restart: started right before this instance quits.
    pub(super) restart_into: Option<PathBuf>,
    /// A close request already warned about changes that failed to save.
    pub(super) discard_on_close: bool,
}

/// Global keyboard/controller hotkeys, DS1 shortcut editing, and key capture.
pub(super) struct HotkeyState {
    pub(super) config: veyveytool_core::desktop_hotkeys::Hotkeys,
    pub(super) desktop_kind: veyveytool_core::desktop_hotkeys::Desktop,
    pub(super) seen: Option<u64>,
    pub(super) ds1_edit: Option<(usize, String, bool)>,
    pub(super) capture: Option<capture::Capture>,
    pub(super) capture_fields: HashMap<capture::Capture, FocusHandle>,
    pub(super) capture_error: Option<(capture::Capture, String)>,
    /// Who else uses a combination, by the combination.
    pub(super) taken: HashMap<String, String>,
    pub(super) taken_search: Option<Task<()>>,
    /// Reads controllers for controller hotkeys while the window is open.
    pub(super) pad_listener: Option<veyveytool_controller::Listener>,
    /// Bumped on every listener restart so stale signals are dropped.
    pub(super) pad_generation: u64,
    /// Recording a controller gesture into a hotkey row.
    pub(super) pad_recorder: Option<veyveytool_controller::Recorder>,
    /// Windows: global hotkeys are on (Apply) or paused (Remove).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) active: bool,
    /// An Apply/Remove of global hotkeys is running in the background.
    pub(super) applying: bool,
    /// Apply once more when that's done, or remove them.
    pub(super) apply_again: Option<bool>,
    /// Listens to the keys that no desktop has for us.
    #[cfg(any(windows, target_os = "linux"))]
    pub(super) listener: Option<veyveytool_core::desktop_hotkeys::Listener>,
    /// Bumped on every listener restart so stale queued presses are dropped.
    pub(super) generation: u64,
    /// Shift or Ctrl is held and nothing else was pressed, while recording.
    pub(super) held_alone: Option<&'static str>,
    /// Bumped on every raw-key recording start so stale captured combos are dropped.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) record_generation: u64,
}

impl Default for HotkeyState {
    fn default() -> Self {
        Self {
            config: Default::default(),
            desktop_kind: veyveytool_core::desktop_hotkeys::Desktop::detect(),
            seen: None,
            ds1_edit: None,
            capture: None,
            capture_fields: HashMap::new(),
            capture_error: None,
            taken: HashMap::new(),
            taken_search: None,
            pad_listener: None,
            pad_generation: 0,
            pad_recorder: None,
            active: true,
            applying: false,
            apply_again: None,
            #[cfg(any(windows, target_os = "linux"))]
            listener: None,
            generation: 0,
            held_alone: None,
            record_generation: 0,
        }
    }
}

/// Layout presets, item loadouts and grace or bonfire presets.
#[derive(Default)]
pub(super) struct PresetState {
    pub(super) store: veyveytool_core::presets::Presets,
    pub(super) name: Option<String>,
    /// The loadout or grace preset shown in each preset pane.
    pub(super) chosen: HashMap<veyveytool_core::library::presets::Shelf, String>,
    /// The names there were before an import: the first new one is shown.
    pub(super) importing: Option<(veyveytool_core::library::presets::Shelf, Vec<String>)>,
    /// A new preset's name while it is typed.
    pub(super) draft: Option<(veyveytool_core::library::presets::Shelf, String)>,
    /// The preset waiting for a second click to delete it.
    pub(super) deleting: Option<(veyveytool_core::library::presets::Shelf, String)>,
}

/// Enemy act names stored across games and inline act-rename state.
#[derive(Default)]
pub(super) struct ActState {
    pub(super) book: veyveytool_core::acts::ActBook,
    /// Counts up when a name in the scripts or of an act changes.
    pub(super) changes: u32,
    pub(super) edit: Option<(Game, String, u32, String)>,
    /// Act names arrived from storage (edits wait for them).
    pub(super) loaded: bool,
    /// Storage could not be opened, so act names never arrive.
    pub(super) failed: bool,
}

/// Settings tab navigation state.
#[derive(Default)]
pub(super) struct SettingsState {
    /// The section to scroll to.
    pub(super) target: Option<SharedString>,
    pub(super) page: views::SettingsPage,
    /// What's looked for on every page.
    pub(super) query: String,
}

impl SettingsState {
    pub(super) fn is_searched(&self) -> bool {
        !self.query.trim().is_empty()
    }
}

/// Active game practice request tracking, confirmations, skin picker, and scope edits.
#[derive(Default)]
pub(super) struct PracticeState {
    pub(super) pending: Option<u64>,
    /// The pending request is over in a moment. Buttons that would go off
    /// and on again for it would only flicker.
    pub(super) is_quick: bool,
    /// What was pressed during a quick request.
    pub(super) queued: std::collections::VecDeque<Request>,
    /// Attach to the game that the pending scan finds.
    pub(super) attach_found: bool,
    pub(super) pending_control: Option<(FeatureContext, usize)>,
    /// What a slider or a button set a number to.
    pub(super) wanted: Option<panes::numbers::Wanted>,
    pub(super) confirm_progression: Option<(FeatureContext, Library)>,
    pub(super) skin_picker: panes::skin::SkinPicker,
    pub(super) scope_edit: Option<scope::ScopeEdit>,
}
