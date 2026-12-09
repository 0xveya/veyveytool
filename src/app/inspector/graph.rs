//! Native graph layout and a shared pan/zoom camera.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub title: Title,
    pub enemy: u32,
    pub script: usize,
    pub function: usize,
    pub mode: AiMode,
}

pub(super) type Rect = (f32, f32, f32, f32);
pub(super) type Edge = (usize, usize, &'static str, bool);

pub(super) struct FlowGeometry {
    pub function: FunctionView,
    pub reachable: Vec<bool>,
    pub rects: Vec<Rect>,
    pub edges: Vec<Edge>,
    pub size: [f32; 2],
}

impl FlowGeometry {
    pub fn lines(&self, id: usize) -> Vec<(String, Option<u32>)> {
        let mut lines: Vec<_> = self.function.graph.blocks[id]
            .stmts
            .iter()
            .map(|s| (s.text.clone(), s.attacks.first().map(|a| a.animation)))
            .collect();
        if lines.len() > MAX_LINES {
            let extra = lines.len() - MAX_LINES + 1;
            lines.truncate(MAX_LINES - 1);
            lines.push((format!("… {extra} more lines (Pseudo-Lua shows all)"), None));
        }
        lines
    }

    pub fn new(function: FunctionView) -> Self {
        let graph = &function.graph;
        let reachable = graph.reachable();
        let layout: Vec<(usize, usize)> = graph
            .layout()
            .into_iter()
            .enumerate()
            .map(|(id, place)| if reachable[id] { place } else { (0, 0) })
            .collect();
        // Node heights from their content, then row heights.
        let lines_of = |id: usize| -> Vec<(String, Option<u32>)> {
            let block = &graph.blocks[id];
            let mut lines: Vec<(String, Option<u32>)> = block
                .stmts
                .iter()
                .map(|s| (s.text.clone(), s.attacks.first().map(|a| a.animation)))
                .collect();
            if lines.len() > MAX_LINES {
                let extra = lines.len() - MAX_LINES + 1;
                lines.truncate(MAX_LINES - 1);
                lines.push((format!("… {extra} more lines (Pseudo-Lua shows all)"), None));
            }
            lines
        };
        let mut heights = vec![0f32; graph.blocks.len()];
        for (id, block) in graph.blocks.iter().enumerate() {
            let extra = match block.exit {
                Exit::Branch { .. } => 1.6,
                Exit::Return => 1.,
                Exit::Goto(_) => 0.,
            };
            heights[id] = 26. + (lines_of(id).len() as f32 + extra).max(1.) * LINE_H;
        }
        let rows = layout.iter().map(|(_, r)| *r).max().unwrap_or(0) + 1;
        let cols = layout.iter().map(|(c, _)| *c).max().unwrap_or(0) + 1;
        let mut row_h = vec![0f32; rows];
        for (id, (_, r)) in layout.iter().enumerate() {
            row_h[*r] = row_h[*r].max(heights[id]);
        }
        let mut row_y = vec![24f32; rows];
        for r in 1..rows {
            row_y[r] = row_y[r - 1] + row_h[r - 1] + GAP_Y;
        }
        let rects: Vec<(f32, f32, f32, f32)> = layout
            .iter()
            .enumerate()
            .map(|(id, (c, r))| {
                (
                    24. + *c as f32 * (NODE_W + GAP_X),
                    row_y[*r],
                    NODE_W,
                    heights[id],
                )
            })
            .collect();
        let width = 24. + cols as f32 * (NODE_W + GAP_X) + 60.;
        let height = row_y[rows - 1] + row_h[rows - 1] + 40.;
        let edges: Vec<(usize, usize, &'static str, bool)> = graph
            .edges()
            .into_iter()
            .filter(|e| reachable[e.from])
            .map(|e| (e.from, e.to, e.label, e.back))
            .collect();
        Self {
            function,
            reachable,
            rects,
            edges,
            size: [width, height],
        }
    }
}

pub(super) struct View {
    offset: [f32; 2],
    scale: f32,
    auto: bool,
    size: [f32; 2],
    bounds: Bounds<Pixels>,
    drag: Option<(Point<Pixels>, [f32; 2], bool)>,
    focus: FocusHandle,
}

impl View {
    pub fn fit(&mut self) {
        self.auto = true;
        self.size = [0.; 2];
    }

    fn fit_size(&mut self, size: [f32; 2], graph: [f32; 2]) {
        self.size = size;
        // Fit may go below the manual zoom minimum for very large graphs.
        self.scale = ((size[0] - 32.).max(1.) / graph[0].max(1.))
            .min((size[1] - 32.).max(1.) / graph[1].max(1.))
            .min(1.);
        self.offset = [
            (size[0] - graph[0] * self.scale) / 2.,
            (size[1] - graph[1] * self.scale) / 2.,
        ];
    }

    fn zoom(&mut self, position: Point<Pixels>, factor: f32) {
        let anchor = [
            f32::from(position.x - self.bounds.origin.x),
            f32::from(position.y - self.bounds.origin.y),
        ];
        let scale = (self.scale * factor).clamp(self.scale.min(0.4), 2.);
        self.offset = zoom_offset(self.offset, self.scale, scale, anchor);
        self.scale = scale;
        self.auto = false;
    }
}

fn zoom_offset(offset: [f32; 2], before: f32, after: f32, anchor: [f32; 2]) -> [f32; 2] {
    std::array::from_fn(|i| anchor[i] - (anchor[i] - offset[i]) * after / before)
}

impl Desktop {
    pub(super) fn graph_camera(
        &mut self,
        key: &str,
        graph: [f32; 2],
        cx: &mut Context<Self>,
    ) -> (f32, [f32; 2]) {
        let view = self
            .inspector
            .graph_views
            .entry(key.to_owned())
            .or_insert_with(|| View {
                offset: [0.; 2],
                scale: 1.,
                auto: true,
                size: [0.; 2],
                bounds: Bounds::default(),
                drag: None,
                focus: cx.focus_handle(),
            });
        let size = [
            f32::from(view.bounds.size.width),
            f32::from(view.bounds.size.height),
        ];
        if view.auto && size != view.size && size[0] > 1. && size[1] > 1. {
            view.fit_size(size, graph);
        }
        (view.scale, view.offset)
    }

    pub(super) fn graph_surface(
        &mut self,
        key: String,
        graph: [f32; 2],
        offset: [f32; 2],
        content: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = &self.inspector.graph_views[&key];
        let focus = view.focus.clone();
        let fit_key = key.clone();
        let bounds_key = key.clone();
        let scroll_key = key.clone();
        let pinch_key = key.clone();
        let down_key = key.clone();
        let move_key = key.clone();
        let up_key = key.clone();
        let key_key = key.clone();
        let desktop = cx.entity().downgrade();
        div()
            .id(SharedString::from(key.clone()))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x0c0c0f))
            .cursor_grab()
            .track_focus(&focus)
            .on_prepaint(move |bounds, window, cx| {
                let Some(desktop) = desktop.upgrade() else {
                    return;
                };
                desktop.update(cx, |this, cx| {
                    let view = this
                        .inspector
                        .graph_views
                        .get_mut(&bounds_key)
                        .expect("graph view");
                    view.bounds = bounds;
                    let size = [f32::from(bounds.size.width), f32::from(bounds.size.height)];
                    if view.auto && size != view.size && size[0] > 1. && size[1] > 1. {
                        view.fit_size(size, graph);
                        window.request_animation_frame();
                        cx.notify();
                    }
                });
            })
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                let view = this
                    .inspector
                    .graph_views
                    .get_mut(&scroll_key)
                    .expect("graph view");
                let delta = e.delta.pixel_delta(px(20.));
                if e.modifiers.control || e.modifiers.platform {
                    view.zoom(e.position, (f32::from(delta.y) * 0.004).exp());
                } else {
                    view.auto = false;
                    if e.modifiers.shift {
                        view.offset[0] += f32::from(delta.y) + f32::from(delta.x);
                    } else {
                        view.offset[0] += f32::from(delta.x);
                        view.offset[1] += f32::from(delta.y);
                    }
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(move |this, e: &PinchEvent, _, cx| {
                this.inspector
                    .graph_views
                    .get_mut(&pinch_key)
                    .expect("graph view")
                    .zoom(e.position, (1. + e.delta).max(0.01));
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    let view = this
                        .inspector
                        .graph_views
                        .get_mut(&down_key)
                        .expect("graph view");
                    view.focus.focus(window, cx);
                    if e.click_count == 2 {
                        view.fit();
                        cx.notify();
                    }
                    view.drag = Some((e.position, view.offset, false));
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                let view = this
                    .inspector
                    .graph_views
                    .get_mut(&move_key)
                    .expect("graph view");
                if e.pressed_button != Some(MouseButton::Left) {
                    view.drag = None;
                    return;
                }
                if let Some((start, offset, moved)) = &mut view.drag {
                    let delta = e.position - *start;
                    *moved |= f32::from(delta.x).abs() + f32::from(delta.y).abs() > 4.;
                    if *moved {
                        view.auto = false;
                        view.offset = [
                            offset[0] + f32::from(delta.x),
                            offset[1] + f32::from(delta.y),
                        ];
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| {
                    this.inspector
                        .graph_views
                        .get_mut(&up_key)
                        .expect("graph view")
                        .drag = None;
                }),
            )
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key.eq_ignore_ascii_case("f")
                    && e.keystroke.modifiers == Default::default()
                {
                    this.inspector
                        .graph_views
                        .get_mut(&key_key)
                        .expect("graph view")
                        .fit();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(
                div()
                    .absolute()
                    .left(px(offset[0]))
                    .top(px(offset[1]))
                    .child(content),
            )
            .child(
                div().absolute().right_2().bottom_2().child(
                    self.icon_button(
                        format!("fit-{key}"),
                        "target",
                        "Fit graph · F · double-click empty space",
                        Action::Inspector(InspectorAction::FitGraph(fit_key)),
                        true,
                        cx,
                    )
                    .small()
                    .bg(rgb(SURFACE)),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::zoom_offset;

    #[test]
    fn zoom_keeps_the_world_point_under_the_pointer() {
        for (before, after) in [(1., 2.), (2., 0.4), (0.15, 0.4)] {
            let offset = [-120., 75.];
            let anchor = [231., 146.];
            let next = zoom_offset(offset, before, after, anchor);
            for i in 0..2 {
                let world = (anchor[i] - offset[i]) / before;
                assert!((next[i] + world * after - anchor[i]).abs() < 0.001);
            }
        }
    }
}
