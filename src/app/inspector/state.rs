//! What the inspector remembers, grouped by the feature that owns it.
use super::catalog::{Place, Search};
use super::{AiMode, Load, ScriptRef};
use super::{decisions, fight, graph, installations, labels, live, lua, notes, tree};
#[cfg(feature = "viewer3d")]
use super::{model3d, thumbnails};
use crate::app::*;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::ops::{Index, IndexMut};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use veyveytool_core::fights::{attacks::Form, book::Met};
use veyveytool_inspector::{Catalog, EnemyData, Title};

#[derive(Default)]
pub(in crate::app) struct InspectorState {
    pub(super) installations: installations::State,
    /// Bumped when the game folder changes, so results of older loads are dropped.
    pub(in crate::app) generation: u64,
    pub(in crate::app) enemies: EnemyState,
    pub(super) encounters: Encounters,
    pub(super) fights: fight::State,
    pub(super) graphs: graph::State,
    pub(super) decisions: decisions::State,
    /// How the fights of all games are shown.
    pub(in crate::app) look: decisions::Look,
    pub(in crate::app) pictures: super::Pictures,
    pub(super) lua: HashMap<String, lua::Document>,
    pub(super) labels: labels::State,
    pub(super) indices: super::home::Indices,
    pub(in crate::app) notes: notes::State,
    /// Whether the page follows the enemy you target in the game.
    pub(super) live: bool,
    #[cfg(feature = "viewer3d")]
    pub(super) view3d: model3d::View3d,
    pub(super) parts: super::part::Parts,
    /// The parts each window shows in this frame.
    pub(super) drawn: Vec<(super::part::Part, Title, gpui::WindowId)>,
    /// Outlives `view3d`, which is replaced when the game folder changes.
    #[cfg(feature = "viewer3d")]
    pub(super) viewer_settings: model3d::SettingsSave,
    #[cfg(feature = "viewer3d")]
    pub(super) thumbnails: thumbnails::Thumbnails,
}

/// How often the acts of an enemy were met in recorded fights.
pub(super) struct Counted {
    /// How often those had changed until then.
    pub(super) changes: (u64, u64),
    /// `None` when they can't be recorded, or until they are counted.
    pub(super) met: Option<Arc<Met>>,
}

/// The enemy catalogs, the selected enemy of each game and the list's filters.
pub(in crate::app) struct EnemyState {
    pub(super) catalogs: HashMap<Title, Load<Arc<Catalog>>>,
    pub(super) data: HashMap<(Title, u32), Load<Arc<EnemyData>>>,
    /// What recorded fights are compared with, kept when the enemy itself is
    /// forgotten.
    pub(super) forms: HashMap<(Title, u32), Load<Arc<Form>>>,
    pub(super) met: HashMap<(Title, u32), Counted>,
    pub(super) selected: HashMap<Title, u32>,
    /// The enemies used last, the latest first.
    pub(super) recent: Vec<(Title, u32)>,
    pub(super) pinned: HashMap<Title, BTreeSet<String>>,
    pub(super) pinned_loaded: HashSet<Title>,
    pub(super) bosses_only: bool,
    pub(super) searches: HashMap<(Title, Place), Search>,
    /// The game and window whose boss list is dropped down.
    pub(super) open: Option<(Title, gpui::WindowId)>,
    /// Where the button for it was drawn.
    pub(super) button: Rc<Cell<Bounds<Pixels>>>,
    /// Enemy requested on the command line, applied once the catalog loads.
    pub(in crate::app) pending: Option<String>,
}

impl Default for EnemyState {
    fn default() -> Self {
        Self {
            catalogs: HashMap::new(),
            data: HashMap::new(),
            forms: HashMap::new(),
            met: HashMap::new(),
            selected: HashMap::new(),
            recent: Vec::new(),
            pinned: HashMap::new(),
            pinned_loaded: HashSet::new(),
            bosses_only: true,
            searches: HashMap::new(),
            open: None,
            button: Rc::default(),
            pending: None,
        }
    }
}

/// What is on screen of the enemy selected in one game.
#[derive(Default)]
pub(super) struct Encounter {
    pub(super) ai: AiState,
    pub(super) playback: Playback,
    pub(super) player: PlayerState,
    /// What it does in the game, while the page follows it.
    pub(super) now: Option<live::Now>,
    pub(super) tree: tree::State,
}

/// One for each game: windows and workspaces show panes of several at once.
#[derive(Default)]
pub(super) struct Encounters([Encounter; Title::COUNT]);

impl Index<Title> for Encounters {
    type Output = Encounter;

    fn index(&self, title: Title) -> &Encounter {
        &self.0[title as usize]
    }
}

impl IndexMut<Title> for Encounters {
    fn index_mut(&mut self, title: Title) -> &mut Encounter {
        &mut self.0[title as usize]
    }
}

/// Which script and function the AI pane shows, and how.
#[derive(Default)]
pub(super) struct AiState {
    pub(super) script: usize,
    pub(super) function: Option<usize>,
    /// All of the script instead of a function, in the look of the Lua.
    pub(super) whole: bool,
    pub(super) mode: AiMode,
}

/// The selected animation and the playhead shared by the timeline and 3D view.
pub(super) struct Playback {
    pub(super) animation: Option<u64>,
    pub(super) attacks_only: bool,
    /// When playback started and the playhead time at that moment.
    pub(super) playing: Option<(Instant, f32)>,
    pub(super) playhead: f32,
    /// Animations still to play after the current one.
    pub(super) sequence: VecDeque<u64>,
    /// Animations of the current chain already played (their root motion
    /// carries over in the 3D view).
    pub(super) chain: Vec<u64>,
    /// The playhead follows the pointer until the button is up.
    pub(super) scrubbing: bool,
    /// The list of all its events is unfolded.
    pub(super) events_open: bool,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            animation: None,
            attacks_only: true,
            playing: None,
            playhead: 0.,
            sequence: VecDeque::new(),
            chain: Vec::new(),
            scrubbing: false,
            events_open: false,
        }
    }
}

impl Playback {
    /// Play `animation` from its first frame.
    pub(super) fn start(&mut self, animation: u64) {
        self.animation = Some(animation);
        self.playhead = 0.;
        self.playing = Some((Instant::now(), 0.));
    }

    /// Play `animations` one after another, if there are any.
    pub(super) fn play(&mut self, animations: Vec<u64>) {
        let mut animations = VecDeque::from(animations);
        if let Some(first) = animations.pop_front() {
            self.start(first);
            self.sequence = animations;
            self.chain.clear();
        }
    }

    /// Deselect the animation and forget its chain.
    pub(super) fn clear(&mut self) {
        self.animation = None;
        self.playing = None;
        self.sequence.clear();
        self.chain.clear();
    }
}

/// The situation the fight views evaluate and the 3D view draws.
pub(super) struct PlayerState {
    /// Metres between the player and the enemy.
    pub(super) distance: f32,
    /// Degrees clockwise from the enemy's front (180 = behind).
    pub(super) angle: f32,
    pub(super) boss_hp: f32,
    pub(super) memory: BTreeMap<i64, f64>,
    pub(super) flags: BTreeMap<String, bool>,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            distance: 3.0,
            angle: 0.0,
            boss_hp: 1.0,
            memory: BTreeMap::new(),
            flags: BTreeMap::new(),
        }
    }
}

/// How many enemies stay in memory besides those selected, to go back to them
/// at once.
pub(super) const KEPT: usize = 4;

impl EnemyState {
    /// Notes that an enemy is used now, and forgets those that weren't for
    /// long.
    pub(super) fn used(&mut self, enemy: (Title, u32)) {
        if self.recent.first() == Some(&enemy) {
            return;
        }
        self.recent.retain(|other| *other != enemy);
        self.recent.insert(0, enemy);
        self.recent.truncate(KEPT);
        let (recent, selected) = (&self.recent, &self.selected);
        let kept = |enemy: &(Title, u32)| {
            recent.contains(enemy) || selected.get(&enemy.0) == Some(&enemy.1)
        };
        self.data.retain(|enemy, _| kept(enemy));
    }
}

impl InspectorState {
    /// Before `window` draws its panes.
    pub(in crate::app) fn begin_frame(&mut self, window: gpui::WindowId) {
        self.drawn.retain(|(_, _, other)| *other != window);
    }

    #[cfg(feature = "viewer3d")]
    pub(in crate::app) fn cancel_3d_drag(&mut self) {
        self.view3d.cancel_drag();
    }

    /// Forget everything derived from the encounter that was on screen.
    pub(super) fn clear_encounter(&mut self, title: Title) {
        let encounter = &mut self.encounters[title];
        encounter.playback.clear();
        encounter.tree.clear();
        encounter.now = None;
        self.graphs.clear();
        self.decisions.clear();
        self.fights = Default::default();
    }

    /// The text of one function, or of the whole script without one.
    pub(super) fn document_key(&self, script: ScriptRef<'_>, function: Option<usize>) -> String {
        format!("{}/{function:?}", self.source_key(script))
    }

    /// Installation, encounter and actual script, never just the shared model.
    pub(super) fn source_key(&self, script: ScriptRef<'_>) -> String {
        let source = script.get();
        format!(
            "{:?}/{}/{}/{}/{:?}/{:?}",
            script.title,
            self.generation,
            script.data.enemy.id,
            source.battle_id,
            source.binder,
            source.file
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Encounters, EnemyData, EnemyState, InspectorState, KEPT, Load, Playback, ScriptRef, Title,
    };
    use std::sync::Arc;

    #[test]
    fn the_last_enemies_and_those_selected_stay_in_memory() {
        let mut enemies = EnemyState::default();
        let ring = |id| (Title::EldenRing, id);
        let elsewhere = (Title::DarkSouls3, 100);
        let open = |enemies: &mut EnemyState, enemy: (Title, u32)| {
            enemies.selected.insert(enemy.0, enemy.1);
            enemies.used(enemy);
            enemies.data.insert(enemy, Load::Loading);
        };
        open(&mut enemies, elsewhere);
        for id in 0..10 {
            open(&mut enemies, ring(id));
        }
        // Back to one that's still there.
        open(&mut enemies, ring(7));
        let mut kept: Vec<_> = enemies.data.keys().copied().collect();
        kept.sort();
        let mut expected: Vec<_> = (6..10).map(ring).chain([elsewhere]).collect();
        expected.sort();
        assert_eq!(kept, expected);
        assert_eq!(enemies.recent.len(), KEPT);
    }

    #[test]
    fn documents_and_geometry_distinguish_encounters_scripts_and_installations() {
        let mut state = InspectorState::default();
        let mut data = EnemyData {
            goal_scripts: Default::default(),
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
                logic: false,
                variant: None,
                functions: vec![],
                lua: None,
                acts: vec![],
                states: None,
                code: None,
                error: None,
            }],
            tae: None,
            animations_from: None,
            parts: None,
            effects: vec![],
            radius: None,
            blows: Default::default(),
            notes: vec![],
        };
        let key = |state: &InspectorState, data: &EnemyData| {
            state.source_key(ScriptRef {
                title: Title::EldenRing,
                data: &Arc::new(data.clone()),
                index: 0,
            })
        };
        let first = key(&state, &data);
        data.enemy.id = 2;
        assert_ne!(first, key(&state, &data));
        data.enemy.id = 1;
        data.scripts[0].file = "213001_battle.lua".into();
        assert_ne!(first, key(&state, &data));
        data.scripts[0].file = "213000_battle.lua".into();
        state.generation += 1;
        assert_ne!(first, key(&state, &data));
    }

    #[test]
    fn games_have_their_own_playback_and_player() {
        let mut encounters = Encounters::default();
        encounters[Title::EldenRing].playback.start(3000);
        encounters[Title::EldenRing].player.distance = 12.;
        let other = &encounters[Title::DarkSouls3];
        assert_eq!(other.playback.animation, None);
        assert!(other.player.distance != 12.);
        let shown = encounters[Title::EldenRing].playback.animation;
        assert_eq!(shown, Some(3000));
    }

    #[test]
    fn starting_an_animation_rewinds_and_clearing_keeps_the_filter() {
        let mut playback = Playback {
            attacks_only: false,
            playhead: 1.5,
            sequence: [3001].into(),
            chain: vec![3000],
            ..Playback::default()
        };
        playback.start(3002);
        assert_eq!((playback.animation, playback.playhead), (Some(3002), 0.));
        assert!(playback.playing.is_some());
        assert_eq!(playback.sequence, [3001]);
        playback.clear();
        assert!(playback.animation.is_none() && playback.playing.is_none());
        assert!(playback.sequence.is_empty() && playback.chain.is_empty());
        assert!(!playback.attacks_only);
    }
}
