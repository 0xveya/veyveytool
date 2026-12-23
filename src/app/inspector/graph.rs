//! Native graph layout and a shared pan/zoom camera.
use super::*;

gpui::actions!(behavior_graph, [FitGraph]);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::app) struct Key {
    pub source: String,
    pub title: Title,
    pub enemy: u32,
    pub script: usize,
    pub function: usize,
    pub mode: AiMode,
}

/// Laid-out flowcharts and the camera of every graph on screen.
#[derive(Default)]
pub(super) struct State {
    pub views: HashMap<String, View>,
    pub flows: HashMap<Key, Arc<FlowGeometry>>,
    keys_bound: bool,
}

impl State {
    pub fn clear(&mut self) {
        self.views.clear();
        self.flows.clear();
    }
}

pub(super) fn act_number(text: &str) -> Option<u32> {
    text.strip_prefix("Act ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn simplify_esd(function: &mut FunctionView) {
    for block in &mut function.graph.blocks {
        if let Exit::Branch { cond, yes, .. } = &block.exit
            && matches!(cond.trim(), "true" | "1")
        {
            block.exit = Exit::Goto(*yes);
        }
    }
    let redirect = |mut target: usize| {
        let mut seen = Vec::new();
        while !seen.contains(&target) {
            seen.push(target);
            let block = &function.graph.blocks[target];
            if !block.stmts.is_empty() {
                break;
            }
            if let Exit::Goto(next) = block.exit {
                target = next;
            } else {
                break;
            }
        }
        target
    };
    let targets: Vec<_> = (0..function.graph.blocks.len()).map(redirect).collect();
    for block in &mut function.graph.blocks {
        match &mut block.exit {
            Exit::Goto(target) => *target = targets[*target],
            Exit::Branch { yes, no, .. } => {
                *yes = targets[*yes];
                *no = targets[*no];
            }
            Exit::Return => {}
        }
    }
}

/// Keep each weighted act visible as its own preview card.
fn split_acts(function: &mut FunctionView) {
    use veyveytool_inspector::luadec::Block;
    let source = &function.graph.blocks;
    let mut entries = Vec::new();
    let mut blocks = Vec::new();
    let stride = source.iter().map(|b| b.stmts.len() + 1).max().unwrap_or(1);
    for block in source {
        entries.push(blocks.len());
        let split = block.stmts.iter().any(|s| act_number(&s.text).is_some());
        let count = if split {
            block.stmts.len() + usize::from(matches!(block.exit, Exit::Branch { .. }))
        } else {
            1
        };
        for part in 0..count {
            blocks.push(Block {
                id: blocks.len(),
                start: block.start.saturating_mul(stride) + part,
                end: block.end.saturating_mul(stride) + part,
                stmts: if split {
                    block.stmts.get(part).cloned().into_iter().collect()
                } else {
                    block.stmts.clone()
                },
                exit: if part + 1 < count {
                    Exit::Goto(blocks.len() + 1)
                } else {
                    block.exit.clone()
                },
            });
        }
    }
    for (index, block) in source.iter().enumerate() {
        let last = entries.get(index + 1).copied().unwrap_or(blocks.len()) - 1;
        blocks[last].exit = match &block.exit {
            Exit::Goto(t) => Exit::Goto(entries[*t]),
            Exit::Branch { cond, yes, no } => Exit::Branch {
                cond: cond.clone(),
                yes: entries[*yes],
                no: entries[*no],
            },
            Exit::Return => Exit::Return,
        };
    }
    function.graph.blocks = blocks;
}

/// ESD states precede their condition blocks in storage; visit in flow order.
fn esd_layout(graph: &veyveytool_inspector::Graph) -> Vec<(usize, usize)> {
    let mut order: Vec<_> = (0..graph.blocks.len()).collect();
    order.sort_by_key(|i| graph.blocks[*i].start);
    let mut rows = vec![0; order.len()];
    for id in &order {
        for (next, _) in graph.successors(*id) {
            if !graph.is_back(*id, next) {
                rows[next] = rows[next].max(rows[*id] + 1);
            }
        }
    }
    let mut columns = HashMap::<usize, usize>::new();
    rows.into_iter()
        .map(|row| {
            let column = columns.entry(row).or_default();
            let result = (*column, row);
            *column += 1;
            result
        })
        .collect()
}

pub(super) type Rect = (f32, f32, f32, f32);
pub(super) type Edge = (usize, usize, &'static str, bool);

pub(super) struct FlowGeometry {
    pub function: FunctionView,
    source: FunctionView,
    labels: veyveytool_labels::Book,
    scope: veyveytool_labels::Scope,
    pub originals: Vec<String>,
    pub reachable: Vec<bool>,
    pub rects: Vec<Rect>,
    pub edges: Vec<Edge>,
    pub size: [f32; 2],
    pub titles: Vec<String>,
    lines: Vec<Vec<(String, Option<u32>)>>,
    expanded: std::collections::BTreeSet<usize>,
    raw: bool,
    pub code: Vec<Vec<lua::Line>>,
    pub conditions: Vec<lua::Line>,
}

impl FlowGeometry {
    pub fn lines(&self, id: usize) -> &[(String, Option<u32>)] {
        &self.lines[id]
    }

    pub fn toggle(&self, id: usize, cx: &App) -> Self {
        let mut expanded = self.expanded.clone();
        if !expanded.remove(&id) {
            expanded.insert(id);
        }
        Self::build(
            self.source.clone(),
            self.raw,
            expanded,
            &self.labels,
            &self.scope,
            cx,
        )
    }

    pub fn new(
        function: FunctionView,
        raw: bool,
        labels: &veyveytool_labels::Book,
        scope: &veyveytool_labels::Scope,
        cx: &App,
    ) -> Self {
        Self::build(function, raw, Default::default(), labels, scope, cx)
    }

    fn build(
        mut function: FunctionView,
        raw: bool,
        expanded: std::collections::BTreeSet<usize>,
        labels: &veyveytool_labels::Book,
        scope: &veyveytool_labels::Scope,
        cx: &App,
    ) -> Self {
        let source = function.clone();
        let esd = function.name.starts_with("StateGroup_");
        if esd {
            simplify_esd(&mut function);
        } else if !raw {
            split_acts(&mut function);
        }
        let originals = function
            .graph
            .blocks
            .iter()
            .map(|block| {
                let mut text = block
                    .stmts
                    .iter()
                    .map(|s| s.text.clone())
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Exit::Branch { cond, .. } = &block.exit {
                    text.push('\n');
                    text.push_str(cond);
                }
                if let Some(state) = block
                    .stmts
                    .first()
                    .and_then(|s| s.text.strip_prefix("-- state "))
                {
                    text.push_str(&format!("\nState {state}"));
                }
                text
            })
            .collect();
        for block in &mut function.graph.blocks {
            for stmt in &mut block.stmts {
                stmt.text = if raw || esd {
                    labels.render_lua(scope, &stmt.text).text
                } else {
                    labels.render(scope, &stmt.text).text
                };
            }
            if let Exit::Branch { cond, .. } = &mut block.exit {
                *cond = if raw || esd {
                    labels.render_lua(scope, cond).text
                } else {
                    labels.render(scope, cond).text
                };
            }
        }
        let raw = raw && !esd;
        let graph = &function.graph;
        let reachable = graph.reachable();
        let layout: Vec<(usize, usize)> = if esd {
            esd_layout(graph)
        } else {
            graph.layout()
        }
        .into_iter()
        .enumerate()
        .map(|(id, place)| if reachable[id] { place } else { (0, 0) })
        .collect();
        let titles: Vec<String> = graph
            .blocks
            .iter()
            .enumerate()
            .map(|(id, block)| {
                if esd {
                    return match &block.exit {
                        Exit::Branch { cond, .. } => {
                            veyveytool_inspector::fight::human::esd_condition(cond)
                        }
                        _ => block
                            .stmts
                            .iter()
                            .find(|s| !s.text.starts_with("--"))
                            .map(|s| veyveytool_inspector::fight::human::esd_statement(&s.text))
                            .or_else(|| {
                                block
                                    .stmts
                                    .first()
                                    .and_then(|s| s.text.strip_prefix("-- state "))
                                    .map(|id| format!("State {id}"))
                            })
                            .unwrap_or_else(|| "End".into()),
                    };
                }
                if raw {
                    let kind = match block.exit {
                        Exit::Branch { .. } => "decision",
                        Exit::Return => "end",
                        Exit::Goto(_) => "step",
                    };
                    format!("{kind} {id}")
                } else {
                    match &block.exit {
                        Exit::Branch { cond, .. } => {
                            format!("{}?", cond.trim().trim_end_matches('?').trim_end())
                        }
                        _ => block
                            .stmts
                            .first()
                            .map(|s| s.text.clone())
                            .unwrap_or_else(|| "End".into()),
                    }
                }
            })
            .collect();
        let lines: Vec<Vec<(String, Option<u32>)>> = graph
            .blocks
            .iter()
            .enumerate()
            .map(|(id, block)| {
                let skip = usize::from(!raw && !matches!(block.exit, Exit::Branch { .. }));
                let mut lines: Vec<_> = block
                    .stmts
                    .iter()
                    .filter(|s| !esd || !s.text.starts_with("--"))
                    .skip(if esd {
                        usize::from(!matches!(block.exit, Exit::Branch { .. }))
                    } else {
                        skip
                    })
                    .flat_map(|s| {
                        s.text.lines().map(|text| {
                            (
                                if esd {
                                    veyveytool_inspector::fight::human::esd_statement(text)
                                } else {
                                    text.to_owned()
                                },
                                s.attacks.first().map(|a| a.animation),
                            )
                        })
                    })
                    .collect();
                let limit = if raw { 3 } else { MAX_LINES };
                if !expanded.contains(&id) && lines.len() > limit {
                    let extra = lines.len() - limit;
                    lines.truncate(limit);
                    lines.push((format!("… {extra} more"), None));
                } else if expanded.contains(&id) {
                    lines.push(("Show less".into(), None));
                }
                lines
            })
            .collect();
        let texts: Vec<String> = lines
            .iter()
            .flat_map(|lines| lines.iter().map(|(text, _)| text.clone()))
            .chain(graph.blocks.iter().map(|block| match &block.exit {
                Exit::Branch { cond, .. } => format!("if {}", cond.trim().trim_end_matches('?')),
                _ => String::new(),
            }))
            .collect();
        let mut highlighted = lua::highlight(&texts, cx).into_iter();
        let code = lines
            .iter()
            .map(|lines| highlighted.by_ref().take(lines.len()).collect())
            .collect();
        let conditions = highlighted.collect();
        let mut heights = vec![0f32; graph.blocks.len()];
        for (id, block) in graph.blocks.iter().enumerate() {
            let extra = match block.exit {
                Exit::Branch { .. } if raw => 1.6,
                Exit::Branch { .. } => 0.,
                Exit::Return => 1.,
                Exit::Goto(_) => 0.,
            };
            heights[id] =
                (if raw { 26. } else { 42. }) + (lines[id].len() as f32 + extra).max(1.) * LINE_H;
        }
        if !raw {
            for (id, title) in titles.iter().enumerate() {
                if act_number(title).is_some()
                    || (esd && graph.blocks[id].stmts.iter().any(|s| !s.attacks.is_empty()))
                {
                    heights[id] = heights[id].max(88.);
                }
            }
        }
        let rows = layout.iter().map(|(_, r)| *r).max().unwrap_or(0) + 1;
        let cols = layout.iter().map(|(c, _)| *c).max().unwrap_or(0) + 1;
        let mut row_h = vec![0f32; rows];
        for (id, (_, r)) in layout.iter().enumerate() {
            if reachable[id] {
                row_h[*r] = row_h[*r].max(heights[id]);
            }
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
            source,
            labels: labels.clone(),
            scope: scope.clone(),
            originals,
            code,
            conditions,
            titles,
            lines,
            expanded,
            raw,
            reachable,
            rects,
            edges,
            size: [width, height],
        }
    }
}

/// Where a graph's [`View`] puts it this frame.
pub(super) struct Camera {
    key: String,
    pub scale: f32,
    offset: [f32; 2],
}

pub(super) struct View {
    offset: [f32; 2],
    scale: f32,
    auto: bool,
    tree: bool,
    fitted: bool,
    size: [f32; 2],
    bounds: Bounds<Pixels>,
    graph: [f32; 2],
    drag: Option<(Point<Pixels>, [f32; 2], bool)>,
    focus: FocusHandle,
}

impl View {
    fn visible(&self, (x, y, w, h): Rect) -> bool {
        let size = self.bounds.size;
        if size.width <= px(1.) || size.height <= px(1.) {
            return true;
        }
        let left = self.offset[0] + x * self.scale;
        let top = self.offset[1] + y * self.scale;
        left < f32::from(size.width)
            && top < f32::from(size.height)
            && left + w * self.scale > 0.
            && top + h * self.scale > 0.
    }

    pub fn fit(&mut self) {
        self.auto = true;
        self.fitted = true;
        self.size = [0.; 2];
    }

    fn fit_size(&mut self, size: [f32; 2], graph: [f32; 2]) {
        self.size = size;
        self.graph = graph;
        (self.scale, self.offset) = if self.fitted {
            let scale = ((size[0] - 24.) / graph[0].max(1.))
                .min((size[1] - 24.) / graph[1].max(1.))
                .min(1.);
            (
                scale,
                [
                    (size[0] - graph[0] * scale) / 2.,
                    (size[1] - graph[1] * scale) / 2.,
                ],
            )
        } else {
            auto_fit(size, graph, self.tree)
        };
    }

    fn zoom(&mut self, position: Point<Pixels>, factor: f32) {
        let anchor = [
            f32::from(position.x - self.bounds.origin.x),
            f32::from(position.y - self.bounds.origin.y),
        ];
        let scale = (self.scale * factor).clamp(0.02, 2.);
        self.offset = zoom_offset(self.offset, self.scale, scale, anchor);
        self.scale = scale;
        self.auto = false;
    }
}

fn auto_fit(size: [f32; 2], graph: [f32; 2], tree: bool) -> (f32, [f32; 2]) {
    let fit = ((size[0] - 24.).max(1.) / graph[0].max(1.))
        .min((size[1] - 24.).max(1.) / graph[1].max(1.))
        .min(1.);
    // Large graphs start at a readable size; the rest is reached by panning.
    if tree || fit < 0.85 {
        (1., [12.; 2])
    } else {
        (
            fit,
            [
                (size[0] - graph[0] * fit) / 2.,
                (size[1] - graph[1] * fit) / 2.,
            ],
        )
    }
}

fn zoom_offset(offset: [f32; 2], before: f32, after: f32, anchor: [f32; 2]) -> [f32; 2] {
    std::array::from_fn(|i| anchor[i] - (anchor[i] - offset[i]) * after / before)
}

impl Desktop {
    pub(super) fn graph_camera(
        &mut self,
        key: String,
        graph: [f32; 2],
        cx: &mut Context<Self>,
    ) -> Camera {
        if !self.inspector.graphs.keys_bound {
            cx.bind_keys([KeyBinding::new("f", FitGraph, Some("BehaviorGraph"))]);
            self.inspector.graphs.keys_bound = true;
        }
        let view = self
            .inspector
            .graphs
            .views
            .entry(key.clone())
            .or_insert_with(|| View {
                offset: [0.; 2],
                scale: 1.,
                auto: true,
                tree: key.starts_with("tree/"),
                fitted: false,
                size: [0.; 2],
                bounds: Bounds::default(),
                graph: [0.; 2],
                drag: None,
                focus: cx.focus_handle(),
            });
        let size = [
            f32::from(view.bounds.size.width),
            f32::from(view.bounds.size.height),
        ];
        if view.auto && (size != view.size || graph != view.graph) && size[0] > 1. && size[1] > 1. {
            view.fit_size(size, graph);
        }
        Camera {
            scale: view.scale,
            offset: view.offset,
            key,
        }
    }

    pub(super) fn graph_visible(&self, camera: &Camera, rect: Rect) -> bool {
        self.inspector.graphs.views[&camera.key].visible(rect)
    }

    pub(super) fn graph_surface(
        &mut self,
        camera: Camera,
        graph: [f32; 2],
        content: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Camera { key, offset, .. } = camera;
        let view = &self.inspector.graphs.views[&key];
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
                        .graphs
                        .views
                        .get_mut(&bounds_key)
                        .expect("graph view");
                    view.bounds = bounds;
                    let size = [f32::from(bounds.size.width), f32::from(bounds.size.height)];
                    if view.auto
                        && (size != view.size || graph != view.graph)
                        && size[0] > 1.
                        && size[1] > 1.
                    {
                        view.fit_size(size, graph);
                        window.request_animation_frame();
                        cx.notify();
                    }
                });
            })
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                let view = this
                    .inspector
                    .graphs
                    .views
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
                    .graphs
                    .views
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
                        .graphs
                        .views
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
                    .graphs
                    .views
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
                        .graphs
                        .views
                        .get_mut(&up_key)
                        .expect("graph view")
                        .drag = None;
                }),
            )
            .key_context("BehaviorGraph")
            .on_action(cx.listener(move |this, _: &FitGraph, _, cx| {
                this.inspector
                    .graphs
                    .views
                    .get_mut(&key_key)
                    .expect("graph view")
                    .fit();
                cx.stop_propagation();
                cx.notify();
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
    use super::{auto_fit, zoom_offset};

    #[test]
    fn automatic_fit_preserves_readable_text() {
        assert_eq!(auto_fit([440., 300.], [400., 180.], true), (1., [12.; 2]));
        for tree in [true, false] {
            assert_eq!(auto_fit([440., 300.], [1200., 1800.], tree), (1., [12.; 2]));
        }
        let (scale, _) = auto_fit([440., 300.], [460., 180.], false);
        assert!((0.85..=1.).contains(&scale));
    }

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

#[cfg(test)]
mod esd_tests {
    use super::{Exit, FunctionView, simplify_esd};
    use veyveytool_inspector::luadec::{Block, Graph, Stmt};

    #[test]
    fn unconditional_esd_checks_become_direct_edges() {
        let state = |id, text: &str, exit| Block {
            id,
            start: id,
            end: id,
            stmts: if text.is_empty() {
                vec![]
            } else {
                vec![Stmt {
                    text: text.into(),
                    attacks: vec![],
                }]
            },
            exit,
        };
        let mut function = FunctionView {
            name: "StateGroup_1".into(),
            params: vec![],
            line: 0,
            depth: 1,
            attacks: vec![],
            graph: Graph {
                blocks: vec![
                    state(0, "-- state 0", Exit::Goto(2)),
                    state(1, "-- state 1", Exit::Return),
                    state(
                        2,
                        "",
                        Exit::Branch {
                            cond: "true".into(),
                            yes: 1,
                            no: 0,
                        },
                    ),
                ],
            },
        };
        simplify_esd(&mut function);
        assert!(matches!(function.graph.blocks[0].exit, Exit::Goto(1)));
        assert_eq!(function.graph.reachable(), vec![true, true, false]);
    }
}
