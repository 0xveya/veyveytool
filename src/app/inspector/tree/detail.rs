//! The selected act beside the tree: its attacks, combo follow-ups, cooldown
//! and what comes next.
use super::super::fight::percent;
use super::super::*;
use super::{LINE, TreeView, anims};
use veyveytool_inspector::fight::{Outcome, Step, Tree};

/// Steps a player sees (memory writes are bookkeeping).
fn visible(outcome: &Outcome) -> Vec<&Step> {
    outcome
        .steps
        .iter()
        .filter(|s| !s.is_bookkeeping())
        .collect()
}

fn active_cooldowns(cooldowns: &[String]) -> Vec<&str> {
    cooldowns
        .iter()
        .filter(|c| !c.contains("within 0s"))
        .map(String::as_str)
        .collect()
}

/// Effects the outcomes watch for next that have follow-ups of their own.
fn chained_effects(tree: &Tree, outcomes: &[Outcome]) -> Vec<i64> {
    let mut next = Vec::new();
    for step in outcomes.iter().flat_map(|outcome| &outcome.steps) {
        if let Step::Observe(effect) = step
            && !next.contains(effect)
            && tree.combos.iter().any(|combo| combo.effect == *effect)
        {
            next.push(*effect);
        }
    }
    next
}

impl Desktop {
    pub(super) fn tree_act_detail(
        &mut self,
        context: FeatureContext,
        view: &TreeView<'_>,
        act: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let TreeView { tree, scope, .. } = view;
        let mut detail = column()
            .w_full()
            .gap_1p5()
            .p_2()
            .border_l_1()
            .border_color(rgb(DIVIDER));
        let Some(node) = tree.acts.get(&act) else {
            return detail;
        };
        detail = detail.child(self.tree_act_header(
            context,
            view.script.title,
            (&view.key, act),
            window,
            cx,
        ));
        if !node.observes.is_empty() {
            detail = detail.child(card_title("Combo follow-ups").text_size(px(13.)).mt_1());
            for effect in &node.observes {
                let mut path = Vec::new();
                detail = detail.child(self.combo_view(
                    view,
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
                    view,
                    format!("next-{act}-{a}"),
                    (*a, *c),
                    1.,
                    cx,
                ));
            }
            detail = detail.child(next);
        }
        detail = detail.child(self.tree_act_outcomes(view, act, &node.plan, cx));
        let cooldown = active_cooldowns(&node.cooldown);
        if !cooldown.is_empty() {
            detail = detail
                .child(muted(format!("Cooldown: {}", cooldown.join("; "))).text_size(px(11.)));
        }
        if !tree.after.is_empty() {
            detail = detail.child(
                muted(format!("After any act: {}", self.after_any_act(view))).text_size(px(11.)),
            );
        }
        detail
    }

    /// What it does after every act, with odds.
    fn after_any_act(&self, view: &TreeView<'_>) -> String {
        view.tree
            .after
            .iter()
            .take(4)
            .map(|o| {
                let steps = visible(o)
                    .iter()
                    .map(|s| self.named_text(&view.scope, &s.describe()))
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
            .join(" · ")
    }

    fn tree_act_header(
        &mut self,
        context: FeatureContext,
        title: Title,
        (key, act): (&str, u32),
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
                    EncounterAction::FocusAct(None).of(title),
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
                            Action::EditAct(game, key.to_owned(), act),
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

    /// What one outcome does, step by step; attacks play when clicked.
    fn tree_outcome_steps(
        &self,
        view: &TreeView<'_>,
        outcome: &Outcome,
        id: &str,
        cx: &Context<Self>,
    ) -> Div {
        let title = view.script.title;
        let mut steps = column().gap_0p5();
        let shown = visible(outcome);
        if shown.is_empty() {
            steps = steps.child(muted("Nothing (stays put)").text_size(px(11.5)));
        }
        for (j, step) in shown.into_iter().enumerate() {
            let text = match step {
                Step::Attack { anim, .. } => {
                    self.attack_label(view.script.title, view.script.data, u64::from(*anim))
                }
                other => self.named_text(&view.scope, &other.describe()),
            };
            steps = steps.child(match step.animation() {
                Some(anim) => row()
                    .id(SharedString::from(format!("tree-step-{id}-{j}")))
                    .gap_1()
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.inspector_action(
                            EncounterAction::Animation(u64::from(anim)).of(title),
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
        steps
    }

    fn tree_act_outcomes(
        &self,
        view: &TreeView<'_>,
        act: u32,
        plans: &[Outcome],
        cx: &Context<Self>,
    ) -> Div {
        let mut out = column()
            .gap_1p5()
            .child(card_title("Attacks").text_size(px(13.)).mt_1());
        for (i, outcome) in plans.iter().take(6).enumerate() {
            let chain = anims(outcome);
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
                                    EncounterAction::PlaySequence(chain.clone())
                                        .of(view.script.title),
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
                                    view.script.title,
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
                .child(self.tree_outcome_steps(view, outcome, &format!("{act}-{i}"), cx));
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

    /// The follow-ups of one watched effect, by distance, with the
    /// follow-ups' own follow-ups nested under them.
    fn combo_view(
        &self,
        view: &TreeView<'_>,
        effect: i64,
        within: Option<&[usize]>,
        path: &mut Vec<i64>,
        id: String,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tree = view.tree;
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
                            view.script.title,
                            view.script.data,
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
                                select: EncounterAction::PlaySequence(chain),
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
                for e in chained_effects(tree, &range.outcomes) {
                    out = out.child(self.combo_view(
                        view,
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
}

#[cfg(test)]
mod tests {
    use super::{Outcome, Step, Tree, active_cooldowns, chained_effects};
    use veyveytool_inspector::fight::Combo;

    #[test]
    fn active_cooldowns_drops_zero_second_entries() {
        let raw = vec![
            "not within 0s".to_owned(),
            "not within 8s".to_owned(),
            "twice within 0s".to_owned(),
        ];
        assert_eq!(active_cooldowns(&raw), vec!["not within 8s"]);
    }

    #[test]
    fn only_effects_with_follow_ups_chain_and_only_once() {
        let combo = |effect| Combo {
            states: vec![0],
            effect,
            ranges: vec![],
        };
        let tree = Tree {
            states: vec![],
            opener: None,
            combos: vec![combo(10), combo(20)],
            assumptions: Default::default(),
            acts: Default::default(),
            after: vec![],
            incomplete: false,
        };
        let watching = |effects: &[i64]| Outcome {
            chance: 0.5,
            steps: effects.iter().copied().map(Step::Observe).collect(),
        };
        let outcomes = [watching(&[20, 99]), watching(&[10, 20])];
        assert_eq!(chained_effects(&tree, &outcomes), [20, 10]);
        assert!(chained_effects(&tree, &[]).is_empty());
    }
}
