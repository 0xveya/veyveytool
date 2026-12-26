//! Draws one function's [`FlowGeometry`]: its nodes, the edges between them
//! and the attacks and names its lines link to.
#[cfg(feature = "viewer3d")]
use super::graph::act_number;
use super::graph::{Edge, FlowGeometry, GAP_Y, LINE_H, Rect};
use super::*;
use veyveytool_inspector::luadec::Block;

/// The function on screen: whose it is, where its nodes are and at what zoom.
struct FlowView<'a> {
    script: ScriptRef<'a>,
    scope: veyveytool_labels::Scope,
    key: graph::Key,
    geometry: &'a Arc<FlowGeometry>,
    scale: f32,
}

impl FlowView<'_> {
    fn block(&self, id: usize) -> &Block {
        &self.geometry.function.graph.blocks[id]
    }

    /// The attack a node is titled after.
    fn title_attack(&self, id: usize) -> Option<u32> {
        let block = self.block(id);
        (self.geometry.plain() && !matches!(block.exit, Exit::Branch { .. }))
            .then(|| block.stmts.iter().find_map(|s| s.attacks.first()))
            .flatten()
            .map(|attack| attack.animation)
    }

    /// The animation previewed beside a node: its act's first attack, else
    /// the one it is titled after.
    #[cfg(feature = "viewer3d")]
    fn preview_animation(&self, id: usize) -> Option<u64> {
        if !self.geometry.plain() {
            return None;
        }
        let script = self.script.get();
        act_number(&self.geometry.titles[id])
            .and_then(|act| script.acts.iter().find(|a| a.number == act))
            .and_then(|act| script.functions.get(act.function))
            .and_then(|function| function.attacks.first())
            .map(|attack| attack.animation)
            .or_else(|| self.title_attack(id))
            .map(u64::from)
    }
}

/// The corners of an edge: down and across to the next node, or around the
/// right side when it loops back.
fn edge_route(from: Rect, to: Rect, label: &str, back: bool) -> [[f32; 2]; 4] {
    let (fx, fy, fw, fh) = from;
    let (tx, ty, tw, _) = to;
    if back {
        let right = fx.max(tx) + fw.max(tw) + 18.;
        [
            [fx + fw, fy + fh / 2.],
            [right, fy + fh / 2.],
            [right, ty + 12.],
            [tx + tw, ty + 12.],
        ]
    } else {
        let side = match label {
            "no" => 40.,
            "yes" => -40.,
            _ => 0.,
        };
        let start = [fx + fw / 2. + side, fy + fh];
        let end = [tx + tw / 2., ty];
        let middle = start[1] + (GAP_Y / 2.).min((end[1] - start[1]) / 2.);
        [start, [start[0], middle], [end[0], middle], end]
    }
}

/// An arrow head with its tip at `tip`, pointing left into a loop's target or
/// down into the next node.
fn arrow_head([x, y]: [f32; 2], back: bool) -> [[f32; 2]; 3] {
    if back {
        [[x, y], [x + 7., y - 4.], [x + 7., y + 4.]]
    } else {
        [[x, y], [x - 4., y - 7.], [x + 4., y - 7.]]
    }
}

fn paint_edge(
    geometry: &FlowGeometry,
    (from, to, label, back): &Edge,
    origin: Point<Pixels>,
    scale: f32,
    window: &mut Window,
) {
    let at = |[x, y]: [f32; 2]| point(origin.x + px(x * scale), origin.y + px(y * scale));
    let color = match *label {
        "yes" => GOOD.get(),
        "no" => BAD.get(),
        _ => FAINT.get(),
    };
    let route = edge_route(geometry.rects[*from], geometry.rects[*to], label, *back);
    let mut line = PathBuilder::stroke(px(1.6 * scale));
    if *back {
        line = line.dash_array(&[px(4. * scale), px(3. * scale)]);
    }
    line.move_to(at(route[0]));
    for corner in &route[1..] {
        line.line_to(at(*corner));
    }
    let [tip, left, right] = arrow_head(route[3], *back);
    let mut head = PathBuilder::fill();
    head.move_to(at(tip));
    head.line_to(at(left));
    head.line_to(at(right));
    head.close();
    for path in [line.build(), head.build()].into_iter().flatten() {
        window.paint_path(path, rgb(color));
    }
}

fn edges_canvas(geometry: Arc<FlowGeometry>, scale: f32) -> impl IntoElement {
    let [width, height] = geometry.size;
    canvas(
        move |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            for edge in &geometry.edges {
                paint_edge(&geometry, edge, bounds.origin, scale, window);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .w(px(width * scale))
    .h(px(height * scale))
}

/// "yes" or "no" beside where a decision's edge leaves it.
fn branch_label((from, _, label, back): &Edge, rects: &[Rect], scale: f32) -> Option<Div> {
    if label.is_empty() || *back {
        return None;
    }
    let (x, y, w, h) = rects[*from];
    let dx = if *label == "no" { 46. } else { -66. };
    Some(
        div()
            .absolute()
            .left(px((x + w / 2. + dx) * scale))
            .top(px((y + h + 2.) * scale))
            .text_size(px(10. * scale))
            .text_color(rgb(if *label == "yes" {
                GOOD.get()
            } else {
                BAD.get()
            }))
            .child(*label),
    )
}

/// Two lines hold about 84 characters.
fn shorten_title(title: String) -> String {
    if title.chars().count() > 84 {
        format!("{}…", title.chars().take(81).collect::<String>())
    } else {
        title
    }
}

impl Desktop {
    pub(super) fn flowchart(
        &mut self,
        script: ScriptRef<'_>,
        function: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let key = graph::Key {
            source: self.inspector.source_key(script),
            title: script.title,
            enemy: self.inspector.enemies.selected[&script.title],
            script: script.index,
            function,
            mode: self.inspector.encounters[script.title].ai.mode,
        };
        let scope = script.scope(Some(function));
        let geometry = self.flow_geometry(script, &key, &scope);
        let camera = self.graph_camera(
            format!("{key:?}/{:?}", window.window_handle().window_id()),
            geometry.size,
            cx,
        );
        let scale = camera.scale;
        let view = FlowView {
            script,
            scope,
            key,
            geometry: &geometry,
            scale,
        };
        let [width, height] = geometry.size;
        let nodes = (0..geometry.rects.len())
            .filter(|id| {
                geometry.reachable[*id] && self.graph_visible(&camera, geometry.rects[*id])
            })
            .map(|id| self.flow_node(&view, id, cx));
        let surface = div()
            .relative()
            .w(px(width * scale))
            .h(px(height * scale))
            .child(edges_canvas(geometry.clone(), scale))
            .children(nodes)
            .children(
                geometry
                    .edges
                    .iter()
                    .filter_map(|edge| branch_label(edge, &geometry.rects, scale)),
            );
        self.graph_surface(camera, geometry.size, surface.into_any_element(), cx)
    }

    fn flow_geometry(
        &mut self,
        script: ScriptRef<'_>,
        key: &graph::Key,
        scope: &veyveytool_labels::Scope,
    ) -> Arc<FlowGeometry> {
        if let Some(geometry) = self.inspector.graphs.flows.get(key) {
            return geometry.clone();
        }
        let function = &script.get().functions[key.function];
        let raw = key.mode != AiMode::Flow;
        let function = if raw || function.name.starts_with("StateGroup_") {
            function.clone()
        } else {
            self.fight_for(script).flowchart(function)
        };
        let geometry = Arc::new(FlowGeometry::new(
            function,
            raw,
            &self.inspector.labels.book,
            scope,
        ));
        self.inspector
            .graphs
            .flows
            .insert(key.clone(), geometry.clone());
        geometry
    }

    fn flow_node(&self, view: &FlowView<'_>, id: usize, cx: &Context<Self>) -> AnyElement {
        let scale = view.scale;
        let (x, y, w, h) = view.geometry.rects[id];
        let decision = matches!(view.block(id).exit, Exit::Branch { .. });
        let node = column()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.grab_graph(e);
                    cx.stop_propagation();
                }),
            )
            .absolute()
            .left(px(x * scale))
            .top(px(y * scale))
            .w(px(w * scale))
            .h(px(h * scale))
            .px(px(8. * scale))
            .py(px(4. * scale))
            .bg(SURFACE.rgb())
            .border(px(scale))
            .border_color(rgb(if decision {
                DECISION.get()
            } else {
                DIVIDER.get()
            }))
            .rounded(px(6. * scale))
            .overflow_hidden()
            .child(self.flow_heading(view, id, cx));
        #[cfg(feature = "viewer3d")]
        let node = match view.preview_animation(id) {
            Some(animation) => node.pl(px(88. * scale)).child(
                self.act_thumbnail(view.script.title, view.script.data, Some(animation))
                    .absolute()
                    .left(px(8. * scale))
                    .top(px(8. * scale))
                    .w(px(72. * scale))
                    .h(px(72. * scale)),
            ),
            None => node,
        };
        node.children((0..view.geometry.lines(id).len()).map(|i| self.flow_line(view, id, i, cx)))
            .children(flow_exit(view, id))
            .id(SharedString::from(format!("symbol-node-{id}")))
            .context_menu(self.symbol_menu(
                view.scope.clone(),
                view.geometry.originals[id].clone(),
                cx,
            ))
            .into_any_element()
    }

    fn flow_heading(&self, view: &FlowView<'_>, id: usize, cx: &Context<Self>) -> AnyElement {
        let FlowView {
            script,
            geometry,
            scale,
            ..
        } = *view;
        let plain = geometry.plain();
        let attack = view.title_attack(id);
        let title = if let Some(animation) = attack {
            self.attack_label(script.title, script.data, u64::from(animation))
        } else if plain {
            self.behavior_line(script.title, script.index, &geometry.titles[id], None)
        } else {
            geometry.titles[id].clone()
        };
        let title = self.named_text(&view.scope, &title);
        let full_title = format!("{}\n{}", title, geometry.originals[id]);
        let heading = div()
            .id(SharedString::from(format!("flow-heading-{id}")))
            .tooltip(move |window, cx| crate::app::widgets::tip(full_title.clone(), window, cx))
            .text_size(px(if plain { 12. * scale } else { 10. * scale }))
            .line_height(px(17. * scale))
            .text_color(rgb(if plain { TEXT.get() } else { MUTED.get() }))
            .h(px(if plain { 34. * scale } else { 16. * scale }))
            .overflow_hidden()
            .child(shorten_title(title));
        let Some(animation) = attack else {
            return heading.into_any_element();
        };
        let game = script.title;
        heading
            .id(SharedString::from(format!("flow-title-{id}")))
            .text_color(ATTACK.rgb())
            .cursor_pointer()
            .child(muted(format!(" · a{animation}")).text_size(px(10. * scale)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.inspector_action(
                    EncounterAction::Animation(u64::from(animation)).of(game),
                    window,
                    cx,
                );
            }))
            .into_any_element()
    }

    /// One line of a node: an attack to play, "… more", or plain text.
    fn flow_line(
        &self,
        view: &FlowView<'_>,
        id: usize,
        index: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        let FlowView {
            script,
            geometry,
            scale,
            ..
        } = *view;
        let plain = geometry.plain();
        let (text, attack) = &geometry.lines(id)[index];
        let line = div()
            .h(px(LINE_H * scale))
            .text_size(px(11.5 * scale))
            .line_height(px(LINE_H * scale))
            .when(!plain, |d| d.font_family("monospace"))
            .truncate()
            .flex()
            .items_center()
            .gap(px(4. * scale))
            .child(if plain {
                div().truncate().child(self.behavior_line(
                    script.title,
                    script.index,
                    text,
                    *attack,
                ))
            } else {
                div().truncate().child(geometry.code[id][index].element())
            })
            .children(attack.filter(|_| plain).map(|id| {
                muted(format!("a{id}"))
                    .text_size(px(10. * scale))
                    .flex_shrink_0()
            }));
        if text.starts_with("… ") || text == "Show less" {
            let key = view.key.clone();
            return line
                .id(SharedString::from(format!("flow-expand-{id}")))
                .text_color(MUTED.rgb())
                .cursor_pointer()
                .hover(|s| s.text_color(TEXT.rgb()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.inspector_action(InspectorAction::ExpandNode(key.clone(), id), window, cx);
                }))
                .into_any_element();
        }
        let Some(animation) = *attack else {
            return line.text_color(TEXT.rgb()).into_any_element();
        };
        let game = script.title;
        line.id(SharedString::from(format!("flow-attack-{id}-{index}")))
            .text_color(ATTACK.rgb())
            .cursor_pointer()
            .hover(|s| s.bg(HOVER.rgb()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.inspector_action(
                    EncounterAction::Animation(u64::from(animation)).of(game),
                    window,
                    cx,
                )
            }))
            .into_any_element()
    }
}

/// How a node ends: the condition of a code decision, or "end" where the
/// function returns without saying so.
fn flow_exit(view: &FlowView<'_>, id: usize) -> Option<Div> {
    let scale = view.scale;
    let block = view.block(id);
    match &block.exit {
        Exit::Branch { .. } if !view.geometry.plain() => Some(
            div()
                .mt(px(4. * scale))
                .text_size(px(11.5 * scale))
                .font_family("monospace")
                .text_color(DECISION.rgb())
                .truncate()
                .child(view.geometry.conditions[id].element()),
        ),
        Exit::Return
            if !view.geometry.is_state_group()
                && block.stmts.iter().all(|s| !s.text.starts_with("return")) =>
        {
            Some(muted("end").text_size(px(11. * scale)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{edge_route, shorten_title};

    #[test]
    fn edges_leave_and_enter_their_nodes() {
        let upper = (0., 0., 320., 60.);
        let lower = (400., 200., 320., 60.);
        let route = edge_route(upper, lower, "yes", false);
        assert_eq!(route[0], [120., 60.]);
        assert_eq!(route[3], [560., 200.]);
        assert!(route[1][1] > 60. && route[1][1] < 200.);
        assert_eq!(route[1][1], route[2][1]);

        // Loops go around the right of both nodes.
        let route = edge_route(lower, upper, "", true);
        assert_eq!(route[0], [720., 230.]);
        assert_eq!(route[3], [320., 12.]);
        assert!(route[1][0] > 720. && route[2][0] == route[1][0]);
    }

    #[test]
    fn long_titles_are_cut_by_characters() {
        let fits = "é".repeat(84);
        assert_eq!(shorten_title(fits.clone()), fits);
        let cut = shorten_title("é".repeat(85));
        assert_eq!(cut.chars().count(), 82);
        assert!(cut.ends_with('…'));
    }
}
