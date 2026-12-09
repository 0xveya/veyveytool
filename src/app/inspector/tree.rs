//! The AI pane's "Flowchart" mode: the whole fight as a move tree, like a
//! hand-made chart. Its HP phase, then where you are around it, then how
//! far, then the acts it picks with their weights. Each act plays with ▶.
//! Clicking an act shows what it does (attacks, cooldown) and which acts
//! can follow it, which are highlighted in the tree.
use super::*;
use veyveytool_inspector::Situation;
use veyveytool_inspector::fight::{Outcome, Step, Tree, human};

/// Tree line color and the width of a level's label box.
const LINE: u32 = 0x3a3842;
const RANGE_W: f32 = 112.;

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

/// One level of the tree: its label, then its children indented under a
/// vertical line, each with a short connector.
fn branch(label: AnyElement, children: Vec<AnyElement>) -> Div {
    let mut list = column()
        .ml(px(10.))
        .pt_1()
        .gap_1()
        .border_l_2()
        .border_color(rgb(LINE));
    for child in children {
        list = list.child(
            row()
                .items_start()
                .child(
                    div()
                        .flex_shrink_0()
                        .mt(px(11.))
                        .w(px(12.))
                        .h(px(2.))
                        .bg(rgb(LINE)),
                )
                .child(div().flex_1().min_w_0().child(child)),
        );
    }
    column().child(label).child(list)
}

fn level_box(title: String, sub: Option<String>, color: u32) -> AnyElement {
    row()
        .gap_2()
        .items_center()
        .child(
            div()
                .flex_shrink_0()
                .px_2()
                .py_0p5()
                .rounded_md()
                .border_1()
                .border_color(rgb(color))
                .bg(rgb(SURFACE))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(TEXT))
                .child(title),
        )
        .when_some(sub, |c, sub| {
            c.child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(MUTED))
                    .truncate()
                    .child(sub),
            )
        })
        .into_any_element()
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

    pub(super) fn tree_view(
        &mut self,
        context: FeatureContext,
        title: Title,
        data: &EnemyData,
        script_index: usize,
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
                        "Its Activate function does not pick acts by weight. The Lua flowchart \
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
        // What an act mostly does, short: "Combo 3025", "Strafes".
        let summary = |act: u32| -> Option<String> {
            let steps = &tree.acts.get(&act)?.plan.first()?.steps;
            let step = steps
                .iter()
                .find(|s| matches!(s, Step::Attack { .. }))
                .or_else(|| steps.iter().find(|s| matches!(s, Step::Move { .. })))?;
            Some(match step {
                Step::Attack { anim, goal } if goal.contains("Combo") => format!("Combo {anim}"),
                Step::Attack { anim, .. } => format!("Attack {anim}"),
                other => other.describe(),
            })
        };
        // An act as a pill: weight, name or first attack, ▶.
        let pill = |this: &Self, id: String, act: u32, chance: f64, cx: &Context<Self>| {
            let selected = focus == Some(act);
            let follow = follows.contains(&act);
            let border = if selected {
                accent
            } else if follow {
                YES
            } else {
                BORDER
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
                .items_center()
                .pr_0p5()
                .min_h(px(40.))
                .rounded_md()
                .border_1()
                .border_color(rgb(border))
                .bg(rgb(if selected { HOVER } else { SURFACE }))
                .child(
                    row()
                        .id(SharedString::from(format!("tree-act-{id}")))
                        .gap_1()
                        .items_center()
                        .h_full()
                        .pl_1p5()
                        .pr_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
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
                                Some(this.act_thumbnail(title, data, chain.first().copied(), false))
                            }
                            #[cfg(not(feature = "viewer3d"))]
                            {
                                None::<Div>
                            }
                        })
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(TEXT))
                                .child(format!("Act {act:02}")),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(accent))
                                .child(percent(chance)),
                        )
                        .when(!what.is_empty(), |r| {
                            r.child(
                                div()
                                    .max_w(px(150.))
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED))
                                    .child(what),
                            )
                        }),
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
                        .tooltip("Play this act's attacks in the timeline and 3D view"),
                    )
                })
        };

        let mut states = Vec::new();
        for (t, state) in tree.states.iter().enumerate() {
            let mut phases = Vec::new();
            for (p, phase) in state.phases.iter().enumerate() {
                let mut sides = Vec::new();
                for (s, side) in phase.sides.iter().enumerate() {
                    let mut ranges = Vec::new();
                    for (r, range) in side.ranges.iter().enumerate() {
                        let mut acts = row().gap_1().flex_wrap();
                        for (act, chance) in &range.acts {
                            acts = acts.child(pill(
                                self,
                                format!("{t}-{p}-{s}-{r}-{act}"),
                                *act,
                                *chance,
                                cx,
                            ));
                        }
                        if range.acts.is_empty() {
                            acts = acts
                                .child(muted("No act: it waits or repositions").text_size(px(11.)));
                        } else if range.none > 0.01 {
                            acts = acts.child(
                                muted(format!("Nothing {}", percent(range.none)))
                                    .text_size(px(11.)),
                            );
                        }
                        ranges.push(
                            row()
                                .items_start()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .w(px(RANGE_W))
                                        .mt(px(4.))
                                        .text_size(px(11.5))
                                        .text_color(rgb(TEXT))
                                        .child(range.label()),
                                )
                                .child(acts.flex_1().min_w_0())
                                .into_any_element(),
                        );
                    }
                    sides.push(
                        branch(
                            level_box(side.label(), Some(side.degrees()), DECISION),
                            ranges,
                        )
                        .into_any_element(),
                    );
                }
                phases
                    .push(branch(level_box(phase.label(), None, accent), sides).into_any_element());
            }
            if tree.states.len() > 1 {
                states.push(
                    branch(level_box(state.label(), None, ATTACK), phases).into_any_element(),
                );
            } else {
                states.extend(phases);
            }
        }
        let chart = branch(
            level_box(
                "Neutral".into(),
                Some(match tree.opener {
                    Some(_) => {
                        "After its opener, it picks an act each time the last one ends".into()
                    }
                    None => "It picks an act each time the last one ends".into(),
                }),
                BORDER_STRONG,
            ),
            states,
        );
        let opener = tree.opener.map(|act| {
            row()
                .gap_2()
                .items_center()
                .child(level_box("Opener".into(), None, BORDER_STRONG))
                .child(pill(self, format!("opener-{act}"), act, 1.0, cx))
                .child(muted("its first move, picked once").text_size(px(11.)))
        });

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
                        .child(card_title(format!("Act {act:02}")).text_size(px(14.)))
                        .child(
                            muted(name.unwrap_or_default())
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
                        let text = step.describe();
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
                                "{} more ways in the Fight view",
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
                        next = next.child(pill(self, format!("next-{act}-{a}"), *a, *c, cx));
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

        let scroll = self
            .scrolls
            .entry(format!("inspector-tree-{title:?}"))
            .or_default()
            .clone();
        let detail_scroll = self
            .scrolls
            .entry(format!("inspector-tree-detail-{title:?}"))
            .or_default()
            .clone();
        row()
            .size_full()
            .child(
                div()
                    .id(SharedString::from(format!("inspector-tree-body-{title:?}")))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .vertical_scrollbar(&scroll)
                    .child(
                        column()
                            .p_3()
                            .gap_2()
                            .child(
                                muted(format!(
                                    "{}: what it picks by its HP, where you are and how far. \
                                     Click an act for its attacks and follow-ups, ▶ to play.{}",
                                    script.file.trim_end_matches(".lua"),
                                    if tree.incomplete {
                                        " Some branches were cut off (loops or too many paths)."
                                    } else {
                                        ""
                                    }
                                ))
                                .text_size(px(11.5)),
                            )
                            .child(
                                row()
                                    .gap_3()
                                    .flex_wrap()
                                    .child(
                                        label("Yellow: where you are around it")
                                            .text_size(px(11.))
                                            .text_color(rgb(DECISION)),
                                    )
                                    .child(
                                        label("Outlined: the selected act")
                                            .text_size(px(11.))
                                            .text_color(rgb(accent)),
                                    )
                                    .child(
                                        label("Green: can follow it")
                                            .text_size(px(11.))
                                            .text_color(rgb(YES)),
                                    ),
                            )
                            .when(!tree.assumptions.is_empty(), |c| {
                                let mut chips = row()
                                    .gap_1()
                                    .flex_wrap()
                                    .items_center()
                                    .child(muted("Assume").text_size(px(11.)));
                                for raw in &tree.assumptions {
                                    let on = self
                                        .inspector
                                        .flags
                                        .get(raw)
                                        .copied()
                                        .unwrap_or(raw.starts_with("IsFinishTimer"));
                                    let text =
                                        human::query(&veyveytool_inspector::fight::expr::expr(
                                            &format!("ai:{raw}"),
                                        ))
                                        .filter(|t| !t.is_empty())
                                        .unwrap_or_else(|| raw.clone());
                                    chips = chips.child(
                                        self.chip(
                                            format!("tree-flag-{raw}"),
                                            text,
                                            InspectorAction::Flag(raw.clone(), !on),
                                            on,
                                            cx,
                                        )
                                        .xsmall()
                                        .tooltip(
                                            "Toggle and the tree is rebuilt with the other answer",
                                        ),
                                    );
                                }
                                c.child(chips)
                            })
                            .children(opener)
                            .child(chart),
                    ),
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
