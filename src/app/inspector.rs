//! "Bosses & AI": pick a boss or enemy of an installed game and read its AI
//! as a flowchart or pseudo-Lua, its attacks as event timelines, and keep
//! strategy notes on the boss, its acts and attacks. Acts link to the act
//! names and the act-repeat practice of the Target view.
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
    fn inspector_title(&self, context: FeatureContext) -> Option<Title> {
        let title = title_of(context.game)?;
        self.inspector
            .installations
            .config
            .active
            .get(title.short())
            .copied()
            .or(Some(title))
    }

    /// Follow notes storage saved under a new id (another process had taken
    /// theirs).
    pub(super) fn renumber_notes(&mut self, moved: &[(u64, u64)]) {
        if moved.is_empty() {
            return;
        }
        // Map from the ids the save started with, in one pass. Storage picks
        // new ids no note in that snapshot used; a note created since then
        // with the same id would be astronomically unlikely (random ids).
        let map: HashMap<u64, u64> = moved.iter().copied().collect();
        for note in &mut self.inspector.notes.notes {
            if let Some(&new) = map.get(&note.id) {
                note.id = new;
            }
        }
        if let Some(new) = self.inspector.note.and_then(|id| map.get(&id).copied()) {
            self.inspector.note = Some(new);
        }
        for &old in map.keys() {
            // Its editor sends edits to the old id; the next render builds a
            // new one from the (already edited) note.
            self.inspector.body.remove(&old);
            self.inspector.inputs.remove(&format!("title-{old}"));
        }
    }

    fn notes_not_ready(&mut self) {
        let message = if self.inspector.notes_failed {
            "Strategy notes could not be loaded; restart to try again"
        } else {
            "Strategy notes are still loading"
        };
        self.set_status(message.into(), true);
    }

    /// Start loading the notes in the background; true once they're here.
    fn ensure_notes(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.inspector.notes_loaded {
            self.inspector.notes_loaded = true;
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { crate::tools::load_notes() })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    match result {
                        Ok(book) => {
                            this.inspector.notes = book;
                            this.inspector.notes_ready = true;
                        }
                        Err(error) => {
                            this.inspector.notes_failed = true;
                            this.set_status(format!("Load strategy notes: {error:#}"), true);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        self.inspector.notes_ready
    }

    pub(super) fn ensure_catalog(&mut self, title: Title, cx: &mut Context<Self>) {
        if self.inspector.catalogs.contains_key(&title) {
            return;
        }
        self.ensure_installations(cx);
        if !self.inspector.installations.ready {
            return;
        }
        let Some(install) = self.chosen_installation(title) else {
            let diagnostics = self.inspector.installations.found.diagnostics.join("\n");
            self.inspector.catalogs.insert(
                title,
                Load::Failed(format!(
                    "Choose the {} folder in Settings → Game folders.{}{}",
                    title.label(),
                    if diagnostics.is_empty() { "" } else { "\n" },
                    diagnostics
                )),
            );
            return;
        };
        self.inspector.catalogs.insert(title, Load::Loading);
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    veyveytool_inspector::validate(title, &install.root)?;
                    Catalog::open_as(title, &install.root)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation != generation {
                    return;
                }
                match result {
                    Ok(catalog) => {
                        let catalog = Arc::new(catalog);
                        if let Some(pending) = this.inspector.pending.take() {
                            // `c5320@3003`: the enemy, then an animation to play.
                            let (query, animation) = match pending.split_once('@') {
                                Some((q, a)) => (q.to_owned(), a.parse::<u64>().ok()),
                                None => (pending, None),
                            };
                            match catalog.find(&query) {
                                Some(enemy) => {
                                    let chr = enemy.id;
                                    this.inspector.catalogs.insert(title, Load::Ready(catalog));
                                    this.select_enemy(title, chr, cx);
                                    if let Some(id) = animation {
                                        this.inspector.animation = Some(id);
                                        this.inspector.playhead = 0.;
                                        this.inspector.playing =
                                            Some((std::time::Instant::now(), 0.));
                                    }
                                    cx.notify();
                                    return;
                                }
                                None => this.status = format!("No enemy matches {query:?}"),
                            }
                        }
                        this.inspector.catalogs.insert(title, Load::Ready(catalog));
                    }
                    Err(error) => {
                        this.inspector
                            .catalogs
                            .insert(title, Load::Failed(format!("{error:#}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn encounter_for_battle(&self, title: Title, battle: u32) -> Option<u32> {
        if let Some(data) = self.current(title)
            && data.enemy.battle_ids.contains(&battle)
        {
            return Some(data.enemy.id);
        }
        let Some(Load::Ready(catalog)) = self.inspector.catalogs.get(&title) else {
            return None;
        };
        catalog
            .enemies
            .iter()
            .find(|enemy| enemy.battle_ids.contains(&battle))
            .map(|enemy| enemy.id)
    }

    fn select_model(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        let id = match self.inspector.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => catalog.enemy(chr).map(|enemy| enemy.id),
            _ => None,
        };
        if let Some(id) = id {
            self.select_enemy(title, id, cx);
        }
    }

    fn select_enemy(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        #[cfg(feature = "viewer3d")]
        {
            self.inspector.view3d.clear_export();
        }
        self.inspector.selected.insert(title, chr);
        self.inspector.sequence.clear();
        self.inspector.chain.clear();
        self.inspector.flow_geometry.clear();
        self.inspector.graph_views.clear();
        self.inspector.tree_geometry.clear();
        self.inspector.tree_cache = None;
        self.inspector.fight_cache = None;
        self.inspector.fights.clear();
        self.inspector.script = 0;
        self.inspector.function = None;
        self.inspector.tree_focus = None;
        self.inspector.animation = None;
        self.inspector.playing = None;
        self.inspector.playhead = 0.;
        self.inspector.note = None;
        self.ensure_enemy(title, chr, cx);
    }

    pub(super) fn ensure_enemy(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        if self.inspector.data.contains_key(&(title, chr)) {
            return;
        }
        let Some(Load::Ready(catalog)) = self.inspector.catalogs.get(&title) else {
            self.ensure_catalog(title, cx);
            return;
        };
        let catalog = catalog.clone();
        self.inspector.data.insert((title, chr), Load::Loading);
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { catalog.load_encounter(chr) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation != generation {
                    return;
                }
                this.inspector.data.insert(
                    (title, chr),
                    match result {
                        Ok(data) => Load::Ready(Arc::new(data)),
                        Err(error) => Load::Failed(format!("{error:#}")),
                    },
                );
                cx.notify();
            });
        })
        .detach();
    }

    /// "3000/3001" for an act of a battle script, loading it in the
    /// background the first time (used by the Target view's act list).
    pub(super) fn inspector_attacks(
        &mut self,
        battle_id: u32,
        act: u32,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let title = Title::DarkSoulsRemastered;
        self.ensure_catalog(title, cx);
        let chr = self.encounter_for_battle(title, battle_id)?;
        self.ensure_enemy(title, chr, cx);
        let Some(Load::Ready(data)) = self.inspector.data.get(&(title, chr)) else {
            return None;
        };
        let script = data.scripts.iter().find(|s| s.battle_id == battle_id)?;
        let act = script.acts.iter().find(|a| a.number == act)?;
        let mut ids: Vec<String> = Vec::new();
        for attack in act.attacks.iter().filter(|a| a.animation >= 1000) {
            let id = attack.animation.to_string();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Some(ids.join("/"))
    }

    /// Advance the shared playhead (timeline and 3D view), looping.
    fn tick_playback(&mut self, length: f32, window: &mut Window) {
        if let Some((started, from)) = self.inspector.playing {
            let t = from + started.elapsed().as_secs_f32();
            if t > length
                && let Some(next) = self.inspector.sequence.pop_front()
            {
                if let Some(done) = self.inspector.animation {
                    self.inspector.chain.push(done);
                }
                self.inspector.animation = Some(next);
                self.inspector.playhead = 0.;
                self.inspector.playing = Some((std::time::Instant::now(), 0.));
                window.request_animation_frame();
                return;
            }
            self.inspector.playhead = if t > length + 0.4 {
                self.inspector.playing = Some((std::time::Instant::now(), 0.));
                0.
            } else {
                t.min(length)
            };
            window.request_animation_frame();
        }
    }

    fn current(&self, title: Title) -> Option<Arc<EnemyData>> {
        let chr = self.inspector.selected.get(&title)?;
        match self.inspector.data.get(&(title, *chr))? {
            Load::Ready(data) => Some(data.clone()),
            _ => None,
        }
    }

    /// Act-name key of the selected enemy, as the Target view uses it.
    fn act_key(&self, game: Game, data: &EnemyData, battle_id: u32) -> String {
        if game == Game::DarkSouls1 {
            battle_id.to_string()
        } else {
            data.enemy.key()
        }
    }

    pub(super) fn inspector_act_keys(&self, game: Game, enemy: &str) -> Vec<String> {
        if game == Game::DarkSouls1 {
            return vec![enemy.into()];
        }
        let Some(title) = title_of(game) else {
            return vec![enemy.into()];
        };
        let aliases = |encounter: &veyveytool_inspector::Enemy| {
            let mut keys = vec![encounter.key()];
            if let Some(legacy) = veyveytool_core::acts::model_key(game, None, encounter.chr) {
                keys.push(legacy);
            }
            keys.extend(encounter.names.iter().cloned());
            keys.push(encounter.model());
            keys
        };
        if let Some(target) = self
            .snapshot
            .target
            .as_ref()
            .filter(|target| target.name.trim() == enemy)
            && let (Some(model), Some(think)) = (target.model, target.think_param)
            && let Some(Load::Ready(catalog)) = self.inspector.catalogs.get(&title)
            && let Some(encounter) = catalog
                .enemies
                .iter()
                .find(|row| row.chr == model && row.think_param == Some(think))
        {
            return aliases(encounter);
        }
        if let Some(data) = self.current(title) {
            let keys = aliases(&data.enemy);
            if keys.iter().any(|key| key == enemy) {
                return keys;
            }
        }
        if let Some(Load::Ready(catalog)) = self.inspector.catalogs.get(&title) {
            let mut matches = catalog
                .enemies
                .iter()
                .map(aliases)
                .filter(|keys| keys.iter().any(|key| key == enemy));
            if let Some(keys) = matches.next()
                && matches.next().is_none()
            {
                return keys;
            }
        }
        vec![enemy.into()]
    }

    fn attack_label(&self, game: Game, data: &EnemyData, animation: u64) -> String {
        for (index, script) in data.scripts.iter().enumerate() {
            let scope = labels::scope(
                title_of(game).unwrap_or(Title::DarkSoulsRemastered),
                data,
                index,
                None,
            );
            if let Some(name) = self
                .inspector
                .labels
                .book
                .name(&scope.key(veyveytool_labels::Kind::Attack, &animation.to_string()))
            {
                return name.into();
            }
            let key = self.act_key(game, data, script.battle_id);
            for act in &script.acts {
                if act
                    .attacks
                    .iter()
                    .any(|a| u64::from(a.animation) == animation)
                    && let Some(name) = self.act_name(game, &key, act.number)
                {
                    return name.to_owned();
                }
            }
        }
        let attack = data
            .scripts
            .iter()
            .flat_map(|script| &script.functions)
            .flat_map(|function| &function.attacks)
            .find(|attack| u64::from(attack.animation) == animation);
        match attack {
            Some(attack) if attack.goal.contains("Combo") => "Combo attack".into(),
            Some(_) => "Attack".into(),
            None if animation == 0 => "Idle".into(),
            None => "Animation".into(),
        }
    }

    fn behavior_line(
        &self,
        title: Title,
        script_index: usize,
        text: &str,
        attack: Option<u32>,
    ) -> String {
        let Some(data) = self.current(title) else {
            return text.into();
        };
        let game = self.context().game;
        if let Some(animation) = attack {
            return self.attack_label(game, &data, u64::from(animation));
        }
        if let Some((number, rest)) = text.strip_prefix("Act ").and_then(|s| s.split_once(' '))
            && let Ok(act) = number.parse::<u32>()
        {
            let key = self.act_key(game, &data, data.scripts[script_index].battle_id);
            if let Some(name) = self.act_name(game, &key, act) {
                return format!("{name} · Act {act:02} {rest}");
            }
        }
        let scope = labels::scope(
            title,
            &data,
            script_index,
            self.inspector
                .function
                .or_else(|| data.scripts[script_index].activate()),
        );
        self.named_text(&scope, text)
    }

    pub(super) fn inspector_action(
        &mut self,
        action: InspectorAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use InspectorAction as A;
        let title = self.inspector_title(self.context());
        match action {
            A::Select(title, chr) => self.select_enemy(title, chr, cx),
            A::TogglePin(title, key) => {
                let entry = self.inspector.pinned.entry(title).or_default();
                let now_pinned = if entry.contains(&key) {
                    entry.remove(&key);
                    false
                } else {
                    entry.insert(key.clone());
                    true
                };
                let game_id = title.short().to_owned();
                cx.spawn(async move |_, cx| {
                    let _ = cx
                        .background_executor()
                        .spawn(async move {
                            if let Ok(storage) = veyveytool_storage::global() {
                                let _ = storage.set_pinned_entity(&game_id, &key, now_pinned);
                            }
                        })
                        .await;
                })
                .detach();
            }
            A::BossesOnly(on) => self.inspector.bosses_only = on,
            A::Script(index) => {
                self.inspector.script = index;
                self.inspector.function = None;
            }
            A::Function(index) => {
                self.inspector.function = Some(index);
                if matches!(self.inspector.ai_mode, AiMode::Fight | AiMode::Tree) {
                    self.inspector.ai_mode = AiMode::Flow;
                }
            }
            A::AiMode(mode) => self.inspector.ai_mode = mode,
            A::Label(edit) => self.label_edit(edit, window, cx),
            A::CopyLua(key, original) => {
                if let Some(document) = self.inspector.lua.get(&key) {
                    cx.write_to_clipboard(ClipboardItem::new_string(if original {
                        document.original.clone()
                    } else {
                        document.text.to_string()
                    }));
                    self.set_status("Copied the reconstructed Lua script".into(), false);
                }
            }
            A::SaveLua(key, battle, original) => {
                if let Some(document) = self.inspector.lua.get(&key) {
                    let text = if original {
                        document.original.clone()
                    } else {
                        document.text.to_string()
                    };
                    self.set_status("Saving Lua…".into(), false);
                    cx.spawn(async move |this, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(async move {
                                let home = std::env::var_os("HOME")
                                    .or_else(|| std::env::var_os("USERPROFILE"))
                                    .ok_or_else(|| {
                                        anyhow::anyhow!("Home directory is unavailable")
                                    })?;
                                crate::tools::save_lua(
                                    &std::path::PathBuf::from(home).join("Downloads"),
                                    battle,
                                    &text,
                                )
                            })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            match result {
                                Ok(path) => this
                                    .set_status(format!("Saved Lua to {}", path.display()), false),
                                Err(error) => this.set_status(format!("Save Lua: {error:#}"), true),
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            A::FitGraph(key) => {
                if let Some(view) = self.inspector.graph_views.get_mut(&key) {
                    view.fit();
                }
            }
            A::ExpandNode(key, node) => {
                if let Some(geometry) = self.inspector.flow_geometry.get_mut(&key) {
                    *geometry = Arc::new(geometry.toggle(node, cx));
                }
            }
            A::PlayAct(act) => {
                if let Some(title) = title
                    && let Some(data) = self.current(title)
                {
                    let script = self
                        .inspector
                        .script
                        .min(data.scripts.len().saturating_sub(1));
                    if !data.scripts.is_empty() {
                        let chain = self
                            .fight_for(title, &data, script)
                            .plan(act, &self.situation())
                            .first()
                            .map(|outcome| {
                                outcome
                                    .steps
                                    .iter()
                                    .filter_map(veyveytool_inspector::fight::Step::animation)
                                    .map(u64::from)
                                    .collect()
                            })
                            .unwrap_or_default();
                        self.inspector_action(A::PlaySequence(chain), window, cx);
                    }
                }
            }
            A::PlaySequence(list) => {
                let mut list: std::collections::VecDeque<u64> = list.into();
                if let Some(first) = list.pop_front() {
                    self.inspector.animation = Some(first);
                    self.inspector.playhead = 0.;
                    self.inspector.playing = Some((std::time::Instant::now(), 0.));
                    self.inspector.sequence = list;
                    self.inspector.chain.clear();
                }
            }
            #[cfg(feature = "viewer3d")]
            A::CopyGif(animations) => self.copy_gif(animations, cx),
            A::FocusAct(act) => self.inspector.tree_focus = act,
            A::NameAct(key, act) => {
                self.inspector.tree_focus = Some(act);
                self.action(Action::EditAct(key, act), window, cx);
            }
            A::ChooseGif(act) => {
                self.inspector.ai_mode = AiMode::Tree;
                self.inspector.tree_focus = Some(act);
            }
            A::BossHp(hp) => self.inspector.boss_hp = hp.clamp(0.0, 1.0),
            A::Memory(i, v) => {
                self.inspector.memory.insert(i, v);
            }
            A::Flag(key, on) => {
                self.inspector.flags.insert(key, on);
            }
            A::Animation(id) => {
                self.inspector.sequence.clear();
                self.inspector.chain.clear();
                self.inspector.animation = Some(id);
                self.inspector.playhead = 0.;
                self.inspector.playing = Some((std::time::Instant::now(), 0.));
            }
            A::AttacksOnly(on) => self.inspector.attacks_only = on,
            A::Play => {
                self.inspector.playing = Some((std::time::Instant::now(), self.inspector.playhead));
            }
            A::Pause => self.inspector.playing = None,
            A::Stand(d) => self.inspector.stand = d.clamp(0.0, 30.0),
            A::StandAngle(a) => self.inspector.angle = a.rem_euclid(360.0),
            #[cfg(feature = "viewer3d")]
            A::View3d(action) => self.view3d_action(action, cx),
            A::Seek(t) => {
                self.inspector.playhead = t.max(0.);
                if self.inspector.playing.is_some() {
                    self.inspector.playing =
                        Some((std::time::Instant::now(), self.inspector.playhead));
                }
            }
            A::OpenBattle(battle_id, act) => {
                let context = self.context();
                if let Some(title) = self.inspector_title(context) {
                    self.action(
                        Action::Go(Destination::Feature(Section::Inspector)),
                        window,
                        cx,
                    );
                    let Some(chr) = self.encounter_for_battle(title, battle_id) else {
                        return;
                    };
                    if self.inspector.selected.get(&title) != Some(&chr) {
                        self.select_enemy(title, chr, cx);
                    }
                    if let Some(data) = self.current(title)
                        && let Some(script) =
                            data.scripts.iter().position(|s| s.battle_id == battle_id)
                    {
                        self.inspector.script = script;
                        self.inspector.function = act.and_then(|act| {
                            data.scripts[script]
                                .acts
                                .iter()
                                .find(|a| a.number == act)
                                .map(|a| a.function)
                        });
                    }
                }
            }
            A::Reload(title) => self.invalidate_installation(title, cx),
            A::NewNote(mut targets) => {
                if let Some(data) = title.and_then(|title| self.current(title)) {
                    targets.retain(|target| !matches!(target, NoteTarget::Boss { .. }));
                    targets.push(NoteTarget::Encounter {
                        chr: data.enemy.chr,
                        key: data.enemy.key(),
                    });
                }
                if !self.ensure_notes(cx) {
                    self.notes_not_ready();
                    return;
                }
                let Some(title) = title else { return };
                let name = self
                    .current(title)
                    .map(|d| d.enemy.names.first().cloned().unwrap_or(d.enemy.model()))
                    .unwrap_or_default();
                let heading = match targets
                    .iter()
                    .find(|t| matches!(t, NoteTarget::Attack { .. }))
                {
                    Some(NoteTarget::Attack { animation, .. }) => {
                        format!("{name}: attack {animation}")
                    }
                    _ => format!("{name} strategy"),
                };
                let id = self
                    .inspector
                    .notes
                    .create(title.short(), &heading, targets);
                self.inspector.note = Some(id);
                self.save_now(super::saver::SaveTarget::StrategyNotes, cx);
            }
            A::OpenNote(id) => self.inspector.note = Some(id),
            A::CloseNote => self.inspector.note = None,
            A::DeleteNote(id) => {
                self.inspector.notes.remove(id);
                self.inspector.body.remove(&id);
                if self.inspector.note == Some(id) {
                    self.inspector.note = None;
                }
                self.status = "Deleted the note".into();
                self.save_now(super::saver::SaveTarget::StrategyNotes, cx);
            }
            A::Attach(id, target) => {
                self.inspector.notes.edit(id, |n| {
                    if !n.targets.contains(&target) {
                        n.targets.push(target);
                    }
                });
                self.save_now(super::saver::SaveTarget::StrategyNotes, cx);
            }
            A::Detach(id, index) => {
                self.inspector.notes.edit(id, |n| {
                    if index < n.targets.len() {
                        n.targets.remove(index);
                    }
                });
                self.save_now(super::saver::SaveTarget::StrategyNotes, cx);
            }
            A::AddImage(id) => {
                let path = self.inspector.image_draft.trim().to_owned();
                if path.is_empty() || !std::path::Path::new(&path).exists() {
                    self.status =
                        "Enter the path of an existing image, or copy one and use Paste".into();
                } else {
                    match self.add_image_files(id, &[std::path::PathBuf::from(&path)], cx) {
                        Ok(_) => {
                            self.inspector.image_draft.clear();
                            self.inspector.inputs.remove("image");
                        }
                        Err(error) => self.set_status(format!("{error:#}"), true),
                    }
                }
            }
            A::PasteImage(id) => {
                let item = cx.read_from_clipboard();
                let image = item.as_ref().and_then(|item| {
                    item.entries().iter().find_map(|entry| match entry {
                        ClipboardEntry::Image(image) => Some(image.clone()),
                        _ => None,
                    })
                });
                // Pasted pictures and pasted file paths are both copied into
                // the managed media folder, named by content.
                let saved = match image {
                    Some(image) => crate::tools::notes_path().and_then(|(_, media)| {
                        let ext = match image.format {
                            ImageFormat::Png => "png",
                            ImageFormat::Jpeg => "jpg",
                            ImageFormat::Gif => "gif",
                            ImageFormat::Webp => "webp",
                            ImageFormat::Bmp => "bmp",
                            _ => anyhow::bail!(
                                "That image type isn't supported; paste a PNG or JPEG"
                            ),
                        };
                        veyveytool_notes::store_media(&media, &image.bytes, ext)
                    }),
                    None => match item.and_then(|i| i.text()) {
                        Some(text) if std::path::Path::new(text.trim()).exists() => {
                            crate::tools::notes_path().and_then(|(_, media)| {
                                veyveytool_notes::import_image(
                                    &media,
                                    std::path::Path::new(text.trim()),
                                )
                            })
                        }
                        _ => Err(anyhow::anyhow!("The clipboard holds no image")),
                    },
                };
                match saved {
                    Ok(path) => {
                        self.inspector.notes.edit(id, |n| {
                            n.media.push(Media::Image {
                                path,
                                caption: String::new(),
                            })
                        });
                        self.status = "Added the image".into();
                        self.save_now(super::saver::SaveTarget::StrategyNotes, cx);
                    }
                    Err(error) => self.set_status(format!("{error:#}"), true),
                }
            }
            A::AddVideo(id) => {
                let source = self.inspector.video_draft.trim().to_owned();
                let start =
                    veyveytool_notes::parse_timestamp(&self.inspector.time_draft).unwrap_or(0);
                if source.is_empty() {
                    self.status = "Paste a video URL or file path first".into();
                } else {
                    self.inspector.notes.edit(id, |n| {
                        n.media.push(Media::Video {
                            source,
                            start,
                            caption: String::new(),
                        })
                    });
                    self.inspector.video_draft.clear();
                    self.inspector.time_draft.clear();
                    self.inspector.inputs.remove("video");
                    self.inspector.inputs.remove("time");
                    self.save_now(super::saver::SaveTarget::StrategyNotes, cx);
                }
            }
            A::RemoveMedia(id, index) => {
                self.inspector.notes.edit(id, |n| {
                    if index < n.media.len() {
                        n.media.remove(index);
                    }
                });
                self.save_now(super::saver::SaveTarget::StrategyNotes, cx);
            }
            A::OpenMedia(id, index, at) => {
                let media = self
                    .inspector
                    .notes
                    .get(id)
                    .and_then(|n| n.media.get(index).cloned());
                match media {
                    Some(Media::Video { source, start, .. }) if !source.starts_with("http") => {
                        let seconds = at.unwrap_or(start);
                        let mpv = std::process::Command::new("mpv")
                            .arg(format!("--start={seconds}"))
                            .arg(&source)
                            .spawn();
                        if mpv.is_err() {
                            cx.open_url(&format!("file://{source}"));
                        }
                    }
                    Some(media @ Media::Video { .. }) => {
                        if let Some(url) = media.video_url(at) {
                            cx.open_url(&url);
                        }
                    }
                    Some(Media::Image { path, .. }) => {
                        let real = crate::tools::resolve_media(&path);
                        if real.exists() {
                            cx.open_url(&format!("file://{}", real.display()));
                        } else {
                            self.set_status(format!("Image missing: {}", real.display()), true);
                        }
                    }
                    None => {}
                }
            }
            A::InsertReference(id, text) => {
                self.inspector.notes.edit(id, |n| {
                    if !n.body.is_empty() && !n.body.ends_with([' ', '\n']) {
                        n.body.push(' ');
                    }
                    n.body.push_str(&text);
                });
                if let (Some(entry), Some(note)) =
                    (self.inspector.body.get(&id), self.inspector.notes.get(id))
                {
                    let body = note.body.clone();
                    entry
                        .state
                        .update(cx, |state, cx| state.set_value(body, window, cx));
                }
                self.save_now(super::saver::SaveTarget::StrategyNotes, cx);
            }
            A::ExportNotes(title, chr) => {
                let ids: Vec<u64> = self
                    .inspector
                    .notes
                    .notes
                    .iter()
                    .filter(|n| n.game == title.short() && chr.is_none_or(|c| n.about_boss(c)))
                    .map(|n| n.id)
                    .collect();
                let result = crate::tools::notes_path().and_then(|(dir, media)| {
                    anyhow::ensure!(!ids.is_empty(), "No notes to export");
                    let _ = media;
                    let dirs = crate::tools::media_dirs();
                    let refs: Vec<&std::path::Path> = dirs.iter().map(|d| d.as_path()).collect();
                    let mut bundle = self.inspector.notes.export(&ids, &refs)?;
                    bundle.labels = self.inspector.labels.book.clone();
                    bundle
                        .labels
                        .entries
                        .retain(|entry| entry.key.game == title.short());
                    let dir = dir.join("exports");
                    std::fs::create_dir_all(&dir)?;
                    let name = match chr {
                        Some(c) => format!("notes-{}-c{c:04}.json", title.short()),
                        None => format!("notes-{}.json", title.short()),
                    };
                    let path = dir.join(name);
                    std::fs::write(&path, bundle.to_json()?)?;
                    Ok((path, bundle.notes.len(), bundle.files.len()))
                });
                match result {
                    Ok((path, notes, images)) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            path.display().to_string(),
                        ));
                        self.status = format!(
                            "Exported {notes} notes and {images} images to {} (path copied)",
                            path.display()
                        );
                    }
                    Err(error) => self.set_status(format!("Export notes: {error:#}"), true),
                }
            }
            A::ImportNotes => {
                if !self.ensure_notes(cx) {
                    self.notes_not_ready();
                    return;
                }
                let text = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .unwrap_or_default();
                let text = text.trim().to_owned();
                let json = if text.starts_with('{') {
                    Ok(text.clone())
                } else {
                    std::fs::read_to_string(&text).map_err(|_| {
                        anyhow::anyhow!("Copy a notes bundle file path or its JSON first")
                    })
                };
                self.import_notes_json(json, cx);
            }
        }
        cx.notify();
    }

    /// Merge a notes bundle (JSON text) into the strategy notes.
    fn import_notes_json(&mut self, json: anyhow::Result<String>, cx: &mut Context<Self>) {
        let result = (|| -> anyhow::Result<(usize, veyveytool_labels::Merge)> {
            let bundle = veyveytool_notes::Bundle::from_json(&json?)?;
            let (_, media) = crate::tools::notes_path()?;
            self.inspector
                .notes
                .import_with_labels(bundle, &media, &mut self.inspector.labels.book)
        })();
        match result {
            Ok((changed, labels)) => {
                self.inspector.body.clear();
                self.save_now(super::saver::SaveTarget::StrategyNotes, cx);
                self.save_labels(cx);
                self.inspector.lua.clear();
                self.inspector.flow_geometry.clear();
                self.status = format!(
                    "Imported {changed} notes · {} names · {} conflicts kept local",
                    labels.added,
                    labels.conflicts.len()
                );
            }
            Err(error) => self.set_status(format!("Import notes: {error:#}"), true),
        }
        cx.notify();
    }

    /// Copy image files into the managed media folder and attach them to
    /// note `id`. Returns how many were added.
    fn add_image_files(
        &mut self,
        id: u64,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) -> anyhow::Result<usize> {
        let (_, media) = crate::tools::notes_path()?;
        let names = paths
            .iter()
            .map(|path| veyveytool_notes::import_image(&media, path))
            .collect::<anyhow::Result<Vec<String>>>()?;
        self.inspector.notes.edit(id, |n| {
            for name in &names {
                n.media.push(Media::Image {
                    path: name.clone(),
                    caption: String::new(),
                });
            }
        });
        self.status = match names.len() {
            1 => "Added the image".into(),
            n => format!("Added {n} images"),
        };
        self.save_now(super::saver::SaveTarget::StrategyNotes, cx);
        Ok(names.len())
    }

    /// Files dropped on a note: images are copied in and attached, a `.json`
    /// notes bundle is imported; anything else is refused with the reason.
    fn drop_on_note(&mut self, id: u64, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        let (bundles, files): (Vec<_>, Vec<_>) = paths.iter().cloned().partition(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        });
        for bundle in bundles {
            let json = std::fs::read_to_string(&bundle)
                .map_err(|e| anyhow::anyhow!("read {}: {e}", bundle.display()));
            self.import_notes_json(json, cx);
        }
        if !files.is_empty()
            && let Err(error) = self.add_image_files(id, &files, cx)
        {
            self.set_status(format!("{error:#}"), true);
        }
        cx.notify();
    }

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

    #[cfg(feature = "viewer3d")]
    pub(super) fn ensure_catalog_for(&mut self, title: Title, cx: &mut Context<Self>) {
        self.ensure_catalog(title, cx);
    }

    #[cfg(feature = "viewer3d")]
    pub(super) fn inspector_catalog_arc(&self, title: Title) -> Option<Arc<Catalog>> {
        match self.inspector.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => Some(catalog.clone()),
            _ => None,
        }
    }

    fn ensure_pinned(&mut self, title: Title, cx: &mut Context<Self>) {
        if !self.inspector.pinned_loaded.insert(title) {
            return;
        }
        let game_id = title.short().to_owned();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    veyveytool_storage::global()
                        .and_then(|s| s.pinned_entities(&game_id))
                        .unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.inspector
                    .pinned
                    .entry(title)
                    .or_default()
                    .extend(loaded);
                cx.notify();
            });
        })
        .detach();
    }

    fn enemies_view(
        &mut self,
        context: FeatureContext,
        title: Title,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let catalog = match self.inspector.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => catalog.clone(),
            Some(Load::Failed(error)) => {
                return column()
                    .p_3()
                    .gap_2()
                    .child(self.installation_selector(title, cx))
                    .child(muted(error.clone()))
                    .child(
                        self.button(
                            "inspector-reload",
                            "Retry",
                            Action::Inspector(InspectorAction::Reload(title)),
                            true,
                            cx,
                        )
                        .small(),
                    )
                    .into_any_element();
            }
            _ => {
                return column()
                    .p_3()
                    .child(muted(format!("Reading {}…", title.label())))
                    .into_any_element();
            }
        };
        let filter = self.workspace.ensure(context).filter.to_lowercase();
        let selected = self.inspector.selected.get(&title).copied();
        let bosses_only = self.inspector.bosses_only;
        let pinned_set = self
            .inspector
            .pinned
            .get(&title)
            .cloned()
            .unwrap_or_default();

        let mut pinned_hits = Vec::new();
        let mut boss_hits = Vec::new();
        let mut enemy_hits = Vec::new();
        for hit in catalog.search(&filter) {
            let enemy = hit.enemy;
            let key = enemy.key();
            let is_pinned = pinned_set.contains(&key);
            if bosses_only
                && !is_pinned
                && ((!enemy.boss && filter.is_empty()) || !catalog.has_ai(enemy))
            {
                continue;
            }
            if is_pinned {
                pinned_hits.push((hit, key, true));
            } else if enemy.boss {
                boss_hits.push((hit, key, false));
            } else {
                enemy_hits.push((hit, key, false));
            }
        }
        let shown = pinned_hits.len() + boss_hits.len() + enemy_hits.len();
        let mut list = column();
        type GroupedHit<'a> = (veyveytool_inspector::SearchMatch<'a>, String, bool);
        let groups: [(&str, Vec<GroupedHit<'_>>); 3] = [
            ("Pinned", pinned_hits),
            ("Bosses", boss_hits),
            ("Enemies", enemy_hits),
        ];
        for (group_label, hits) in groups {
            if hits.is_empty() {
                continue;
            }
            list = list.child(
                row()
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .bg(rgb(SURFACE))
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(
                        muted(group_label)
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(div().flex_1())
                    .child(muted(format!("{}", hits.len())).text_size(px(10.))),
            );
            for (hit, entity_key, is_pinned) in hits {
                let enemy = hit.enemy;
                let chr = enemy.id;
                let is_selected = selected == Some(chr);
                let notes = self
                    .inspector
                    .notes
                    .for_encounter(title.short(), enemy.chr, &entity_key)
                    .len();
                let name = hit.name;
                let duplicate_name = catalog
                    .enemies
                    .iter()
                    .filter(|other| other.names.contains(&name))
                    .count()
                    > 1;
                let hint = if duplicate_name {
                    enemy
                        .npc_param
                        .map(|npc| format!("NPC {npc}"))
                        .unwrap_or_else(|| enemy.model())
                } else {
                    String::new()
                };
                let accent = self.appearance.accent();
                let pin_key = entity_key.clone();
                let pin_btn = div()
                    .id(SharedString::from(format!("pin-enemy-{group_label}-{chr}")))
                    .px_1()
                    .py_0p5()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(BORDER)))
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(if is_pinned {
                            "Unpin"
                        } else {
                            "Pin to top"
                        })
                        .build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.inspector_action(
                            InspectorAction::TogglePin(title, pin_key.clone()),
                            window,
                            cx,
                        );
                    }))
                    .child(
                        icon("pin")
                            .size(px(12.))
                            .text_color(if is_pinned { rgb(accent) } else { rgb(0x6e6a78) }),
                    );

                list = list.child(
                    div()
                        .id(SharedString::from(format!("enemy-{group_label}-{chr}")))
                        .flex_shrink_0()
                        .px_3()
                        .py_1p5()
                        .border_b_1()
                        .border_color(rgb(DIVIDER))
                        .when(is_selected, |s| {
                            s.bg(rgb(HOVER))
                                .border_l_2()
                                .border_color(rgb(accent))
                        })
                        .hover(|s| s.bg(rgb(HOVER)))
                        .cursor_pointer()
                        .when(!catalog.has_ai(enemy), |d| {
                            d.opacity(0.55).tooltip(|window, cx| {
                                gpui::component::tooltip::Tooltip::new("No AI script")
                                    .build(window, cx)
                            })
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.inspector_action(InspectorAction::Select(title, chr), window, cx)
                        }))
                        .child(
                            row()
                                .gap_2()
                                .items_center()
                                .child(label(name).flex_1().truncate().text_size(px(13.)))
                                .when(duplicate_name, |r| {
                                    r.child(muted(hint).text_size(px(10.)))
                                })
                                .when(enemy.boss, |r| {
                                    r.child(
                                        muted("boss")
                                            .text_size(px(11.))
                                            .text_color(rgb(0xe5534b)),
                                    )
                                })
                                .when(notes > 0, |r| {
                                    r.child(muted(format!("{notes} ✎")).text_size(px(11.)))
                                })
                                .child(pin_btn),
                        )
                        .child(
                            muted(format!(
                                "{}{}{}",
                                enemy.model(),
                                enemy
                                    .npc_param
                                    .map(|npc| format!(" · NPC {npc}"))
                                    .unwrap_or_default(),
                                if enemy.battle_ids.is_empty() {
                                    String::new()
                                } else {
                                    format!(
                                        " · AI {}",
                                        enemy
                                            .battle_ids
                                            .iter()
                                            .map(u32::to_string)
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    )
                                }
                            ))
                            .text_size(px(10.))
                            .text_color(rgb(0x85818e)),
                        ),
                );
            }
        }
        if shown == 0 {
            list = list.child(
                div()
                    .p_3()
                    .child(self.no_matches(context, Field::Filter, cx)),
            );
        }
        let scroll = self
            .scrolls
            .entry(format!("inspector-enemies-{title:?}"))
            .or_default()
            .clone();
        column()
            .size_full()
            .child(self.installation_selector(title, cx))
            .child(
                row()
                    .flex_shrink_0()
                    .gap_1()
                    .p_2()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(self.chip(
                        "bosses-only",
                        "Bosses",
                        InspectorAction::BossesOnly(true),
                        bosses_only,
                        cx,
                    ))
                    .child(self.chip(
                        "all-enemies",
                        "All",
                        InspectorAction::BossesOnly(false),
                        !bosses_only,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(muted(format!("{shown}")).text_size(px(11.))),
            )
            .child(
                div()
                    .id(SharedString::from(format!(
                        "inspector-enemy-list-{title:?}"
                    )))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .vertical_scrollbar(&scroll)
                    .child(list),
            )
            .into_any_element()
    }

    fn placeholder(&self, title: Title) -> Option<AnyElement> {
        let chr = match self.inspector.selected.get(&title) {
            Some(chr) => *chr,
            None => {
                return Some(
                    column()
                        .p_4()
                        .child(muted("Pick a boss or enemy"))
                        .into_any_element(),
                );
            }
        };
        match self.inspector.data.get(&(title, chr)) {
            Some(Load::Ready(_)) => None,
            Some(Load::Failed(error)) => Some(
                column()
                    .p_4()
                    .child(muted(error.clone()))
                    .into_any_element(),
            ),
            _ => Some(
                column()
                    .p_4()
                    .child(muted("Loading encounter…"))
                    .into_any_element(),
            ),
        }
    }

    fn ai_view(
        &mut self,
        context: FeatureContext,
        title: Title,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(placeholder) = self.placeholder(title) {
            return placeholder;
        }
        let Some(data) = self.current(title) else {
            return div().into_any_element();
        };
        if data.scripts.is_empty() {
            let mut view = column().p_4().gap_2().child(card_title(data.enemy.label()));
            for note in &data.notes {
                view = view.child(muted(note.clone()));
            }
            return view.into_any_element();
        }
        let script_index = self.inspector.script.min(data.scripts.len() - 1);
        let script = &data.scripts[script_index];
        let function_index = self
            .inspector
            .function
            .filter(|f| *f < script.functions.len())
            .or_else(|| script.activate())
            .unwrap_or(0);
        let mut header = row()
            .flex_shrink_0()
            .gap_1()
            .p_2()
            .flex_wrap()
            .border_b_1()
            .border_color(rgb(DIVIDER));
        header = header.child(
            label(
                data.enemy
                    .names
                    .first()
                    .cloned()
                    .unwrap_or_else(|| data.enemy.model()),
            )
            .text_size(px(13.)),
        );
        let script_label = |s: &veyveytool_inspector::Script| {
            if s.file.ends_with(".esd") {
                "State script".to_owned()
            } else {
                format!(
                    "{} script",
                    s.file
                        .trim_end_matches(".lua")
                        .split_once('_')
                        .map(|(_, kind)| kind)
                        .unwrap_or("battle")
                )
            }
        };
        if data.scripts.len() == 1 {
            header = header.child(label(script_label(script)).text_size(px(12.)));
        } else {
            let desktop = cx.entity();
            let choices: Vec<_> = data
                .scripts
                .iter()
                .enumerate()
                .map(|(i, s)| (i, format!("{} · {}", script_label(s), s.file)))
                .collect();
            header = header.child(
                Button::new("script-picker")
                    .small()
                    .ghost()
                    .label(script_label(script))
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, _| {
                        for (i, name) in &choices {
                            let desktop = desktop.clone();
                            let i = *i;
                            menu = menu.item(
                                PopupMenuItem::new(name.clone())
                                    .checked(i == script_index)
                                    .on_click(move |_, window, cx| {
                                        desktop.update(cx, |this, cx| {
                                            this.inspector_action(
                                                InspectorAction::Script(i),
                                                window,
                                                cx,
                                            );
                                        })
                                    }),
                            );
                        }
                        menu
                    }),
            );
        }
        header = header
            .child(muted(script.battle_id.to_string()).text_size(px(10.)))
            .child(div().flex_1())
            .children(
                [
                    (
                        AiMode::Fight,
                        "At this position",
                        "What it does where the player stands",
                    ),
                    (
                        AiMode::Tree,
                        "Behavior tree",
                        "Phase, position and distance, then its attacks",
                    ),
                    (
                        AiMode::Flow,
                        "Function flow",
                        "The selected function in plain English",
                    ),
                    (AiMode::Raw, "Code", "Technical views of the decompiled Lua"),
                ]
                .map(|(mode, text, tip)| {
                    self.chip(
                        format!("ai-mode-{mode:?}"),
                        text,
                        InspectorAction::AiMode(mode),
                        self.inspector.ai_mode == mode
                            || (mode == AiMode::Raw
                                && matches!(self.inspector.ai_mode, AiMode::Source | AiMode::Lua)),
                        cx,
                    )
                    .tooltip(tip)
                }),
            );
        if matches!(
            self.inspector.ai_mode,
            AiMode::Raw | AiMode::Source | AiMode::Lua
        ) {
            header = header.child(
                row().gap_1().children(
                    [
                        (AiMode::Raw, "Lua flowchart"),
                        (AiMode::Source, "Pseudo-Lua"),
                        (AiMode::Lua, "Raw Lua"),
                    ]
                    .map(|(mode, text)| {
                        self.chip(
                            format!("code-mode-{mode:?}"),
                            text,
                            InspectorAction::AiMode(mode),
                            self.inspector.ai_mode == mode,
                            cx,
                        )
                        .xsmall()
                        .tooltip(if mode == AiMode::Lua { "Whole script reconstructed from bytecode. Original comments and local names are unavailable; output may contain pseudo-Lua." } else { "Decompiled function" })
                    }),
                ),
            );
        }
        let desktop = cx.entity();
        header = header.child(
            Button::new("symbol-names-menu")
                .ghost()
                .xsmall()
                .label("Names")
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    menu.item(Self::menu_action(
                        &desktop,
                        "Export names…",
                        Action::Inspector(InspectorAction::Label(labels::Edit::Export)),
                    ))
                    .item(Self::menu_action(
                        &desktop,
                        "Import names…",
                        Action::Inspector(InspectorAction::Label(labels::Edit::Import)),
                    ))
                }),
        );
        let editor = self.label_editor(cx);
        if let Some(error) = &script.error {
            return column()
                .size_full()
                .child(header)
                .child(column().p_4().child(muted(error.clone())))
                .into_any_element();
        }
        // Acts are selected in the adjacent list; these are the other functions.
        let mut functions = row()
            .flex_shrink_0()
            .gap_1()
            .px_2()
            .py_1()
            .flex_wrap()
            .border_b_1()
            .border_color(rgb(DIVIDER));
        for (i, f) in script.functions.iter().enumerate() {
            if f.depth == 0 || script.acts.iter().any(|act| act.function == i) {
                continue;
            }
            let short = f
                .name
                .rsplit(['_', '.'])
                .next()
                .unwrap_or(&f.name)
                .to_owned();
            let scope = labels::scope(title, &data, script_index, Some(i));
            let short = self
                .inspector
                .labels
                .book
                .name(&scope.key(veyveytool_labels::Kind::Function, &f.name))
                .unwrap_or(&short)
                .to_owned();
            let label_text = if f.attacks.is_empty() {
                short
            } else {
                format!("{short} · {}", f.attacks.len())
            };
            functions = functions.child(
                self.chip(
                    format!("fn-{i}"),
                    label_text,
                    InspectorAction::Function(i),
                    i == function_index,
                    cx,
                )
                .tooltip(f.name.clone())
                .context_menu(self.symbol_menu(scope, format!("{}()", f.name), cx)),
            );
        }
        if script.file.ends_with(".esd") {
            let desktop = cx.entity();
            let choices: Vec<_> = script
                .functions
                .iter()
                .enumerate()
                .map(|(i, function)| {
                    (
                        i,
                        format!(
                            "State group {}",
                            self.inspector
                                .labels
                                .book
                                .name(
                                    &labels::scope(title, &data, script_index, Some(i))
                                        .key(veyveytool_labels::Kind::StateGroup, &function.name)
                                )
                                .map(str::to_owned)
                                .unwrap_or_else(|| {
                                    veyveytool_inspector::fight::human::esd_group(
                                        function.name.trim_start_matches("StateGroup_"),
                                    )
                                })
                        ),
                    )
                })
                .collect();
            functions = row()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(rgb(DIVIDER))
                .child(
                    Button::new("state-group-picker")
                        .small()
                        .ghost()
                        .label(choices[function_index].1.clone())
                        .dropdown_caret(true)
                        .dropdown_menu(move |mut menu, _, _| {
                            for (i, name) in &choices {
                                let desktop = desktop.clone();
                                let i = *i;
                                menu = menu.item(
                                    PopupMenuItem::new(name.clone())
                                        .checked(i == function_index)
                                        .on_click(move |_, window, cx| {
                                            desktop.update(cx, |this, cx| {
                                                this.inspector_action(
                                                    InspectorAction::Function(i),
                                                    window,
                                                    cx,
                                                );
                                            })
                                        }),
                                );
                            }
                            menu
                        }),
                );
        }
        let function = &script.functions[function_index];
        // Dark Souls II's ezstate AI has no acts to weigh: every mode but
        // the source shows its state flowchart.
        let esd = script.file.ends_with(".esd");
        let body = match self.inspector.ai_mode {
            AiMode::Source => {
                self.lua_view(title, &data, script_index, Some(function_index), window, cx)
            }
            AiMode::Lua => self.lua_view(title, &data, script_index, None, window, cx),
            _ if esd => column()
                .size_full()
                .child(div().flex_1().min_h_0().child(self.flowchart(
                    function,
                    title,
                    script_index,
                    function_index,
                    window,
                    cx,
                )))
                .into_any_element(),
            AiMode::Raw => {
                self.flowchart(function, title, script_index, function_index, window, cx)
            }
            AiMode::Flow => {
                self.flowchart(function, title, script_index, function_index, window, cx)
            }
            AiMode::Fight => self.fight_view(context, title, &data, script_index, window, cx),
            AiMode::Tree => self.tree_view(context, title, &data, script_index, window, cx),
        };
        let acts = self.acts_view(
            context,
            title,
            &data,
            script_index,
            function_index,
            window,
            cx,
        );
        column()
            .size_full()
            .child(header)
            .children(editor)
            .when(
                matches!(
                    self.inspector.ai_mode,
                    AiMode::Flow | AiMode::Raw | AiMode::Source
                ) || esd,
                |c| c.child(functions),
            )
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_w_0().h_full().child(body))
                    .when(
                        !matches!(self.inspector.ai_mode, AiMode::Lua | AiMode::Tree) && !esd,
                        |r| {
                            r.child(
                                div()
                                    .w(px(300.))
                                    .h_full()
                                    .flex_shrink_0()
                                    .border_l_1()
                                    .border_color(rgb(DIVIDER))
                                    .child(acts),
                            )
                        },
                    ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn flowchart(
        &mut self,
        function: &FunctionView,
        title: Title,
        script_index: usize,
        function_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let data = self.current(title).expect("selected enemy data");
        let scope = labels::scope(title, &data, script_index, Some(function_index));
        let key = graph::Key {
            source: self.inspector.source_key(title, &data, script_index),
            title,
            enemy: self.inspector.selected[&title],
            script: script_index,
            function: function_index,
            mode: self.inspector.ai_mode,
        };
        let geometry = if let Some(geometry) = self.inspector.flow_geometry.get(&key) {
            geometry.clone()
        } else {
            let function = if key.mode == AiMode::Flow && !function.name.starts_with("StateGroup_")
            {
                let data = self.current(title).expect("selected enemy data");
                self.fight_for(title, &data, script_index)
                    .flowchart(function)
            } else {
                function.clone()
            };
            let geometry = Arc::new(graph::FlowGeometry::new(
                function,
                key.mode != AiMode::Flow,
                &self.inspector.labels.book,
                &scope,
                cx,
            ));
            self.inspector
                .flow_geometry
                .insert(key.clone(), geometry.clone());
            geometry
        };
        let view_key = format!("{key:?}/{:?}", window.window_handle().window_id());
        let (scale, offset) = self.graph_camera(&view_key, geometry.size, cx);
        let graph = &geometry.function.graph;
        let rects = &geometry.rects;
        let edges = &geometry.edges;
        let lines_of = |id| geometry.lines(id);
        let [width, height] = geometry.size;
        let paint_geometry = geometry.clone();
        let lines_canvas = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                let o = bounds.origin;
                let at = |x: f32, y: f32| point(o.x + px(x * scale), o.y + px(y * scale));
                for (from, to, label, back) in &paint_geometry.edges {
                    let (fx, fy, fw, fh) = paint_geometry.rects[*from];
                    let (tx, ty, tw, _) = paint_geometry.rects[*to];
                    let color = match *label {
                        "yes" => YES,
                        "no" => NO,
                        _ => 0x6e7681,
                    };
                    let mut line = PathBuilder::stroke(px(1.6 * scale));
                    if *back {
                        line = line.dash_array(&[px(4. * scale), px(3. * scale)]);
                        let right = fx.max(tx) + fw.max(tw) + 18.;
                        line.move_to(at(fx + fw, fy + fh / 2.));
                        line.line_to(at(right, fy + fh / 2.));
                        line.line_to(at(right, ty + 12.));
                        line.line_to(at(tx + tw, ty + 12.));
                    } else {
                        let start = (
                            fx + fw / 2.
                                + if *label == "no" {
                                    40.
                                } else if *label == "yes" {
                                    -40.
                                } else {
                                    0.
                                },
                            fy + fh,
                        );
                        let end = (tx + tw / 2., ty);
                        let mid = start.1 + (GAP_Y / 2.).min((end.1 - start.1) / 2.);
                        line.move_to(at(start.0, start.1));
                        line.line_to(at(start.0, mid));
                        line.line_to(at(end.0, mid));
                        line.line_to(at(end.0, end.1));
                    }
                    if let Ok(path) = line.build() {
                        window.paint_path(path, rgb(color));
                    }
                    // Arrow head.
                    let (ax, ay) = if *back {
                        (tx + tw, ty + 12.)
                    } else {
                        (tx + tw / 2., ty)
                    };
                    let mut head = PathBuilder::fill();
                    if *back {
                        head.move_to(at(ax, ay));
                        head.line_to(at(ax + 7., ay - 4.));
                        head.line_to(at(ax + 7., ay + 4.));
                    } else {
                        head.move_to(at(ax, ay));
                        head.line_to(at(ax - 4., ay - 7.));
                        head.line_to(at(ax + 4., ay - 7.));
                    }
                    head.close();
                    if let Ok(path) = head.build() {
                        window.paint_path(path, rgb(color));
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .w(px(width * scale))
        .h(px(height * scale));
        let mut surface = div()
            .relative()
            .w(px(width * scale))
            .h(px(height * scale))
            .child(lines_canvas);
        for (id, block) in graph.blocks.iter().enumerate() {
            if !geometry.reachable[id] {
                continue;
            }
            let (x, y, w, h) = rects[id];
            if !self.inspector.graph_views[&view_key].visible(rects[id]) {
                continue;
            }
            let border = if matches!(block.exit, Exit::Branch { .. }) {
                DECISION
            } else {
                DIVIDER
            };
            let plain =
                key.mode == AiMode::Flow || geometry.function.name.starts_with("StateGroup_");
            let title_attack = (plain && !matches!(block.exit, Exit::Branch { .. }))
                .then(|| block.stmts.iter().find_map(|s| s.attacks.first()))
                .flatten()
                .map(|a| a.animation);
            let title_text = if let Some(animation) = title_attack {
                self.attack_label(
                    self.context().game,
                    &self.current(title).expect("selected enemy"),
                    u64::from(animation),
                )
            } else if plain {
                self.behavior_line(title, script_index, &geometry.titles[id], None)
            } else {
                geometry.titles[id].clone()
            };
            let title_text = self.named_text(&scope, &title_text);
            let full_title = format!("{}\n{}", title_text, geometry.originals[id]);
            let title_text = if title_text.chars().count() > 84 {
                format!("{}…", title_text.chars().take(81).collect::<String>())
            } else {
                title_text
            };
            let heading = div()
                .id(SharedString::from(format!("flow-heading-{id}")))
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(full_title.clone()).build(window, cx)
                })
                .text_size(px(if plain { 12. * scale } else { 10. * scale }))
                .line_height(px(17. * scale))
                .text_color(rgb(if plain { TEXT } else { MUTED }))
                .h(px(if plain { 34. * scale } else { 16. * scale }))
                .overflow_hidden()
                .child(title_text);
            let heading = if let Some(animation) = title_attack {
                heading
                    .id(SharedString::from(format!("flow-title-{id}")))
                    .text_color(rgb(ATTACK))
                    .cursor_pointer()
                    .child(muted(format!(" · a{animation}")).text_size(px(10. * scale)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.inspector_action(
                            InspectorAction::Animation(u64::from(animation)),
                            window,
                            cx,
                        );
                    }))
                    .into_any_element()
            } else {
                heading.into_any_element()
            };
            #[cfg(feature = "viewer3d")]
            let preview = if plain {
                let data = self.current(title).expect("selected enemy");
                let animation = graph::act_number(&geometry.titles[id])
                    .and_then(|act| {
                        data.scripts[script_index]
                            .acts
                            .iter()
                            .find(|a| a.number == act)
                    })
                    .and_then(|act| data.scripts[script_index].functions.get(act.function))
                    .and_then(|f| f.attacks.first())
                    .map(|a| u64::from(a.animation))
                    .or(title_attack.map(u64::from));
                animation.map(|animation| {
                    self.act_thumbnail(title, &data, Some(animation), false)
                        .absolute()
                        .left(px(8. * scale))
                        .top(px(8. * scale))
                        .w(px(72. * scale))
                        .h(px(72. * scale))
                })
            } else {
                None
            };
            let mut node = column()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .absolute()
                .left(px(x * scale))
                .top(px(y * scale))
                .w(px(w * scale))
                .h(px(h * scale))
                .px(px(8. * scale))
                .py(px(4. * scale))
                .bg(rgb(SURFACE))
                .border(px(scale))
                .border_color(rgb(border))
                .rounded(px(6. * scale))
                .overflow_hidden()
                .child(heading);
            #[cfg(feature = "viewer3d")]
            if let Some(preview) = preview {
                node = node.pl(px(88. * scale)).child(preview);
            }
            for (i, (text, attack)) in lines_of(id).iter().enumerate() {
                let line = div()
                    .h(px(LINE_H * scale))
                    .text_size(px(11.5 * scale))
                    .line_height(px(LINE_H * scale))
                    .when(!plain, |d| d.font_family("monospace"))
                    .truncate()
                    .flex()
                    .items_center()
                    .gap(px(4. * scale))
                    .child(if plain {
                        div()
                            .truncate()
                            .child(self.behavior_line(title, script_index, text, *attack))
                            .into_any_element()
                    } else {
                        div()
                            .truncate()
                            .child(geometry.code[id][i].element())
                            .into_any_element()
                    })
                    .children(attack.filter(|_| plain).map(|id| {
                        muted(format!("a{id}"))
                            .text_size(px(10. * scale))
                            .flex_shrink_0()
                    }));
                let expand = text.starts_with("… ") || text == "Show less";
                if expand {
                    let key = key.clone();
                    node = node.child(
                        line.id(SharedString::from(format!("flow-expand-{id}")))
                            .text_color(rgb(MUTED))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(TEXT)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.inspector_action(
                                    InspectorAction::ExpandNode(key.clone(), id),
                                    window,
                                    cx,
                                );
                            })),
                    );
                    continue;
                }
                node = node.child(match *attack {
                    Some(animation) => line
                        .id(SharedString::from(format!("flow-attack-{id}-{i}")))
                        .text_color(rgb(ATTACK))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.inspector_action(
                                InspectorAction::Animation(u64::from(animation)),
                                window,
                                cx,
                            )
                        }))
                        .into_any_element(),
                    None => line.text_color(rgb(TEXT)).into_any_element(),
                });
            }
            match &block.exit {
                Exit::Branch { .. } if !plain => {
                    node = node.child(
                        div()
                            .mt(px(4. * scale))
                            .text_size(px(11.5 * scale))
                            .font_family("monospace")
                            .text_color(rgb(DECISION))
                            .truncate()
                            .child(geometry.conditions[id].element()),
                    );
                }
                Exit::Return
                    if !geometry.function.name.starts_with("StateGroup_")
                        && block.stmts.iter().all(|s| !s.text.starts_with("return")) =>
                {
                    node = node.child(muted("end").text_size(px(11. * scale)));
                }
                _ => {}
            }
            surface = surface.child(
                node.id(SharedString::from(format!("symbol-node-{id}")))
                    .context_menu(self.symbol_menu(
                        scope.clone(),
                        geometry.originals[id].clone(),
                        cx,
                    )),
            );
        }
        // Yes/no labels next to each decision's outgoing edges.
        for (from, _, label, back) in edges {
            if label.is_empty() || *back {
                continue;
            }
            let (x, y, w, h) = rects[*from];
            let dx = if *label == "no" { 46. } else { -66. };
            surface = surface.child(
                div()
                    .absolute()
                    .left(px((x + w / 2. + dx) * scale))
                    .top(px((y + h + 2.) * scale))
                    .text_size(px(10. * scale))
                    .text_color(rgb(if *label == "yes" { YES } else { NO }))
                    .child(*label),
            );
        }
        self.graph_surface(
            view_key,
            geometry.size,
            offset,
            surface.into_any_element(),
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn acts_view(
        &mut self,
        context: FeatureContext,
        title: Title,
        data: &EnemyData,
        script_index: usize,
        function_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let script = &data.scripts[script_index];
        let key = self.act_key(context.game, data, script.battle_id);
        let mut view = row().p_2().gap_2().flex_wrap();
        for act in &script.acts {
            let number = act.number;
            if let Some(editor) = self.act_editor(context, &key, number, window, cx) {
                view = view.child(editor);
                continue;
            }
            let chain = act
                .attacks
                .first()
                .map(|attack| u64::from(attack.animation))
                .into_iter()
                .collect();
            let fallback = act
                .attacks
                .first()
                .map(|attack| {
                    veyveytool_inspector::fight::Step::from_goal(
                        &attack.goal,
                        Some(f64::from(attack.animation)),
                        &[],
                    )
                    .preview_label()
                })
                .or_else(|| {
                    script.functions[act.function]
                        .graph
                        .blocks
                        .iter()
                        .flat_map(|block| &block.stmts)
                        .filter(|stmt| {
                            stmt.text.contains(":AddSubGoal(") || stmt.text.contains(":AddTopGoal(")
                        })
                        .find_map(|stmt| {
                            veyveytool_inspector::fight::human::statement(
                                &stmt.text,
                                None,
                                &Default::default(),
                            )
                        })
                })
                .unwrap_or_else(|| "Wait".into());
            view = view.child(
                self.act_tile(
                    title,
                    data,
                    tiles::Tile {
                        id: format!("act-list-{number}"),
                        label: format!("Act {number}"),
                        probability: None,
                        preview: act
                            .attacks
                            .iter()
                            .map(|attack| u64::from(attack.animation))
                            .collect(),
                        fallback,
                        ambiguous: true,
                        play: Some(InspectorAction::PlayAct(number)),
                        chain,
                        selected: act.function == function_index,
                        follows: false,
                        select: InspectorAction::Function(act.function),
                        name: Some((key.clone(), number)),
                        scale: 1.,
                    },
                    cx,
                ),
            );
        }
        if script.acts.is_empty() {
            view = view.child(muted("This script defines no ActNN functions."));
        }
        let scroll = self
            .scrolls
            .entry(format!("inspector-acts-{title:?}"))
            .or_default()
            .clone();
        div()
            .id(SharedString::from(format!("inspector-acts-{title:?}")))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .child(view)
            .into_any_element()
    }

    fn timeline_view(
        &mut self,
        title: Title,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(placeholder) = self.placeholder(title) {
            return placeholder;
        }
        let Some(data) = self.current(title) else {
            return div().into_any_element();
        };
        let Some(tae) = data.tae.as_ref() else {
            return column()
                .p_4()
                .children(data.notes.iter().map(|n| muted(n.clone())))
                .into_any_element();
        };
        let attacks = data.attacks();
        let flavor = tae.flavor;
        let bounds = self
            .bounds
            .entry(format!("inspector-timeline-{title:?}"))
            .or_default()
            .clone();
        let narrow = f32::from(bounds.get().size.width) < 580.;
        let this = cx.entity().downgrade();
        let layout = row()
            .size_full()
            .when(narrow, |d| d.flex_col())
            .on_prepaint(move |current, _, cx| {
                bounds.set(current);
                if (f32::from(current.size.width) < 580.) != narrow {
                    cx.defer(move |cx| {
                        let _ = this.update(cx, |_, cx| cx.notify());
                    });
                }
            });
        // Animation list.
        let mut list = column();
        for anim in &tae.animations {
            let used = attacks.get(&(anim.id as u32));
            if self.inspector.attacks_only && used.is_none() && !attacks.is_empty() {
                continue;
            }
            let id = anim.id;
            let selected = self.inspector.animation == Some(id);
            let notes = self
                .inspector
                .notes
                .about(
                    title.short(),
                    &NoteTarget::Attack {
                        chr: data.enemy.chr,
                        animation: id as u32,
                    },
                )
                .filter(|note| note.in_encounter(&data.enemy.key()))
                .count();
            list = list.child(
                div()
                    .id(SharedString::from(format!("anim-{id}")))
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .cursor_pointer()
                    .when(selected, |s| s.bg(rgb(HOVER)))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.inspector_action(InspectorAction::Animation(id), window, cx)
                    }))
                    .child(
                        row()
                            .gap_1()
                            .child(
                                row()
                                    .gap_1()
                                    .items_center()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        label(if used.is_some() {
                                            self.attack_label(self.context().game, &data, id)
                                        } else {
                                            anim.name(flavor)
                                        })
                                        .text_size(px(12.))
                                        .truncate(),
                                    )
                                    .children(used.map(|_| {
                                        muted(format!("· {}", anim.name(flavor)))
                                            .text_size(px(10.))
                                            .flex_shrink_0()
                                    })),
                            )
                            .when(notes > 0, |r| {
                                r.child(muted(format!("{notes} ✎")).text_size(px(11.)))
                            })
                            .child(
                                muted(format!("{:.1}s", anim.active_length(flavor)))
                                    .text_size(px(11.)),
                            ),
                    )
                    .children(used.map(|acts| {
                        muted(format!(
                            "acts {}",
                            acts.iter()
                                .map(|(_, a)| a.to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ))
                        .text_size(px(10.))
                        .text_color(rgb(MUTED))
                    })),
            );
        }
        let list_scroll = self
            .scrolls
            .entry(format!("inspector-anims-{title:?}"))
            .or_default()
            .clone();
        let list = column()
            .when(narrow, |d| d.w_full().h(px(100.)).border_b_1())
            .when(!narrow, |d| d.w(px(190.)).h_full().border_r_1())
            .flex_shrink_0()
            .border_color(rgb(DIVIDER))
            .child(
                row()
                    .flex_shrink_0()
                    .gap_1()
                    .p_1()
                    .child(
                        self.chip(
                            "anims-attacks",
                            "AI attacks",
                            InspectorAction::AttacksOnly(true),
                            self.inspector.attacks_only,
                            cx,
                        )
                        .xsmall(),
                    )
                    .child(
                        self.chip(
                            "anims-all",
                            "All",
                            InspectorAction::AttacksOnly(false),
                            !self.inspector.attacks_only,
                            cx,
                        )
                        .xsmall(),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("inspector-anim-list-{title:?}")))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&list_scroll)
                    .vertical_scrollbar(&list_scroll)
                    .child(list),
            );
        let anim = self
            .inspector
            .animation
            .and_then(|id| tae.animations.iter().find(|a| a.id == id));
        let Some(anim) = anim else {
            return layout
                .child(list)
                .child(column().p_4().child(muted("Pick an animation")))
                .into_any_element();
        };
        let length = anim.active_length(flavor).max(0.1);
        // Without event times (Dark Souls II) the 3D view's clip length
        // drives playback.
        if length > 0.2 {
            self.tick_playback(length, window);
        }
        let playhead = self.inspector.playhead;
        let frame = (playhead * 30.).round() as u32;
        // Category lanes.
        let mut lanes: BTreeMap<Category, Vec<(f32, f32, String, bool)>> = BTreeMap::new();
        for event in &anim.events {
            let (label_text, category) = veyveytool_inspector::describe(event, flavor);
            if matches!(category, Category::Sound | Category::Effect) {
                continue;
            }
            let end = if event.end > 1000. {
                length
            } else {
                event.end.min(length)
            };
            let active = event.start <= playhead && playhead <= end;
            lanes
                .entry(category)
                .or_default()
                .push((event.start, end, label_text, active));
        }
        let mut timeline = column().min_w(px(360.)).gap_1().p_2();
        // At most six intervals remain readable at the lane's minimum width.
        let total_frames = (length * 30.).ceil() as u32;
        let tick_frames = total_frames.div_ceil(6).div_ceil(10).max(1) * 10;
        let mut ruler = div().relative().h(px(16.)).w_full();
        for f in (0..=total_frames).step_by(tick_frames as usize) {
            ruler = ruler.child(
                div()
                    .absolute()
                    .left(relative(f as f32 / 30. / length))
                    .text_size(px(9.))
                    .text_color(rgb(MUTED))
                    .child(format!("{f}")),
            );
        }
        timeline = timeline.child(
            row()
                .child(div().w(px(110.)).flex_shrink_0())
                .child(div().flex_1().min_w(px(220.)).child(ruler)),
        );
        for (category, events) in &lanes {
            let color = category_color(*category);
            let mut lane = div()
                .relative()
                .h(px(22.))
                .w_full()
                .bg(rgb(0x121216))
                .rounded_sm();
            for (start, end, text, active) in events {
                let width = ((end - start) / length).max(0.006);
                lane = lane.child(
                    div()
                        .absolute()
                        .top(px(2.))
                        .h(px(18.))
                        .left(relative(start / length))
                        .w(relative(width))
                        .bg(rgba((color << 8) | if *active { 0xff } else { 0x90 }))
                        .rounded_sm()
                        .overflow_hidden()
                        .px_1()
                        .text_size(px(9.5))
                        .whitespace_nowrap()
                        .text_color(rgb(0x0b0b0e))
                        .child(text.clone()),
                );
            }
            lane = lane.child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .w(px(2.))
                    .left(relative(playhead / length))
                    .bg(rgb(TEXT)),
            );
            timeline = timeline.child(
                row()
                    .gap_2()
                    .child(
                        label(category.label())
                            .w(px(110.))
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_size(px(11.))
                            .text_color(rgb(color)),
                    )
                    .child(div().flex_1().min_w(px(220.)).child(lane)),
            );
        }
        let used = attacks.get(&(anim.id as u32)).cloned().unwrap_or_default();
        let chr = data.enemy.chr;
        let animation = anim.id as u32;
        let playing = self.inspector.playing.is_some();
        let header = row()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .p_2()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(
                card_title(anim.name(flavor))
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .whitespace_nowrap()
                    .flex_shrink_0(),
            )
            .child(
                muted(format!("frame {frame}/{total_frames} · {playhead:.2}s"))
                    .text_size(px(12.))
                    .whitespace_nowrap()
                    .flex_shrink_0(),
            )
            .child(div().flex_1())
            .child(
                row()
                    .flex_wrap()
                    .gap_1()
                    .items_center()
                    .child(
                        self.chip(
                            "anim-play",
                            if playing { "Pause" } else { "Play" },
                            if playing {
                                InspectorAction::Pause
                            } else {
                                InspectorAction::Play
                            },
                            playing,
                            cx,
                        )
                        .flex_shrink_0(),
                    )
                    .child(
                        self.chip(
                            "anim-back",
                            "−1f",
                            InspectorAction::Seek(playhead - 1. / 30.),
                            false,
                            cx,
                        )
                        .xsmall()
                        .flex_shrink_0()
                        .tooltip("Previous frame"),
                    )
                    .child(
                        self.chip(
                            "anim-fwd",
                            "+1f",
                            InspectorAction::Seek(playhead + 1. / 30.),
                            false,
                            cx,
                        )
                        .xsmall()
                        .flex_shrink_0()
                        .tooltip("Next frame"),
                    )
                    .child(
                        self.button(
                            "anim-note",
                            "Note",
                            Action::Inspector(InspectorAction::NewNote(vec![
                                NoteTarget::Boss { chr },
                                NoteTarget::Attack { chr, animation },
                            ])),
                            true,
                            cx,
                        )
                        .xsmall()
                        .flex_shrink_0()
                        .tooltip("Note this attack"),
                    ),
            );
        // Event table: hit windows and i-frames in frames.
        let mut table = column().px_2().pb_2();
        for event in &anim.events {
            let (text, category) = veyveytool_inspector::describe(event, flavor);
            if matches!(
                category,
                Category::Sound | Category::Effect | Category::Other
            ) {
                continue;
            }
            let end = if event.end > 1000. {
                "∞".to_owned()
            } else {
                format!("{}", (event.end * 30.).round())
            };
            table = table.child(
                row()
                    .gap_2()
                    .child(
                        muted(format!("f{}–{end}", (event.start * 30.).round()))
                            .w(px(72.))
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_size(px(11.)),
                    )
                    .child(
                        div()
                            .w(px(8.))
                            .h(px(8.))
                            .rounded_full()
                            .bg(rgb(category_color(category))),
                    )
                    .child(label(text).text_size(px(11.))),
            );
        }
        let used_text = if used.is_empty() {
            "Not queued directly by the AI scripts".to_owned()
        } else {
            format!(
                "Used by {}",
                used.iter()
                    .map(|(b, a)| format!("battle {b} act {a}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let scroll = self
            .scrolls
            .entry(format!("inspector-timeline-{title:?}"))
            .or_default()
            .clone();
        let lane_scroll = self
            .scrolls
            .entry(format!("inspector-lanes-{title:?}"))
            .or_default()
            .clone();
        layout
            .child(list)
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .when(narrow, |d| d.w_full())
                    .when(!narrow, |d| d.h_full())
                    .child(header)
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "inspector-timeline-body-{title:?}"
                            )))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .vertical_scrollbar(&scroll)
                            .child(
                                div()
                                    .id("attack-timeline-lanes")
                                    .w_full()
                                    .overflow_x_scroll()
                                    .track_scroll(&lane_scroll)
                                    .horizontal_scrollbar(&lane_scroll)
                                    .child(timeline),
                            )
                            .child(
                                muted(used_text)
                                    .px_2()
                                    .pb_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(ATTACK)),
                            )
                            .child(table),
                    ),
            )
            .into_any_element()
    }

    fn draft_input(
        &mut self,
        draft: Draft,
        value: String,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Input {
        let key = match draft {
            Draft::Title(id) => format!("title-{id}"),
            Draft::Image => "image".into(),
            Draft::Video => "video".into(),
            Draft::Time => "time".into(),
        };
        if !self.inspector.inputs.contains_key(&key) {
            let state = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                state.set_value(value.clone(), window, cx);
                state
            });
            let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    let value = state.read(cx).value().to_string();
                    match draft {
                        Draft::Title(id) => {
                            this.inspector
                                .notes
                                .edit(id, |n| n.title = value.chars().take(120).collect());
                            this.schedule_save(super::saver::SaveTarget::StrategyNotes, cx);
                        }
                        Draft::Image => this.inspector.image_draft = value,
                        Draft::Video => this.inspector.video_draft = value,
                        Draft::Time => this.inspector.time_draft = value,
                    }
                    cx.notify();
                }
            });
            self.inspector.inputs.insert(
                key.clone(),
                InputEntry {
                    state,
                    placeholder: placeholder.into(),
                    _subscription: subscription,
                },
            );
        }
        Input::new(&self.inspector.inputs[&key].state)
    }

    fn body_editor(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.inspector.body.contains_key(&id) {
            let text = self
                .inspector
                .notes
                .get(id)
                .map(|n| n.body.clone())
                .unwrap_or_default();
            let state = cx.new(|cx| {
                let mut state = gpui::component::input::TextareaState::new(window, cx).placeholder(
                    "Strategy in Markdown… link attacks with [[attack:3000]], acts with [[act:224000:1]], media with [[video:1@1:23]]",
                );
                state.set_value(text, window, cx);
                state
            });
            let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    let value = state.read(cx).value().to_string();
                    this.inspector.notes.edit(id, |n| n.body = value);
                    this.schedule_save(super::saver::SaveTarget::StrategyNotes, cx);
                    this.refresh_reference_tokens(state, cx);
                }
            });
            self.refresh_reference_tokens(&state, cx);
            self.inspector.body.insert(
                id,
                NotesEntry {
                    state,
                    _subscription: subscription,
                },
            );
        }
        let state = self.inspector.body[&id].state.clone();
        let mode = self.note_mode;
        let toggle = self.note_toolbar(
            &format!("strategy-{id}"),
            super::saver::SaveTarget::StrategyNotes,
            None,
            cx,
        );
        let preview = mode.rendered().then(|| {
            let text = state.read(cx).value().to_string();
            let markdown = super::saver::markdown_with_links(&text, |inner| {
                veyveytool_notes::references(&format!("[[{inner}]]"))
                    .first()
                    .map(|r| r.label())
            });
            if text.trim().is_empty() {
                muted("Nothing written yet").into_any_element()
            } else {
                gpui::component::text::TextView::markdown(
                    SharedString::from(format!("note-md-{id}")),
                    markdown,
                )
                .into_any_element()
            }
        });
        let editor = mode.editor().then(|| {
            let desktop = cx.entity().downgrade();
            gpui::component::input::Textarea::new(&state)
                .token(|token, _, _| {
                    gpui::component::input::InputToken::new(token).text_color(rgb(ATTACK))
                })
                .on_token_click(move |event, window, cx| {
                    let token = event.token().id().to_string();
                    if let Some(desktop) = desktop.upgrade() {
                        desktop.update(cx, |this, cx| this.open_reference(id, &token, window, cx));
                    }
                })
                .h(px(150.))
        });
        column()
            .gap_1()
            .child(toggle)
            .children(editor)
            .when(mode == super::saver::NoteMode::Live, |s| {
                s.child(div().h(px(1.)).my_1().bg(rgb(DIVIDER)))
            })
            .children(preview)
            .into_any_element()
    }

    fn refresh_reference_tokens(
        &mut self,
        state: &Entity<gpui::component::input::TextareaState>,
        cx: &mut Context<Self>,
    ) {
        use gpui::base::input::{InlineToken, InputContent};
        let text = state.read(cx).value().to_string();
        let mut content = InputContent::new(text.clone());
        for (i, reference) in veyveytool_notes::references(&text).into_iter().enumerate() {
            let token =
                InlineToken::new(format!("ref:{i}"), text[reference.span.clone()].to_owned())
                    .with_label(reference.label());
            if let Ok(next) = content.clone().with_token(reference.span.clone(), token) {
                content = next;
            }
        }
        state.update(cx, |state, cx| {
            let _ = state.set_tokens(content, cx);
        });
    }

    /// Follow a `[[...]]` link: attacks open their timeline, media open.
    fn open_reference(
        &mut self,
        id: u64,
        token: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(note) = self.inspector.notes.get(id).cloned() else {
            return;
        };
        let Some(index) = token
            .strip_prefix("ref:")
            .and_then(|i| i.parse::<usize>().ok())
        else {
            return;
        };
        let Some(reference) = note.references().into_iter().nth(index) else {
            return;
        };
        let title = self.inspector_title(self.context());
        match reference.kind {
            ReferenceKind::Attack { chr, animation } => {
                if let (Some(title), Some(chr)) = (title, chr)
                    && self.current(title).is_none_or(|data| data.enemy.chr != chr)
                {
                    self.select_model(title, chr, cx);
                }
                self.inspector_action(InspectorAction::Animation(u64::from(animation)), window, cx);
            }
            ReferenceKind::Act { battle_id, act } => self.inspector_action(
                InspectorAction::OpenBattle(battle_id, Some(act)),
                window,
                cx,
            ),
            ReferenceKind::Boss { chr } => {
                if let Some(title) = title {
                    self.select_model(title, chr, cx);
                }
            }
            ReferenceKind::Image { index } | ReferenceKind::Video { index, at: None } => self
                .inspector_action(
                    InspectorAction::OpenMedia(id, index.saturating_sub(1), None),
                    window,
                    cx,
                ),
            ReferenceKind::Video { index, at } => self.inspector_action(
                InspectorAction::OpenMedia(id, index.saturating_sub(1), at),
                window,
                cx,
            ),
        }
        cx.notify();
    }

    fn strategy_notes_view(
        &mut self,
        title: Title,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(placeholder) = self.placeholder(title) {
            return placeholder;
        }
        let Some(data) = self.current(title) else {
            return div().into_any_element();
        };
        let chr = data.enemy.chr;
        let selected_attack = self.inspector.animation.map(|a| NoteTarget::Attack {
            chr,
            animation: a as u32,
        });
        let header = row()
            .flex_shrink_0()
            .gap_1()
            .p_2()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(
                card_title(
                    data.enemy
                        .names
                        .first()
                        .cloned()
                        .unwrap_or(data.enemy.model()),
                )
                .text_size(px(13.))
                .flex_1()
                .truncate(),
            )
            .child(
                self.button(
                    "note-new",
                    "New",
                    Action::Inspector(InspectorAction::NewNote(
                        std::iter::once(NoteTarget::Boss { chr })
                            .chain(selected_attack.clone())
                            .collect(),
                    )),
                    true,
                    cx,
                )
                .xsmall()
                .primary()
                .tooltip("New note on this boss (and the selected attack)"),
            )
            .child(
                self.icon_button(
                    "notes-export",
                    "copy",
                    "Export this boss's notes (path copied)",
                    Action::Inspector(InspectorAction::ExportNotes(title, Some(chr))),
                    true,
                    cx,
                )
                .xsmall(),
            )
            .child(
                self.icon_button(
                    "notes-import",
                    "paste",
                    "Import a notes bundle (copy its path or JSON first)",
                    Action::Inspector(InspectorAction::ImportNotes),
                    true,
                    cx,
                )
                .xsmall(),
            );
        let body = match self
            .inspector
            .note
            .filter(|id| self.inspector.notes.get(*id).is_some())
        {
            Some(id) => self.note_detail(id, title, &data, window, cx),
            None => {
                let mut list = column().p_2().gap_1();
                let notes: Vec<veyveytool_notes::Note> = self
                    .inspector
                    .notes
                    .for_encounter(title.short(), chr, &data.enemy.key())
                    .into_iter()
                    .cloned()
                    .collect();
                if notes.is_empty() {
                    list = list.child(muted("No notes yet"));
                }
                for note in notes {
                    let id = note.id;
                    let about_selected = selected_attack.as_ref().is_some_and(|t| note.is_about(t));
                    list = list.child(
                        div()
                            .id(SharedString::from(format!("note-{id}")))
                            .flex_shrink_0()
                            .p_2()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(if about_selected { ATTACK } else { DIVIDER }))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(HOVER)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.inspector_action(InspectorAction::OpenNote(id), window, cx)
                            }))
                            .child(
                                label(note.title.clone())
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                muted(
                                    note.targets
                                        .iter()
                                        .map(|t| match t {
                                            NoteTarget::Boss { .. } => "boss".to_owned(),
                                            NoteTarget::Encounter { .. } => "encounter".to_owned(),
                                            NoteTarget::Attack { animation, .. } => {
                                                format!("attack {animation}")
                                            }
                                            NoteTarget::Act { act, .. } => format!("act {act}"),
                                        })
                                        .chain(
                                            (!note.media.is_empty())
                                                .then(|| format!("{} media", note.media.len())),
                                        )
                                        .collect::<Vec<_>>()
                                        .join(" · "),
                                )
                                .text_size(px(11.)),
                            )
                            .children(
                                note.body
                                    .lines()
                                    .map(plain_markdown_line)
                                    .find(|l| !l.is_empty())
                                    .map(|l| muted(l.to_owned()).text_size(px(12.)).truncate()),
                            ),
                    );
                }
                list.into_any_element()
            }
        };
        let scroll = self
            .scrolls
            .entry(format!("inspector-notes-{title:?}"))
            .or_default()
            .clone();
        column()
            .size_full()
            .child(header)
            .child(
                div()
                    .id(SharedString::from(format!(
                        "inspector-notes-body-{title:?}"
                    )))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .vertical_scrollbar(&scroll)
                    .child(body),
            )
            .into_any_element()
    }

    fn note_detail(
        &mut self,
        id: u64,
        title: Title,
        data: &EnemyData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(note) = self.inspector.notes.get(id).cloned() else {
            return div().into_any_element();
        };
        let chr = data.enemy.chr;
        let title_input = self
            .draft_input(Draft::Title(id), note.title.clone(), "Title", window, cx)
            .small();
        let accent = self.appearance.accent();
        let mut view = column()
            .id(SharedString::from(format!("note-drop-{id}")))
            .p_2()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_color(gpui::transparent_black())
            // Drop image files to attach them, or a notes bundle to import it.
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(rgb(accent)))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                this.drop_on_note(id, paths.paths(), cx);
            }))
            .child(
                row()
                    .gap_1()
                    .child(
                        self.icon_button(
                            "note-back",
                            "arrow-up",
                            "Back to the list",
                            Action::Inspector(InspectorAction::CloseNote),
                            true,
                            cx,
                        )
                        .xsmall(),
                    )
                    .child(div().flex_1().child(title_input))
                    .child(
                        self.icon_button(
                            format!("note-delete-{id}"),
                            "delete",
                            "Delete this note",
                            Action::Inspector(InspectorAction::DeleteNote(id)),
                            true,
                            cx,
                        )
                        .xsmall(),
                    ),
            );
        // Attached targets.
        let mut targets = row().gap_1().flex_wrap();
        for (i, target) in note.targets.iter().enumerate() {
            let text = match target {
                NoteTarget::Encounter { .. } => data.enemy.name(),
                NoteTarget::Boss { chr } => data
                    .enemy
                    .names
                    .first()
                    .cloned()
                    .filter(|_| *chr == data.enemy.chr)
                    .unwrap_or(format!("c{chr:04}")),
                NoteTarget::Attack { animation, .. } => format!("attack {animation}"),
                NoteTarget::Act { act, battle_id } => format!("act {act} ({battle_id})"),
            };
            let open = match target {
                NoteTarget::Attack { animation, .. } => {
                    Some(InspectorAction::Animation(u64::from(*animation)))
                }
                NoteTarget::Act { battle_id, act } => {
                    Some(InspectorAction::OpenBattle(*battle_id, Some(*act)))
                }
                NoteTarget::Boss { .. } | NoteTarget::Encounter { .. } => None,
            };
            targets = targets.child(
                row()
                    .gap_0p5()
                    .child(match open {
                        Some(action) => self
                            .chip(format!("note-target-{i}"), text, action, false, cx)
                            .xsmall()
                            .into_any_element(),
                        None => muted(text).text_size(px(11.)).px_1().into_any_element(),
                    })
                    .child(
                        self.icon_button(
                            format!("note-detach-{i}"),
                            "close",
                            "Detach",
                            Action::Inspector(InspectorAction::Detach(id, i)),
                            true,
                            cx,
                        )
                        .xsmall(),
                    ),
            );
        }
        if let Some(animation) = self.inspector.animation {
            let target = NoteTarget::Attack {
                chr,
                animation: animation as u32,
            };
            if !note.targets.contains(&target) {
                targets = targets.child(
                    self.chip(
                        "note-attach-attack",
                        format!("+ attack {animation}"),
                        InspectorAction::Attach(id, target),
                        false,
                        cx,
                    )
                    .xsmall(),
                );
            }
            targets = targets.child(
                self.chip(
                    "note-ref-attack",
                    format!("insert [[attack:{animation}]]"),
                    InspectorAction::InsertReference(id, format!("[[attack:{animation}]]")),
                    false,
                    cx,
                )
                .xsmall(),
            );
        }
        view = view.child(targets);
        view = view.child(self.body_editor(id, window, cx));
        // Media.
        for (index, media) in note.media.iter().enumerate() {
            let n = index + 1;
            match media {
                Media::Image { path, caption } => {
                    let real = crate::tools::resolve_media(path);
                    let missing = !real.exists();
                    view = view.child(
                        column()
                            .gap_1()
                            .child(
                                row()
                                    .gap_1()
                                    .child(
                                        muted(format!("[[image:{n}]] {caption}"))
                                            .text_size(px(11.))
                                            .flex_1(),
                                    )
                                    .child(
                                        self.icon_button(
                                            format!("media-open-{index}"),
                                            "open",
                                            "Open",
                                            Action::Inspector(InspectorAction::OpenMedia(
                                                id, index, None,
                                            )),
                                            true,
                                            cx,
                                        )
                                        .xsmall(),
                                    )
                                    .child(
                                        self.icon_button(
                                            format!("media-remove-{index}"),
                                            "close",
                                            "Remove",
                                            Action::Inspector(InspectorAction::RemoveMedia(
                                                id, index,
                                            )),
                                            true,
                                            cx,
                                        )
                                        .xsmall(),
                                    ),
                            )
                            .child(if missing {
                                label(format!("Missing image: {path}"))
                                    .text_size(px(12.))
                                    .text_color(rgb(0xf85149))
                                    .into_any_element()
                            } else {
                                img(real)
                                    .max_h(px(180.))
                                    .max_w_full()
                                    .rounded_md()
                                    .into_any_element()
                            }),
                    );
                }
                Media::Video { source, start, .. } => {
                    view = view.child(
                        row()
                            .gap_1()
                            .child(muted(format!("[[video:{n}]]")).text_size(px(11.)))
                            .child(label(source.clone()).text_size(px(11.)).truncate().flex_1())
                            .child(
                                self.button(
                                    format!("media-play-{index}"),
                                    if *start > 0 {
                                        format!("▶ {}", veyveytool_notes::timestamp(*start))
                                    } else {
                                        "▶".into()
                                    },
                                    Action::Inspector(InspectorAction::OpenMedia(id, index, None)),
                                    true,
                                    cx,
                                )
                                .xsmall(),
                            )
                            .child(
                                self.icon_button(
                                    format!("media-remove-{index}"),
                                    "close",
                                    "Remove",
                                    Action::Inspector(InspectorAction::RemoveMedia(id, index)),
                                    true,
                                    cx,
                                )
                                .xsmall(),
                            ),
                    );
                }
            }
        }
        let image = self.inspector.image_draft.clone();
        let video = self.inspector.video_draft.clone();
        let time = self.inspector.time_draft.clone();
        view = view
            .child(
                row()
                    .gap_1()
                    .child(
                        div().flex_1().child(
                            self.draft_input(Draft::Image, image, "Image file path", window, cx)
                                .xsmall(),
                        ),
                    )
                    .child(
                        self.button(
                            "note-add-image",
                            "Add image",
                            Action::Inspector(InspectorAction::AddImage(id)),
                            true,
                            cx,
                        )
                        .xsmall(),
                    )
                    .child(
                        self.icon_button(
                            "note-paste-image",
                            "paste",
                            "Paste an image from the clipboard",
                            Action::Inspector(InspectorAction::PasteImage(id)),
                            true,
                            cx,
                        )
                        .xsmall(),
                    ),
            )
            .child(
                row()
                    .gap_1()
                    .child(
                        div().flex_1().child(
                            self.draft_input(Draft::Video, video, "Video URL or file", window, cx)
                                .xsmall(),
                        ),
                    )
                    .child(
                        div().w(px(64.)).child(
                            self.draft_input(Draft::Time, time, "1:23", window, cx)
                                .xsmall(),
                        ),
                    )
                    .child(
                        self.button(
                            "note-add-video",
                            "Add video",
                            Action::Inspector(InspectorAction::AddVideo(id)),
                            true,
                            cx,
                        )
                        .xsmall(),
                    ),
            );
        let _ = title;
        view.into_any_element()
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
