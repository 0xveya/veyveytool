//! The AI pane's "Behavior tree" mode: the whole fight as a move tree, like a
//! hand-made chart. Its HP phase, then where you are around it, then how
//! far, then the acts it picks with their weights. Each act plays with ▶.
//! Clicking an act shows what it does (attacks, cooldown) and which acts
//! can follow it, which are highlighted in the tree.
mod detail;
mod geometry;
use super::fight::percent;
use super::*;
use geometry::{Condition, Geometry, Level, tree_connectors};
use gpui::component::menu::ContextMenuExt as _;
use veyveytool_inspector::Situation;
use veyveytool_inspector::fight::{Outcome, Step, Tree};

/// Tree connector color.
const LINE: u32 = 0x3a3842;

/// The tree on screen, its selected act and how its acts are named.
struct TreeView<'a> {
    script: ScriptRef<'a>,
    tree: &'a Tree,
    scope: veyveytool_labels::Scope,
    /// The enemy's key in the act names.
    key: String,
    focus: Option<u32>,
    /// Acts that can come right after the selected one.
    follows: Vec<u32>,
}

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

fn anims(outcome: &Outcome) -> Vec<u64> {
    outcome
        .steps
        .iter()
        .filter_map(Step::animation)
        .map(u64::from)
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

impl Desktop {
    /// The fight tree, built in the background (a second for big scripts).
    fn tree_for(&mut self, script: ScriptRef<'_>, cx: &mut Context<Self>) -> Option<Arc<Tree>> {
        let title = script.title;
        let fight = self.fight_for(script);
        // HP, angle and distance are swept; memory and assumptions apply.
        let player = &self.inspector.encounters[title].player;
        let base = Situation {
            numbers: player.memory.clone(),
            flags: player.flags.clone(),
            ..Situation::default()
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
            let tree =
                cx.background_executor()
                    .spawn(async move {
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

    fn tree_act_tile(
        &self,
        view: &TreeView<'_>,
        id: String,
        (act, chance): (u32, f64),
        scale: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ScriptRef { title, data, .. } = view.script;
        let node = view.tree.acts.get(&act);
        let selected = view.focus == Some(act);
        let chain: Vec<u64> = node
            .and_then(|n| n.plan.first())
            .map(anims)
            .unwrap_or_default();
        let plans = node.map(|node| node.plan.as_slice()).unwrap_or_default();
        let script_attacks: Vec<u32> = view
            .script
            .get()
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
                ambiguous: plans.len() > 1,
                selected,
                follows: view.follows.contains(&act),
                select: EncounterAction::FocusAct(if selected { None } else { Some(act) }),
                name: Some((view.key.clone(), act)),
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

    fn tree_chart(
        &mut self,
        view: &TreeView<'_>,
        geometry: &Arc<Geometry>,
        camera: graph::Camera,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let accent = self.ui.appearance.accent();
        let scale = camera.scale;
        let mut chart = div()
            .relative()
            .w(px(geometry.size[0] * scale))
            .h(px(geometry.size[1] * scale))
            .child(tree_connectors(geometry.clone(), scale));
        for (index, condition) in geometry.labels.iter().enumerate() {
            if !self.graph_visible(&camera, condition.rect) {
                continue;
            }
            chart = chart.child(self.tree_condition_node(
                index,
                condition,
                &view.scope,
                scale,
                accent,
                cx,
            ));
        }
        for (i, pick) in geometry.picks.iter().enumerate() {
            if !self.graph_visible(&camera, pick.rect) {
                continue;
            }
            let (x, y, w, h) = pick.rect;
            chart = chart.child(
                div()
                    .absolute()
                    .left(px(x * scale))
                    .top(px(y * scale))
                    .w(px(w * scale))
                    .h(px(h * scale))
                    .child(self.tree_act_tile(
                        view,
                        format!("pick-{i}"),
                        (pick.act, pick.chance),
                        scale,
                        cx,
                    )),
            );
        }
        self.graph_surface(camera, geometry.size, chart.into_any_element(), cx)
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
        let Some(tree) = self.tree_for(script, cx) else {
            return column()
                .p_4()
                .child(muted("Building the fight tree…"))
                .into_any_element();
        };
        let title = script.title;
        let geometry_key = self.inspector.encounters[title]
            .tree
            .cache
            .as_ref()
            .expect("loaded tree")
            .0
            .clone();
        let geometry = self.inspector.encounters[title]
            .tree
            .geometry
            .entry(geometry_key.clone())
            .or_insert_with(|| Arc::new(Geometry::new(&tree)))
            .clone();
        let view_key = format!(
            "tree/{geometry_key}/{:?}",
            window.window_handle().window_id()
        );
        let camera = self.graph_camera(view_key, geometry.size, cx);
        let focus = self.inspector.encounters[title]
            .tree
            .focus
            .filter(|a| tree.acts.contains_key(a));
        let view = TreeView {
            script,
            tree: &tree,
            scope: script.act_scope(),
            key: self.act_key(context.game, script.data, script.get().battle_id),
            focus,
            follows: focus
                .and_then(|a| tree.acts.get(&a))
                .map(|n| n.next.iter().map(|(a, _)| *a).collect())
                .unwrap_or_default(),
        };
        let chart = self.tree_chart(&view, &geometry, camera, cx);
        let detail = focus.map(|act| self.tree_act_detail(context, &view, act, window, cx));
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
                        c.child(
                            self.assumption_row(
                                view.script.title,
                                "tree-flag",
                                &tree.assumptions,
                                &view.scope,
                                cx,
                            )
                            .px_2(),
                        )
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
    use super::{Outcome, Step, collect_preview_animations};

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
}
