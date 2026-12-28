//! The fight as one chart: where you are around the boss, how far away, and
//! what it does there with which odds. It shows the phase of the chosen HP; a
//! circle over it puts you somewhere and lights up the row for that place.
mod combos;
pub(super) mod detail;
mod geometry;
pub(super) mod position;
use super::fight::percent;
use super::*;
use geometry::{Geometry, Level, Node, Shape, What, connectors};
pub(super) use geometry::{LINE_HEIGHT, Part, chip_width, node_height, text_width};
use gpui::component::menu::ContextMenuExt as _;
use std::{cell::Cell, rc::Rc};
use veyveytool_inspector::Situation;
use veyveytool_inspector::fight::{Idle, Outcome, Phase, Step, Tree};

/// What it does where it picks no act.
const NO_ACT: &str = "No act";

/// How high the legend at the bottom of the chart is.
const LEGEND: f32 = 50.;

/// The parts of a fight that there are, and their names.
type Parts = Arc<[(Part, String)]>;

/// The tree on screen, its selected act and how its acts are named.
pub(super) struct TreeView<'a> {
    pub script: ScriptRef<'a>,
    pub tree: &'a Tree,
    pub scope: veyveytool_labels::Scope,
    /// The enemy's key in the act names.
    pub key: String,
    pub focus: Option<u32>,
    pub pictures: Pictures,
    /// Acts that can come right after the selected one.
    follows: Vec<u32>,
    /// From which HP on an act comes, where that isn't the whole fight.
    since: HashMap<u32, String>,
}

#[derive(Default)]
pub(super) struct State {
    /// The tree's key, then the tree once it is built.
    pub cache: Option<(String, Option<Arc<Tree>>)>,
    /// The part of the fight on screen.
    pub part: Part,
    parts: Option<(String, Parts)>,
    /// The selected act.
    pub focus: Option<u32>,
    /// The attacks chosen to follow it, in order.
    pub combo: Vec<Vec<u64>>,
    /// Where the list of what can follow starts on screen.
    pub combos_at: Rc<Cell<Pixels>>,
    pub circle: position::Shown,
    /// How wide the pane of the selected attack is.
    pub beside: Rc<Cell<Pixels>>,
    /// You are being dragged around the circle.
    pub standing: bool,
    /// Bring the row for the player's place into view.
    pub reveal: bool,
    /// Where that row was when it was last brought into view.
    revealed: Option<graph::Rect>,
    request: u64,
    geometry: HashMap<String, Arc<Geometry>>,
}

impl State {
    pub fn clear(&mut self) {
        self.cache = None;
        self.parts = None;
        self.part = Part::default();
        self.geometry.clear();
    }
}

/// The animations for an act's picture, each once: those of its plans, then
/// what else its function plays.
fn collect_preview_animations(
    plans: impl IntoIterator<Item = Vec<u64>>,
    script_attacks: &[u32],
) -> Vec<u64> {
    let mut preview: Vec<u64> = plans.into_iter().flatten().collect();
    preview.extend(script_attacks.iter().copied().map(u64::from));
    let mut seen = std::collections::BTreeSet::new();
    preview.retain(|animation| seen.insert(*animation));
    preview
}

/// What an act can play, each way once: the attacks and steps that its goals
/// name.
fn ways_of<'a>(plans: impl IntoIterator<Item = &'a Outcome>) -> Vec<Vec<u64>> {
    let mut ways: Vec<Vec<u64>> = Vec::new();
    for plan in plans {
        let named = plan.steps.iter().filter_map(Step::animation);
        let way: Vec<u64> = named.map(u64::from).collect();
        if !way.is_empty() && !ways.contains(&way) {
            ways.push(way);
        }
    }
    ways
}

/// The attacks of an outcome, without its steps.
fn attacks_of(outcome: &Outcome) -> Vec<u64> {
    let attacks = outcome.steps.iter().filter_map(|step| match step {
        Step::Attack { anim, .. } => Some(u64::from(*anim)),
        _ => None,
    });
    attacks.collect()
}

/// The one animation that makes a boss go on as it does in this state: with
/// it, it gets the effect that the state is about.
fn trigger(state: &veyveytool_inspector::fight::State, tree: &Tree) -> Option<u32> {
    let label = state.label();
    let effect = label.strip_prefix("When it has special effect ")?;
    match tree.starts.get(&effect.parse().ok()?)?.as_slice() {
        [animation] => Some(*animation),
        _ => None,
    }
}

/// `text` with the special effect it asks about told by the attack that gives
/// it: a phase that starts when Morgott has effect 16200 starts after 3024.
pub(super) fn after_attack(text: &str, tree: &Tree) -> Option<String> {
    const HAS: &str = "it has special effect ";
    const LACKS: &str = "it has no special effect ";
    let mut out = String::new();
    let mut rest = text;
    let mut told = false;
    loop {
        let has = rest.find(HAS).map(|at| (at, HAS, "it did"));
        let lacks = rest.find(LACKS).map(|at| (at, LACKS, "it has not done"));
        let next = has.into_iter().chain(lacks).min_by_key(|(at, ..)| *at);
        let Some((at, ask, did)) = next else {
            out.push_str(rest);
            return told.then_some(out);
        };
        let (before, after) = (&rest[..at], &rest[at + ask.len()..]);
        let digits = after
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after.len());
        let (effect, after) = after.split_at(digits);
        let attacks = effect
            .parse()
            .ok()
            .and_then(|effect| tree.starts.get(&effect));
        // Several attacks give effects that say something else than a phase.
        let Some([attack]) = attacks.map(Vec::as_slice) else {
            out.push_str(&rest[..at + ask.len() + digits]);
            rest = after;
            continue;
        };
        told = true;
        rest = after;
        match before {
            "When " if out.is_empty() => {
                // Those of a phase or an event are no attacks.
                let is_attack = (3000..4000).contains(&(attack % 1_000_000));
                let what = if is_attack { "" } else { "animation " };
                out = format!("After {what}{attack}");
            }
            "When not (" if out.is_empty() && after.starts_with(')') => {
                out = format!("Before {attack}");
                rest = &after[1..];
            }
            _ => out.push_str(&format!("{before}{did} {attack}")),
        }
    }
}

impl Desktop {
    /// The fight tree, built in the background (a second for big scripts).
    fn tree_for(&mut self, script: ScriptRef<'_>, cx: &mut Context<Self>) -> Option<Arc<Tree>> {
        let title = script.title;
        let states = script.get().states.is_some();
        let (data, index) = (script.data.clone(), script.index);
        let fight = self.fight_for(script);
        // HP, angle and distance are swept; memory and assumptions apply.
        let player = &self.inspector.encounters[title].player;
        let base = Situation {
            numbers: player.memory.clone(),
            flags: player.flags.clone(),
            ..script.data.at_the_start()
        };
        let key = format!("{}/{base:?}", self.inspector.source_key(script));
        if let Some((k, tree)) = &self.inspector.encounters[title].tree.cache
            && *k == key
        {
            return tree.clone();
        }
        self.inspector.encounters[title].tree.request += 1;
        let request = self.inspector.encounters[title].tree.request;
        let generation = self.inspector.generation;
        let encounter = script.data.enemy.id;
        self.inspector.encounters[title].tree.cache = Some((key.clone(), None));
        let started = script.data.started_effects();
        cx.spawn(async move |this, cx| {
            let tree = cx
                .background_executor()
                .spawn(async move {
                    if states {
                        return data.state_fight(index).unwrap_or_default();
                    }
                    veyveytool_inspector::tie_follow_ups(fight.tree(&base), &started)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.encounters[title].tree.request != request
                    || this.inspector.generation != generation
                    || this.inspector.enemies.selected.get(&title) != Some(&encounter)
                {
                    return;
                }
                if let Some((k, slot)) = &mut this.inspector.encounters[title].tree.cache
                    && *k == key
                {
                    *slot = Some(Arc::new(tree));
                    cx.notify();
                }
            });
        })
        .detach();
        None
    }

    /// What an act is called: the name it was given, else its attacks, else
    /// the goal that moves it.
    pub(super) fn act_words(
        &self,
        script: ScriptRef<'_>,
        tree: &Tree,
        key: &str,
        act: u32,
    ) -> String {
        self.act_words_as(script, tree, key, act, u64::to_string)
    }

    /// What stands beside the act's number, which says a part of the numbers
    /// of its attacks already.
    pub(super) fn words_beside_act(
        &self,
        script: ScriptRef<'_>,
        tree: &Tree,
        key: &str,
        act: u32,
    ) -> String {
        let number = |animation: &u64| script.get().number_beside(act, *animation);
        self.act_words_as(script, tree, key, act, number)
    }

    fn act_words_as(
        &self,
        script: ScriptRef<'_>,
        tree: &Tree,
        key: &str,
        act: u32,
        number: impl Fn(&u64) -> String,
    ) -> String {
        let ScriptRef { title, data, .. } = script;
        if let Some(name) = game_of(title).and_then(|game| self.act_name(game, key, act)) {
            return name.to_owned();
        }
        let node = tree.acts.get(&act);
        let plans = node.map(|node| node.plan.as_slice()).unwrap_or_default();
        let elsewhere = node.map(|node| node.elsewhere.as_slice());
        let mut ways = ways_of(plans.iter().chain(elsewhere.unwrap_or_default()));
        if plans.is_empty() {
            let act = script.get().acts.iter().find(|source| source.number == act);
            let used = act.into_iter().flat_map(|act| &act.attacks);
            ways.extend(used.map(|attack| vec![u64::from(attack.animation)]));
        }
        /// More ways than these are only counted.
        const SHOWN: usize = 2;
        let words: Vec<String> = (ways.iter().take(SHOWN))
            .map(|way| self.attack_words_as(title, data, way, &number))
            .collect();
        match ways.len() {
            0 => tiles::fallback(plans),
            count if count > SHOWN => format!("{} / +{}", words.join(" / "), count - SHOWN),
            _ => words.join(" / "),
        }
    }

    pub(super) fn tree_act_tile(
        &self,
        view: &TreeView<'_>,
        id: String,
        (act, chance): (u32, Option<f64>),
        value: Option<String>,
        (look, scale): (tiles::Look, f32),
        cx: &Context<Self>,
    ) -> AnyElement {
        let ScriptRef { title, data, .. } = view.script;
        let node = view.tree.acts.get(&act);
        let plans = node.map(|node| node.plan.as_slice()).unwrap_or_default();
        let chain = plans.first().map(|plan| view.pictures.chain(data, plan));
        let chain = chain.unwrap_or_default();
        let label = self.words_beside_act(view.script, view.tree, &view.key, act);
        self.act_tile(
            title,
            data,
            tiles::Tile {
                id: format!("tree-act-{id}"),
                look,
                label: match look {
                    tiles::Look::Picture => format!("A{act} {label}"),
                    _ => label,
                },
                number: format!("Act {act}"),
                since: view.since.get(&act).filter(|_| value.is_none()).cloned(),
                chance,
                value,
                preview: view.preview(act),
                fallback: tiles::fallback(plans),
                chain: chain.clone(),
                ambiguous: plans.len() > 1,
                selected: view.focus == Some(act),
                follows: view.follows.contains(&act),
                select: EncounterAction::FocusAct(Some(act)),
                name: Some((view.key.clone(), act)),
                scale,
            },
            cx,
        )
    }

    /// Text of the chart with the names of this script's numbers.
    pub(super) fn chart_text(&self, view: &TreeView<'_>, text: &str) -> String {
        let book = &self.inspector.labels.book;
        let named = book.render_own(&view.scope, text).text;
        let told = after_attack(&named, view.tree).unwrap_or(named);
        book.render_listed(&view.scope, &told).text
    }

    fn tree_node(
        &self,
        view: &TreeView<'_>,
        (index, node): (usize, &Node),
        lit: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let title = view.script.title;
        let (x, y, w, h) = node.rect;
        let text = node.text.clone();
        let tooltip = match &node.detail {
            Some(detail) => format!("{text} · {detail}"),
            None if text == node.raw => text.clone(),
            None => format!("{text}\n{}", node.raw),
        };
        let place = node.place;
        let cause = node.special.and_then(|index| {
            let special = view.tree.specials.get(index)?;
            Some(special.cause.clone())
        });
        let boxed = matches!(node.level, Level::First | Level::Special);
        let question = node.level == Level::Question;
        let grab = |d: Stateful<Div>| {
            d.cursor_pointer()
                .hover(|s| s.bg(BORDER.rgb()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseDownEvent, _, cx| {
                        this.grab_graph(e);
                        cx.stop_propagation();
                    }),
                )
        };
        div()
            .id(SharedString::from(format!("tree-node-{index}")))
            .absolute()
            .left(px(x * scale))
            .top(px(y * scale))
            .w(px(w * scale))
            .h(px(h * scale))
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded(px(if boxed { 8. } else { 4. } * scale))
            .text_size(px(13. * scale))
            .line_height(px(LINE_HEIGHT * scale))
            .when(question, |d| {
                d.text_center()
                    .whitespace_nowrap()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(TEXT.rgb())
            })
            .when(boxed, |d| d.px(px(10. * scale)).bg(SURFACE.rgb()))
            .when(!boxed && !question, |d| {
                d.text_color(rgb(if lit { ACCENT.get() } else { TEXT.get() }))
            })
            .child(div().w_full().min_w_0().child(text))
            .when(!question && !node.text.is_empty(), |d| {
                d.tooltip(move |window, cx| crate::app::widgets::tip(tooltip.clone(), window, cx))
            })
            .when_some(place, |d, place| {
                grab(d).on_click(cx.listener(move |this, _, _, cx| {
                    let player = &mut this.inspector.encounters[title].player;
                    player.angle = place.angle.unwrap_or(player.angle);
                    player.distance = place.distance.unwrap_or(player.distance);
                    cx.notify();
                }))
            })
            .when_some(cause, |d, cause| {
                grab(d).on_click(cx.listener(move |this, _, _, cx| {
                    let encounter = &mut this.inspector.encounters[title];
                    let player = &mut encounter.player;
                    let mut assumed = Situation {
                        numbers: std::mem::take(&mut player.memory),
                        flags: std::mem::take(&mut player.flags),
                        ..Situation::default()
                    };
                    cause.apply(&mut assumed);
                    (player.memory, player.flags) = (assumed.numbers, assumed.flags);
                    encounter.tree.part = Part::default();
                    cx.notify();
                }))
            })
            .context_menu(self.symbol_menu(view.scope.clone(), node.raw.clone(), cx))
            .into_any_element()
    }

    /// An attack and what may follow it.
    fn tree_steps_tile(
        &self,
        view: &TreeView<'_>,
        id: String,
        (steps, chance): (&Arc<[Step]>, Option<f64>),
        (look, scale): (tiles::Look, f32),
        cx: &Context<Self>,
    ) -> AnyElement {
        let ScriptRef { title, data, .. } = view.script;
        let outcome = [Outcome {
            chance: 1.,
            steps: steps.to_vec(),
        }];
        let chain = view.pictures.chain(data, &outcome[0]);
        let first = view.pictures.of(data, &outcome[0]).first().copied();
        let label = self.steps_words(title, data, &outcome[0]);
        let playing = self.inspector.encounters[title].playback.animation;
        self.act_tile(
            title,
            data,
            tiles::Tile {
                value: None,
                id,
                look,
                label,
                number: String::new(),
                since: None,
                chance,
                preview: chain.clone(),
                fallback: tiles::fallback(&outcome),
                selected: first.is_some() && playing == first,
                chain,
                ambiguous: false,
                follows: false,
                select: match first {
                    Some(first) => EncounterAction::Attack(first),
                    None => EncounterAction::FocusAct(None),
                },
                name: None,
                scale,
            },
            cx,
        )
    }

    /// What an outcome is called: its attacks, else the goal that moves it.
    fn steps_words(&self, title: Title, data: &Arc<EnemyData>, outcome: &Outcome) -> String {
        match attacks_of(outcome) {
            attacks if attacks.is_empty() => tiles::fallback(std::slice::from_ref(outcome)),
            attacks => self.attack_words(title, data, &attacks),
        }
    }

    /// Where it picks no act.
    fn tree_wait_tile(does: &'static str, chance: f64, scale: f32) -> Div {
        row()
            .size_full()
            .px(px(8. * scale))
            .gap(px(6. * scale))
            .rounded(px(8. * scale))
            .bg(SURFACE.rgb())
            .text_size(px(12. * scale))
            .text_color(MUTED.rgb())
            .child(div().flex_1().child(does))
            .child(percent(chance))
    }

    /// What a chip says, and whether it has a picture.
    fn chip_name(&self, view: &TreeView<'_>, what: &What) -> (String, bool) {
        let ScriptRef { title, data, .. } = view.script;
        match what {
            What::Act(act) => {
                let name = self.words_beside_act(view.script, view.tree, &view.key, *act);
                let since = view
                    .since
                    .get(act)
                    .map_or(String::new(), |hp| format!("  {hp}"));
                let name = format!("A{act} {name}{since}");
                (name, !view.preview(*act).is_empty())
            }
            What::Nothing(idle) => (idle.map_or(NO_ACT, Idle::label).into(), false),
            What::Steps(steps) => {
                let outcome = Outcome {
                    chance: 1.,
                    steps: steps.to_vec(),
                };
                let name = self.steps_words(title, data, &outcome);
                (name, !view.pictures.of(data, &outcome).is_empty())
            }
        }
    }

    fn tree_chart(
        &mut self,
        view: &TreeView<'_>,
        geometry: &Arc<Geometry>,
        (camera, size): (graph::Camera, [f32; 2]),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let player = &self.inspector.encounters[view.script.title].player;
        let (angle, distance) = (player.angle, player.distance);
        let here: Vec<&geometry::Row> = (geometry.rows.iter())
            .filter(|row| row.contains(angle, distance))
            .collect();
        let lit: Vec<usize> = here.iter().flat_map(|row| row.path.clone()).collect();
        let accent = ACCENT.get();
        let scale = camera.scale;
        let mut chart = div()
            .relative()
            .w(px(geometry.size[0] * scale))
            .h(px(geometry.size[1] * scale));
        for (x, y, w, h) in here.iter().map(|row| row.rect) {
            chart = chart.child(
                div()
                    .absolute()
                    .left(px(x * scale))
                    .top(px(y * scale))
                    .w(px(w * scale))
                    .h(px(h * scale))
                    .rounded(px(10. * scale))
                    .bg(rgba((accent << 8) | 0x1c)),
            );
        }
        chart = chart.child(connectors(geometry.clone(), lit.clone(), accent, scale));
        for (index, node) in geometry.nodes.iter().enumerate() {
            if self.graph_visible(&camera, node.rect) {
                let lit = lit.contains(&index);
                chart = chart.child(self.tree_node(view, (index, node), lit, scale, cx));
            }
        }
        // What it does now, where you are if it does it there.
        let now = self.inspector.encounters[view.script.title].now;
        let now = now.and_then(|now| Some((now.act?, now.running)));
        let does = |pick: &geometry::Pick| {
            now.is_some_and(|(now, _)| matches!(pick.what, What::Act(act) if act == now))
        };
        let around = |pick: &geometry::Pick| here.iter().any(|row| row.holds(pick.rect));
        let only_here = geometry.picks.iter().any(|pick| does(pick) && around(pick));
        for (i, pick) in geometry.picks.iter().enumerate() {
            if !self.graph_visible(&camera, pick.rect) {
                continue;
            }
            let (x, y, w, h) = pick.rect;
            let look = pick.look;
            let tile = match &pick.what {
                What::Act(act) => {
                    let id = format!("pick-{i}");
                    self.tree_act_tile(view, id, (*act, pick.chance), None, (look, scale), cx)
                }
                What::Nothing(idle) => {
                    let chance = pick.chance.unwrap_or(1.);
                    let does = idle.map_or(NO_ACT, Idle::label);
                    Self::tree_wait_tile(does, chance, scale).into_any_element()
                }
                What::Steps(steps) => {
                    let id = format!("follow-{i}");
                    self.tree_steps_tile(view, id, (steps, pick.chance), (look, scale), cx)
                }
            };
            chart = chart.child(
                div()
                    .absolute()
                    .left(px(x * scale))
                    .top(px(y * scale))
                    .w(px(w * scale))
                    .h(px(h * scale))
                    .child(tile)
                    .when(does(pick) && (around(pick) || !only_here), |d| {
                        let running = now.is_some_and(|(_, running)| running);
                        let tint = if running { 0x58 } else { 0x28 };
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(px(8. * scale))
                                .bg(rgba((accent << 8) | tint)),
                        )
                    }),
            );
        }
        self.graph_surface(camera, size, chart.into_any_element(), cx)
    }

    /// The chart's tree if it is built, with the script it belongs to.
    pub(super) fn fight_tree(
        &mut self,
        context: FeatureContext,
        script: ScriptRef<'_>,
        cx: &mut Context<Self>,
    ) -> Option<(Arc<Tree>, String)> {
        let tree = self.tree_for(script, cx)?;
        let key = self.act_key(context.game, script.data, script.get().battle_id);
        Some((tree, key))
    }

    pub(super) fn tree_view(
        &mut self,
        context: FeatureContext,
        script: ScriptRef<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let Some(script) = self.script_with_acts(script) else {
            return column()
                .p_4()
                .child(card_title("No act table in this script"))
                .into_any_element();
        };
        let Some((tree, key)) = self.fight_tree(context, script, cx) else {
            return column()
                .p_4()
                .child(muted("Reading the fight…"))
                .into_any_element();
        };
        if tree.states.is_empty() {
            return column()
                .p_4()
                .child(muted("No attacks found in its script"))
                .into_any_element();
        }
        let title = script.title;
        let encounter = &self.inspector.encounters[title];
        let hp = encounter.player.boss_hp;
        let source = encounter
            .tree
            .cache
            .as_ref()
            .expect("loaded tree")
            .0
            .clone();
        let window_id = window.window_handle().window_id();
        let parts = self.chart_parts(title, &source, hp, &tree);
        let state = &mut self.inspector.encounters[title].tree;
        if !parts.iter().any(|(part, _)| *part == state.part) {
            state.part = parts.first().map(|(part, _)| *part).unwrap_or_default();
        }
        let part = state.part;
        // The rest of the fight is lists, not questions.
        let is_tree = self.inspector.look == Look::Tree && matches!(part, Part::State(_));
        let (shape, chart) = match is_tree {
            true => (Shape::Columns, "columns"),
            false => (Shape::Rows, "tree"),
        };
        let view_key = format!("{chart}/{source}/{hp}/{part:?}/{window_id:?}");
        let width = (self.graph_width(&view_key) - 24.).round();
        let focus = self.focused_act(title, &tree);
        let view = TreeView::new(script, &tree, key, focus, self.inspector.pictures);
        let known = (self.acts.changes, Arc::as_ptr(script.data));
        let geometry_key = format!("{source}/{hp}/{width}/{part:?}/{shape:?}/{known:?}");
        let known = (self.inspector.encounters[title].tree.geometry)
            .get(&geometry_key)
            .cloned();
        let geometry = known.unwrap_or_else(|| {
            let words = geometry::Words {
                chip: &|what| self.chip_name(&view, what),
                text: &|text| self.chart_text(&view, text),
            };
            let geometry = Arc::new(Geometry::new(&tree, hp, width, (part, shape), words));
            (self.inspector.encounters[title].tree.geometry).insert(geometry_key, geometry.clone());
            geometry
        });
        let shows_circle = part != Part::Specials
            && self.inspector.encounters[title].tree.circle != position::Shown::Hidden;
        let floats = shows_circle && !self.attack_is_beside(title, window);
        // The last rows can be moved out from under what lies over the chart.
        let over = match floats {
            true => self.inspector.encounters[title].tree.circle.size(width),
            false => LEGEND,
        };
        let size = [geometry.size[0], geometry.size[1] + over + 12.];
        let camera = self.graph_camera(view_key.clone(), size, cx);
        let follows = self.inspector.live && self.inspector.encounters[title].now.is_some();
        if follows || self.inspector.encounters[title].tree.reveal {
            let player = &self.inspector.encounters[title].player;
            let (angle, distance) = (player.angle, player.distance);
            let mut rows = geometry.rows.iter();
            let row = rows.find(|row| row.contains(angle, distance));
            let rect = row.map(|row| row.rect);
            let state = &self.inspector.encounters[title].tree;
            // While it follows a fight, only when you get to another row.
            if state.reveal || state.revealed != rect {
                // Above the legend, not under it.
                let done = rect
                    .is_none_or(|(x, y, w, h)| self.graph_reveal(&view_key, (x, y, w, h + LEGEND)));
                let state = &mut self.inspector.encounters[title].tree;
                state.reveal = !done;
                state.revealed = rect;
            }
        }
        let chart = self.tree_chart(&view, &geometry, (camera, size), cx);
        let circle = floats.then(|| self.position_circle(&view, width, cx));
        column()
            .size_full()
            .when(tree.incomplete, |c| {
                c.child(muted("Incomplete branches").text_size(px(11.)).px_2())
            })
            .when(parts.len() > 1, |c| {
                c.child(self.part_tabs(&view, &parts, part, cx))
            })
            .children(self.trigger_tile(&view, part, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(chart)
                    .child(self.chart_legend(title, width >= 560., cx))
                    .children(circle),
            )
            .into_any_element()
    }

    /// What makes the boss go on like this, to see what it looks like.
    fn trigger_tile(&self, view: &TreeView<'_>, part: Part, cx: &Context<Self>) -> Option<Div> {
        let Part::State(index) = part else {
            return None;
        };
        let animation = u64::from(trigger(view.tree.states.get(index)?, view.tree)?);
        let ScriptRef { title, data, .. } = view.script;
        let label = self.attack_words(title, data, &[animation]);
        let width = chip_width(&(label.clone(), true), false);
        let tile = tiles::Tile {
            id: format!("trigger-{animation}"),
            look: tiles::Look::Chip,
            fallback: label.clone(),
            label,
            number: String::new(),
            since: None,
            chance: None,
            value: None,
            preview: vec![animation],
            chain: vec![animation],
            ambiguous: false,
            selected: self.inspector.encounters[title].playback.animation == Some(animation),
            follows: false,
            select: EncounterAction::Attack(animation),
            name: None,
            scale: 1.,
        };
        let tile = self.act_tile(title, data, tile, cx);
        let tile = div().w(px(width)).h(px(tiles::CHIP)).child(tile);
        Some(
            row()
                .flex_shrink_0()
                .gap_2()
                .px_3()
                .pb_1p5()
                .child(muted("After"))
                .child(tile),
        )
    }

    /// The parts of the fight, kept as long as the tree and the HP are.
    fn chart_parts(&mut self, title: Title, source: &str, hp: f32, tree: &Tree) -> Parts {
        let state = &mut self.inspector.encounters[title].tree;
        let key = format!("{source}/{hp}");
        match &state.parts {
            Some((known, parts)) if *known == key => parts.clone(),
            _ => {
                let parts: Parts = geometry::parts(tree, hp).into();
                state.parts = Some((key, parts.clone()));
                parts
            }
        }
    }

    /// The usual fight, what it does when something is so, and the rest.
    fn part_tabs(
        &self,
        view: &TreeView<'_>,
        parts: &Parts,
        shown: Part,
        cx: &Context<Self>,
    ) -> Div {
        let title = view.script.title;
        let menus = parts.iter().enumerate().map(|(index, (part, text))| {
            let part = *part;
            let menu = self.symbol_menu(view.scope.clone(), text.clone(), cx);
            let text = geometry::brief(&self.chart_text(view, text));
            // A button keeps the right click to itself.
            let tab = Button::new(SharedString::from(format!("chart-part-{index}")))
                .label(text)
                .small()
                .ghost()
                .selected(part == shown)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.inspector.encounters[title].tree.part = part;
                    cx.notify();
                }));
            div()
                .id(SharedString::from(format!("chart-part-menu-{index}")))
                .child(tab)
                .context_menu(menu)
        });
        row()
            .flex_shrink_0()
            .flex_wrap()
            .gap_1()
            .px_3()
            .py_1p5()
            .children(menus)
    }

    /// What the dots mean.
    fn chart_legend(&self, title: Title, words: bool, cx: &Context<Self>) -> AnyElement {
        use position::Shown;
        let hidden = self.inspector.encounters[title].tree.circle == Shown::Hidden;
        let circle = Button::new("chart-circle")
            .icon(icon("person"))
            .tooltip(if hidden {
                "Show the circle"
            } else {
                "Hide the circle"
            })
            .xsmall()
            .ghost()
            .on_click(cx.listener(move |this, _, _, cx| {
                let circle = &mut this.inspector.encounters[title].tree.circle;
                *circle = if hidden { Shown::Small } else { Shown::Hidden };
                cx.notify();
            }));
        (tiles::legend(words).child(circle))
            .absolute()
            .left_3()
            .bottom_3()
            .occlude()
            .into_any_element()
    }

    /// The selected act, if this fight has it.
    pub(super) fn focused_act(&self, title: Title, tree: &Tree) -> Option<u32> {
        let focus = self.inspector.encounters[title].tree.focus;
        focus.filter(|act| tree.acts.contains_key(act))
    }
}

impl<'a> TreeView<'a> {
    pub(super) fn new(
        script: ScriptRef<'a>,
        tree: &'a Tree,
        key: String,
        focus: Option<u32>,
        pictures: Pictures,
    ) -> Self {
        let next = focus.and_then(|act| tree.acts.get(&act));
        Self {
            script,
            tree,
            scope: script.act_scope(),
            key,
            focus,
            pictures,
            since: acts_since(tree),
            follows: next
                .map(|node| node.next.iter().map(|(act, _)| *act).collect())
                .unwrap_or_default(),
        }
    }

    /// The animations that show an act.
    fn preview(&self, act: u32) -> Vec<u64> {
        let plans = self.tree.acts.get(&act).map(|node| node.plan.as_slice());
        let source = self.script.get().acts.iter().find(|a| a.number == act);
        let attacks: Vec<u32> = (source.into_iter().flat_map(|source| &source.attacks))
            .map(|attack| attack.animation)
            .filter(|id| {
                self.pictures.moves || !veyveytool_inspector::movement::is_step(u64::from(*id))
            })
            .collect();
        let plans = plans.unwrap_or_default().iter();
        let shown = plans.map(|plan| self.pictures.of(self.script.data, plan));
        collect_preview_animations(shown, &attacks)
    }
}

/// For acts that only come below some HP: that HP.
fn acts_since(tree: &Tree) -> HashMap<u32, String> {
    let mut highest: HashMap<u32, f32> = HashMap::new();
    for phase in tree.states.iter().flat_map(|state| &state.phases) {
        let first = phase.first.iter().filter_map(|first| first.act);
        let ranges = phase.sides.iter().flat_map(|side| &side.ranges);
        let acts = ranges.flat_map(|range| range.acts.iter().map(|(act, _)| *act));
        for act in first.chain(acts) {
            let hp = highest.entry(act).or_default();
            *hp = hp.max(phase.hp_to);
        }
    }
    (highest.into_iter())
        .filter(|(_, hp)| *hp < 1.)
        .map(|(act, hp)| (act, format!("≤ {}", percent(hp.into()))))
        .collect()
}

/// HP ranges the fight differs in, from full health down.
pub(super) fn hp_phases(tree: &Tree) -> Vec<Phase> {
    let phases = || tree.states.iter().flat_map(|state| &state.phases);
    let mut cuts: Vec<f32> = phases().flat_map(|p| [p.hp_from, p.hp_to]).collect();
    cuts.sort_by(f32::total_cmp);
    cuts.dedup();
    let phase = |hp_from, hp_to| Phase {
        hp_from,
        hp_to,
        first: Vec::new(),
        sides: Vec::new(),
    };
    let full = phases().any(|p| p.hp_from >= 1.).then(|| phase(1., 1.));
    let between = cuts.windows(2).rev().map(|cut| phase(cut[0], cut[1]));
    full.into_iter().chain(between).collect()
}

#[cfg(test)]
mod tests {
    use super::{Outcome, Phase, Step, Tree, collect_preview_animations, hp_phases, ways_of};
    use veyveytool_inspector::fight::State;

    #[test]
    fn phases_are_told_by_the_attack_that_starts_them() {
        let tree = Tree {
            starts: [(16200, vec![3024]), (7, vec![3000, 3001])].into(),
            ..Tree::default()
        };
        let named = |text| super::after_attack(text, &tree);
        assert_eq!(
            named("When it has special effect 16200").as_deref(),
            Some("After 3024")
        );
        assert_eq!(
            named("When not (it has special effect 16200) and you are guarding").as_deref(),
            Some("Before 3024 and you are guarding")
        );
        assert_eq!(
            named("First, until it has special effect 16200").as_deref(),
            Some("First, until it did 3024")
        );
        assert_eq!(named("When it has special effect 7"), None);
        assert_eq!(
            named("HP ≤ 80% and it has no special effect 16200 or it has special effect 7")
                .as_deref(),
            Some("HP ≤ 80% and it has not done 3024 or it has special effect 7")
        );
        assert_eq!(
            named("it has special effect 7 or it has special effect 16200").as_deref(),
            Some("it has special effect 7 or it did 3024")
        );
        assert_eq!(named("Usually"), None);
    }

    #[test]
    fn hp_phases_cover_every_difference_from_full_health_down() {
        let phase = |hp_from, hp_to| Phase {
            hp_from,
            hp_to,
            first: vec![],
            sides: vec![],
        };
        let state = |phases| State {
            when: vec![],
            phases,
        };
        let labels = |states| {
            let tree = Tree {
                states,
                ..Default::default()
            };
            hp_phases(&tree)
                .iter()
                .map(Phase::label)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(vec![state(vec![phase(0., 1.)])]), ["Whole fight"]);
        assert_eq!(
            labels(vec![
                state(vec![phase(0.65, 1.), phase(0., 0.65)]),
                state(vec![phase(0.3, 1.)]),
            ]),
            ["Above 65% HP", "30% to 65% HP", "Below 30% HP"]
        );
        assert_eq!(
            labels(vec![state(vec![phase(1., 1.), phase(0., 1.)])]),
            ["Full HP", "Whole fight"]
        );
    }

    #[test]
    fn an_act_that_steps_to_either_side_has_two_ways() {
        let step = |anim| Outcome {
            chance: 0.5,
            steps: vec![Step::Move {
                goal: "SpinStep".into(),
                anim: Some(anim),
            }],
        };
        let walk = Outcome {
            chance: 0.1,
            steps: vec![Step::Approach {
                stop: Some(2.),
                run_from: None,
                guard: None,
            }],
        };
        let plans = [step(6003), step(6002), step(6003), walk];
        assert_eq!(ways_of(&plans), [vec![6003], vec![6002]]);
    }

    #[test]
    fn collect_preview_animations_deduplicates_preserving_order() {
        assert_eq!(
            collect_preview_animations([vec![3001, 3002, 3001]], &[3002, 3005, 3001]),
            vec![3001, 3002, 3005]
        );
    }
}
