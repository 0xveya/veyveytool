//! The shared pan/zoom camera of the flowchart and the fight tree.
use super::*;

gpui::actions!(behavior_graph, [FitGraph]);

/// The camera of every graph on screen.
#[derive(Default)]
pub(super) struct State {
    pub views: HashMap<String, View>,
    keys_bound: bool,
}

impl State {
    pub fn clear(&mut self) {
        self.views.clear();
    }
}

/// Left, top, width and height in graph units.
pub(super) type Rect = (f32, f32, f32, f32);

/// Where a graph's [`View`] puts it this frame.
pub(super) struct Camera {
    key: String,
    pub scale: f32,
    offset: [f32; 2],
}

/// How a chart is made to fit its pane until somebody moves it.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    /// All of it, if it stays readable.
    Whole,
    /// As wide as its pane and read downwards.
    Rows,
    /// Its whole width if it stays readable, whatever its height.
    Columns,
}

impl Fit {
    fn of(key: &str) -> Self {
        match key.split('/').next() {
            Some("tree") => Self::Rows,
            Some("columns") => Self::Columns,
            _ => Self::Whole,
        }
    }
}

pub(super) struct View {
    offset: [f32; 2],
    scale: f32,
    auto: bool,
    kind: Fit,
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

    /// Moves as little as it takes to have the whole height of `rect` on
    /// screen, or its top if it doesn't fit.
    fn reveal(&mut self, (x, y, _, h): Rect) {
        const MARGIN: f32 = 16.;
        let left = self.offset[0] + x * self.scale;
        if self.kind != Fit::Rows && !(0. ..f32::from(self.bounds.size.width)).contains(&left) {
            self.offset[0] -= left - MARGIN;
            self.auto = false;
        }
        let height = f32::from(self.bounds.size.height);
        let top = self.offset[1] + y * self.scale;
        let bottom = top + h * self.scale;
        if top >= MARGIN && bottom <= height - MARGIN {
            return;
        }
        let up = bottom - (height - MARGIN);
        self.offset[1] -= if top < MARGIN {
            top - MARGIN
        } else {
            up.min(top - MARGIN)
        };
        self.auto = false;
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
            auto_fit(size, graph, self.kind)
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

/// Smaller than this, the text of a chart can't be read.
const READABLE: f32 = 0.62;

fn auto_fit(size: [f32; 2], graph: [f32; 2], kind: Fit) -> (f32, [f32; 2]) {
    let [wide, high] =
        std::array::from_fn(|i| ((size[i] - 24.).max(1.) / graph[i].max(1.)).min(1.));
    let scale = match kind {
        Fit::Rows => return (wide.max(READABLE), [12.; 2]),
        Fit::Columns => wide,
        Fit::Whole => wide.min(high),
    };
    // Large graphs start at a readable size; the rest is reached by panning.
    let least = match kind {
        Fit::Whole => 0.75,
        _ => READABLE,
    };
    if scale < least {
        return (1., [12.; 2]);
    }
    let middle: [f32; 2] = std::array::from_fn(|i| (size[i] - graph[i] * scale) / 2.);
    let top = match kind {
        Fit::Columns => 12.,
        _ => middle[1],
    };
    (scale, [middle[0], top])
}

/// The nearest place to `offset` where `length` still fills a view of `size`,
/// but for a margin.
fn in_view(offset: f32, length: f32, size: f32, margin: f32) -> f32 {
    let end = (size - length - margin).min(margin);
    offset.clamp(end, margin)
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
                kind: Fit::of(&key),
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
        } else if !view.auto && size[0] > 1. && size[1] > 1. {
            // The chart ends where its last row does; a graph may be moved
            // out from under what lies over it.
            let margin = if view.kind == Fit::Rows {
                [12.; 2]
            } else {
                size.map(|s| s * 0.4)
            };
            view.offset = std::array::from_fn(|i| {
                in_view(view.offset[i], graph[i] * view.scale, size[i], margin[i])
            });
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

    /// How wide the view of a graph is, 0 before it is first drawn.
    pub(super) fn graph_width(&self, key: &str) -> f32 {
        let view = self.inspector.graphs.views.get(key);
        view.map_or(0., |view| f32::from(view.bounds.size.width))
    }

    /// `false` while its place on screen isn't known yet.
    pub(super) fn graph_reveal(&mut self, key: &str, rect: Rect) -> bool {
        match self.graph_view(key) {
            Some(view) if view.bounds.size.height > px(1.) => {
                view.reveal(rect);
                true
            }
            _ => false,
        }
    }

    /// The view of a graph. A window can still show one after another window
    /// chose a different enemy, until it is drawn again.
    fn graph_view(&mut self, key: &str) -> Option<&mut View> {
        self.inspector.graphs.views.get_mut(key)
    }

    /// Takes the graph at `position` to pan it, from a node as well.
    pub(super) fn grab_graph(&mut self, event: &MouseDownEvent) {
        let at = event.position;
        for view in self.inspector.graphs.views.values_mut() {
            if view.bounds.contains(&at) {
                view.drag = Some((at, view.offset, event.button == MouseButton::Middle));
            }
        }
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
            .bg(BG.rgb())
            .cursor_grab()
            .track_focus(&focus)
            .on_prepaint(move |bounds, window, cx| {
                let Some(desktop) = desktop.upgrade() else {
                    return;
                };
                desktop.update(cx, |this, cx| {
                    let Some(view) = this.graph_view(&bounds_key) else {
                        return;
                    };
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
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, window, cx| {
                let e = &keyhints::scrolled(e, window);
                let Some(view) = this.graph_view(&scroll_key) else {
                    return;
                };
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
                if let Some(view) = this.graph_view(&pinch_key) {
                    view.zoom(e.position, (1. + e.delta).max(0.01));
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    let Some(view) = this.graph_view(&down_key) else {
                        return;
                    };
                    view.focus.focus(window, cx);
                    if e.click_count == 2 {
                        view.fit();
                        cx.notify();
                    }
                    view.drag = Some((e.position, view.offset, false));
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    // Space and the wheel button pan the canvas it is on.
                    if this.workspaces.pan.is_none() {
                        this.grab_graph(e);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                let elsewhere = this.workspaces.pan.is_some() || this.workspaces.drag.is_some();
                let Some(view) = this.graph_view(&move_key) else {
                    return;
                };
                let held = matches!(
                    e.pressed_button,
                    Some(MouseButton::Left | MouseButton::Middle)
                );
                if elsewhere || !held {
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
            // Before the nodes, so a drag that began on one doesn't click it.
            .capture_any_mouse_up(cx.listener(move |this, _, _, cx| {
                let drag = this.graph_view(&up_key).and_then(|view| view.drag.take());
                if drag.is_some_and(|(_, _, moved)| moved) {
                    cx.stop_propagation();
                }
            }))
            .key_context("BehaviorGraph")
            .on_action(cx.listener(move |this, _: &FitGraph, _, cx| {
                if let Some(view) = this.graph_view(&key_key) {
                    view.fit();
                }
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
                    .bg(SURFACE.rgb()),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Fit, auto_fit, in_view, zoom_offset};

    #[test]
    fn a_chart_cannot_be_scrolled_away() {
        // Longer than the view: from its top to its end.
        assert_eq!(in_view(50., 1000., 400., 12.), 12.);
        assert_eq!(in_view(-300., 1000., 400., 12.), -300.);
        assert_eq!(in_view(-5000., 1000., 400., 12.), -612.);
        // Shorter: it stays where it is.
        assert_eq!(in_view(-90., 100., 400., 12.), 12.);
        assert_eq!(in_view(90., 100., 400., 12.), 12.);
    }

    #[test]
    fn automatic_fit_preserves_readable_text() {
        assert_eq!(
            auto_fit([440., 300.], [400., 180.], Fit::Rows),
            (1., [12.; 2])
        );
        // A chart gets smaller in a narrow pane, but not too small to read.
        assert_eq!(
            auto_fit([536., 300.], [640., 1800.], Fit::Rows),
            (0.8, [12.; 2])
        );
        assert_eq!(
            auto_fit([300., 300.], [640., 1800.], Fit::Rows),
            (0.62, [12.; 2])
        );
        assert_eq!(
            auto_fit([440., 300.], [1200., 1800.], Fit::Whole),
            (1., [12.; 2])
        );
        let (scale, _) = auto_fit([440., 300.], [460., 180.], Fit::Whole);
        assert!((0.85..=1.).contains(&scale));
        // Columns only have to fit in width; too many of them are panned.
        assert_eq!(
            auto_fit([424., 300.], [500., 1800.], Fit::Columns),
            (0.8, [12.; 2])
        );
        assert_eq!(
            auto_fit([440., 300.], [1200., 1800.], Fit::Columns),
            (1., [12.; 2])
        );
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
