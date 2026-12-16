use super::*;
use gpui::component::{ElementExt as _, switch::Switch};
use std::{cell::Cell, rc::Rc};
use veyveytool_core::game::Command;
use veyveytool_core::{
    custom::Slot,
    layout::Layout,
    workspace::{BrowserPane, ControlPane, TargetPanel, WindowConfig, WindowRecord, map_layout},
};
use widgets::{Selection, kbd};

const PANE_GAP: f32 = 8.;

/// Smallest size a pane may be resized to, so content never wraps per letter.
const MIN_PANE_WIDTH: f32 = 240.;
const MIN_PANE_HEIGHT: f32 = 120.;

/// The startup spawn item id of an Items entry, when the game can spawn it on
/// new game.
fn startup_item(game: Game, library: Library, index: usize) -> Option<u32> {
    use veyveytool_core::game::darksouls1::resources::ITEMS;
    if library != Library::Items || !veyveytool_core::startup_spawn::supported(game) {
        return None;
    }
    let id = match game {
        Game::DarkSouls1 => ITEMS.get(index)?.id,
        _ => return None,
    };
    veyveytool_core::startup_spawn::item_name(game, id).map(|_| id)
}

/// Minimum extent of a layout subtree along one axis (`vertical` = heights),
/// keeping its nested split ratios as they are.
fn min_extent<T>(layout: &Layout<T>, vertical: bool) -> f32 {
    match layout {
        Layout::Pane { .. } => {
            if vertical {
                MIN_PANE_HEIGHT
            } else {
                MIN_PANE_WIDTH
            }
        }
        Layout::Split {
            horizontal,
            ratio,
            a,
            b,
        } => {
            let (a, b) = (min_extent(a, vertical), min_extent(b, vertical));
            if *horizontal == vertical {
                let ratio = ratio.clamp(0.05, 0.95);
                (a / ratio).max((b + PANE_GAP) / (1. - ratio))
            } else {
                a.max(b)
            }
        }
    }
}

/// Which pane layout an interaction applies to: a feature's own layout or a
/// user-built workspace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Scope {
    Feature(FeatureContext),
    Custom(u64),
}
impl Scope {
    fn area_key(self) -> String {
        match self {
            Self::Feature(context) => format!("area-{context:?}"),
            Self::Custom(id) => format!("area-custom-{id}"),
        }
    }
    fn slot_key(self, slot: Slot) -> String {
        match (self, slot.context()) {
            (Self::Feature(context), Some((_, pane))) => format!("pane-{context:?}-{pane:?}"),
            _ => format!("slot-{self:?}-{slot:?}"),
        }
    }
}
/// Where a pane is rendered, which decides its header behaviour.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Host {
    Feature,
    Detached,
    Custom(u64),
}

pub(super) struct Drag {
    scope: Scope,
    pane: Slot,
    label: SharedString,
    position: Point<Pixels>,
    target: Option<(Slot, bool, bool)>,
    origin: Point<Pixels>,
    active: bool,
    layout: Layout<Slot>,
    hitboxes: Vec<(Slot, Bounds<Pixels>)>,
    from: Vec<(Slot, Bounds<Pixels>)>,
    to: Vec<(Slot, Bounds<Pixels>)>,
    changed: std::time::Instant,
    area: Bounds<Pixels>,
    narrow: bool,
}

impl Drag {
    pub(super) fn is_active(&self) -> bool {
        self.active
    }
    fn progress(&self) -> f32 {
        let t = (self.changed.elapsed().as_secs_f32() / 0.14).min(1.);
        1. - (1. - t).powi(3)
    }

    fn geometry(&self) -> Vec<(Slot, Bounds<Pixels>)> {
        let t = self.progress();
        self.to
            .iter()
            .map(|(pane, to)| {
                let from = self
                    .from
                    .iter()
                    .find(|(p, _)| p == pane)
                    .map(|(_, b)| b)
                    .unwrap_or(to);
                (
                    *pane,
                    Bounds {
                        origin: point(
                            from.origin.x + (to.origin.x - from.origin.x) * t,
                            from.origin.y + (to.origin.y - from.origin.y) * t,
                        ),
                        size: size(
                            from.size.width + (to.size.width - from.size.width) * t,
                            from.size.height + (to.size.height - from.size.height) * t,
                        ),
                    },
                )
            })
            .collect()
    }
}

fn pane_rects<T: Copy>(
    layout: &Layout<T>,
    bounds: Bounds<Pixels>,
    output: &mut Vec<(T, Bounds<Pixels>)>,
) {
    match layout {
        Layout::Pane { value } => output.push((*value, bounds)),
        Layout::Split {
            horizontal,
            ratio,
            a,
            b,
        } => {
            let mut first = bounds;
            let mut second = bounds;
            if *horizontal {
                first.size.height = bounds.size.height * *ratio;
                second.origin.y += first.size.height + px(PANE_GAP);
                second.size.height =
                    (bounds.size.height - first.size.height - px(PANE_GAP)).max(px(0.));
            } else {
                first.size.width = bounds.size.width * *ratio;
                second.origin.x += first.size.width + px(PANE_GAP);
                second.size.width =
                    (bounds.size.width - first.size.width - px(PANE_GAP)).max(px(0.));
            }
            pane_rects(a, first, output);
            pane_rects(b, second, output);
        }
    }
}
/// Set the ratio of the split at `path`, keeping both sides above their
/// minimum size.
fn set_ratio<T>(layout: &mut Layout<T>, path: &[bool], horizontal: bool, ratio: f32, total: f32) {
    let mut node = layout;
    for right in path {
        if let Layout::Split { a, b, .. } = node {
            node = if *right { b } else { a };
        }
    }
    if let Layout::Split {
        ratio: current,
        a,
        b,
        ..
    } = node
    {
        let low = min_extent(a, horizontal) / total;
        let high = 1. - (min_extent(b, horizontal) + PANE_GAP) / total;
        *current = if low <= high {
            ratio.clamp(low, high)
        } else {
            ratio.clamp(0.1, 0.9)
        };
    }
}
pub(super) struct Resize {
    scope: Scope,
    path: Vec<bool>,
    bounds: Bounds<Pixels>,
    horizontal: bool,
}
impl Resize {
    pub(super) fn horizontal(&self) -> bool {
        self.horizontal
    }
}
pub(super) struct Detached {
    context: FeatureContext,
    pane: Pane,
    handle: AnyWindowHandle,
    size: Size<Pixels>,
    position: Option<Point<Pixels>>,
}
struct PaneWindow {
    desktop: Entity<Desktop>,
    context: FeatureContext,
    pane: Pane,
    _bounds: Subscription,
}
impl Render for PaneWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.desktop.update(cx, |desktop, cx| {
            let content = desktop.pane_view(self.context, self.pane, Host::Detached, window, cx);
            div()
                .size_full()
                .bg(rgb(BG))
                .text_color(rgb(TEXT))
                .text_size(px(14.))
                .track_focus(&desktop.focus)
                .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                    this.modifiers = event.modifiers;
                    cx.notify();
                }))
                .capture_key_down(cx.listener(Desktop::key))
                .child(
                    column()
                        .size_full()
                        .child(column().flex_1().child(content))
                        .child(desktop.status_line(cx)),
                )
                .children(desktop.palette_view(window, cx))
        })
    }
}

impl Desktop {
    /// The detached pane shown in `window`, if it is a pane window.
    pub(super) fn detached_in(&self, window: &Window) -> Option<(FeatureContext, Pane)> {
        let id = window.window_handle().window_id();
        self.detached
            .iter()
            .find(|d| d.handle.window_id() == id)
            .map(|d| (d.context, d.pane))
    }
    pub(super) fn layout_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = self
            .workspace
            .ensure(context)
            .layout
            .clone()
            .map(|layout| map_layout(layout, |pane| Slot::pane(context, pane)));
        self.scope_view(Scope::Feature(context), layout, window, cx)
    }
    pub(super) fn custom_layout_view(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.custom.get(id).is_some_and(|w| w.canvas.enabled) {
            return self.custom_canvas_view(id, window, cx);
        }
        let layout = self.custom.get(id).and_then(|w| w.layout.clone());
        self.scope_view(Scope::Custom(id), layout, window, cx)
    }
    fn scope_view(
        &mut self,
        scope: Scope,
        layout: Option<Layout<Slot>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = f32::from(window.viewport_size().width);
        let layout = layout.map(|layout| {
            if width < 1000. {
                layout.fit_width((width - 260.).max(200.), 200.)
            } else {
                layout
            }
        });
        let preview = self
            .drag
            .as_ref()
            .filter(|drag| drag.scope == scope && drag.active)
            .map(|drag| (drag.pane, drag.geometry(), drag.area, drag.progress() < 1.));
        // Ctrl+Space: one pane alone (cheap to draw, so it toggles instantly).
        let zoomed = self.zoomed.filter(|(s, slot)| {
            *s == scope && layout.as_ref().is_some_and(|l| l.values().contains(slot))
        });
        let content = if let Some((_, slot)) = zoomed {
            self.leaf_view(scope, slot, window, cx)
        } else if let Some((source, geometry, area, animating)) = preview {
            if animating {
                window.request_animation_frame();
            }
            let mut panes = div().relative().size_full();
            for (slot, bounds) in geometry {
                let body = if slot == source {
                    div()
                        .size_full()
                        .rounded_md()
                        .border_2()
                        .border_color(rgb(self.appearance.accent()))
                        .bg(rgba((self.appearance.accent() << 8) | 0x12))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(muted("Drop here"))
                        .into_any_element()
                } else {
                    self.leaf_view(scope, slot, window, cx)
                };
                panes = panes.child(
                    div()
                        .absolute()
                        .left(bounds.origin.x - area.origin.x)
                        .top(bounds.origin.y - area.origin.y)
                        .w(bounds.size.width)
                        .h(bounds.size.height)
                        .child(body),
                );
            }
            panes.into_any_element()
        } else if let Some(layout) = layout {
            self.split_view(scope, layout, Vec::new(), window, cx)
        } else {
            match scope {
                Scope::Feature(_) => muted("Panes opened in separate windows.").into_any_element(),
                Scope::Custom(id) => self.custom_empty(id, cx),
            }
        };
        let mut root = div()
            .id(SharedString::from(format!("pane-workspace-{scope:?}")))
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(content);
        let area = self
            .bounds
            .entry(scope.area_key())
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone();
        let capture = area.clone();
        let timer = self.zoom_timer.clone();
        root = root.on_prepaint(move |bounds, _, _| {
            capture.set(bounds);
            if let Some(started) = timer.take() {
                eprintln!(
                    "zoom laid out in {:.1} ms",
                    started.elapsed().as_secs_f64() * 1e3
                );
            }
        });
        let ghost = self
            .drag
            .as_ref()
            .filter(|drag| drag.active && drag.scope == scope)
            .map(|drag| {
                let source = drag
                    .hitboxes
                    .iter()
                    .find(|(slot, _)| *slot == drag.pane)
                    .map(|(_, bounds)| *bounds)
                    .unwrap_or(drag.area);
                // A light header-sized chip follows the pointer; the real pane
                // stays in the layout preview, so nothing heavy is drawn twice.
                let width = source.size.width.min(px(280.));
                let offset = drag.origin - source.origin;
                (
                    drag.label.clone(),
                    point(
                        drag.position.x - drag.area.origin.x - offset.x.min(width - px(24.)),
                        drag.position.y - drag.area.origin.y - offset.y.min(px(18.)),
                    ),
                    width,
                )
            });
        if let Some((title, position, width)) = ghost {
            root = root.child(
                row()
                    .absolute()
                    .left(position.x)
                    .top(position.y)
                    .w(width)
                    .h(px(36.))
                    .px_3()
                    .gap_2()
                    .bg(rgb(SURFACE))
                    .border_1()
                    .border_color(rgb(self.appearance.accent()))
                    .rounded_md()
                    .shadow_lg()
                    .child(icon("grip").text_color(rgb(self.appearance.accent())))
                    .child(label(title).font_weight(FontWeight::MEDIUM).truncate()),
            );
        }
        root.into_any_element()
    }
    /// One pane of a layout, rendered for its scope.
    pub(super) fn leaf_view(
        &mut self,
        scope: Scope,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let host = match scope {
            Scope::Feature(_) => Host::Feature,
            Scope::Custom(id) => Host::Custom(id),
        };
        match (slot.context(), scope) {
            (Some((context, pane)), _) => self.pane_view(context, pane, host, window, cx),
            (None, Scope::Custom(id)) if slot == Slot::Notes => self.notes_view(id, window, cx),
            (None, _) => {
                let body = column()
                    .p_3()
                    .child(muted("This pane is not available for its game."))
                    .into_any_element();
                self.pane_frame(scope, slot, "Unavailable pane".into(), None, host, body, cx)
            }
        }
    }
    fn split_view(
        &mut self,
        scope: Scope,
        layout: Layout<Slot>,
        path: Vec<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layout {
            Layout::Pane { value } => self.leaf_view(scope, value, window, cx),
            Layout::Split {
                horizontal,
                ratio,
                a,
                b,
            } => {
                let key = format!("split-{scope:?}-{path:?}");
                let bounds = self
                    .bounds
                    .entry(key.clone())
                    .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
                    .clone();
                let capture = bounds.clone();
                let resize_path = path.clone();
                let mut a_path = path.clone();
                a_path.push(false);
                let mut b_path = path;
                b_path.push(true);
                let enemy_list = horizontal
                    && matches!(&*a, Layout::Pane { value } if value.context().is_some_and(|(_, pane)| pane == Pane::Inspector(veyveytool_core::workspace::InspectorPane::Enemies)));
                let a = self.split_view(scope, *a, a_path, window, cx);
                let b = self.split_view(scope, *b, b_path, window, cx);
                let handle = div()
                    .id(SharedString::from(key))
                    .flex()
                    .group("pane-resize")
                    .items_center()
                    .justify_center()
                    .when(horizontal, |s| {
                        s.h(px(PANE_GAP)).w_full().cursor_row_resize()
                    })
                    .when(!horizontal, |s| {
                        s.w(px(PANE_GAP)).h_full().cursor_col_resize()
                    })
                    .flex_shrink_0()
                    .child(
                        div()
                            .bg(rgb(BORDER))
                            .group_hover("pane-resize", |s| s.bg(rgb(self.appearance.accent())))
                            .rounded_full()
                            .when(horizontal, |s| s.w(px(32.)).h(px(2.)))
                            .when(!horizontal, |s| s.h(px(32.)).w(px(2.))),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.resize = Some(Resize {
                                scope,
                                path: resize_path.clone(),
                                bounds: bounds.get(),
                                horizontal,
                            });
                            cx.stop_propagation();
                        }),
                    );
                div()
                    .relative()
                    .size_full()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .when(horizontal, |s| s.flex_col())
                    .child(
                        div()
                            .min_h_0()
                            .min_w_0()
                            .flex_basis(relative(ratio))
                            .when(enemy_list, |d| d.min_h(px(260.)))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .child(a),
                    )
                    .child(handle)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_hidden()
                            .child(b),
                    )
                    .on_prepaint(move |bounds, _, _| capture.set(bounds))
                    .into_any_element()
            }
        }
    }
    /// Shared pane chrome: a compact header that doubles as the drag handle,
    /// with one hover-revealed action (pop out, dock or remove).
    #[allow(clippy::too_many_arguments)]
    fn pane_frame(
        &mut self,
        scope: Scope,
        slot: Slot,
        title: SharedString,
        focus: Option<(FeatureContext, Pane)>,
        host: Host,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = scope.slot_key(slot);
        let bounds = self
            .bounds
            .entry(key.clone())
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone();
        let capture = bounds.clone();
        let focused = focus
            .is_some_and(|(context, pane)| self.workspace.ensure(context).focused == Some(pane));
        let draggable = host != Host::Detached;
        let (action, glyph, tip) = match (host, focus) {
            (Host::Custom(id), _) => (
                Some(Action::RemoveSlot(id, slot)),
                "close",
                "Remove from workspace",
            ),
            (Host::Detached, Some((context, pane))) => (
                Some(Action::Dock(context, pane)),
                "open",
                "Dock pane · Ctrl+Shift+O",
            ),
            (Host::Feature, Some((context, pane))) => (
                Some(Action::PopOut(context, pane)),
                "open",
                "Pop out pane · Ctrl+Shift+O",
            ),
            _ => (None, "open", ""),
        };
        let drag_title = title.clone();
        let header = row()
            .id(SharedString::from(format!("header-{key}")))
            .group("pane-header")
            .h(px(32.))
            .flex_shrink_0()
            .pl_2()
            .pr_1()
            .gap_1()
            .bg(rgb(SURFACE))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .id(SharedString::from(format!("title-{key}")))
                    .flex_1()
                    .h_full()
                    .gap_1()
                    // On a canvas the whole header picks the pane up.
                    .when(
                        matches!(scope, Scope::Custom(id) if self.custom.get(id).is_some_and(|w| w.canvas.enabled)),
                        |s| {
                            s.cursor_grab().on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    if let Scope::Custom(id) = scope {
                                        this.canvas_begin_move(
                                            id,
                                            slot,
                                            event.position,
                                            event.modifiers.shift,
                                        );
                                        cx.stop_propagation();
                                        cx.notify();
                                    }
                                }),
                            )
                        },
                    )
                    // Drag from the grip; the rest of the header only focuses.
                    .child(
                        div()
                            .id(SharedString::from(format!("handle-{key}")))
                            .flex_shrink_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .when(draggable, |s| s.cursor_grab())
                            .child(icon("grip").size(px(16.)).text_color(rgb(if focused {
                                self.appearance.accent()
                            } else {
                                MUTED
                            })))
                            .when(host == Host::Feature, |s| {
                                s.tooltip(|window, cx| {
                                    gpui::component::tooltip::Tooltip::new(
                                        "Drag to rearrange · drop outside the window to pop out",
                                    )
                                    .build(window, cx)
                                })
                            })
                            .when(draggable, |s| {
                                s.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                        if let Scope::Custom(id) = scope
                                            && this.custom.get(id).is_some_and(|w| w.canvas.enabled)
                                        {
                                            this.canvas_begin_move(
                                                id,
                                                slot,
                                                event.position,
                                                event.modifiers.shift,
                                            );
                                            cx.stop_propagation();
                                        } else {
                                            this.begin_drag(
                                                scope,
                                                slot,
                                                drag_title.clone(),
                                                event.position,
                                                window,
                                            );
                                        }
                                        cx.notify();
                                    }),
                                )
                            }),
                    )
                    .child(
                        label(title)
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate(),
                    )
                    .children((self.modifiers.control && focus.is_some()).then(|| kbd("Ctrl+F6"))),
            )
            .child({
                let zoomed = self.zoomed == Some((scope, slot));
                let tip = if zoomed {
                    "Restore layout · Ctrl+Space"
                } else {
                    "Fullscreen pane · Ctrl+Space"
                };
                div()
                    .when(!zoomed, |d| {
                        d.opacity(0.).group_hover("pane-header", |s| s.opacity(1.))
                    })
                    .child(
                        self.button(
                            format!("zoom-{key}"),
                            "",
                            Action::ZoomPane((!zoomed).then_some((scope, slot))),
                            true,
                            cx,
                        )
                        .accessibility_label(tip)
                        .ghost()
                        .xsmall()
                        .tab_stop(false)
                        .icon(
                            icon(if zoomed {
                                "fullscreen-exit"
                            } else {
                                "fullscreen"
                            })
                            .size(px(16.)),
                        )
                        .tooltip(tip),
                    )
            })
            .children(action.map(|action| {
                div()
                    .opacity(0.)
                    .group_hover("pane-header", |s| s.opacity(1.))
                    .child(
                        self.button(format!("window-{key}"), "", action, true, cx)
                            .accessibility_label(tip)
                            .ghost()
                            .xsmall()
                            .tab_stop(false)
                            .icon(icon(glyph).size(px(16.)))
                            .tooltip(tip),
                    )
            }));
        // While dragging, only the outlined "Drop here" slot is accented.
        let focused = focused && self.drag.as_ref().is_none_or(|d| !d.is_active());
        let hovered = self.hovered_pane.clone();
        column()
            .id(SharedString::from(format!("pane-{key}")))
            .on_mouse_move(move |_, _, _| {
                if hovered.get() != Some((scope, slot)) {
                    hovered.set(Some((scope, slot)));
                }
            })
            // Clicking anywhere in a pane focuses it (capture phase, so the
            // click still reaches the control under the pointer).
            .capture_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                if let Some((context, pane)) = focus
                    && this.workspace.ensure(context).focused != Some(pane)
                {
                    this.workspace.ensure(context).focused = Some(pane);
                    cx.notify();
                }
            }))
            .relative()
            .size_full()
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(if focused {
                self.appearance.accent()
            } else {
                BORDER
            }))
            .rounded_md()
            .overflow_hidden()
            .child(header)
            .child(body)
            .on_prepaint(move |bounds, _, _| capture.set(bounds))
            .into_any_element()
    }
    pub(super) fn pane_view(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        host: Host,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = match pane {
            Pane::Browser(BrowserPane::List) => self.browser_list(context, window, cx),
            Pane::Browser(BrowserPane::Detail) => self.browser_detail(context, window, cx),
            Pane::Control(ControlPane::Target(panel)) => {
                self.target_view(context, panel, window, cx)
            }
            Pane::Control(ControlPane::Tools) => self.tools_view(context, window, cx),
            Pane::Control(kind) => self.controls_view(context, kind, window, cx),
            Pane::Map(veyveytool_core::workspace::MapPane::Canvas) => div()
                .flex_1()
                .min_h_0()
                .child(self.map_canvas(context, window, cx))
                .into_any_element(),
            Pane::Map(veyveytool_core::workspace::MapPane::Detail) => {
                self.map_detail(context, window, cx)
            }
            #[cfg(feature = "inspector")]
            Pane::Inspector(kind) => self.inspector_pane(context, kind, window, cx),
            #[cfg(not(feature = "inspector"))]
            Pane::Inspector(_) => muted("Built without the inspector feature.").into_any_element(),
            _ => muted("Pane opened in a separate window.").into_any_element(),
        };
        let slot = Slot::pane(context, pane);
        let (scope, title): (Scope, SharedString) = match host {
            Host::Custom(id) => {
                let title = if context.game == self.context().game {
                    slot.label()
                } else {
                    format!(
                        "{} · {}",
                        veyveytool_core::custom::game_label(context.game),
                        slot.label()
                    )
                };
                (Scope::Custom(id), title.into())
            }
            _ => (Scope::Feature(context), pane.label().into()),
        };
        self.pane_frame(scope, slot, title, Some((context, pane)), host, body, cx)
    }
    fn controls_view(
        &mut self,
        context: FeatureContext,
        kind: ControlPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let filter = feature.filter.to_lowercase();
        let inputs = feature.inputs.clone();
        let ready = self.pending.is_none()
            && (context.game != Game::DarkSouls1 || self.snapshot.ds1_ready)
            && (context.game != Game::DarkSouls1
                || context.section != Section::Target
                || self.snapshot.ds1_settings.target_polling && self.snapshot.target.is_some())
            && (context.section == Section::AttachOptions
                || self.snapshot.connection.is_some() && self.snapshot.game == Some(context.game));
        let values = self
            .snapshot
            .values
            .iter()
            .find(|(s, _)| *s == context.section)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let mut content = column().px_3().py_1();
        let mut rows = Vec::new();
        // One-shot actions (Die, Rest, Kill…) read best as named buttons.
        let mut units = Vec::new();
        let mut count = 0;
        for (index, command) in catalog::controls(context.game, context.section)
            .iter()
            .enumerate()
        {
            let visible = match kind {
                ControlPane::Modifiers => matches!(command, Command::Toggle(_)),
                ControlPane::Stats => matches!(command, Command::Stat(_)),
                ControlPane::Actions => !matches!(command, Command::Toggle(_) | Command::Stat(_)),
                _ => false,
            };
            let name = command.to_string();
            if !visible || !name.to_lowercase().contains(&filter) {
                continue;
            }
            count += 1;
            let value = values
                .get(index)
                .and_then(|v| v.clone())
                .unwrap_or_default();
            if matches!(command, Command::Unit(_)) {
                units.push(
                    self.button(
                        format!("unit-{index}"),
                        name.clone(),
                        Action::Control(context, index, false),
                        ready,
                        cx,
                    )
                    .when_some(self.landing_color(context, Some(index)), |s, color| {
                        s.border_2().border_color(color)
                    }),
                );
                continue;
            }
            let copy = if context.section != Section::AttachOptions {
                command
                    .key()
                    .filter(|key| {
                        veyveytool_core::game::commands(context.game)
                            .get_command(key)
                            .is_some()
                    })
                    .map(|key| {
                        self.button(
                            format!("copy-{index}"),
                            "",
                            Action::Go(Destination::Copy(search::cli(
                                context.game,
                                key,
                                veyveytool_core::action::template_value(command),
                            ))),
                            true,
                            cx,
                        )
                        .ghost()
                        .xsmall()
                        .icon(icon("terminal").size(px(16.)))
                        // Hidden until hover, so keep it out of the Tab order;
                        // the palette's > commands cover keyboard use.
                        .tab_stop(false)
                        .accessibility_label(format!("Copy {name} CLI command"))
                        .tooltip("Copy CLI command")
                    })
                    // Secondary: only shown while the row is hovered.
                    // A zero-width anchor keeps the hidden button from taking
                    // label space; the button floats just after the name.
                    .map(|button| {
                        div().relative().w(px(0.)).h(px(0.)).flex_shrink_0().child(
                            div()
                                .absolute()
                                .left(px(-4.))
                                .top(px(-10.))
                                .opacity(0.)
                                .group_hover("control-row", |s| s.opacity(1.))
                                .child(button),
                        )
                    })
            } else {
                None
            };
            let mut control = div()
                .group("control-row")
                .relative()
                .flex_shrink_0()
                .min_h(px(ROW_HEIGHT))
                .py(px(6.))
                .flex()
                .flex_col()
                .justify_center()
                .border_b_1()
                .border_color(rgb(DIVIDER));
            if let Some(color) = self.landing_color(context, Some(index)) {
                control = control.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .rounded_md()
                        .border_color(color),
                );
            }
            // Every row reads the same way: name [copy] … control.
            let title = row()
                .flex_1()
                .min_w(px(72.))
                .gap_2()
                .child(label(name.clone()).truncate())
                .children(copy);
            if matches!(command, Command::Toggle(_)) {
                let action = Action::Control(context, index, false);
                control = control.child(
                    row().gap_2().child(title).child(
                        Switch::new(SharedString::from(format!("toggle-{index}")))
                            .small()
                            .accessibility_label(name.clone())
                            .checked(value == "On")
                            .disabled(!ready)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.action(action.clone(), window, cx)
                            })),
                    ),
                );
            } else {
                let input = self
                    .input(
                        context,
                        Field::Control(index),
                        inputs.get(index).cloned().unwrap_or_default(),
                        veyveytool_core::connection::input_label(command),
                        window,
                        cx,
                    )
                    .disabled(!ready);
                // The live value doubles as the placeholder, so the field shows
                // what is in game until you type a replacement.
                let hint: SharedString = if value.is_empty() {
                    veyveytool_core::connection::input_label(command).into()
                } else {
                    value.clone().into()
                };
                let key = self.field_key(context, Field::Control(index), window);
                if let Some(entry) = self.inputs.get_mut(&key)
                    && entry.placeholder != hint
                {
                    entry.placeholder = hint.clone();
                    entry
                        .state
                        .update(cx, |state, cx| state.set_placeholder(hint, window, cx));
                }
                let dirty = inputs.get(index).is_some_and(|v| !v.trim().is_empty());
                let stat = matches!(command, Command::Stat(_));
                let step =
                    |this: &Self, id: String, glyph: &'static str, amount: i32, what: &str| {
                        this.button(id, "", Action::Increment(context, index, amount), ready, cx)
                            .small()
                            .icon(icon(glyph).size(px(14.)))
                            .accessibility_label(format!("{what} {name}"))
                    };
                // Enter applies; once there is a draft a check button appears
                // inside the field, so the row never reserves or shifts space.
                let input = input.small().when(stat, |input| input.text_center()).when(
                    dirty && ready,
                    |input| {
                        input.suffix(
                            self.button(
                                format!("apply-{index}"),
                                "",
                                Action::Control(context, index, false),
                                true,
                                cx,
                            )
                            .ghost()
                            .xsmall()
                            .icon(
                                icon("check")
                                    .size(px(14.))
                                    .text_color(rgb(self.appearance.accent())),
                            )
                            .accessibility_label(format!("Apply {name}"))
                            .tooltip("Apply · Enter"),
                        )
                    },
                );
                let mut line = row()
                    .ml_auto()
                    .gap_1()
                    .when(stat, |s| s.flex_shrink_0())
                    .when(!stat, |s| s.flex_1().min_w(px(120.)).max_w(px(340.)))
                    .when(stat, |s| {
                        s.child(step(self, format!("dec-{index}"), "remove", -1, "Decrease"))
                    })
                    .child(
                        div()
                            .when(stat, |s| s.w(px(72.)))
                            .when(!stat, |s| s.flex_1().min_w(px(80.)))
                            .child(input),
                    )
                    .when(stat, |s| {
                        s.child(step(self, format!("inc-{index}"), "add", 1, "Increase"))
                    });
                if matches!(command, Command::Option(_)) {
                    line = line.child(
                        self.button(
                            format!("off-{index}"),
                            "Off",
                            Action::Control(context, index, true),
                            ready,
                            cx,
                        )
                        .small(),
                    );
                }
                control = control.child(
                    row()
                        .flex_wrap()
                        .gap_x_3()
                        .gap_y_1()
                        .child(title)
                        .child(line),
                );
            }
            rows.push(control);
        }
        if !units.is_empty() {
            content = content.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .children(units),
            );
        }
        content = content.children(rows);
        if kind == ControlPane::Stats
            && context.section == Section::Player
            && context.game == Game::DarkSouls2
            && filter.is_empty()
        {
            let choices = (0u8..)
                .map_while(|v| {
                    veyveytool_core::game::darksouls2::covenant::CovenantKind::try_from(v).ok()
                })
                .map(|v| v.to_string())
                .collect();
            content = content.child(
                column().gap_2().py_2().child(label("Covenant")).child(
                    self.select(
                        (context, Selection::Covenant),
                        choices,
                        self.snapshot.covenant.map(usize::from),
                        "Choose covenant",
                        window,
                        cx,
                    )
                    .disabled(!ready),
                ),
            );
            count += 1;
        }
        if count == 0 {
            content = content.child(if filter.is_empty() {
                muted("No controls in this pane.").into_any_element()
            } else {
                self.no_matches(context, Field::Filter, cx)
            });
        }
        if context.game == Game::DarkSouls1
            && context.section == Section::Events
            && kind == ControlPane::Actions
        {
            let event_id = self.workspace.ensure(context).event_id.clone();
            content = content
                .child(label("Event flag ID"))
                .child(self.input(
                    context,
                    Field::EventId,
                    event_id,
                    "Unsigned event ID",
                    window,
                    cx,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .child(self.button(
                            "event-read",
                            "Read flag",
                            Action::EventRead(context),
                            ready,
                            cx,
                        ))
                        .child(self.button(
                            "event-set",
                            "Set ON",
                            Action::EventWrite(context, true),
                            ready,
                            cx,
                        ))
                        .child(self.button(
                            "event-clear",
                            "Set OFF",
                            Action::EventWrite(context, false),
                            ready,
                            cx,
                        )),
                );
            if let Some((id, value)) = self.snapshot.ds1_event {
                content = content.child(muted(format!(
                    "Flag {id}: {}",
                    if value { "ON" } else { "OFF" }
                )));
            }
        }
        if context.game == Game::DarkSouls1 && context.section == Section::Player {
            if kind == ControlPane::Stats
                && let Some(level) = self.snapshot.ds1_soul_level
            {
                content = content.child(muted(format!("Soul level: {level}")));
            }
            if kind == ControlPane::Actions
                && let Some(position) = self.snapshot.ds1_position
            {
                let map = position.block.to_be_bytes();
                let map_name =
                    veyveytool_names::map_bytes(veyveytool_names::Game::DarkSoulsRemastered, map)
                        .unwrap_or_else(|| {
                            format!("m{:02}_{:02}_{:02}_{:02}", map[0], map[1], map[2], map[3])
                        });
                content = content.child(muted(format!(
                    "Position: {:.2}, {:.2}, {:.2} · Angle {:.2} · {map_name}",
                    position.coords[0], position.coords[1], position.coords[2], position.angle,
                )));
            }
        }
        let scroll = self
            .scrolls
            .entry(format!("controls-{context:?}-{kind:?}"))
            .or_default()
            .clone();
        div()
            .id(SharedString::from(format!("controls-scroll-{kind:?}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .child(content)
            .into_any_element()
    }
    fn browser_list(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let matched = feature.matched.clone();
        let selected = feature.selected;
        let categories = feature.categories.clone();
        let category = feature
            .category
            .as_ref()
            .and_then(|value| categories.iter().position(|v| v == value));
        let count = matched.len();
        let mut content = column().size_full().gap_2().p_2();
        if !categories.is_empty() {
            content = content.child(
                self.select(
                    (context, Selection::Category),
                    categories,
                    category,
                    "All categories",
                    window,
                    cx,
                )
                .cleanable(true),
            );
        }
        let entity = cx.entity();
        let selected_bg = rgba((self.appearance.accent() << 8) | 0x24);
        let accent = rgb(self.appearance.accent());
        let list_scroll = self
            .lists
            .entry(format!("{context:?}"))
            .or_default()
            .clone();
        let list = uniform_list(
            SharedString::from(format!("library-{context:?}")),
            count,
            cx.processor(
                move |this,
                      range: std::ops::Range<usize>,
                      _: &mut Window,
                      _cx: &mut Context<Self>| {
                    let feature = this.workspace.ensure(context);
                    range
                        .filter_map(|row| {
                            matched.get(row).map(|index| {
                                (
                                    *index,
                                    feature.entries[*index].name.clone(),
                                    feature.entries[*index].detail.clone(),
                                )
                            })
                        })
                        .map(|(index, name, detail)| {
                            let entity = entity.clone();
                            div()
                                .id(("entry", index))
                                .w_full()
                                .role(Role::ListBoxOption)
                                .aria_label(name.clone())
                                .aria_description(detail.clone())
                                .aria_selected(selected == Some(index))
                                .h(px(48.))
                                .px_2()
                                .flex()
                                .flex_col()
                                .justify_center()
                                .rounded_md()
                                .when(selected == Some(index), |s| s.bg(selected_bg))
                                .hover(|s| s.bg(rgb(HOVER)))
                                .cursor_pointer()
                                .on_click(move |_, window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.action(Action::Select(context, index), window, cx)
                                    })
                                })
                                .child(
                                    label(name)
                                        .truncate()
                                        .when(selected == Some(index), |s| s.text_color(accent)),
                                )
                                .child(muted(detail).truncate())
                                .into_any_element()
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&list_scroll)
        .h_full();
        content
            .child(if count == 0 {
                self.no_matches(context, Field::Filter, cx)
            } else {
                muted(format!(
                    "{count} result{}",
                    if count == 1 { "" } else { "s" }
                ))
                .px_2()
                .into_any_element()
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .vertical_scrollbar(&list_scroll),
            )
            .into_any_element()
    }
    fn browser_detail(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let Some(index) = feature.selected else {
            return column()
                .p_3()
                .child(label("Select an entry").font_weight(FontWeight::MEDIUM))
                .into_any_element();
        };
        let Some(entry) = feature.entries.get(index) else {
            return muted("Choose a valid entry.").into_any_element();
        };
        let library = feature.library;
        let name = entry.name.clone();
        let route_hint = (context.game == Game::DarkSouls1 && feature.library == Library::Bosses).then_some(match name.as_str() {
            "Asylum Demon" => "Arrives on the upper balcony. Drop into the room and let the encounter begin.",
            "Sif" => "Arrives on the bridge, about 43 m before the fog. Cross into the arena; the first encounter also needs the sword cutscene trigger.",
            "Stray Demon" => "Arrives upstairs. The return-state floor collapse and drop into the basement are still required.",
            "Four Kings" => "Equip Covenant of Artorias before dropping into the Abyss. The shared boss health must be depleted; killing one King is not a full clear.",
            "Ornstein and Smough" => "Defeat one boss, wait for the super phase, then defeat the remaining active boss.",
            "Bed of Chaos" => "This is a multipart fight. Break both branches and reach the core; destroying an appendage is not a full clear.",
            "Seath" => "Enter the Crystal Cave encounter and destroy the immortality crystal before attacking Seath.",
            "Kalameet" => "Arrives in the valley. Use the Kalameet setup shortcut and enter the grounded-fight trigger.",
            "Gwyn" => "Enter the fog and defeat Gwyn. After his death, wait for the bonfire, then interact with it to complete the ending.",
            _ => "Boss warps are approaches. Enter the fog or battle trigger, and wait for the full death sequence before leaving.",
        });
        let detail = entry.detail.clone();
        let quantity = feature.quantity.clone();
        let upgrade = feature.upgrade.clone();
        let modifier = feature.modifier;
        let affinity = feature.affinity;
        let mut view = column()
            .p_3()
            .gap_3()
            .child(
                label(name)
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(muted(detail));
        let disabled_reason = if self.pending.is_some() {
            Some("Working… wait for the current action to finish.")
        } else if self.snapshot.connection.is_none() || self.snapshot.game != Some(context.game) {
            Some("Attach to this game to use its actions.")
        } else if context.game == Game::DarkSouls1 && !self.snapshot.ds1_ready {
            Some("Wait for the game to finish loading.")
        } else {
            None
        };
        let ready = disabled_reason.is_none();
        if context.game == Game::DarkSouls1 && library == Library::Categories {
            let progress = &self.snapshot.spawn_progress;
            view = view
                .child(muted(format!(
                    "Spawned {} / {}{}",
                    progress.done,
                    progress.total,
                    if progress.running { " · running" } else { "" }
                )))
                .child(self.button(
                    "cancel-spawn",
                    "Cancel spawning",
                    Action::CancelSpawn,
                    progress.running,
                    cx,
                ));
        }
        let mut spawn_hint = None;
        if matches!(library, Library::Items | Library::Categories) {
            if let Ok(options) = library::options(context.game, library, index, modifier) {
                if library == Library::Categories {
                    spawn_hint = options.hint;
                } else if let Some(limits) = options.hint {
                    view = view.child(muted(limits));
                }
                if options.quantity {
                    view = view.child(column().gap_2().child(muted("Quantity")).child(self.input(
                        context,
                        Field::Quantity,
                        quantity,
                        "1",
                        window,
                        cx,
                    )));
                }
                if options.upgrade {
                    view = view.child(column().gap_2().child(muted("Upgrade")).child(self.input(
                        context,
                        Field::Upgrade,
                        upgrade,
                        "0",
                        window,
                        cx,
                    )));
                }
                if !options.modifiers.is_empty() {
                    view = view.child(column().gap_2().child(muted(options.modifier_label)).child(
                        self.select(
                            (context, Selection::Modifier),
                            options.modifiers.into_iter().map(|c| c.label).collect(),
                            modifier,
                            options.modifier_label,
                            window,
                            cx,
                        ),
                    ));
                }
                if !options.affinities.is_empty() {
                    view =
                        view.child(column().gap_2().child(muted("Affinity")).child(self.select(
                            (context, Selection::Affinity),
                            options.affinities.into_iter().map(|c| c.label).collect(),
                            affinity,
                            "Affinity",
                            window,
                            cx,
                        )));
                }
            }
            if let Some(id) = startup_item(context.game, library, index) {
                use veyveytool_core::startup_spawn::{Change, noun};
                let entry = self.snapshot.startup_spawn.get(context.game);
                let checked = entry.active() == Some(id);
                let text = format!("Spawn this {} on new game", noun(context.game));
                // Unchecking switches the spawn off; checking picks this item.
                let action = Action::StartupSpawn(
                    context.game,
                    if checked {
                        Change::Enabled(false)
                    } else {
                        Change::Item(id)
                    },
                );
                view = view.child(
                    row()
                        .min_h(px(ROW_HEIGHT))
                        .gap_2()
                        .child(label(text.clone()).flex_1())
                        .child(
                            Switch::new("startup-spawn-item")
                                .small()
                                .accessibility_label(text)
                                .checked(checked)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.action(action.clone(), window, cx)
                                })),
                        ),
                );
            }
            view = view.child(
                self.button(
                    "spawn",
                    "Spawn",
                    Action::RunLibrary(context, library::Operation::Spawn),
                    ready,
                    cx,
                )
                .primary()
                .when_some(spawn_hint, |s, hint| s.tooltip(hint)),
            );
        } else {
            let mut actions = row().flex_wrap().gap_2().child(
                self.button(
                    "warp",
                    "Warp",
                    Action::RunLibrary(context, library::Operation::Warp),
                    ready,
                    cx,
                )
                .primary()
                .when_some(route_hint, |s, hint| s.tooltip(hint)),
            );
            for (name, operation) in library::travel_actions(context.game, library) {
                actions = actions.child(self.button(
                    format!("travel-{name}"),
                    if *operation == library::Operation::UnlockAll
                        && self.confirm_progression == Some((context, library))
                    {
                        format!("Confirm {}?", name.to_lowercase())
                    } else {
                        (*name).into()
                    },
                    Action::RunLibrary(context, *operation),
                    ready,
                    cx,
                ));
            }
            view = view.child(actions);
        }
        if let Some(reason) = disabled_reason {
            view = view.child(muted(reason));
        }
        let scroll = self
            .scrolls
            .entry(format!("details-{context:?}"))
            .or_default()
            .clone();
        div()
            .id("browser-details")
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(view)
            .into_any_element()
    }
    /// The startup spawn switch for one game: the label names the chosen
    /// item, the hover button copies the CLI command, and the switch is the
    /// one place that turns the spawn on or off.
    pub(super) fn startup_spawn_row(&self, game: Game, cx: &mut Context<Self>) -> Div {
        use veyveytool_core::startup_spawn::{self as startup, Change};
        let entry = self.snapshot.startup_spawn.get(game);
        let noun = startup::a_noun(game);
        let reason = startup::unsupported_reason(game);
        let text = match entry.item.and_then(|id| startup::item_name(game, id)) {
            Some(name) => format!("Spawn {name} on new game"),
            None => format!("Spawn {noun} on new game"),
        };
        let hint = match (&reason, entry.item) {
            (Some(reason), _) => Some(reason.clone()),
            (None, None) => Some(format!(
                "Choose {noun} in Items, then switch on its new-game spawn"
            )),
            (None, Some(_)) => None,
        };
        // A spawn that is on can always be switched off, even where it could
        // no longer fire; switching on needs an item and a new-game signal.
        let can_toggle = entry.enabled || (reason.is_none() && entry.item.is_some());
        let unavailable = reason.is_some();
        let action = Action::StartupSpawn(game, Change::Enabled(!entry.enabled));
        let copy = self
            .button(
                format!(
                    "startup-spawn-copy-{}",
                    veyveytool_core::route::game_id(game)
                ),
                "",
                Action::Go(Destination::Copy(search::cli(
                    game,
                    startup::COMMAND,
                    Some(if entry.enabled { "off" } else { "on" }),
                ))),
                true,
                cx,
            )
            .ghost()
            .xsmall()
            .icon(icon("terminal").size(px(16.)))
            .tab_stop(false)
            .accessibility_label(format!("Copy {text} CLI command"))
            .tooltip("Copy CLI command");
        let switch = Switch::new(SharedString::from(format!(
            "startup-spawn-{}",
            veyveytool_core::route::game_id(game)
        )))
        .small()
        .accessibility_label(text.clone())
        .tooltip(hint.unwrap_or_else(|| "Spawns once when a new character first loads. Stays enabled across restarts until switched off. Choose the item in Practice → Items.".into()))
        .checked(entry.enabled)
        .disabled(!can_toggle)
        .on_click(cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)));
        column()
            .group("control-row")
            .min_h(px(ROW_HEIGHT))
            .py(px(6.))
            .justify_center()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(
                row()
                    .gap_2()
                    .child(
                        row()
                            .flex_1()
                            .min_w(px(72.))
                            .gap_2()
                            .child(label(text).truncate())
                            .child(
                                div()
                                    .opacity(0.)
                                    .group_hover("control-row", |s| s.opacity(1.))
                                    .child(copy),
                            ),
                    )
                    .child(switch),
            )
            .when(unavailable, |s| {
                s.child(muted("Startup spawn unavailable").text_size(px(12.)))
            })
    }
    fn tools_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let utility = veyveytool_core::utility::Utility::new(context.game);
        let mut view = column().gap_2().px_3().py_1();
        for (group, options) in utility.groups.into_iter().enumerate() {
            let selected = self
                .tools
                .get(&format!("{:?}-{group}", context.game))
                .copied();
            view = view.child(
                row()
                    .min_h(px(ROW_HEIGHT))
                    .flex_wrap()
                    .gap_x_3()
                    .gap_y_1()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(label(options.tool.label()).flex_1().min_w(px(64.)))
                    .child(
                        row()
                            .flex_1()
                            .min_w(px(176.))
                            .max_w(px(340.))
                            .gap_1()
                            .child(div().flex_1().min_w(px(96.)).child(self.select(
                                (context, Selection::Tool(group)),
                                options.choices.into_iter().map(|c| c.1).collect(),
                                selected,
                                options.tool.label(),
                                window,
                                cx,
                            )))
                            .child(self.button(
                                format!("tool-{group}"),
                                "Open",
                                Action::Tool(options.tool, selected.unwrap_or(0)),
                                self.ready()
                                    && self.snapshot.game == Some(context.game)
                                    && selected.is_some(),
                                cx,
                            )),
                    ),
            );
        }
        view = view.child(muted("Startup spawn").text_size(px(12.)).pt_3());
        view = view.child(self.startup_spawn_row(context.game, cx));
        if context.game == Game::DarkSouls1 {
            use veyveytool_core::ds1_practice::{Action as Practice, Meter, Preference};
            let settings = self.snapshot.ds1_settings.clone();
            if self.snapshot.ds1_temporal_aa == Some(true) {
                view = view.child(muted("Temporal AA enabled").id("temporal-aa-status").tooltip(|window, cx| {
                    gpui::component::tooltip::Tooltip::new("Temporal AA can hide debug drawing. Change AA in the game's graphics settings if needed.").build(window, cx)
                }));
            }
            view = view.child(muted("Practice preferences").text_size(px(12.)).pt_3());
            for preference in Preference::ALL
                .into_iter()
                .chain(Meter::ALL.map(Preference::Meter))
            {
                let action = Action::Ds1Practice(Practice::Toggle(preference));
                view = view.child(
                    row()
                        .min_h(px(ROW_HEIGHT))
                        .gap_2()
                        .border_b_1()
                        .border_color(rgb(DIVIDER))
                        .child(label(preference.label()).flex_1())
                        .child(
                            Switch::new(SharedString::from(format!("practice-{preference:?}")))
                                .small()
                                .accessibility_label(preference.label())
                                .tooltip(match preference {
                                    Preference::HealOverTime => {
                                        "Healing: 3.3% max HP every 64 ms. Reapplied after load."
                                    }
                                    _ => "Enabled flags are reapplied after load",
                                })
                                .checked(preference.enabled(&settings))
                                .disabled(self.snapshot.game != Some(context.game))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.action(action.clone(), window, cx)
                                })),
                        ),
                );
            }
            view = view
                .child(self.button(
                    "ds1-shortcut-settings",
                    "Configure global shortcuts and Niri windows",
                    Action::Go(Destination::Settings("DS1 shortcuts")),
                    true,
                    cx,
                ))
                .child(self.button(
                    "speed-toggle",
                    "Toggle desired animation speed",
                    Action::Ds1Practice(Practice::ToggleSpeed),
                    self.ready(),
                    cx,
                ))
                .child(
                    row()
                        .gap_2()
                        .child(self.button(
                            "speed-down",
                            "Speed −0.25",
                            Action::Ds1Practice(Practice::AdjustSpeed(false)),
                            self.ready(),
                            cx,
                        ))
                        .child(self.button(
                            "speed-up",
                            "Speed +0.25",
                            Action::Ds1Practice(Practice::AdjustSpeed(true)),
                            self.ready(),
                            cx,
                        )),
                );
        }
        div()
            .id("tools-scroll")
            .flex_1()
            .overflow_y_scroll()
            .child(view)
            .into_any_element()
    }
    fn target_view(
        &mut self,
        context: FeatureContext,
        panel: TargetPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target_scroll = self
            .scrolls
            .entry(format!("target-{context:?}-{panel:?}"))
            .or_default()
            .clone();
        let content = |view: Div| {
            if context.game == Game::DarkSouls1 {
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id(SharedString::from(format!("target-{panel:?}")))
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(&target_scroll)
                            .child(view),
                    )
                    .vertical_scrollbar(&target_scroll)
                    .into_any_element()
            } else {
                view.into_any_element()
            }
        };
        let mut view = column().gap_3().p_3();
        if context.game == Game::DarkSouls1 && panel == TargetPanel::Overview {
            view = view.child(self.button(
                "target-polling",
                if self.snapshot.ds1_settings.target_polling {
                    "Disable target options"
                } else {
                    "Enable target options"
                },
                Action::Ds1Practice(veyveytool_core::ds1_practice::Action::Toggle(
                    veyveytool_core::ds1_practice::Preference::TargetPolling,
                )),
                self.pending.is_none() && self.snapshot.game == Some(context.game),
                cx,
            ));
        }
        if context.game == Game::DarkSouls1 && panel == TargetPanel::Activity {
            view = view.child(self.button(
                "repeat-act-off",
                "Stop repeating",
                Action::Ds1Practice(veyveytool_core::ds1_practice::Action::RepeatAct(None)),
                self.connected() && self.snapshot.game == Some(context.game),
                cx,
            ));
        }
        let target = if self.snapshot.game == Some(context.game) {
            self.snapshot.target.clone()
        } else {
            None
        };
        let Some(target) = target else {
            view = view.child(muted("No target"));
            if panel == TargetPanel::Activity {
                view = view.child(self.act_share(context, cx));
            }
            return content(view);
        };
        match panel {
            TargetPanel::Overview => {
                view = view.child(label(target.name.clone()).text_size(px(17.)));
                if context.game == Game::DarkSouls1 {
                    view = view.child(row().flex_wrap().gap_1().children(
                        [0, 25, 50, 75, 100].map(|percent| {
                            self.button(
                                format!("target-hp-{percent}"),
                                format!("{percent}%"),
                                Action::Ds1Practice(
                                    veyveytool_core::ds1_practice::Action::TargetHp(percent),
                                ),
                                self.ready(),
                                cx,
                            )
                        }),
                    ));
                }
                if let Some(health) = &target.health
                    && (context.game != Game::DarkSouls1
                        || self
                            .snapshot
                            .ds1_settings
                            .meters
                            .contains(&veyveytool_core::ds1_practice::Meter::Health))
                {
                    view = view.child(meter("Health", health, 0xf69ac0));
                }
                if let Some(distance) = target.distance {
                    view = view.child(muted(format!("Distance  {distance:.1}")));
                }
            }
            TargetPanel::Poise => {
                if let Some(poise) = &target.poise
                    && (context.game != Game::DarkSouls1
                        || self
                            .snapshot
                            .ds1_settings
                            .meters
                            .contains(&veyveytool_core::ds1_practice::Meter::Poise))
                {
                    view = view.child(meter("Poise", poise, 0xf6c785));
                }
                if let Some(posture) = &target.posture {
                    view = view.child(meter("Posture", posture, 0x9ccef8));
                }
                if let Some(timer) = target.timer {
                    view = view.child(muted(format!("Recovery  {timer:.2} s")));
                }
            }
            TargetPanel::Resistances => {
                if self.snapshot.ds1_settings.resistance_overlay {
                    if self
                        .snapshot
                        .ds1_settings
                        .meters
                        .contains(&veyveytool_core::ds1_practice::Meter::Health)
                        && let Some(health) = &target.health
                    {
                        view = view.child(meter("Health", health, 0xf69ac0));
                    }
                    if self
                        .snapshot
                        .ds1_settings
                        .meters
                        .contains(&veyveytool_core::ds1_practice::Meter::Poise)
                    {
                        if let Some(poise) = &target.poise {
                            view = view.child(meter("Poise", poise, 0xf6c785));
                        }
                        if let Some(timer) = target.timer {
                            view = view.child(muted(format!("Recovery  {timer:.2} s")));
                        }
                    }
                    for resistance in &target.resistances {
                        if !self.snapshot.ds1_settings.meters.contains(&resistance.kind) {
                            continue;
                        }
                        if resistance.immune {
                            view =
                                view.child(muted(format!("{}  Immune", resistance.kind.label())));
                        } else if let Some(gauge) = &resistance.gauge {
                            view = view.child(meter(resistance.kind.label(), gauge, 0x9ccef8));
                        }
                    }
                } else {
                    view = view.child(
                        muted("Resistance meters disabled")
                            .id("resistance-meter-status")
                            .tooltip(|window, cx| {
                                gpui::component::tooltip::Tooltip::new(
                                    "Enable resistance meters in Utility",
                                )
                                .build(window, cx)
                            }),
                    );
                }
            }
            TargetPanel::Activity if context.game == Game::DarkSouls1 => {
                view = view.child(muted(if target.acts.is_empty() {
                    "This target has no exported AI acts."
                } else {
                    "Available AI acts"
                }));
                for act in &target.acts {
                    let Some(battle_id) = target.battle_id else {
                        continue;
                    };
                    let act = *act;
                    let enemy = battle_id.to_string();
                    if let Some(editor) = self.act_editor(context, &enemy, act, window, cx) {
                        view = view.child(editor);
                        continue;
                    }
                    let title = self
                        .act_name(context.game, &enemy, act)
                        .map(|name| format!("Act {act} · {name}"))
                        .unwrap_or_else(|| format!("Repeat Act {act}"));
                    #[cfg(feature = "inspector")]
                    let title = match self.inspector_attacks(battle_id, act, cx) {
                        Some(attacks) if !attacks.is_empty() => format!("{title} · {attacks}"),
                        _ => title,
                    };
                    #[cfg(feature = "inspector")]
                    let ai_link = self
                        .icon_button(
                            format!("act-ai-{act}"),
                            "flow",
                            "Open this act's AI, attacks and notes in Bosses & AI",
                            Action::Inspector(super::inspector::InspectorAction::OpenBattle(
                                battle_id,
                                Some(act),
                            )),
                            true,
                            cx,
                        )
                        .small();
                    view =
                        view.child(
                            row()
                                .w_full()
                                .flex_shrink_0()
                                .gap_1()
                                .child({
                                    div()
                            .id(SharedString::from(format!("act-row-{act}")))
                            .flex_1()
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, window, cx| {
                                    this.action(
                                        Action::EditAct(battle_id.to_string(), act),
                                        window,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                self.button(
                                    format!("repeat-act-{act}"),
                                    title,
                                    Action::Ds1Practice(
                                        veyveytool_core::ds1_practice::Action::RepeatAct(Some(act)),
                                    ),
                                    self.ready(),
                                    cx,
                                )
                                .w_full()
                                .tooltip("Click to repeat · Right-click to name this Act")
                                .selected(target.repeating_act == Some(act)),
                            )
                                })
                                .children({
                                    #[cfg(feature = "inspector")]
                                    {
                                        Some(ai_link)
                                    }
                                    #[cfg(not(feature = "inspector"))]
                                    {
                                        None::<Button>
                                    }
                                }),
                        );
                }
            }
            TargetPanel::Activity => {
                #[cfg(feature = "inspector")]
                if let Some(title) = super::inspector::title_of(context.game) {
                    self.ensure_catalog(title, cx);
                }
                let enemy = veyveytool_core::acts::enemy_key(context.game, &target);
                let last = target
                    .last_act
                    .as_deref()
                    .and_then(|act| act.trim().parse::<u32>().ok());
                match last.and_then(|act| self.act_editor(context, &enemy, act, window, cx)) {
                    Some(editor) => view = view.child(editor),
                    None => {
                        let name = last
                            .and_then(|act| self.act_name(context.game, &enemy, act))
                            .map(|name| format!(" · {name}"))
                            .unwrap_or_default();
                        view = view.child(
                            row()
                                .min_h(px(ROW_HEIGHT))
                                .gap_2()
                                .border_b_1()
                                .border_color(rgb(DIVIDER))
                                .child(muted("Last act").w(px(84.)))
                                .child(
                                    label(format!(
                                        "{}{name}",
                                        target.last_act.as_deref().unwrap_or("—")
                                    ))
                                    .flex_1()
                                    .truncate(),
                                )
                                .children(last.map(|act| {
                                    self.button(
                                        "name-last-act",
                                        "Name",
                                        Action::EditAct(enemy.clone(), act),
                                        true,
                                        cx,
                                    )
                                    .small()
                                    .ghost()
                                    .tooltip("Name this act; names are saved per enemy")
                                })),
                        );
                    }
                }
                view = view.child(
                    row()
                        .min_h(px(ROW_HEIGHT))
                        .gap_2()
                        .border_b_1()
                        .border_color(rgb(DIVIDER))
                        .child(muted("Animation").w(px(84.)))
                        .child(label(target.animation.clone().unwrap_or("—".into())).truncate()),
                );
            }
        }
        if panel == TargetPanel::Activity {
            view = view.child(self.act_share(context, cx));
        }
        content(view)
    }
    /// Inline editor for an act name, shown while that act is being named.
    pub(super) fn act_editor(
        &mut self,
        context: FeatureContext,
        enemy: &str,
        act: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (_, _, draft) = self
            .act_edit
            .clone()
            .filter(|(e, a, _)| *e == self.act_identity(context.game, enemy) && *a == act)?;
        Some(
            column()
                .flex_shrink_0()
                .gap_2()
                .p_3()
                .border_1()
                .border_color(rgb(self.appearance.accent()))
                .rounded_md()
                .child(label(format!("Name act {act}")).font_weight(FontWeight::MEDIUM))
                .child(
                    self.input(
                        context,
                        Field::ActName,
                        draft,
                        "Act name (empty to reset)",
                        window,
                        cx,
                    )
                    .small()
                    .w_full(),
                )
                .child(
                    row()
                        .gap_2()
                        .child(
                            self.button(
                                format!("save-act-{act}"),
                                "Save",
                                Action::ConfirmAct,
                                true,
                                cx,
                            )
                            .small()
                            .primary(),
                        )
                        .child(
                            self.button(
                                format!("cancel-act-{act}"),
                                "Cancel",
                                Action::CancelAct,
                                true,
                                cx,
                            )
                            .small()
                            .ghost(),
                        ),
                )
                .into_any_element(),
        )
    }
    /// Import/export of act names as share codes, so friends can swap them.
    fn act_share(&self, context: FeatureContext, cx: &Context<Self>) -> AnyElement {
        let count = self.acts.count(context.game);
        column()
            .flex_shrink_0()
            .gap_2()
            .pt_2()
            .child(
                row()
                    .gap_2()
                    .child(muted("Act names").flex_1())
                    .child(muted(format!("{count} saved")).text_size(px(12.))),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .when(count > 0, |s| {
                        s.child(
                            self.button(
                                "export-acts",
                                "Copy share code",
                                Action::ExportActs(context.game),
                                count > 0,
                                cx,
                            )
                            .small()
                            .tooltip("Copy this game's act names to paste for a friend"),
                        )
                    })
                    .child(
                        self.button(
                            "import-acts",
                            "Paste from clipboard",
                            Action::ImportActs,
                            true,
                            cx,
                        )
                        .small()
                        .ghost()
                        .tooltip("Merge act names from a share code; yours are kept"),
                    ),
            )
            .into_any_element()
    }
    /// Track the pointer during a drag or resize; returns whether the frame
    /// needs redrawing.
    pub(super) fn pointer(&mut self, position: Point<Pixels>) -> bool {
        let mut changed = false;
        if let Some(resize) = &self.resize {
            changed = true;
            let (ratio, total) = if resize.horizontal {
                (
                    (position.y - resize.bounds.origin.y) / resize.bounds.size.height,
                    f32::from(resize.bounds.size.height),
                )
            } else {
                (
                    (position.x - resize.bounds.origin.x) / resize.bounds.size.width,
                    f32::from(resize.bounds.size.width),
                )
            };
            let (path, horizontal) = (resize.path.clone(), resize.horizontal);
            match resize.scope {
                Scope::Feature(context) => {
                    if let Some(layout) = &mut self.workspace.ensure(context).layout {
                        set_ratio(layout, &path, horizontal, ratio, total);
                    }
                }
                Scope::Custom(id) => {
                    if let Some(layout) = self.custom.get_mut(id).and_then(|w| w.layout.as_mut()) {
                        set_ratio(layout, &path, horizontal, ratio, total);
                    }
                }
            }
        }
        if let Some(drag) = &mut self.drag {
            drag.position = position;
            if !drag.active
                && (position.x - drag.origin.x).abs() + (position.y - drag.origin.y).abs() < px(6.)
            {
                return changed;
            }
            drag.active = true;
            changed = true;
            let mut target = None;
            for (slot, bounds) in &drag.hitboxes {
                if *slot == drag.pane || !bounds.contains(&position) {
                    continue;
                }
                let x = (position.x - bounds.origin.x) / bounds.size.width;
                let y = (position.y - bounds.origin.y) / bounds.size.height;
                let mut horizontal = (y - 0.5).abs() > (x - 0.5).abs();
                let previous = drag.target.filter(|(previous, _, _)| previous == slot);
                if let Some((_, axis, _)) = previous
                    && ((y - 0.5).abs() - (x - 0.5).abs()).abs() < 0.08
                {
                    horizontal = axis;
                }
                let fraction = if horizontal { y } else { x };
                let before = previous
                    .filter(|(_, axis, _)| *axis == horizontal && (fraction - 0.5).abs() < 0.08)
                    .map(|(_, _, before)| before)
                    .unwrap_or(fraction < 0.5);
                target = Some((*slot, horizontal, before));
                break;
            }
            if target != drag.target {
                drag.from = drag.geometry();
                drag.to = drag.hitboxes.clone();
                if let Some((slot, horizontal, before)) = target
                    && let Some(mut layout) = drag.layout.clone().without(drag.pane)
                    && layout.split(slot, drag.pane, horizontal, before)
                {
                    if drag.narrow {
                        layout = layout.fit_width(f32::from(drag.area.size.width), 200.);
                    }
                    drag.to.clear();
                    pane_rects(&layout, drag.area, &mut drag.to);
                }
                drag.changed = std::time::Instant::now();
                drag.target = target;
            }
        }
        changed
    }
    fn scope_layout(&mut self, scope: Scope) -> Option<Layout<Slot>> {
        match scope {
            Scope::Feature(context) => self
                .workspace
                .ensure(context)
                .layout
                .clone()
                .map(|layout| map_layout(layout, |pane| Slot::pane(context, pane))),
            Scope::Custom(id) => self.custom.get(id).and_then(|w| w.layout.clone()),
        }
    }
    fn save_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        match scope {
            Scope::Feature(context) => self.store_layout(context, cx),
            // Same file as notes and names: only the serialized writer touches it.
            Scope::Custom(_) => self.save_now(super::saver::SaveTarget::Workspaces, cx),
        }
    }
    fn begin_drag(
        &mut self,
        scope: Scope,
        slot: Slot,
        label: SharedString,
        position: Point<Pixels>,
        window: &Window,
    ) {
        let Some(layout) = self.scope_layout(scope) else {
            return;
        };
        let hitboxes: Vec<_> = layout
            .values()
            .into_iter()
            .filter_map(|slot| {
                self.bounds
                    .get(&scope.slot_key(slot))
                    .map(|bounds| (slot, bounds.get()))
            })
            .collect();
        let Some(area) = self
            .bounds
            .get(&scope.area_key())
            .map(|bounds| bounds.get())
        else {
            return;
        };
        self.drag = Some(Drag {
            scope,
            pane: slot,
            label,
            position,
            target: None,
            origin: position,
            active: false,
            layout,
            from: hitboxes.clone(),
            to: hitboxes.clone(),
            hitboxes,
            changed: std::time::Instant::now(),
            area,
            narrow: window.viewport_size().width < px(1000.),
        });
    }
    pub(super) fn release(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag.is_none() && self.resize.is_none() {
            return;
        }
        if let Some(resize) = self.resize.take() {
            self.save_scope(resize.scope, cx);
        }
        if let Some(drag) = self.drag.take().filter(|drag| drag.active) {
            let outside = position.x < px(0.)
                || position.y < px(0.)
                || position.x > window.viewport_size().width
                || position.y > window.viewport_size().height;
            match (drag.scope, drag.target) {
                (Scope::Feature(context), Some((target, horizontal, before))) => {
                    if let (Some((_, source)), Some((_, target))) =
                        (drag.pane.context(), target.context())
                        && self
                            .workspace
                            .ensure(context)
                            .move_pane(source, target, horizontal, before)
                    {
                        self.save_scope(drag.scope, cx);
                    }
                }
                (Scope::Custom(id), Some((target, horizontal, before))) => {
                    if let Some(workspace) = self.custom.get_mut(id)
                        && let Some(mut layout) =
                            workspace.layout.clone().and_then(|l| l.without(drag.pane))
                        && layout.split(target, drag.pane, horizontal, before)
                    {
                        workspace.layout = Some(layout);
                        self.save_scope(drag.scope, cx);
                    }
                }
                (Scope::Feature(context), None) if outside => {
                    if let Some((_, pane)) = drag.pane.context() {
                        self.pop_out(context, pane, cx);
                    }
                }
                _ => {}
            }
        }
        cx.notify();
        cx.refresh_windows();
    }
    /// Free-form notes for a custom workspace; saved shortly after typing.
    fn notes_view(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use gpui::component::input::TextareaState;
        if !self.notes.contains_key(&id) {
            let text = self
                .custom
                .get(id)
                .map(|w| w.notes.clone())
                .unwrap_or_default();
            let state = cx.new(|cx| {
                let mut state = TextareaState::new(window, cx)
                    .placeholder("Notes · Markdown · [[links]] to places, bosses and items");
                state.set_value(text, window, cx);
                state
            });
            let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    let value = state.read(cx).value().to_string();
                    if let Some(workspace) = this.custom.get_mut(id) {
                        workspace.notes = value;
                    }
                    this.schedule_custom_save(cx);
                    let games = this.note_games(id);
                    this.refresh_note_tokens(state, &games, cx);
                }
            });
            let games = self.note_games(id);
            self.refresh_note_tokens(&state, &games, cx);
            self.notes.insert(
                id,
                NotesEntry {
                    state,
                    _subscription: subscription,
                },
            );
        }
        let state = self.notes[&id].state.clone();
        let mode = self.note_mode;
        let preview = mode.rendered().then(|| {
            let text = state.read(cx).value().to_string();
            let games = self.note_games(id);
            let names: std::collections::HashMap<String, String> = self
                .resolve_links(&games, &text)
                .into_iter()
                .map(|(range, target)| {
                    let inner = text[range].trim_start_matches("[[").trim_end_matches("]]");
                    (inner.to_owned(), target.name().to_owned())
                })
                .collect();
            let scroll = self
                .scrolls
                .entry(format!("notes-preview-{id}"))
                .or_default()
                .clone();
            div()
                .id(SharedString::from(format!("notes-preview-{id}")))
                .size_full()
                .px_2()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .vertical_scrollbar(&scroll)
                .child(if text.trim().is_empty() {
                    muted("Nothing written yet").into_any_element()
                } else {
                    gpui::component::text::TextView::markdown(
                        SharedString::from(format!("notes-md-{id}")),
                        super::saver::markdown_with_links(&text, |inner| names.get(inner).cloned()),
                    )
                    .into_any_element()
                })
                .into_any_element()
        });
        let editor = mode.editor().then(|| {
            self.note_editor(&state, cx)
                .h_full()
                .appearance(false)
                .into_any_element()
        });
        let link = mode.editor().then(|| {
            self.icon_button(
                format!("notes-link-{id}"),
                "add",
                "Insert a [[link]] to a place, boss or item",
                Action::PickLink(super::map::LinkTarget::Workspace(id)),
                true,
                cx,
            )
            .small()
            .into_any_element()
        });
        let content = match (editor, preview) {
            (Some(editor), Some(preview)) => column()
                .size_full()
                .child(div().flex_1().min_h_0().child(editor))
                .child(
                    div()
                        .h(px(1.))
                        .mx_2()
                        .my_1()
                        .flex_shrink_0()
                        .bg(rgb(DIVIDER)),
                )
                .child(div().flex_1().min_h_0().child(preview))
                .into_any_element(),
            (Some(only), None) | (None, Some(only)) => only,
            (None, None) => div().into_any_element(),
        };
        let body = column()
            .flex_1()
            .min_h_0()
            .px_1()
            .pt_1()
            .pb_2()
            .gap_1()
            .child(
                self.note_toolbar(
                    &format!("workspace-{id}"),
                    super::saver::SaveTarget::Workspaces,
                    link,
                    cx,
                )
                .px_1(),
            )
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element();
        self.pane_frame(
            Scope::Custom(id),
            Slot::Notes,
            "Notes".into(),
            None,
            Host::Custom(id),
            body,
            cx,
        )
    }
    pub(super) fn custom_empty(&self, id: u64, cx: &Context<Self>) -> AnyElement {
        column()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_dashed()
            .border_color(rgb(BORDER))
            .child(icon("dashboard").size(px(28.)).text_color(rgb(MUTED)))
            .child(label("This workspace is empty"))
            .child(
                row()
                    .gap_2()
                    .child(
                        self.button(
                            "custom-empty-add",
                            "Add pane",
                            Action::PanePicker(id),
                            true,
                            cx,
                        )
                        .icon(icon("add"))
                        .small()
                        .primary(),
                    )
                    .child(
                        self.button(
                            "custom-empty-notes",
                            "Add notes",
                            Action::AddSlot(id, Slot::Notes),
                            true,
                            cx,
                        )
                        .small()
                        .ghost(),
                    ),
            )
            .into_any_element()
    }
    /// Games a workspace's notes can link into.
    fn note_games(&self, id: u64) -> Vec<veyveytool_core::maps::GameEdition> {
        let current = self.context().game;
        self.custom
            .get(id)
            .map(|w| super::map::scope_games(&w.scope(), current))
            .unwrap_or_else(|| super::map::scope_games(&Default::default(), current))
    }
    pub(super) fn pop_out(&mut self, context: FeatureContext, pane: Pane, cx: &mut Context<Self>) {
        self.open_pane(context, pane, (size(px(480.), px(420.)), None), cx);
    }
    fn open_pane(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        placement: (Size<Pixels>, Option<Point<Pixels>>),
        cx: &mut Context<Self>,
    ) {
        let (size, position) = placement;
        if self
            .detached
            .iter()
            .any(|d| d.context == context && d.pane == pane)
        {
            return;
        }
        let desktop = cx.entity();
        let close = desktop.downgrade();
        cx.spawn(async move |parent, cx| {
            let result = cx.update(|cx| {
                let kind = gpui::WindowKind::Normal;
                #[cfg(target_os = "linux")]
                let kind = if context.game == Game::DarkSouls1
                    && pane == Pane::Control(ControlPane::Target(TargetPanel::Resistances))
                    && std::env::var_os("WAYLAND_DISPLAY").is_some()
                    && std::env::var_os("NIRI_SOCKET").is_some()
                {
                    use gpui::layer_shell::{
                        Anchor, KeyboardInteractivity, Layer, LayerShellOptions,
                    };
                    gpui::WindowKind::LayerShell(LayerShellOptions {
                        namespace: "veyveytool-ds1-resistances".into(),
                        layer: Layer::Overlay,
                        anchor: Anchor::TOP | Anchor::RIGHT,
                        margin: Some((px(16.), px(16.), px(0.), px(0.))),
                        keyboard_interactivity: KeyboardInteractivity::None,
                        ..Default::default()
                    })
                } else {
                    kind
                };
                gpui::open_window(
                    WindowOptions {
                        kind,
                        app_id: Some("veyveytool".into()),
                        window_bounds: Some(WindowBounds::Windowed(
                            position
                                .map(|origin| Bounds { origin, size })
                                .unwrap_or_else(|| Bounds::centered(None, size, cx)),
                        )),
                        window_min_size: Some(gpui::size(px(280.), px(220.))),
                        titlebar: Some(TitlebarOptions {
                            title: Some(
                                format!("{} · {} · veyveytool", context.game, pane.label()).into(),
                            ),
                            ..Default::default()
                        }),
                        inactive_frame_interval: None,
                        low_power_frame_interval: None,
                        ..Default::default()
                    },
                    cx,
                    move |window, cx| {
                        window.on_window_should_close(cx, move |_, cx| {
                            let _ = close.update(cx, |this, cx| {
                                this.return_pane(context, pane, cx);
                                cx.notify();
                                cx.refresh_windows();
                            });
                            true
                        });
                        cx.new(|cx| {
                            let bounds = cx.observe_window_bounds(
                                window,
                                |this: &mut PaneWindow, window, cx| {
                                    this.desktop.update(cx, |desktop, cx| {
                                        if let Some(detached) =
                                            desktop.detached.iter_mut().find(|d| {
                                                d.context == this.context && d.pane == this.pane
                                            })
                                        {
                                            detached.size = window.viewport_size();
                                            // Native Wayland compositors own absolute placement.
                                            detached.position = None;
                                        }
                                        desktop.schedule_window_save(cx);
                                        cx.notify();
                                    });
                                },
                            );
                            PaneWindow {
                                desktop,
                                context,
                                pane,
                                _bounds: bounds,
                            }
                        })
                    },
                )
            });
            let _ = parent.update(cx, |this, cx| {
                match result {
                    Ok((handle, _)) => {
                        this.workspace.ensure(context).detach(pane);
                        this.detached.push(Detached {
                            context,
                            pane,
                            handle,
                            size,
                            position,
                        });
                        this.save_now(super::saver::SaveTarget::Session, cx);
                    }
                    Err(error) => this.set_status(format!("Open pane: {error:#}"), true),
                }
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
    }
    fn return_pane(&mut self, context: FeatureContext, pane: Pane, cx: &mut Context<Self>) {
        self.detached
            .retain(|d| d.context != context || d.pane != pane);
        self.workspace.ensure(context).dock(pane);
        self.store_layout(context, cx);
        self.save_now(super::saver::SaveTarget::Session, cx);
    }
    pub(super) fn dock(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(handle) = self
            .detached
            .iter()
            .find(|d| d.context == context && d.pane == pane)
            .map(|d| d.handle)
        {
            self.return_pane(context, pane, cx);
            if handle.window_id() == window.window_handle().window_id() {
                window.remove_window();
            } else if let Err(error) = handle.update(cx, |_, window, _| window.remove_window()) {
                self.set_status(format!("Close pane: {error:#}"), true);
            }
        }
    }
    /// Note that detached windows changed; the close path saves them.
    pub(super) fn save_windows(&mut self) {
        self.mark_unsaved(super::saver::SaveTarget::Session);
    }
    /// The detached pane windows as stored in the session.
    pub(super) fn window_config(&self) -> WindowConfig {
        WindowConfig {
            windows: self
                .detached
                .iter()
                .map(|d| WindowRecord {
                    game: veyveytool_core::route::game_id(d.context.game).into(),
                    section: d.context.section,
                    pane: d.pane,
                    width: d.size.width.into(),
                    height: d.size.height.into(),
                    position: d.position.map(|p| [p.x.into(), p.y.into()]),
                })
                .collect(),
        }
    }
    pub(super) fn restore_windows(
        &mut self,
        stored: anyhow::Result<WindowConfig>,
        cx: &mut Context<Self>,
    ) {
        match stored {
            Ok(config) => {
                for record in &config.windows {
                    if let Some(context) = record.context() {
                        let detached: Vec<_> = config
                            .windows
                            .iter()
                            .filter(|r| r.context() == Some(context))
                            .map(|r| r.pane)
                            .collect();
                        self.workspace
                            .ensure(context)
                            .load_layout_with_detached(&self.layouts, &detached);
                    }
                }
                for record in config.windows {
                    if let Some(context) = record.context() {
                        let [width, height] = record.size();
                        self.open_pane(
                            context,
                            record.pane,
                            (
                                size(px(width), px(height)),
                                record
                                    .position
                                    .filter(|p| p.iter().all(|v| v.is_finite()))
                                    .map(|p| point(px(p[0]), px(p[1]))),
                            ),
                            cx,
                        );
                    }
                }
            }
            Err(error) => self.set_status(format!("Load windows: {error:#}"), true),
        }
    }
}
fn meter(name: &str, gauge: &veyveytool_core::target::Gauge, color: u32) -> AnyElement {
    column()
        .gap_2()
        .child(
            row()
                .justify_between()
                .child(label(SharedString::from(name.to_owned())))
                .child(muted(format!(
                    "{:.digits$} / {:.digits$}",
                    gauge.current,
                    gauge.max,
                    digits = gauge.fraction_digits
                ))),
        )
        .child(
            div().h(px(5.)).bg(rgb(BORDER)).rounded_full().child(
                div()
                    .h_full()
                    .w(relative((gauge.current / gauge.max).clamp(0., 1.)))
                    .bg(rgb(color))
                    .rounded_full(),
            ),
        )
        .into_any_element()
}
