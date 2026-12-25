//! What can follow the selected attack, and what can follow that.
use super::super::fight::percent;
use super::super::*;
use super::detail::{section, visible};
use super::{TreeView, after_attack, anims};
use veyveytool_inspector::fight::{ComboRange, ComboSide, Outcome};

/// Nothing ever follows from this side.
fn stops(side: &ComboSide) -> bool {
    let mut outcomes = side.ranges.iter().flat_map(|range| &range.outcomes);
    outcomes.all(|outcome| visible(outcome).is_empty())
}

/// The direction in the middle of a side's first span.
fn middle(side: &ComboSide) -> f32 {
    let Some((from, to)) = side.spans.first() else {
        return 0.;
    };
    (from + (to - from).rem_euclid(360.) / 2.).rem_euclid(360.)
}

fn short(animations: &[u64]) -> Vec<u32> {
    let ids = animations.iter().map(|id| u32::try_from(*id));
    ids.filter_map(Result::ok).collect()
}

impl Desktop {
    /// The combo so far, then what can follow it from where you stand.
    pub(super) fn combos(&self, view: &TreeView<'_>, act: u32, cx: &Context<Self>) -> Option<Div> {
        let title = view.script.title;
        let encounter = &self.inspector.encounters[title];
        let path = &encounter.tree.combo;
        let own = match path.last() {
            Some(chain) => view.tree.started_by(&short(chain)),
            None => view.tree.follow_effects(act),
        };
        // Without animation events nobody knows which act they come after.
        let any = own.is_empty() && path.is_empty() && view.tree.signals.is_empty();
        let effects = if any { &view.tree.watches } else { &own };
        let hp = encounter.player.boss_hp;
        let follow_ups = view.tree.follow_ups(effects, hp);
        if follow_ups.is_empty() && path.is_empty() {
            return None;
        }
        let top = encounter.tree.combos_at.clone();
        let place = canvas(move |bounds, _, _| top.set(bounds.top()), |_, (), _, _| {});
        let heading = if any {
            "Combos after any act"
        } else {
            "Combos"
        };
        let mut out = section(heading)
            .relative()
            .child(place.absolute().inset_0());
        if !path.is_empty() {
            out = out.child(self.combo_path(view, act, path, cx));
        }
        if follow_ups.is_empty() {
            out = out.child(muted("Ends here").text_size(dp(12.)));
        }
        let states = (view.tree.states.iter())
            .filter(|state| state.phases.iter().any(|phase| phase.contains(hp)))
            .count();
        for (index, follow_up) in follow_ups.iter().enumerate() {
            let mut list = column().gap_1p5();
            if follow_up.states.len() < states {
                let names = follow_up.states.iter().map(|state| {
                    let text = view.tree.states[*state].label();
                    after_attack(&text, view.tree).unwrap_or(text)
                });
                let names = names.collect::<Vec<_>>().join(", ");
                list = list.child(label(names).text_size(dp(12.)));
            }
            for (number, side) in follow_up.sides.iter().enumerate() {
                let id = format!("combo-{act}-{}-{index}-{number}", path.len());
                list = list.child(self.combo_side(view, side, id, cx));
            }
            out = out.child(list);
        }
        Some(out)
    }

    /// Back to where the combos start, after going down a long list of them.
    pub(in crate::app::inspector) fn show_combos_top(&self, title: Title) {
        let top = self.inspector.encounters[title].tree.combos_at.get();
        let scroll = format!("inspector-timeline-{title:?}");
        if let Some(scroll) = self.ui.scrolls.get(&scroll) {
            let above = scroll.bounds().top() - top;
            if above > px(0.) {
                scroll.set_offset(scroll.offset() + point(px(0.), above + dp(8.)));
            }
        }
    }

    /// The attacks up to here, each a way back.
    fn combo_path(
        &self,
        view: &TreeView<'_>,
        act: u32,
        path: &[Vec<u64>],
        cx: &Context<Self>,
    ) -> Div {
        let title = view.script.title;
        let mut out = row().flex_wrap().gap_1().text_size(dp(12.));
        for depth in 0..=path.len() {
            let name = match depth.checked_sub(1) {
                None => self.act_words(view.script, view.tree, &view.key, act),
                Some(step) => self.follow_name(view, &path[step]),
            };
            let back = EncounterAction::Combo(path[..depth].to_vec());
            out = out
                .when(depth > 0, |out| out.child(muted("›")))
                .child(if depth == path.len() {
                    div().px_1().child(name).into_any_element()
                } else {
                    div()
                        .id(SharedString::from(format!("combo-back-{depth}")))
                        .px_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .text_color(rgb(MUTED))
                        .hover(|s| s.bg(rgb(HOVER)).text_color(rgb(TEXT)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.inspector_action(back.clone().of(title), window, cx);
                        }))
                        .child(name)
                        .into_any_element()
                });
        }
        out
    }

    fn follow_name(&self, view: &TreeView<'_>, chain: &[u64]) -> String {
        self.attack_words(view.script.title, view.script.data, chain)
    }

    /// A direction: open when you stand there, and a click puts you there.
    fn combo_side(
        &self,
        view: &TreeView<'_>,
        side: &ComboSide,
        id: String,
        cx: &Context<Self>,
    ) -> Div {
        let title = view.script.title;
        let player = &self.inspector.encounters[title].player;
        let here = side.contains(player.angle);
        let mut out = column().gap_1p5();
        if !side.is_all_around() {
            let angle = middle(side);
            out = out.child(
                row()
                    .id(SharedString::from(id.clone()))
                    .gap_2()
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let action = EncounterAction::StandAngle(angle).of(title);
                        this.inspector_action(action, window, cx);
                    }))
                    .text_size(dp(12.))
                    .child(
                        label(side.label())
                            .text_color(rgb(if here { TEXT } else { MUTED }))
                            .when(here, |name| name.font_weight(FontWeight::SEMIBOLD)),
                    )
                    .child(muted(side.degrees()).text_size(dp(11.)))
                    .when(stops(side), |row| {
                        row.child(div().flex_1()).child(muted("Stops"))
                    }),
            );
        }
        if !here || stops(side) {
            return out;
        }
        let ranges = side.ranges.iter().enumerate();
        out.children(
            ranges.map(|(index, range)| self.combo_range(view, range, format!("{id}-{index}"), cx)),
        )
    }

    fn combo_range(
        &self,
        view: &TreeView<'_>,
        range: &ComboRange,
        id: String,
        cx: &Context<Self>,
    ) -> Div {
        let title = view.script.title;
        let here = range.contains(self.inspector.encounters[title].player.distance);
        let color = if here {
            self.ui.appearance.accent()
        } else {
            MUTED
        };
        let there = match range.to {
            Some(to) => (range.from + to) / 2.,
            None => range.from + 1.,
        };
        let outcomes = range.outcomes.iter().enumerate();
        column()
            .gap_1()
            .pl_2()
            .border_l_2()
            .border_color(rgb(if here { color } else { BORDER }))
            .child(
                div()
                    .id(SharedString::from(id.clone()))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.inspector_action(EncounterAction::Stand(there).of(title), window, cx);
                    }))
                    .text_size(dp(12.))
                    .text_color(rgb(color))
                    .child(range.label()),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .items_start()
                    .children(outcomes.map(|(index, outcome)| {
                        self.follow_up(view, outcome, format!("{id}-{index}"), cx)
                    })),
            )
    }

    /// An attack that may follow, or in words what it does instead.
    fn follow_up(
        &self,
        view: &TreeView<'_>,
        outcome: &Outcome,
        id: String,
        cx: &Context<Self>,
    ) -> AnyElement {
        let title = view.script.title;
        let chain = anims(outcome);
        if chain.is_empty() {
            let steps = visible(outcome).into_iter();
            let steps: Vec<String> = steps
                .map(|step| self.named_text(&view.scope, &step.describe()))
                .collect();
            let does = if steps.is_empty() {
                "Stops".to_owned()
            } else {
                steps.join(" → ")
            };
            let text = if outcome.chance > 0.995 {
                does
            } else {
                format!("{does} {}", percent(outcome.chance))
            };
            return muted(text).text_size(dp(12.)).into_any_element();
        }
        let mut path = self.inspector.encounters[title].tree.combo.clone();
        path.push(chain.clone());
        self.act_tile(
            title,
            view.script.data,
            tiles::Tile {
                id,
                look: tiles::Look::Small,
                label: self.follow_name(view, &chain),
                number: chain.first().map_or(String::new(), |id| format!("a{id}")),
                since: None,
                chance: Some(outcome.chance),
                preview: chain.clone(),
                fallback: tiles::fallback(std::slice::from_ref(outcome)),
                chain,
                ambiguous: false,
                selected: false,
                follows: false,
                select: EncounterAction::Combo(path),
                name: None,
                // Three fit next to each other in the pane.
                scale: 0.9,
            },
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{ComboSide, middle};

    #[test]
    fn a_side_is_stood_in_at_its_middle() {
        let side = |spans| ComboSide {
            spans,
            ranges: vec![],
        };
        assert_eq!(middle(&side(vec![(285., 75.)])), 0.);
        assert_eq!(middle(&side(vec![(75., 285.)])), 180.);
        assert!(side(vec![(255., 285.)]).contains(middle(&side(vec![(255., 285.)]))));
    }
}
