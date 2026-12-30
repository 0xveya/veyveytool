//! "Bosses & AI": pick a boss or enemy of an installed game and read its AI
//! as a flowchart or Lua, its attacks as event timelines, and keep
//! strategy notes on the boss, its acts and attacks. Acts link to the act
//! names and the act-repeat practice of the Target view.
mod actions;
mod ai;
mod attacks;
mod catalog;
mod decisions;
mod effects;
pub(super) use decisions::Look;
pub(crate) use pictures::Shown;
pub(super) use pictures::{Pictures, Setting};
mod notes;
mod part;
#[cfg(feature = "viewer3d")]
mod paths;
#[cfg(feature = "viewer3d")]
pub(crate) use paths::report as paths;
mod pictures;

mod fight;
mod forms;
#[cfg(feature = "viewer3d")]
pub(super) use forms::Motion;
pub(super) use forms::Wanted;
#[cfg(feature = "viewer3d")]
mod gaps;
#[cfg(feature = "viewer3d")]
pub(super) use gaps::Bodies;
mod home;
pub(super) use home::Bosses;
mod minds;
pub(super) use minds::Minds;
mod installations;
pub(super) use installations::FolderAction;
mod graph;
mod grid;
mod labels;
mod live;
mod lua;
#[cfg(feature = "viewer3d")]
mod model3d;
mod script;
mod state;
#[cfg(feature = "viewer3d")]
mod thumbnails;
mod tiles;
mod timeline;
mod tree;
use super::widgets::card_title;
use super::*;
use gpui::component::ElementExt as _;
use gpui::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
#[cfg(feature = "viewer3d")]
use model3d::{View3d, View3dAction};
use part::Part;
pub(super) use part::redraw_parts_with;
use script::ScriptRef;
pub(super) use state::InspectorState;
use std::collections::BTreeMap;
use std::sync::Arc;
use veyveytool_core::workspace::InspectorPane;
use veyveytool_inspector::{Catalog, Category, EnemyData, Flavor, Title};
use veyveytool_notes::{Media, NoteBook, ReferenceKind, Target as NoteTarget};

pub(super) fn title_of(game: Game) -> Option<Title> {
    match game {
        Game::DarkSouls1 => Some(Title::DarkSoulsRemastered),
        Game::DarkSouls2 => Some(Title::DarkSouls2Scholar),
        Game::DarkSouls3 => Some(Title::DarkSouls3),
        Game::EldenRing => Some(Title::EldenRing),
        _ => None,
    }
}

pub(super) fn game_of(title: Title) -> Option<Game> {
    match title {
        Title::DarkSoulsRemastered | Title::DarkSoulsPtde => Some(Game::DarkSouls1),
        Title::DarkSouls2Scholar => Some(Game::DarkSouls2),
        Title::DarkSouls3 => Some(Game::DarkSouls3),
        Title::EldenRing => Some(Game::EldenRing),
        Title::Sekiro => None,
    }
}

pub(super) enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum AiMode {
    /// The chart: where you are, how far, and what it does there.
    #[default]
    Fight,
    /// A picture of every attack.
    Attacks,
    /// The script of an enemy whose choices aren't in it, so that there is no
    /// chart to show it beside.
    Script,
}

#[derive(Clone, Debug)]
pub(super) enum InspectorAction {
    /// For the game whose pane it was clicked in.
    In(Title, EncounterAction),
    BossesOnly(bool),
    Label(labels::Edit),
    CopyLua(String, bool),
    SaveLua(String, u32, bool),
    FitGraph(String),
    #[cfg(feature = "viewer3d")]
    View3d(View3dAction),
    OpenNote(u64),
    NoteKind(notes::Kind),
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
    ImportNotes,
}

/// What is done to the enemy a game's panes show.
#[derive(Clone, Debug)]
pub(super) enum EncounterAction {
    Select(u32),
    /// Back to the page of all enemies.
    ShowAll,
    TogglePin(String),
    Reload,
    Script(usize),
    AiMode(AiMode),
    Look(decisions::Look),
    /// A function of the script, in the look that is on screen.
    Page(usize),
    /// All of the script as text.
    WholeScript,
    /// Play these animations one after another (an act's attack chain).
    PlaySequence(Vec<u64>),
    /// Shows an act of another enemy with these attacks.
    Show(u32, u32, Vec<u64>),
    #[cfg(feature = "viewer3d")]
    CopyGif(Vec<u64>),
    /// Select and play an act (its follow-ups light up in the chart).
    FocusAct(Option<u32>),
    /// The attacks chosen to follow the selected act, in order.
    Combo(Vec<Vec<u64>>),
    ChooseGif(u32),
    NameAct(String, u32),
    BossHp(f32),
    /// Follow the enemy targeted in the game, or stop.
    Live(bool),
    Memory(i64, f64),
    /// Assume the answer to questions that mean the same.
    Flags(Vec<String>, bool),
    AssumeNothing,
    Animation(u64),
    /// Select and play an attack by itself, without the act it is from.
    Attack(u64),
    ShowEvents(bool),
    AttacksOnly(bool),
    Play,
    Pause,
    Seek(f32),
    /// Player distance for the fight overview and the 3D view.
    Stand(f32),
    StandAngle(f32),
    /// From the Target view: show this battle script, optionally at an act.
    OpenBattle(u32, Option<u32>),
    NewNote(Vec<NoteTarget>),
    ExportNotes(Option<u32>),
}

impl EncounterAction {
    pub(super) fn of(self, title: Title) -> InspectorAction {
        InspectorAction::In(title, self)
    }
}

impl Desktop {
    pub(super) fn inspector_pane(
        &mut self,
        context: FeatureContext,
        pane: InspectorPane,
        // The tab has the pane's controls in its own toolbar.
        in_tab: bool,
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
            && !self.inspector.enemies.selected.contains_key(&title)
        {
            return column()
                .p_4()
                .child(muted("No enemy selected"))
                .into_any_element();
        }
        match pane {
            InspectorPane::Enemies => self.enemies_view(title, window, cx),
            InspectorPane::Ai => self.part(Part::Fight(context, in_tab), title, window, cx),
            InspectorPane::Animations => self.part(Part::Attack(context), title, window, cx),
            InspectorPane::Notes => self.strategy_notes_view(title, window, cx),
            #[cfg(feature = "viewer3d")]
            InspectorPane::Model => {
                if let Some(game) = game_of(title)
                    && self.placeholder(title).is_none()
                    && let Err(elsewhere) =
                        self.claim_view(viewports::Viewport::Model(game), window, cx)
                {
                    return elsewhere;
                }
                self.part(Part::Model, title, window, cx)
            }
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
    ink(match category {
        Category::Hitbox => BAD.get(),
        Category::Projectile => 0xf0883e,
        Category::Invincible => 0x56d364,
        Category::SuperArmor => 0xb083f0,
        Category::Parry => 0x6cb6ff,
        Category::Cancel => 0xe0c35c,
        Category::Movement => 0x8b949e,
        Category::Effect => 0x56d4bc,
        Category::Sound => 0x6e7681,
        Category::Other => 0x9a96a3,
    })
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
