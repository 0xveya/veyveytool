//! What the fight says about the selected act: its follow-ups, the ways it can
//! go, its cooldown and what comes after it.
use super::super::fight::percent;
use super::super::*;
use super::TreeView;
use veyveytool_inspector::fight::{Outcome, Step};

/// Steps a player sees (memory writes are bookkeeping).
pub(super) fn visible(outcome: &Outcome) -> Vec<&Step> {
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

/// "20 s" after its own attack, "20 s after a3004" after another.
fn cooldown_text(text: &str, own: &[u64]) -> String {
    let after = (text.strip_prefix("not within "))
        .and_then(|rest| rest.split_once("s after "))
        .and_then(|(seconds, attack)| Some((seconds, attack.parse::<u64>().ok()?)));
    match after {
        Some((seconds, attack)) if own.contains(&attack) => format!("{seconds} s"),
        Some((seconds, attack)) => format!("{seconds} s after a{attack}"),
        None => text.to_owned(),
    }
}

pub(in crate::app::inspector) fn section(name: &'static str) -> Div {
    column().gap_1p5().child(muted(name).text_size(dp(12.)))
}

impl Desktop {
    /// Nothing until an act is selected and the fight has been read.
    pub(in crate::app::inspector) fn act_detail(
        &mut self,
        context: FeatureContext,
        title: Title,
        data: &Arc<EnemyData>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let index = self.inspector.encounters[title].ai.script;
        let index = index.min(data.scripts.len().checked_sub(1)?);
        let script = self.script_with_acts(ScriptRef { title, data, index })?;
        let (tree, key) = self.fight_tree(context, script, cx)?;
        let act = self.focused_act(title, &tree)?;
        let view = TreeView::new(script, &tree, key, Some(act), self.inspector.pictures);
        Some(self.tree_act_detail(&view, act, cx))
    }

    fn tree_act_detail(&self, view: &TreeView<'_>, act: u32, cx: &Context<Self>) -> Div {
        let TreeView { tree, scope, .. } = view;
        let mut detail = column().w_full().gap_3();
        let Some(node) = tree.acts.get(&act) else {
            return detail;
        };
        detail = detail.children(self.combos(view, act, cx));
        // The rest is about the act, not about what followed it.
        if !self.inspector.encounters[view.script.title]
            .tree
            .combo
            .is_empty()
        {
            return detail;
        }
        if !node.next.is_empty() {
            let sets = node
                .sets
                .iter()
                .map(|(k, v)| self.named_text(scope, &format!("#{k} = {v}")))
                .collect::<Vec<_>>()
                .join(", ");
            let next = node.next.iter().take(8).map(|(next, chance)| {
                let id = format!("next-{act}-{next}");
                self.tree_act_tile(
                    view,
                    id,
                    (*next, Some(*chance)),
                    None,
                    (tiles::Look::Small, 1.),
                    cx,
                )
            });
            detail = detail.child(
                section("Goes on with")
                    .child(row().gap_2().flex_wrap().children(next))
                    .child(muted(format!("Remembers {sets}")).text_size(dp(11.))),
            );
        }
        detail = detail.children(self.tree_act_outcomes(view, act, &node.plan, cx));
        let cooldown = active_cooldowns(&node.cooldown);
        if !cooldown.is_empty() {
            let attacks = node
                .plan
                .iter()
                .flat_map(|plan| view.script.data.plays(plan))
                .collect::<Vec<_>>();
            let cooldown = cooldown
                .into_iter()
                .map(|text| cooldown_text(text, &attacks));
            let text = self.named_text(scope, &cooldown.collect::<Vec<_>>().join(", "));
            detail = detail.child(section("Cooldown").child(label(text).text_size(dp(12.))));
        }
        let text = self.after_any_act(view);
        if !text.is_empty() {
            detail = detail.child(section("After any act").child(label(text).text_size(dp(12.))));
        }
        detail
    }

    /// What it does after every act, with odds. Empty when that is nothing
    /// or only a function of its script.
    fn after_any_act(&self, view: &TreeView<'_>) -> String {
        let after = view.tree.after.iter().filter_map(|outcome| {
            let steps: Vec<String> = visible(outcome)
                .into_iter()
                .filter(|step| !matches!(step, Step::Call(_)))
                .map(|step| self.named_text(&view.scope, &step.describe()))
                .collect();
            let steps = steps.join(" → ");
            match outcome.chance {
                _ if steps.is_empty() => None,
                0.995.. => Some(steps),
                chance => Some(format!("{} {steps}", percent(chance))),
            }
        });
        after.take(4).collect::<Vec<_>>().join(" · ")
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
            steps = steps.child(muted("Nothing (stays put)").text_size(dp(12.)));
        }
        for (j, step) in shown.into_iter().enumerate() {
            let text = match step {
                Step::Attack { anim, .. } => {
                    self.attack_label(view.script.title, view.script.data, u64::from(*anim))
                }
                other => self.named_text(&view.scope, &other.describe()),
            };
            let plays = match step.animation() {
                Some(anim) => vec![u64::from(anim)],
                None if view.pictures.moves => view.script.data.step_plays(step),
                None => Vec::new(),
            };
            let numbers: Vec<String> = plays.iter().map(|id| format!("a{id}")).collect();
            steps = steps.child(if plays.is_empty() {
                div()
                    .px_1()
                    .text_size(dp(12.))
                    .text_color(TEXT.rgb())
                    .child(text)
                    .into_any_element()
            } else {
                let is_attack = matches!(step, Step::Attack { .. });
                row()
                    .id(SharedString::from(format!("tree-step-{id}-{j}")))
                    .gap_1()
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(HOVER.rgb()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let action = match plays[..] {
                            [one] => EncounterAction::Animation(one),
                            _ => EncounterAction::PlaySequence(plays.clone()),
                        };
                        this.inspector_action(action.of(title), window, cx)
                    }))
                    .child(
                        div()
                            .text_size(dp(12.))
                            .text_color(if is_attack { ATTACK.rgb() } else { TEXT.rgb() })
                            .child(text),
                    )
                    .child(muted(numbers.join(" / ")).text_size(dp(11.)))
                    .into_any_element()
            });
        }
        steps
    }

    /// The ways the act can go, unless it is always the one attack.
    fn tree_act_outcomes(
        &self,
        view: &TreeView<'_>,
        act: u32,
        plans: &[Outcome],
        cx: &Context<Self>,
    ) -> Option<Div> {
        const SHOWN: usize = 8;
        let plain = |plan: &Outcome| {
            let mut steps = visible(plan);
            steps.retain(|step| !matches!(step, Step::Approach { .. }));
            steps.len() < 2
        };
        if plans.len() < 2 && plans.iter().all(plain) {
            return None;
        }
        let several = plans.len() > 1;
        let mut out = section(if several { "Can go" } else { "Goes" });
        for (i, outcome) in plans.iter().take(SHOWN).enumerate() {
            let chain = view.pictures.chain(view.script.data, outcome);
            out = out.child(
                row()
                    .gap_2()
                    .items_start()
                    .when(several, |r| {
                        r.child(
                            label(percent(outcome.chance))
                                .w(dp(36.))
                                .flex_shrink_0()
                                .text_size(dp(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ATTACK.rgb()),
                        )
                    })
                    .child(
                        self.tree_outcome_steps(view, outcome, &format!("{act}-{i}"), cx)
                            .flex_1()
                            .min_w_0(),
                    )
                    .when(chain.len() > 1, |r| {
                        r.child(
                            self.icon_button(
                                format!("tree-chain-{act}-{i}"),
                                "play",
                                "Play all of it",
                                Action::Inspector(
                                    EncounterAction::PlaySequence(chain).of(view.script.title),
                                ),
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                    }),
            );
        }
        if plans.len() > SHOWN {
            let rest: f64 = plans[SHOWN..].iter().map(|plan| plan.chance).sum();
            let more = plans.len() - SHOWN;
            out = out.child(muted(format!("{more} more, {}", percent(rest))).text_size(dp(11.)));
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{active_cooldowns, cooldown_text};

    #[test]
    fn a_cooldown_names_the_attack_unless_it_is_its_own() {
        let text = "not within 20s after 3000";
        assert_eq!(cooldown_text(text, &[3000]), "20 s");
        assert_eq!(cooldown_text(text, &[3001]), "20 s after a3000");
        assert_eq!(cooldown_text("twice within 5s", &[]), "twice within 5s");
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
