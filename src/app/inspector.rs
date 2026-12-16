//! "Bosses & AI": pick a boss or enemy of an installed game and read its AI
//! as a flowchart or pseudo-Lua, its attacks as event timelines, and keep
//! strategy notes on the boss, its acts and attacks. Acts link to the act
//! names and the act-repeat practice of the Target view.
mod actions;
mod ai;
mod attacks;
mod catalog;
mod notes;

mod fight;
mod installations;
pub(super) use installations::FolderAction;
mod graph;
mod labels;
mod lua;
#[cfg(feature = "viewer3d")]
mod model3d;
#[cfg(feature = "viewer3d")]
mod thumbnails;
mod tiles;
mod tree;
use super::widgets::card_title;
use super::*;
use gpui::component::ElementExt as _;
use gpui::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
#[cfg(feature = "viewer3d")]
use model3d::{View3d, View3dAction};
use std::collections::BTreeMap;
use std::sync::Arc;
use veyveytool_core::workspace::InspectorPane;
use veyveytool_inspector::luadec::{Exit, FunctionView};
use veyveytool_inspector::{Catalog, Category, EnemyData, Flavor, Title};
use veyveytool_notes::{Media, NoteBook, ReferenceKind, Target as NoteTarget};

/// Flowchart node width and the gaps between nodes.
const NODE_W: f32 = 320.;
const GAP_X: f32 = 56.;
const GAP_Y: f32 = 46.;
const LINE_H: f32 = 17.;
const MAX_LINES: usize = 12;
const ATTACK: u32 = 0xf0a04b;
const YES: u32 = 0x56d364;
const NO: u32 = 0xf85149;
const DECISION: u32 = 0xe0c35c;

pub(super) fn title_of(game: Game) -> Option<Title> {
    match game {
        Game::DarkSouls1 => Some(Title::DarkSoulsRemastered),
        Game::DarkSouls2 => Some(Title::DarkSouls2Scholar),
        Game::DarkSouls3 => Some(Title::DarkSouls3),
        Game::EldenRing => Some(Title::EldenRing),
        _ => None,
    }
}

pub(super) enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

pub(super) struct InspectorState {
    installations: installations::State,
    generation: u64,
    catalogs: HashMap<Title, Load<Arc<Catalog>>>,
    selected: HashMap<Title, u32>,
    pinned: HashMap<Title, std::collections::BTreeSet<String>>,
    pinned_loaded: std::collections::HashSet<Title>,
    data: HashMap<(Title, u32), Load<Arc<EnemyData>>>,
    script: usize,
    function: Option<usize>,
    ai_mode: AiMode,
    animation: Option<u64>,
    attacks_only: bool,
    bosses_only: bool,
    /// When playback started and the playhead time at that moment.
    playing: Option<(std::time::Instant, f32)>,
    playhead: f32,
    pub(super) notes: NoteBook,
    /// Loading the notes from storage has started.
    notes_loaded: bool,
    /// The notes arrived from storage (note edits wait for them).
    notes_ready: bool,
    /// The notes could not be loaded: don't save over what's stored.
    pub(super) notes_failed: bool,
    note: Option<u64>,
    body: HashMap<u64, NotesEntry>,
    inputs: HashMap<String, InputEntry>,
    image_draft: String,
    video_draft: String,
    time_draft: String,
    /// Enemy requested on the command line, applied once the catalog loads.
    pub(super) pending: Option<String>,
    /// Where the player stands for the fight overview and the 3D view (m).
    stand: f32,
    boss_hp: f32,
    memory: BTreeMap<i64, f64>,
    flags: BTreeMap<String, bool>,
    /// Animations still to play after the current one.
    sequence: std::collections::VecDeque<u64>,
    /// Animations of the current chain already played (their root motion
    /// carries over in the 3D view).
    chain: Vec<u64>,
    fights: HashMap<String, Arc<veyveytool_inspector::Fight>>,
    fight_cache: Option<(String, Arc<fight::FightResults>)>,
    tree_cache: Option<(String, Option<Arc<veyveytool_inspector::fight::Tree>>)>,
    /// The act selected in the fight tree.
    tree_focus: Option<u32>,
    tree_request: u64,
    graph_views: HashMap<String, graph::View>,
    graph_keys: bool,
    flow_geometry: HashMap<graph::Key, Arc<graph::FlowGeometry>>,
    tree_geometry: HashMap<String, Arc<tree::Geometry>>,
    lua: HashMap<String, lua::Document>,
    labels: labels::State,
    /// Degrees clockwise from the enemy's front (180 = behind).
    angle: f32,
    #[cfg(feature = "viewer3d")]
    view3d: View3d,
    #[cfg(feature = "viewer3d")]
    thumbnails: thumbnails::Thumbnails,
    #[cfg(feature = "viewer3d")]
    viewer_saving: bool,
    #[cfg(feature = "viewer3d")]
    viewer_pending: Option<veyveytool_inspector::model::TextureQuality>,
}

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            installations: Default::default(),
            generation: 0,
            catalogs: HashMap::new(),
            selected: HashMap::new(),
            pinned: HashMap::new(),
            pinned_loaded: std::collections::HashSet::new(),
            data: HashMap::new(),
            script: 0,
            function: None,
            ai_mode: AiMode::Fight,
            animation: None,
            attacks_only: true,
            bosses_only: true,
            playing: None,
            playhead: 0.,
            notes: NoteBook::default(),
            notes_loaded: false,
            notes_ready: false,
            notes_failed: false,
            note: None,
            body: HashMap::new(),
            inputs: HashMap::new(),
            image_draft: String::new(),
            video_draft: String::new(),
            time_draft: String::new(),
            pending: None,
            stand: 3.0,
            boss_hp: 1.0,
            memory: BTreeMap::new(),
            flags: BTreeMap::new(),
            sequence: Default::default(),
            chain: Vec::new(),
            fights: HashMap::new(),
            fight_cache: None,
            tree_cache: None,
            tree_focus: None,
            tree_request: 0,
            graph_views: HashMap::new(),
            graph_keys: false,
            flow_geometry: HashMap::new(),
            tree_geometry: HashMap::new(),
            lua: HashMap::new(),
            labels: labels::State::default(),
            angle: 0.0,
            #[cfg(feature = "viewer3d")]
            view3d: View3d::default(),
            #[cfg(feature = "viewer3d")]
            thumbnails: thumbnails::Thumbnails::default(),
            #[cfg(feature = "viewer3d")]
            viewer_saving: false,
            #[cfg(feature = "viewer3d")]
            viewer_pending: None,
        }
    }
}

impl InspectorState {
    #[cfg(feature = "viewer3d")]
    pub(super) fn cancel_3d_drag(&mut self) {
        self.view3d.cancel_drag();
    }

    /// Installation, encounter and actual script, never just the shared model.
    fn source_key(&self, title: Title, data: &EnemyData, script: usize) -> String {
        let source = &data.scripts[script];
        format!(
            "{:?}/{}/{}/{}/{:?}/{:?}",
            title, self.generation, data.enemy.id, source.battle_id, source.binder, source.file
        )
    }

    /// Whether a note field has keyboard focus (plain-key shortcuts must not fire).
    pub(super) fn typing(&self, window: &Window, cx: &App) -> bool {
        self.labels
            .edit
            .as_ref()
            .is_some_and(|(_, input)| input.read(cx).focus_handle(cx).is_focused(window))
            || self.installations.typing(window, cx)
            || self
                .inputs
                .values()
                .any(|e| e.state.read(cx).focus_handle(cx).is_focused(window))
            || self
                .body
                .values()
                .any(|e| e.state.read(cx).focus_handle(cx).is_focused(window))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum AiMode {
    Fight,
    Tree,
    Flow,
    Raw,
    Source,
    Lua,
}

#[derive(Clone, Debug)]
pub(super) enum InspectorAction {
    Select(Title, u32),
    TogglePin(Title, String),
    BossesOnly(bool),
    Script(usize),
    Function(usize),
    AiMode(AiMode),
    Label(labels::Edit),
    CopyLua(String, bool),
    SaveLua(String, u32, bool),
    FitGraph(String),
    ExpandNode(graph::Key, usize),
    /// Play these animations one after another (an act's attack chain).
    PlaySequence(Vec<u64>),
    PlayAct(u32),
    #[cfg(feature = "viewer3d")]
    CopyGif(Vec<u64>),
    /// Select an act in the fight tree (its follow-ups light up).
    FocusAct(Option<u32>),
    ChooseGif(u32),
    NameAct(String, u32),
    BossHp(f32),
    Memory(i64, f64),
    Flag(String, bool),
    Animation(u64),
    AttacksOnly(bool),
    Play,
    Pause,
    Seek(f32),
    /// Player distance for the fight overview and the 3D view.
    Stand(f32),
    StandAngle(f32),
    #[cfg(feature = "viewer3d")]
    View3d(View3dAction),
    /// From the Target view: show this battle script, optionally at an act.
    OpenBattle(u32, Option<u32>),
    Reload(Title),
    NewNote(Vec<NoteTarget>),
    OpenNote(u64),
    CloseNote,
    DeleteNote(u64),
    Attach(u64, NoteTarget),
    Detach(u64, usize),
    AddImage(u64),
    PasteImage(u64),
    AddVideo(u64),
    RemoveMedia(u64, usize),
    OpenMedia(u64, usize, Option<u32>),
    InsertReference(u64, String),
    ExportNotes(Title, Option<u32>),
    ImportNotes,
}

#[derive(Clone, Copy)]
enum Draft {
    Title(u64),
    Image,
    Video,
    Time,
}

impl Desktop {
    pub(super) fn inspector_pane(
        &mut self,
        context: FeatureContext,
        pane: InspectorPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(title) = self.inspector_title(context) else {
            return column()
                .p_4()
                .child(muted("This game has no inspector support."))
                .into_any_element();
        };
        self.ensure_notes(cx);
        self.ensure_catalog(title, cx);
        self.ensure_labels(cx);
        self.ensure_pinned(title, cx);
        if !matches!(pane, InspectorPane::Ai | InspectorPane::Enemies)
            && !self.inspector.selected.contains_key(&title)
        {
            return div().into_any_element();
        }
        match pane {
            InspectorPane::Enemies => self.enemies_view(context, title, cx),
            InspectorPane::Ai => self.ai_view(context, title, window, cx),
            InspectorPane::Animations => self.timeline_view(title, window, cx),
            InspectorPane::Notes => self.strategy_notes_view(title, window, cx),
            #[cfg(feature = "viewer3d")]
            InspectorPane::Model => self.model_view(title, window, cx),
            #[cfg(not(feature = "viewer3d"))]
            InspectorPane::Model => column()
                .p_4()
                .child(muted("Built without the viewer3d feature."))
                .into_any_element(),
        }
    }

    fn chip(
        &self,
        id: impl Into<SharedString>,
        text: impl Into<SharedString>,
        action: InspectorAction,
        selected: bool,
        cx: &Context<Self>,
    ) -> Button {
        self.button(id, text, Action::Inspector(action), true, cx)
            .small()
            .ghost()
            .selected(selected)
    }
}

fn category_color(category: Category) -> u32 {
    match category {
        Category::Hitbox => 0xf85149,
        Category::Projectile => 0xf0883e,
        Category::Invincible => 0x56d364,
        Category::SuperArmor => 0xb083f0,
        Category::Parry => 0x6cb6ff,
        Category::Cancel => 0xe0c35c,
        Category::Movement => 0x8b949e,
        Category::Effect => 0x56d4bc,
        Category::Sound => 0x6e7681,
        Category::Other => 0x9a96a3,
    }
}

/// Unused flavors keep the match exhaustive when new games are added.
#[allow(dead_code)]
fn flavor_label(flavor: Flavor) -> &'static str {
    match flavor {
        Flavor::Ds1 => "DS1",
        Flavor::Ds3 => "DS3",
        Flavor::Ds2 => "DS2",
        Flavor::Sekiro => "Sekiro/ER",
    }
}

/// A Markdown line as plain text for one-line previews (`## Butt slam` ->
/// `Butt slam`, `- **left**` -> `left`).
fn plain_markdown_line(line: &str) -> String {
    let line = line
        .trim_start()
        .trim_start_matches('#')
        .trim_start_matches(['-', '*', '>', '+'])
        .trim();
    line.replace("**", "").replace("__", "").replace('`', "")
}

#[cfg(test)]
mod identity_tests {
    use super::{EnemyData, InspectorState, Title};

    #[test]
    fn documents_and_geometry_distinguish_encounters_scripts_and_installations() {
        let mut state = InspectorState::default();
        let mut data = EnemyData {
            enemy: veyveytool_inspector::Enemy {
                id: 1,
                chr: 2130,
                npc_param: None,
                think_param: None,
                behavior_variation: None,
                names: vec!["Margit".into()],
                alias: None,
                boss: true,
                battle_ids: vec![213000],
            },
            scripts: vec![veyveytool_inspector::Script {
                battle_id: 213000,
                binder: "ai.luabnd".into(),
                file: "213000_battle.lua".into(),
                functions: vec![],
                acts: vec![],
                error: None,
            }],
            tae: None,
            animations_from: None,
            notes: vec![],
        };
        let first = state.source_key(Title::EldenRing, &data, 0);
        data.enemy.id = 2;
        assert_ne!(first, state.source_key(Title::EldenRing, &data, 0));
        data.enemy.id = 1;
        data.scripts[0].file = "213001_battle.lua".into();
        assert_ne!(first, state.source_key(Title::EldenRing, &data, 0));
        data.scripts[0].file = "213000_battle.lua".into();
        state.generation += 1;
        assert_ne!(first, state.source_key(Title::EldenRing, &data, 0));
    }
}
