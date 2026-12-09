//! The AI pane's "Behavior tree" mode: the whole fight as a move tree, like a
//! hand-made chart. Its HP phase, then where you are around it, then how
//! far, then the acts it picks with their weights. Each act plays with ▶.
//! Clicking an act shows what it does (attacks, cooldown) and which acts
//! can follow it, which are highlighted in the tree.
use super::*;
use veyveytool_inspector::Situation;
use veyveytool_inspector::fight::{Outcome, Step, Tree, human};

/// Tree connector color.
const LINE: u32 = 0x3a3842;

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
    sub: Option<String>,
    level: Level,
}

pub(super) struct Geometry {
    labels: Vec<Condition>,
    picks: Vec<(graph::Rect, u32, f64)>,
    lines: Vec<([f32; 2], [f32; 2])>,
    size: [f32; 2],
}

impl Geometry {
    fn label(&mut self, x: f32, y: f32, text: String, sub: Option<String>, level: Level) {
        let width = if sub.is_some() { 360. } else { 200. };
        self.labels.push(Condition {
            rect: (x, y, width, 26.),
            text,
            sub,
            level,
        });
    }

    fn connect(&mut self, parent: [f32; 2], child: [f32; 2]) {
        self.lines.push((
            [parent[0] + 10., parent[1] + 26.],
            [child[0], child[1] + 13.],
        ));
    }

    fn new(tree: &Tree) -> Self {
        let mut out = Self {
            labels: Vec::new(),
            picks: Vec::new(),
            lines: Vec::new(),
            size: [408., 0.],
        };
        let mut y = 0.;
        if let Some(act) = tree.opener {
            out.label(
                0.,
                y,
                "Opener".into(),
                Some("Picked once".into()),
                Level::Neutral,
            );
            out.connect([0., y], [24., y + 30.]);
            y += 30.;
            out.picks.push(((24., y, 300., 40.), act, 1.));
            y += 50.;
        }
        let neutral_y = y;
        out.label(
            0.,
            y,
            "Neutral".into(),
            Some("Picks an act after its last one ends".into()),
            Level::Neutral,
        );
        y += 30.;
        for state in &tree.states {
            let phase_x = if tree.states.len() > 1 { 48. } else { 24. };
            let state_y = y;
            if tree.states.len() > 1 {
                out.label(24., y, state.label(), None, Level::Neutral);
                out.connect([0., neutral_y], [24., y]);
                y += 30.;
            }
            for phase in &state.phases {
                let phase_y = y;
                out.label(phase_x, y, phase.label(), None, Level::Phase);
                out.connect(
                    if tree.states.len() > 1 {
                        [24., state_y]
                    } else {
                        [0., neutral_y]
                    },
                    [phase_x, y],
                );
                y += 30.;
                for side in &phase.sides {
                    let side_x = phase_x + 24.;
                    let side_y = y;
                    out.label(
                        side_x,
                        y,
                        side.label(),
                        Some(side.degrees()),
                        Level::Position,
                    );
                    out.connect([phase_x, phase_y], [side_x, y]);
                    y += 30.;
                    for range in &side.ranges {
                        let range_x = side_x + 24.;
                        let range_y = y;
                        out.label(range_x, y, range.label(), None, Level::Distance);
                        out.connect([side_x, side_y], [range_x, y]);
                        y += 30.;
                        for (act, chance) in &range.acts {
                            out.picks
                                .push(((range_x + 24., y, 300., 40.), *act, *chance));
                            out.connect([range_x, range_y], [range_x + 24., y]);
                            y += 46.;
                        }
                        if range.acts.is_empty() || range.none > 0.01 {
                            out.label(
                                range_x + 24.,
                                y,
                                "Waits or repositions".into(),
                                Some(percent(range.none)),
                                Level::Distance,
                            );
                            out.connect([range_x, range_y], [range_x + 24., y]);
                            y += 30.;
                        }
                        y += 6.;
                    }
                    y += 6.;
                }
                y += 6.;
            }
        }
        let width = out
            .picks
            .iter()
            .map(|(rect, _, _)| rect.0 + rect.2 + 12.)
            .fold(408., f32::max);
        out.size = [width, y + 12.];
        out
    }
}

impl Desktop {
    /// The follow-ups of one watched effect, by distance, with the
    /// follow-ups' own follow-ups nested under them.
    fn combo_view(
        &self,
        tree: &Tree,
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
                let mut chips = row().gap_1().flex_wrap().items_center();
                for (oi, outcome) in range.outcomes.iter().enumerate() {
                    let chain = anims(outcome);
                    if chain.is_empty() {
                        chips = chips.child(
                            muted(format!("nothing {}", percent(outcome.chance)))
                                .text_size(px(11.)),
                        );
                    } else {
                        let text = format!(
                            "▶ {} {}",
                            chain
                                .iter()
                                .map(u64::to_string)
                                .collect::<Vec<_>>()
                                .join("→"),
                            percent(outcome.chance)
                        );
                        chips = chips.child(
                            self.chip(
                                format!("{id}-{ci}-{ri}-{oi}"),
                                text,
                                InspectorAction::PlaySequence(chain),
                                false,
                                cx,
                            )
                            .xsmall(),
                        );
                    }
                }
                out = out.child(
                    row()
                        .gap_2()
                        .items_start()
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(px(92.))
                                .mt(px(3.))
                                .text_size(px(11.))
                                .text_color(rgb(TEXT))
                                .child(range.label()),
                        )
                        .child(chips.flex_1().min_w_0()),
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
            numbers: self.inspector.memory.clone(),
            flags: self.inspector.flags.clone(),
            ..Situation::default()
        };
        let key = format!("{title:?}/{}/{script}/{base:?}", data.enemy.chr);
        if let Some((k, tree)) = &self.inspector.tree_cache
            && *k == key
        {
            return tree.clone();
        }
        self.inspector.tree_cache = Some((key.clone(), None));
        cx.spawn(async move |this, cx| {
            let tree = cx
                .background_executor()
                .spawn(async move { fight.tree(&base) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some((k, slot)) = &mut this.inspector.tree_cache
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
        let mut script_index = script_index;
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        if !self.fight_for(title, data, script_index).has_activate() {
            if let Some(i) =
                (0..data.scripts.len()).find(|i| self.fight_for(title, data, *i).has_activate())
            {
                script_index = i;
            } else {
                return column()
                    .p_4()
                    .gap_2()
                    .child(card_title("No act table in this script"))
                    .child(muted(
                        "Its Activate function does not pick acts by weight. Code → Lua flowchart \
                         shows its control flow.",
                    ))
                    .into_any_element();
            }
        }
        let Some(tree) = self.tree_for(title, data, script_index, cx) else {
            return column()
                .p_4()
                .child(muted("Building the fight tree…"))
                .into_any_element();
        };
        let geometry_key = self
            .inspector
            .tree_cache
            .as_ref()
            .expect("loaded tree")
            .0
            .clone();
        let geometry = self
            .inspector
            .tree_geometry
            .entry(geometry_key.clone())
            .or_insert_with(|| Arc::new(Geometry::new(&tree)))
            .clone();
        let view_key = format!(
            "tree/{geometry_key}/{:?}",
            window.window_handle().window_id()
        );
        let (scale, offset) = self.graph_camera(&view_key, geometry.size, cx);
        let game = context.game;
        let script = &data.scripts[script_index];
        let key = self.act_key(game, data, script.battle_id);
        let accent = self.appearance.accent();
        let focus = self
            .inspector
            .tree_focus
            .filter(|a| tree.acts.contains_key(a));
        let follows: Vec<u32> = focus
            .and_then(|a| tree.acts.get(&a))
            .map(|n| n.next.iter().map(|(a, _)| *a).collect())
            .unwrap_or_default();
        let name_of = |this: &Self, act: u32| this.act_name(game, &key, act).map(str::to_owned);
        // A generic action description when no authored name is available.
        let summary = |act: u32| -> Option<String> {
            let steps = &tree.acts.get(&act)?.plan.first()?.steps;
            let step = steps
                .iter()
                .find(|s| matches!(s, Step::Attack { .. }))
                .or_else(|| steps.iter().find(|s| matches!(s, Step::Move { .. })))?;
            Some(match step {
                Step::Attack { goal, .. } if goal.contains("Combo") => "Combo attack".into(),
                Step::Attack { .. } => "Attack".into(),
                other => other.describe(),
            })
        };
        // An act: name, evaluated chance and playback.
        let pill = |this: &Self,
                    id: String,
                    act: u32,
                    chance: f64,
                    scale: f32,
                    cx: &Context<Self>| {
            let selected = focus == Some(act);
            let follow = follows.contains(&act);
            let border = if selected {
                accent
            } else if follow {
                YES
            } else {
                DIVIDER
            };
            let what = name_of(this, act)
                .or_else(|| summary(act))
                .unwrap_or_default();
            let chain: Vec<u64> = tree
                .acts
                .get(&act)
                .and_then(|n| n.plan.first())
                .map(anims)
                .unwrap_or_default();
            // The play button sits beside the clickable part, not inside it,
            // so playing does not also select the act.
            row()
                .flex_shrink_0()
                .w(px(300. * scale))
                .items_center()
                .pr(px(2. * scale))
                .h(px(40. * scale))
                .rounded(px(6. * scale))
                .border(px(scale))
                .border_color(rgb(border))
                .bg(rgb(if selected { HOVER } else { SURFACE }))
                .child(
                    row()
                        .id(SharedString::from(format!("tree-act-{id}")))
                        .flex_1()
                        .min_w_0()
                        .gap(px(4. * scale))
                        .items_center()
                        .h_full()
                        .pl(px(6. * scale))
                        .pr(px(4. * scale))
                        .rounded(px(6. * scale))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.inspector_action(
                                InspectorAction::FocusAct(if selected { None } else { Some(act) }),
                                window,
                                cx,
                            )
                        }))
                        .children({
                            #[cfg(feature = "viewer3d")]
                            {
                                Some(
                                    this.act_thumbnail(title, data, chain.first().copied(), false)
                                        .w(px(48. * scale))
                                        .h(px(36. * scale)),
                                )
                            }
                            #[cfg(not(feature = "viewer3d"))]
                            {
                                None::<Div>
                            }
                        })
                        .child(
                            div()
                                .text_size(px(12. * scale))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(TEXT))
                                .flex_shrink_0()
                                .child(format!("Act {act:02}")),
                        )
                        .child(
                            div()
                                .text_size(px(12. * scale))
                                .text_color(rgb(accent))
                                .child(percent(chance)),
                        )
                        .when(!what.is_empty(), |r| {
                            r.child(
                                div()
                                    .max_w(px(110. * scale))
                                    .truncate()
                                    .text_size(px(11. * scale))
                                    .text_color(rgb(TEXT))
                                    .child(what.clone()),
                            )
                        })
                        .children(chain.first().map(|id| {
                            muted(format!("· a{id}"))
                                .text_size(px(10. * scale))
                                .flex_shrink_0()
                        })),
                )
                .when(!chain.is_empty(), |r| {
                    r.child(
                        this.chip(
                            format!("tree-play-{id}"),
                            "▶",
                            InspectorAction::PlaySequence(chain.clone()),
                            false,
                            cx,
                        )
                        .xsmall()
                        .h(px(26. * scale))
                        .w(px(26. * scale))
                        .text_size(px(11. * scale))
                        .tooltip("Play this act's attacks in the timeline and 3D view"),
                    )
                })
        };

        let paint_geometry = geometry.clone();
        let connectors = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                for (from, to) in &paint_geometry.lines {
                    let at = |p: [f32; 2]| {
                        point(
                            bounds.origin.x + px(p[0] * scale),
                            bounds.origin.y + px(p[1] * scale),
                        )
                    };
                    let mut line = PathBuilder::stroke(px(scale));
                    line.move_to(at(*from));
                    line.line_to(at([from[0], to[1]]));
                    line.line_to(at(*to));
                    if let Ok(path) = line.build() {
                        window.paint_path(path, rgb(LINE));
                    }
                }
            },
        )
        .absolute()
        .inset_0();
        let mut chart = div()
            .relative()
            .w(px(geometry.size[0] * scale))
            .h(px(geometry.size[1] * scale))
            .child(connectors);
        for condition in &geometry.labels {
            let (x, y, w, h) = condition.rect;
            if !self.inspector.graph_views[&view_key].visible(condition.rect) {
                continue;
            }
            let border = match condition.level {
                Level::Neutral => BORDER_STRONG,
                Level::Phase => accent,
                Level::Position => DECISION,
                Level::Distance => LINE,
            };
            chart =
                chart.child(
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
                                .flex_shrink_0()
                                .px(px(8. * scale))
                                .py(px(2. * scale))
                                .when(!matches!(condition.level, Level::Distance), |d| {
                                    d.border(px(scale))
                                        .border_color(rgb(border))
                                        .rounded(px(6. * scale))
                                        .bg(rgb(SURFACE))
                                })
                                .text_size(px(12. * scale))
                                .line_height(px(17. * scale))
                                .text_color(rgb(TEXT))
                                .child(condition.text.clone()),
                        )
                        .children(condition.sub.as_ref().map(|text| {
                            muted(text.clone()).text_size(px(10.5 * scale)).truncate()
                        })),
                );
        }
        for (i, ((x, y, w, h), act, chance)) in geometry.picks.iter().enumerate() {
            if !self.inspector.graph_views[&view_key].visible((*x, *y, *w, *h)) {
                continue;
            }
            chart = chart.child(
                div()
                    .absolute()
                    .left(px(x * scale))
                    .top(px(y * scale))
                    .w(px(w * scale))
                    .h(px(h * scale))
                    .child(pill(self, format!("pick-{i}"), *act, *chance, scale, cx)),
            );
        }
        let chart = self.graph_surface(
            view_key,
            geometry.size,
            offset,
            chart.into_any_element(),
            cx,
        );

        // The selected act: what it does, its cooldown and what follows.
        let mut detail = column()
            .w_full()
            .gap_1p5()
            .p_2()
            .border_l_1()
            .border_color(rgb(DIVIDER));
        match focus.and_then(|a| tree.acts.get(&a).map(|n| (a, n))) {
            None => {}
            Some((act, node)) => {
                let name = name_of(self, act);
                #[cfg(feature = "viewer3d")]
                {
                    let chain = node.plan.first().map(anims).unwrap_or_default();
                    let preview = self.act_thumbnail(title, data, chain.first().copied(), true);
                    detail = detail.child(
                        preview
                            .id(SharedString::from(format!("tree-preview-{act}")))
                            .when(!chain.is_empty(), |d| {
                                d.cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.inspector_action(
                                            InspectorAction::PlaySequence(chain.clone()),
                                            window,
                                            cx,
                                        )
                                    }))
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                div()
                                                    .text_size(px(28.))
                                                    .text_color(rgb(TEXT))
                                                    .child("▶"),
                                            ),
                                    )
                            }),
                    );
                }
                detail = detail.child(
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
                                Action::EditAct(key.clone(), act),
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                        .when(game == Game::DarkSouls1, |r| {
                            r.child(
                                self.button(
                                    format!("tree-practice-{act}"),
                                    "Practice",
                                    Action::Ds1Practice(
                                        veyveytool_core::ds1_practice::Action::RepeatAct(Some(act)),
                                    ),
                                    self.ready() && self.snapshot.game == Some(Game::DarkSouls1),
                                    cx,
                                )
                                .xsmall()
                                .tooltip("Make the target repeat this act in the game"),
                            )
                        }),
                );
                for (i, outcome) in node.plan.iter().take(6).enumerate() {
                    let chain = anims(outcome);
                    let mut steps = column().gap_0p5();
                    let shown = visible(outcome);
                    if shown.is_empty() {
                        steps = steps.child(muted("Nothing (stays put)").text_size(px(11.5)));
                    }
                    for (j, step) in shown.into_iter().enumerate() {
                        let text = match step {
                            Step::Attack { anim, .. } => {
                                self.attack_label(game, data, u64::from(*anim))
                            }
                            other => other.describe(),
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
                                    muted(if node.plan.len() > 1 {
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
                                }),
                        )
                        .child(steps);
                    if i == 0 && node.plan.len() > 6 {
                        card = card.child(
                            muted(format!(
                                "{} more ways in At this position",
                                node.plan.len() - 6
                            ))
                            .text_size(px(10.5)),
                        );
                    }
                    detail = detail.child(card);
                }
                if node.plan.is_empty() {
                    detail =
                        detail.child(muted("Its act function was not found.").text_size(px(11.)));
                }
                let cooldown: Vec<&String> = node
                    .cooldown
                    .iter()
                    .filter(|c| !c.contains("within 0s"))
                    .collect();
                if !cooldown.is_empty() {
                    detail = detail.child(
                        muted(format!(
                            "Cooldown: {}",
                            cooldown
                                .iter()
                                .map(|c| c.as_str())
                                .collect::<Vec<_>>()
                                .join("; ")
                        ))
                        .text_size(px(11.)),
                    );
                }
                if !node.observes.is_empty() {
                    detail = detail.child(card_title("Combo follow-ups").text_size(px(13.)).mt_1());
                    detail = detail.child(
                        muted(
                            "What its attacks chain into, by distance (the Interrupt \
                             function, when the attack sets its watched effect). ▶ plays one.",
                        )
                        .text_size(px(11.)),
                    );
                    for effect in &node.observes {
                        let mut path = Vec::new();
                        detail = detail.child(self.combo_view(
                            &tree,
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
                    detail = detail.child(
                        muted("It picks again from the tree where you stand.").text_size(px(11.5)),
                    );
                } else {
                    let sets = node
                        .sets
                        .iter()
                        .map(|(k, v)| format!("#{k} = {v}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    detail = detail.child(
                        muted(format!("It remembers {sets}, so the next pick changes:"))
                            .text_size(px(11.5)),
                    );
                    let mut next = row().gap_1().flex_wrap();
                    for (a, c) in node.next.iter().take(8) {
                        next = next.child(pill(self, format!("next-{act}-{a}"), *a, *c, 1., cx));
                    }
                    detail = detail.child(next);
                }
                if !tree.after.is_empty() {
                    let text = tree
                        .after
                        .iter()
                        .take(4)
                        .map(|o| {
                            let steps = visible(o)
                                .iter()
                                .map(|s| s.describe())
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
                    detail =
                        detail.child(muted(format!("After any act: {text}")).text_size(px(11.)));
                }
            }
        }

        let detail_scroll = self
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
                    .child(
                        muted(if tree.incomplete {
                            "Click an act for attacks and follow-ups. Some branches are incomplete."
                        } else {
                            "Click an act for attacks and follow-ups; ▶ plays it."
                        })
                        .text_size(px(11.))
                        .px_2()
                        .py_1(),
                    )
                    .child(
                        row()
                            .gap_3()
                            .px_2()
                            .py_1()
                            .flex_shrink_0()
                            .child(
                                label("Yellow: position")
                                    .text_size(px(11.))
                                    .text_color(rgb(DECISION)),
                            )
                            .child(
                                label("Pink: selected")
                                    .text_size(px(11.))
                                    .text_color(rgb(accent)),
                            )
                            .child(
                                label("Green: can follow")
                                    .text_size(px(11.))
                                    .text_color(rgb(YES)),
                            ),
                    )
                    .when(!tree.assumptions.is_empty(), |c| {
                        let mut assumptions = row()
                            .gap_1()
                            .flex_wrap()
                            .px_2()
                            .child(muted("Assume").text_size(px(11.)));
                        for raw in &tree.assumptions {
                            let on = self
                                .inspector
                                .flags
                                .get(raw)
                                .copied()
                                .unwrap_or(raw.starts_with("IsFinishTimer"));
                            let text = human::query(&veyveytool_inspector::fight::expr::expr(
                                &format!("ai:{raw}"),
                            ))
                            .filter(|t| !t.is_empty())
                            .unwrap_or_else(|| raw.clone());
                            assumptions = assumptions.child(
                                self.chip(
                                    format!("tree-flag-{raw}"),
                                    text,
                                    InspectorAction::Flag(raw.clone(), !on),
                                    on,
                                    cx,
                                )
                                .xsmall(),
                            );
                        }
                        c.child(assumptions)
                    })
                    .child(div().flex_1().min_h_0().child(chart)),
            )
            .when(focus.is_some(), |r| {
                r.child(
                    div()
                        .id(SharedString::from(format!(
                            "inspector-tree-detail-{title:?}"
                        )))
                        .flex_shrink_0()
                        .w(px(320.))
                        .h_full()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&detail_scroll)
                        .vertical_scrollbar(&detail_scroll)
                        .child(detail),
                )
            })
            .into_any_element()
    }
}
