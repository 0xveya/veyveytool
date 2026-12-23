//! The AI pane's "Behavior tree" mode: the whole fight as a move tree, like a
//! hand-made chart. Its HP phase, then where you are around it, then how
//! far, then the acts it picks with their weights. Each act plays with ▶.
//! Clicking an act shows what it does (attacks, cooldown) and which acts
//! can follow it, which are highlighted in the tree.
use super::*;
use gpui::component::menu::ContextMenuExt as _;
use veyveytool_inspector::Situation;
use veyveytool_inspector::fight::{Outcome, Step, Tree, human};

/// Tree connector color.
const LINE: u32 = 0x3a3842;

#[derive(Default)]
pub(super) struct State {
    /// The tree's key, then the tree once it is built.
    pub cache: Option<(String, Option<Arc<Tree>>)>,
    /// The selected act.
    pub focus: Option<u32>,
    request: u64,
    geometry: HashMap<String, Arc<Geometry>>,
}

impl State {
    pub fn clear(&mut self) {
        self.cache = None;
        self.geometry.clear();
    }
}

fn percent(p: f64) -> String {
    let v = p * 100.0;
    if v > 0.0 && v < 1.0 {
        "<1%".into()
    } else {
        format!("{:.0}%", v.round())
    }
}

fn anims(outcome: &Outcome) -> Vec<u64> {
    outcome
        .steps
        .iter()
        .filter_map(Step::animation)
        .map(u64::from)
        .collect()
}

/// Steps a player sees (memory writes are bookkeeping).
fn visible(outcome: &Outcome) -> Vec<&Step> {
    outcome
        .steps
        .iter()
        .filter(|s| !s.is_bookkeeping())
        .collect()
}

/// Deduplicated animation IDs for an act's thumbnail preview, preserving
/// first-seen order across its evaluated plans and static script attacks.
fn collect_preview_animations(plans: &[Outcome], script_attacks: &[u32]) -> Vec<u64> {
    let mut preview: Vec<u64> = plans
        .iter()
        .flat_map(|outcome| &outcome.steps)
        .filter_map(Step::animation)
        .map(u64::from)
        .collect();
    preview.extend(script_attacks.iter().copied().map(u64::from));
    let mut seen = std::collections::BTreeSet::new();
    preview.retain(|animation| seen.insert(*animation));
    preview
}

fn active_cooldowns(cooldowns: &[String]) -> Vec<&str> {
    cooldowns
        .iter()
        .filter(|c| !c.contains("within 0s"))
        .map(String::as_str)
        .collect()
}

fn tree_connectors(geometry: Arc<Geometry>, scale: f32) -> AnyElement {
    canvas(
        move |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            for (from, to) in &geometry.lines {
                let at = |p: [f32; 2]| {
                    point(
                        bounds.origin.x + px(p[0] * scale),
                        bounds.origin.y + px(p[1] * scale),
                    )
                };
                let mut line = PathBuilder::stroke(px(scale));
                line.move_to(at(*from));
                let middle = (from[0] + to[0]) / 2.;
                line.line_to(at([middle, from[1]]));
                line.line_to(at([middle, to[1]]));
                line.line_to(at(*to));
                if let Ok(path) = line.build() {
                    window.paint_path(path, rgb(LINE));
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

#[derive(Clone, Copy)]
enum Level {
    Neutral,
    Phase,
    Position,
    Distance,
}

struct Condition {
    rect: graph::Rect,
    text: String,
    level: Level,
}

struct Geometry {
    labels: Vec<Condition>,
    picks: Vec<(graph::Rect, u32, f64)>,
    lines: Vec<([f32; 2], [f32; 2])>,
    size: [f32; 2],
}

impl Geometry {
    fn label(&mut self, x: f32, y: f32, text: String, level: Level) -> graph::Rect {
        let rect = (x, y + 34., 170., 44.);
        self.labels.push(Condition { rect, text, level });
        rect
    }

    fn connect(&mut self, parent: graph::Rect, child: graph::Rect) {
        self.lines.push((
            [parent.0 + parent.2, parent.1 + parent.3 / 2.],
            [child.0, child.1 + child.3 / 2.],
        ));
    }

    fn new(tree: &Tree) -> Self {
        let mut out = Self {
            labels: Vec::new(),
            picks: Vec::new(),
            lines: Vec::new(),
            size: [0.; 2],
        };
        let mut y = 0.;
        if let Some(act) = tree.opener {
            let root = out.label(0., y, "Opener".into(), Level::Neutral);
            let card = (210., y, tiles::SIZE, tiles::SIZE);
            out.picks.push((card, act, 1.));
            out.connect(root, card);
            y += 136.;
        }
        let shift = if tree.states.len() > 1 { 210. } else { 0. };
        for state in &tree.states {
            let root =
                (tree.states.len() > 1).then(|| out.label(0., y, state.label(), Level::Neutral));
            for phase in &state.phases {
                let hp = out.label(shift, y, phase.label(), Level::Phase);
                if let Some(root) = root {
                    out.connect(root, hp);
                }
                for side in &phase.sides {
                    let text = if side.degrees() == "all around" {
                        side.label()
                    } else {
                        format!("{} ({})", side.label(), side.degrees())
                    };
                    let angle = out.label(shift + 210., y, text, Level::Position);
                    out.connect(hp, angle);
                    for range in &side.ranges {
                        let distance = out.label(shift + 420., y, range.label(), Level::Distance);
                        out.connect(angle, distance);
                        let start = shift + 630.;
                        for (index, (act, chance)) in range.acts.iter().enumerate() {
                            let column = index % 3;
                            let row = index / 3;
                            let card = (
                                start + column as f32 * 124.,
                                y + row as f32 * 136.,
                                tiles::SIZE,
                                tiles::SIZE,
                            );
                            out.picks.push((card, *act, *chance));
                            if column == 0 {
                                out.connect(distance, card);
                            } else {
                                let bus_y = card.1 - 10.;
                                let bus_x = start - 16.;
                                let parent_y = distance.1 + distance.3 / 2.;
                                out.lines
                                    .push(([distance.0 + distance.2, parent_y], [bus_x, parent_y]));
                                out.lines.push(([bus_x, parent_y], [bus_x, bus_y]));
                                out.lines
                                    .push(([bus_x, bus_y], [card.0 + card.2 / 2., bus_y]));
                                out.lines.push((
                                    [card.0 + card.2 / 2., bus_y],
                                    [card.0 + card.2 / 2., card.1],
                                ));
                            }
                        }
                        y += range.acts.len().div_ceil(3) as f32 * 136.;
                        if range.acts.is_empty() || range.none > 0.01 {
                            let wait = out.label(
                                shift + 630.,
                                y,
                                format!("Wait / reposition · {}", percent(range.none)),
                                Level::Distance,
                            );
                            out.connect(distance, wait);
                            y += 88.;
                        }
                        y += 12.;
                    }
                    y += 12.;
                }
                y += 12.;
            }
        }
        out.size = [shift + 1002., y + 12.];
        out
    }
}

impl Desktop {
    /// The follow-ups of one watched effect, by distance, with the
    /// follow-ups' own follow-ups nested under them.
    #[allow(clippy::too_many_arguments)]
    fn combo_view(
        &self,
        tree: &Tree,
        source: (Title, &EnemyData),
        effect: i64,
        within: Option<&[usize]>,
        path: &mut Vec<i64>,
        id: String,
        cx: &Context<Self>,
    ) -> AnyElement {
        let depth = path.len();
        let mut out = column().gap_1().when(depth > 0, |c| {
            c.ml(px(10.)).pl_2().border_l_1().border_color(rgb(LINE))
        });
        if path.contains(&effect) || depth > 3 {
            return out
                .child(muted("(repeats)").text_size(px(10.5)))
                .into_any_element();
        }
        path.push(effect);
        // Nested chains only show the states their parent applies to.
        let shown = tree.combos.iter().filter(|c| {
            c.effect == effect && within.is_none_or(|w| c.states.iter().any(|s| w.contains(s)))
        });
        for (ci, combo) in shown.enumerate() {
            if tree.states.len() > 1 && within.is_none() {
                let states = combo
                    .states
                    .iter()
                    .map(|i| tree.states[*i].label())
                    .collect::<Vec<_>>()
                    .join(" / ");
                out = out.child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(ATTACK))
                        .child(states),
                );
            }
            for (ri, range) in combo.ranges.iter().enumerate() {
                let mut chips = row().gap_2().flex_wrap();
                for (oi, outcome) in range.outcomes.iter().enumerate() {
                    let chain = anims(outcome);
                    if chain.is_empty() {
                        chips = chips.child(
                            muted(format!("nothing {}", percent(outcome.chance)))
                                .text_size(px(11.)),
                        );
                    } else {
                        let animation = chain[0];
                        chips = chips.child(self.act_tile(
                            source.0,
                            source.1,
                            tiles::Tile {
                                id: format!("{id}-{ci}-{ri}-{oi}"),
                                label: format!("a{animation}"),
                                probability: Some(percent(outcome.chance)),
                                preview: chain.clone(),
                                fallback: tiles::fallback(std::slice::from_ref(outcome)),
                                chain: chain.clone(),
                                ambiguous: false,
                                play: None,
                                selected: false,
                                follows: true,
                                select: InspectorAction::PlaySequence(chain),
                                name: None,
                                scale: 1.,
                            },
                            cx,
                        ));
                    }
                }
                out = out.child(
                    column()
                        .gap_1()
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .border_1()
                                .border_color(rgb(LINE))
                                .rounded_sm()
                                .text_size(px(11.))
                                .text_color(rgb(TEXT))
                                .child(range.label()),
                        )
                        .child(
                            div()
                                .ml_2()
                                .pl_2()
                                .border_l_1()
                                .border_color(rgb(LINE))
                                .child(chips),
                        ),
                );
                // Chains: what the follow-ups watch for next.
                let mut next: Vec<i64> = Vec::new();
                for o in &range.outcomes {
                    for s in &o.steps {
                        if let Step::Observe(e) = s
                            && !next.contains(e)
                            && tree.combos.iter().any(|c| c.effect == *e)
                        {
                            next.push(*e);
                        }
                    }
                }
                for e in next {
                    out = out.child(self.combo_view(
                        tree,
                        source,
                        e,
                        Some(&combo.states),
                        path,
                        format!("{id}-{ci}-{ri}-{e}"),
                        cx,
                    ));
                }
            }
        }
        path.pop();
        out.into_any_element()
    }

    /// The fight tree, built in the background (a second for big scripts).
    fn tree_for(
        &mut self,
        title: Title,
        data: &EnemyData,
        script: usize,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Tree>> {
        let fight = self.fight_for(title, data, script);
        // HP, angle and distance are swept; memory and assumptions apply.
        let base = Situation {
            numbers: self.inspector.player.memory.clone(),
            flags: self.inspector.player.flags.clone(),
            ..Situation::default()
        };
        let key = format!(
            "{}/{base:?}",
            self.inspector.source_key(title, data, script)
        );
        if let Some((k, tree)) = &self.inspector.tree.cache
            && *k == key
        {
            return tree.clone();
        }
        self.inspector.tree.request += 1;
        let request = self.inspector.tree.request;
        let generation = self.inspector.generation;
        let encounter = data.enemy.id;
        self.inspector.tree.cache = Some((key.clone(), None));
        cx.spawn(async move |this, cx| {
            let tree = cx
                .background_executor()
                .spawn(async move { fight.tree(&base) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.tree.request != request
                    || this.inspector.generation != generation
                    || this.inspector.enemies.selected.get(&title) != Some(&encounter)
                {
                    return;
                }
                if let Some((k, slot)) = &mut this.inspector.tree.cache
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

    fn resolve_tree_script(
        &mut self,
        title: Title,
        data: &EnemyData,
        script_index: usize,
    ) -> Option<usize> {
        if self.fight_for(title, data, script_index).has_activate() {
            Some(script_index)
        } else {
            (0..data.scripts.len()).find(|i| self.fight_for(title, data, *i).has_activate())
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tree_act_tile(
        &self,
        title: Title,
        data: &EnemyData,
        script: &veyveytool_inspector::Script,
        tree: &Tree,
        key: &str,
        focus: Option<u32>,
        follows: &[u32],
        id: String,
        act: u32,
        chance: f64,
        scale: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let selected = focus == Some(act);
        let follow = follows.contains(&act);
        let chain: Vec<u64> = tree
            .acts
            .get(&act)
            .and_then(|n| n.plan.first())
            .map(anims)
            .unwrap_or_default();
        let plans = tree
            .acts
            .get(&act)
            .map(|node| node.plan.as_slice())
            .unwrap_or_default();
        let script_attacks: Vec<u32> = script
            .acts
            .iter()
            .find(|source| source.number == act)
            .map(|source| {
                source
                    .attacks
                    .iter()
                    .map(|attack| attack.animation)
                    .collect()
            })
            .unwrap_or_default();
        let preview = collect_preview_animations(plans, &script_attacks);
        self.act_tile(
            title,
            data,
            tiles::Tile {
                id: format!("tree-act-{id}"),
                label: format!("Act {act}"),
                probability: Some(percent(chance)),
                preview,
                fallback: tiles::fallback(plans),
                chain,
                play: None,
                ambiguous: tree.acts.get(&act).is_some_and(|node| node.plan.len() > 1),
                selected,
                follows: follow,
                select: InspectorAction::FocusAct(if selected { None } else { Some(act) }),
                name: Some((key.to_owned(), act)),
                scale,
            },
            cx,
        )
        .into_any_element()
    }

    fn tree_condition_node(
        &self,
        index: usize,
        condition: &Condition,
        scope: &veyveytool_labels::Scope,
        scale: f32,
        accent: u32,
        cx: &Context<Self>,
    ) -> Div {
        let (x, y, w, h) = condition.rect;
        let border = match condition.level {
            Level::Neutral => BORDER_STRONG,
            Level::Phase => accent,
            Level::Position => DECISION,
            Level::Distance => LINE,
        };
        row()
            .absolute()
            .left(px(x * scale))
            .top(px(y * scale))
            .w(px(w * scale))
            .h(px(h * scale))
            .items_center()
            .gap(px(8. * scale))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .px(px(8. * scale))
                    .py(px(5. * scale))
                    .border(px(scale))
                    .border_color(rgb(border))
                    .rounded(px(6. * scale))
                    .bg(rgb(SURFACE))
                    .text_size(px(12. * scale))
                    .line_height(px(17. * scale))
                    .text_color(rgb(TEXT))
                    .child(self.named_text(scope, &condition.text))
                    .id(SharedString::from(format!("tree-condition-{index}")))
                    .tooltip({
                        let raw = condition.text.clone();
                        move |window, cx| {
                            gpui::component::tooltip::Tooltip::new(raw.clone()).build(window, cx)
                        }
                    })
                    .context_menu(self.symbol_menu(scope.clone(), condition.text.clone(), cx)),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn tree_chart(
        &mut self,
        title: Title,
        data: &EnemyData,
        script: &veyveytool_inspector::Script,
        tree: &Tree,
        geometry: &Arc<Geometry>,
        view_key: String,
        scale: f32,
        offset: [f32; 2],
        scope: &veyveytool_labels::Scope,
        key: &str,
        focus: Option<u32>,
        follows: &[u32],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let accent = self.ui.appearance.accent();
        let mut chart = div()
            .relative()
            .w(px(geometry.size[0] * scale))
            .h(px(geometry.size[1] * scale))
            .child(tree_connectors(geometry.clone(), scale));
        for (index, condition) in geometry.labels.iter().enumerate() {
            if !self.inspector.graphs.views[&view_key].visible(condition.rect) {
                continue;
            }
            chart =
                chart.child(self.tree_condition_node(index, condition, scope, scale, accent, cx));
        }
        for (i, ((x, y, w, h), act, chance)) in geometry.picks.iter().enumerate() {
            if !self.inspector.graphs.views[&view_key].visible((*x, *y, *w, *h)) {
                continue;
            }
            chart = chart.child(
                div()
                    .absolute()
                    .left(px(x * scale))
                    .top(px(y * scale))
                    .w(px(w * scale))
                    .h(px(h * scale))
                    .child(self.tree_act_tile(
                        title,
                        data,
                        script,
                        tree,
                        key,
                        focus,
                        follows,
                        format!("pick-{i}"),
                        *act,
                        *chance,
                        scale,
                        cx,
                    )),
            );
        }
        self.graph_surface(
            view_key,
            geometry.size,
            offset,
            chart.into_any_element(),
            cx,
        )
    }

    fn tree_assumptions_bar(
        &self,
        tree: &Tree,
        scope: &veyveytool_labels::Scope,
        cx: &Context<Self>,
    ) -> Div {
        let mut assumptions = row()
            .gap_1()
            .flex_wrap()
            .px_2()
            .child(muted("Assume").text_size(px(11.)));
        for raw in &tree.assumptions {
            let on = self
                .inspector
                .player
                .flags
                .get(raw)
                .copied()
                .unwrap_or(raw.starts_with("IsFinishTimer"));
            let text = human::query(&veyveytool_inspector::fight::expr::expr(&format!(
                "ai:{raw}"
            )))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| raw.clone());
            assumptions = assumptions.child(
                self.chip(
                    format!("tree-flag-{raw}"),
                    self.named_text(scope, &text),
                    InspectorAction::Flag(raw.clone(), !on),
                    on,
                    cx,
                )
                .xsmall()
                .tooltip(raw.clone())
                .context_menu(self.symbol_menu(
                    scope.clone(),
                    format!("ai:{raw}"),
                    cx,
                )),
            );
        }
        assumptions
    }

    fn tree_act_header(
        &mut self,
        context: FeatureContext,
        key: &str,
        act: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let game = context.game;
        let name = self.act_name(game, key, act).map(str::to_owned);
        let mut out = column()
            .gap_1p5()
            .child(
                self.chip(
                    "tree-back",
                    "← Neutral",
                    InspectorAction::FocusAct(None),
                    false,
                    cx,
                )
                .xsmall(),
            )
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .child(
                        card_title(name.clone().unwrap_or_else(|| format!("Act {act:02}")))
                            .text_size(px(14.)),
                    )
                    .child(
                        muted(if name.is_some() {
                            format!("Act {act:02}")
                        } else {
                            String::new()
                        })
                        .text_size(px(12.))
                        .truncate()
                        .flex_1(),
                    )
                    .child(
                        self.button(
                            format!("tree-name-{act}"),
                            "Name",
                            Action::EditAct(key.to_owned(), act),
                            true,
                            cx,
                        )
                        .xsmall(),
                    )
                    .when(game == Game::DarkSouls1, |r| {
                        r.child(
                            self.button(
                                format!("tree-practice-{act}"),
                                "Repeat in game",
                                Action::Ds1Practice(
                                    veyveytool_core::ds1_practice::Action::RepeatAct(Some(act)),
                                ),
                                self.ready() && self.snapshot.game == Some(Game::DarkSouls1),
                                cx,
                            )
                            .xsmall()
                            .tooltip("The boss you target in the game does this act over and over"),
                        )
                    }),
            );
        if let Some(editor) = self.act_editor(context, key, act, window, cx) {
            out = out.child(editor);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn tree_act_outcomes(
        &self,
        game: Game,
        data: &EnemyData,
        scope: &veyveytool_labels::Scope,
        act: u32,
        plans: &[Outcome],
        cx: &Context<Self>,
    ) -> Div {
        let mut out = column()
            .gap_1p5()
            .child(card_title("Attacks").text_size(px(13.)).mt_1());
        for (i, outcome) in plans.iter().take(6).enumerate() {
            let chain = anims(outcome);
            let mut steps = column().gap_0p5();
            let shown = visible(outcome);
            if shown.is_empty() {
                steps = steps.child(muted("Nothing (stays put)").text_size(px(11.5)));
            }
            for (j, step) in shown.into_iter().enumerate() {
                let text = match step {
                    Step::Attack { anim, .. } => self.attack_label(game, data, u64::from(*anim)),
                    other => self.named_text(scope, &other.describe()),
                };
                steps = steps.child(match step.animation() {
                    Some(anim) => row()
                        .id(SharedString::from(format!("tree-step-{act}-{i}-{j}")))
                        .gap_1()
                        .px_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.inspector_action(
                                InspectorAction::Animation(u64::from(anim)),
                                window,
                                cx,
                            )
                        }))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(ATTACK))
                                .child(format!("▶ {text}")),
                        )
                        .child(muted(format!("a{anim}")).text_size(px(10.)))
                        .into_any_element(),
                    None => div()
                        .px_1()
                        .text_size(px(11.5))
                        .text_color(rgb(TEXT))
                        .child(text)
                        .into_any_element(),
                });
            }
            let mut card = column()
                .gap_1()
                .p_1p5()
                .rounded_md()
                .border_1()
                .border_color(rgb(DIVIDER))
                .child(
                    row()
                        .gap_2()
                        .items_center()
                        .child(
                            muted(if plans.len() > 1 {
                                format!("{} of the time", percent(outcome.chance))
                            } else {
                                "Always".into()
                            })
                            .text_size(px(11.))
                            .flex_1(),
                        )
                        .when(!chain.is_empty(), |r| {
                            r.child(
                                self.chip(
                                    format!("tree-chain-{act}-{i}"),
                                    "▶ Play",
                                    InspectorAction::PlaySequence(chain.clone()),
                                    false,
                                    cx,
                                )
                                .xsmall(),
                            )
                        })
                        .children({
                            #[cfg(feature = "viewer3d")]
                            {
                                Some(self.copy_gif_button(
                                    format!("tree-gif-{act}-{i}"),
                                    chain.clone(),
                                    cx,
                                ))
                            }
                            #[cfg(not(feature = "viewer3d"))]
                            {
                                None::<Button>
                            }
                        }),
                )
                .child(steps);
            if i == 0 && plans.len() > 6 {
                card = card.child(
                    muted(format!("{} more ways in At this position", plans.len() - 6))
                        .text_size(px(10.5)),
                );
            }
            out = out.child(card);
        }
        if plans.is_empty() {
            out = out.child(muted("Its act function was not found.").text_size(px(11.)));
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn tree_act_detail(
        &mut self,
        context: FeatureContext,
        title: Title,
        data: &EnemyData,
        script: &veyveytool_inspector::Script,
        tree: &Tree,
        scope: &veyveytool_labels::Scope,
        key: &str,
        act: u32,
        follows: &[u32],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut detail = column()
            .w_full()
            .gap_1p5()
            .p_2()
            .border_l_1()
            .border_color(rgb(DIVIDER));
        let Some(node) = tree.acts.get(&act) else {
            return detail;
        };
        detail = detail.child(self.tree_act_header(context, key, act, window, cx));
        if !node.observes.is_empty() {
            detail = detail.child(card_title("Combo follow-ups").text_size(px(13.)).mt_1());
            for effect in &node.observes {
                let mut path = Vec::new();
                detail = detail.child(self.combo_view(
                    tree,
                    (title, data),
                    *effect,
                    None,
                    &mut path,
                    format!("combo-{act}"),
                    cx,
                ));
            }
        }
        detail = detail.child(card_title("Then").text_size(px(13.)).mt_1());
        if node.next.is_empty() {
            detail = detail.child(muted("Returns to neutral").text_size(px(11.5)));
        } else {
            let sets = node
                .sets
                .iter()
                .map(|(k, v)| self.named_text(scope, &format!("#{k} = {v}")))
                .collect::<Vec<_>>()
                .join(", ");
            detail = detail.child(muted(format!("AI memory: {sets}")).text_size(px(11.5)));
            let mut next = row().gap_2().flex_wrap();
            for (a, c) in node.next.iter().take(8) {
                next = next.child(self.tree_act_tile(
                    title,
                    data,
                    script,
                    tree,
                    key,
                    Some(act),
                    follows,
                    format!("next-{act}-{a}"),
                    *a,
                    *c,
                    1.,
                    cx,
                ));
            }
            detail = detail.child(next);
        }
        detail =
            detail.child(self.tree_act_outcomes(context.game, data, scope, act, &node.plan, cx));
        let cooldown = active_cooldowns(&node.cooldown);
        if !cooldown.is_empty() {
            detail = detail
                .child(muted(format!("Cooldown: {}", cooldown.join("; "))).text_size(px(11.)));
        }
        if !tree.after.is_empty() {
            let text = tree
                .after
                .iter()
                .take(4)
                .map(|o| {
                    let steps = visible(o)
                        .iter()
                        .map(|s| self.named_text(scope, &s.describe()))
                        .collect::<Vec<_>>()
                        .join(" → ");
                    format!(
                        "{} {}",
                        percent(o.chance),
                        if steps.is_empty() {
                            "nothing".into()
                        } else {
                            steps
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ");
            detail = detail.child(muted(format!("After any act: {text}")).text_size(px(11.)));
        }
        detail
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn tree_view(
        &mut self,
        context: FeatureContext,
        title: Title,
        data: &EnemyData,
        script_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let Some(script_index) = self.resolve_tree_script(title, data, script_index) else {
            return column()
                .p_4()
                .child(card_title("No act table in this script"))
                .into_any_element();
        };
        let Some(tree) = self.tree_for(title, data, script_index, cx) else {
            return column()
                .p_4()
                .child(muted("Building the fight tree…"))
                .into_any_element();
        };
        let geometry_key = self
            .inspector
            .tree
            .cache
            .as_ref()
            .expect("loaded tree")
            .0
            .clone();
        let geometry = self
            .inspector
            .tree
            .geometry
            .entry(geometry_key.clone())
            .or_insert_with(|| Arc::new(Geometry::new(&tree)))
            .clone();
        let view_key = format!(
            "tree/{geometry_key}/{:?}",
            window.window_handle().window_id()
        );
        let (scale, offset) = self.graph_camera(&view_key, geometry.size, cx);
        let script = &data.scripts[script_index];
        let scope = labels::scope(title, data, script_index, script.activate());
        let key = self.act_key(context.game, data, script.battle_id);
        let focus = self
            .inspector
            .tree
            .focus
            .filter(|a| tree.acts.contains_key(a));
        let follows: Vec<u32> = focus
            .and_then(|a| tree.acts.get(&a))
            .map(|n| n.next.iter().map(|(a, _)| *a).collect())
            .unwrap_or_default();
        let chart = self.tree_chart(
            title, data, script, &tree, &geometry, view_key, scale, offset, &scope, &key, focus,
            &follows, cx,
        );
        let detail = focus.map(|act| {
            self.tree_act_detail(
                context, title, data, script, &tree, &scope, &key, act, &follows, window, cx,
            )
        });
        let detail_scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-tree-detail-{title:?}"))
            .or_default()
            .clone();
        row()
            .size_full()
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when(tree.incomplete, |c| {
                        c.child(muted("Incomplete branches").text_size(px(11.)).px_2())
                    })
                    .when(!tree.assumptions.is_empty(), |c| {
                        c.child(self.tree_assumptions_bar(&tree, &scope, cx))
                    })
                    .child(div().flex_1().min_h_0().child(chart)),
            )
            .children(detail.map(|detail| {
                div()
                    .id(SharedString::from(format!(
                        "inspector-tree-detail-{title:?}"
                    )))
                    .flex_shrink_0()
                    .w(px(340.))
                    .h_full()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&detail_scroll)
                    .vertical_scrollbar(&detail_scroll)
                    .child(detail)
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Outcome, Step, active_cooldowns, collect_preview_animations, percent};

    #[test]
    fn percent_formats_tiny_and_rounded_probabilities() {
        assert_eq!(percent(0.0), "0%");
        assert_eq!(percent(0.004), "<1%");
        assert_eq!(percent(0.336), "34%");
        assert_eq!(percent(1.0), "100%");
    }

    #[test]
    fn collect_preview_animations_deduplicates_preserving_order() {
        let plans = vec![Outcome {
            chance: 1.0,
            steps: vec![
                Step::Attack {
                    anim: 3001,
                    goal: "Attack".into(),
                },
                Step::Attack {
                    anim: 3002,
                    goal: "Combo".into(),
                },
                Step::Attack {
                    anim: 3001,
                    goal: "Attack".into(),
                },
            ],
        }];
        assert_eq!(
            collect_preview_animations(&plans, &[3002, 3005, 3001]),
            vec![3001, 3002, 3005]
        );
    }

    #[test]
    fn active_cooldowns_drops_zero_second_entries() {
        let raw = vec![
            "not within 0s".to_owned(),
            "not within 8s".to_owned(),
            "twice within 0s".to_owned(),
        ];
        assert_eq!(active_cooldowns(&raw), vec!["not within 8s"]);
    }
}
