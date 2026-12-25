//! Renders a canvas workspace: panes or overview cards at their frames, the
//! selection, and the pointer input over all of it.
use super::super::panes::{HEADER_HEIGHT, Scope};
use super::*;
use gpui::component::ElementExt as _;

/// A rectangle in pixels, relative to the canvas pane.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ScreenRect {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

/// What one canvas shows this frame.
#[derive(Clone, Copy)]
struct CanvasView {
    id: u64,
    camera: Camera,
    zoom: f32,
    /// Pane size in pixels.
    size: (f32, f32),
}

impl CanvasView {
    fn overview(&self) -> bool {
        self.zoom < OVERVIEW
    }

    fn frame_rect(&self, frame: &Frame) -> ScreenRect {
        ScreenRect {
            left: (frame.x - self.camera.x) * self.zoom,
            top: (frame.y - self.camera.y) * self.zoom,
            width: frame.w * self.zoom,
            height: frame.h * self.zoom,
        }
    }

    /// The rectangle spanned by two canvas points, in either order.
    fn band_rect(&self, from: (f32, f32), to: (f32, f32)) -> ScreenRect {
        ScreenRect {
            left: (from.0.min(to.0) - self.camera.x) * self.zoom,
            top: (from.1.min(to.1) - self.camera.y) * self.zoom,
            width: (from.0 - to.0).abs() * self.zoom,
            height: (from.1 - to.1).abs() * self.zoom,
        }
    }

    /// More than a view's size outside the visible area. Those panes are
    /// skipped; they are not free to render.
    fn is_far(&self, rect: ScreenRect) -> bool {
        let (w, h) = self.size;
        rect.left + rect.width < -w
            || rect.left > w * 2.
            || rect.top + rect.height < -h
            || rect.top > h * 2.
    }
}

/// Which edges of a pane a resize handle moves.
#[derive(Clone, Copy)]
enum ResizeEdge {
    Right,
    Bottom,
    Corner,
}

fn placed(rect: ScreenRect) -> Div {
    div()
        .absolute()
        .left(px(rect.left))
        .top(px(rect.top))
        .w(px(rect.width))
        .h(px(rect.height))
}

fn selection_outline(accent: u32) -> Div {
    div()
        .absolute()
        .top(px(-3.))
        .left(px(-3.))
        .right(px(-3.))
        .bottom(px(-3.))
        .rounded_lg()
        .border_2()
        .border_color(rgb(accent))
}

/// Alt+wheel and Middle-drag (without Shift, or with Alt) reach the canvas
/// before any pane does so panning a workspace never moves a 3D viewport.
/// Shift+middle without Alt passes through to map panes for sticky pan.
fn capture_hooks(id: u64, desktop: WeakEntity<Desktop>) -> impl IntoElement {
    canvas(
        move |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            let wheel = desktop.clone();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                let event = &keyhints::scrolled(event, window);
                if phase != DispatchPhase::Capture
                    || !event.modifiers.alt
                    || !bounds.contains(&event.position)
                {
                    return;
                }
                if let Some(desktop) = wheel.upgrade() {
                    desktop.update(cx, |this, cx| {
                        if this.canvas_wheel(id, event, true, cx) {
                            cx.notify();
                        }
                    });
                    cx.stop_propagation();
                }
            });
            let press = desktop.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || !bounds.contains(&event.position) {
                    return;
                }
                if event.modifiers.alt
                    && matches!(event.button, MouseButton::Left | MouseButton::Right)
                    && let Some(desktop) = press.upgrade()
                {
                    let grabbed = desktop.update(cx, |this, cx| {
                        cx.notify();
                        this.canvas_grab(id, event)
                    });
                    if grabbed {
                        cx.stop_propagation();
                    }
                    return;
                }
                if event.button != MouseButton::Middle
                    || (event.modifiers.shift && !event.modifiers.alt)
                {
                    return;
                }
                if let Some(desktop) = press.upgrade() {
                    desktop.update(cx, |this, cx| {
                        this.begin_pan(id, event.position);
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .size_full()
}

impl Desktop {
    pub(in crate::app) fn custom_canvas_view(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.advance_canvas_jump(id, window, cx);
        self.settle_fresh(id);
        let Some(workspace) = self.workspaces.store.get(id) else {
            return div().into_any_element();
        };
        let mut model = workspace.canvas.clone();
        if !model.zoom.is_finite() || model.zoom <= 0. {
            model.zoom = 1.;
        }
        model.set_zoom(model.zoom);
        let slots = self.slots_of(id);
        if slots.is_empty() {
            return self.custom_empty(id, cx);
        }
        let viewport = self.canvas_viewport(id);
        let measured = viewport.get().size;
        let view = CanvasView {
            id,
            camera: self.camera(id),
            zoom: model.zoom,
            // Before the first layout the size is unknown; draw everything once.
            size: if measured.width > px(1.) {
                (f32::from(measured.width), f32::from(measured.height))
            } else {
                (10_000., 10_000.)
            },
        };
        let mut strip = div().relative().size_full();
        for (index, frame) in model.frames_for(&slots).iter().enumerate() {
            if !view.is_far(view.frame_rect(frame)) {
                strip = strip.child(self.canvas_pane(&view, index, frame, window, cx));
            }
        }
        let container = div()
            .id(SharedString::from(format!("canvas-{id}")))
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(capture_hooks(id, cx.entity().downgrade()))
            .child(strip)
            .children(self.canvas_selection_band(&view))
            .on_prepaint(move |bounds, _, _| viewport.set(bounds));
        Self::attach_canvas_input(container, id, cx).into_any_element()
    }

    fn advance_canvas_jump(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(jump) = self.workspaces.jump.as_ref().filter(|j| j.id == id) else {
            return;
        };
        let (camera, zoom, finished) = jump.at(jump.started.elapsed());
        self.workspaces.cameras.insert(id, camera);
        if let Some(workspace) = self.workspaces.store.get_mut(id) {
            workspace.canvas.set_zoom(zoom);
        }
        if finished {
            self.workspaces.jump = None;
            self.schedule_custom_save(cx);
            self.schedule_window_save(cx);
        } else {
            window.request_animation_frame();
        }
    }

    /// One pane (a card in the overview) with its outline and resize handles.
    fn canvas_pane(
        &mut self,
        view: &CanvasView,
        index: usize,
        frame: &Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let slot = frame.slot;
        let accent = self.ui.appearance.accent();
        let is_selected = self.selected(view.id).contains(&slot);
        let body = if view.overview() {
            self.canvas_card(view, index, slot, cx)
        } else {
            scale::zoomed(view.zoom, || {
                self.leaf_view(Scope::Custom(view.id), slot, window, cx)
            })
        };
        let menu_height = if view.overview() {
            relative(1.).into()
        } else {
            (dp(HEADER_HEIGHT) * view.zoom).into()
        };
        // Panes may lie over each other. A click, the wheel and hovering are for
        // the one on top, or for the canvas itself where the pane has no use
        // for them.
        let pane = placed(view.frame_rect(frame))
            .id(SharedString::from(format!(
                "canvas-pane-{}-{index}",
                view.id
            )))
            .occlude();
        Self::attach_canvas_input(pane, view.id, cx)
            .child(body)
            .child(self.canvas_pane_menu(view.id, slot, menu_height, cx))
            .when(is_selected, |s| s.child(selection_outline(accent)))
            .when(!view.overview(), |s| {
                s.children(
                    [ResizeEdge::Right, ResizeEdge::Bottom, ResizeEdge::Corner]
                        .map(|edge| Self::canvas_resize_handle(view.id, index, slot, edge, cx)),
                )
            })
    }

    /// A pane shown as an icon and title while zoomed far out.
    fn canvas_card(
        &self,
        view: &CanvasView,
        index: usize,
        slot: Slot,
        cx: &Context<Self>,
    ) -> AnyElement {
        let CanvasView { id, zoom, .. } = *view;
        let accent = self.ui.appearance.accent();
        let glyph = match slot.context() {
            Some((context, _)) => section_icon(context.section),
            None => "events",
        };
        div()
            .id(SharedString::from(format!("canvas-card-{id}-{index}")))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .p_2()
            .rounded_lg()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .hover(|s| s.border_color(rgb(accent)))
            .cursor_pointer()
            .child(
                icon(glyph)
                    .size(px((28. * zoom / OVERVIEW).max(14.)))
                    .text_color(rgb(accent)),
            )
            .when(zoom > 0.25, |s| {
                s.child(
                    label(slot.label())
                        .text_size(px(13.))
                        .text_center()
                        .font_weight(FontWeight::MEDIUM),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.canvas_begin_move(id, slot, event.position, event.modifiers.shift);
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.click_count() >= 2 {
                    this.canvas_focus(id, index);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn canvas_resize_handle(
        id: u64,
        index: usize,
        slot: Slot,
        edge: ResizeEdge,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let name = match edge {
            ResizeEdge::Right => "right",
            ResizeEdge::Bottom => "bottom",
            ResizeEdge::Corner => "corner",
        };
        let base = div()
            .id(SharedString::from(format!("canvas-{name}-{id}-{index}")))
            .absolute();
        let base = match edge {
            ResizeEdge::Right => base
                .top_0()
                .right(px(-5.))
                .w(px(10.))
                .h_full()
                .cursor_col_resize(),
            ResizeEdge::Bottom => base
                .left_0()
                .bottom(px(-5.))
                .h(px(10.))
                .w_full()
                .cursor_row_resize(),
            ResizeEdge::Corner => base
                .right(px(-7.))
                .bottom(px(-7.))
                .size(px(14.))
                .cursor_nwse_resize(),
        };
        base.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.pin_frames(id);
                if let Some(frame) = this.frames_of(id).into_iter().find(|f| f.slot == slot) {
                    this.workspaces.drag = Some(CanvasDrag::Resize {
                        id,
                        start: event.position,
                        frame,
                        edges: match edge {
                            ResizeEdge::Right => (1, 0),
                            ResizeEdge::Bottom => (0, 1),
                            ResizeEdge::Corner => (1, 1),
                        },
                    });
                }
                cx.stop_propagation();
            }),
        )
    }

    /// The selection rectangle being dragged.
    fn canvas_selection_band(&self, view: &CanvasView) -> Option<Div> {
        let Some(CanvasDrag::Select { id, from, to, .. }) = &self.workspaces.drag else {
            return None;
        };
        let accent = self.ui.appearance.accent();
        (*id == view.id).then(|| {
            placed(view.band_rect(*from, *to))
                .border_1()
                .border_color(rgb(accent))
                .bg(rgba((accent << 8) | 0x22))
        })
    }

    fn attach_canvas_input(el: Stateful<Div>, id: u64, cx: &Context<Self>) -> Stateful<Div> {
        el.on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.begin_pan(id, event.position);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                // Panes handle their own presses; empty space selects.
                let (x, y) = this.canvas_point(id, event.position);
                if this.frames_of(id).iter().any(|f| f.contains(x, y)) {
                    return;
                }
                let base = if event.modifiers.shift {
                    this.selected(id).to_vec()
                } else {
                    Vec::new()
                };
                this.select_panes(id, base.clone());
                this.workspaces.drag = Some(CanvasDrag::Select {
                    id,
                    from: (x, y),
                    to: (x, y),
                    base,
                });
                cx.notify();
            }),
        )
        .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
            let event = &keyhints::scrolled(event, window);
            if this.canvas_wheel(id, event, false, cx) {
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
            this.canvas_zoom(id, 1. + event.delta, Some(event.position));
            if matches!(event.phase, TouchPhase::Ended) {
                this.schedule_custom_save(cx);
            }
            cx.notify();
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Camera, CanvasJump, CanvasView, Duration, Instant, ScreenRect};

    fn view() -> CanvasView {
        CanvasView {
            id: 1,
            camera: Camera { x: 100., y: 50. },
            zoom: 0.5,
            size: (800., 600.),
        }
    }

    #[test]
    fn selection_band_is_the_same_whichever_corner_it_starts_from() {
        let expected = ScreenRect {
            left: -40.,
            top: 5.,
            width: 90.,
            height: 60.,
        };
        assert_eq!(view().band_rect((20., 60.), (200., 180.)), expected);
        assert_eq!(view().band_rect((200., 180.), (20., 60.)), expected);
        assert_eq!(view().band_rect((20., 180.), (200., 60.)), expected);
    }

    #[test]
    fn only_panes_more_than_a_view_away_are_skipped() {
        let at = |left, top| ScreenRect {
            left,
            top,
            width: 100.,
            height: 100.,
        };
        assert!(!view().is_far(at(0., 0.)));
        assert!(!view().is_far(at(-900., 0.)));
        assert!(view().is_far(at(-901., 0.)));
        assert!(!view().is_far(at(1600., 1200.)));
        assert!(view().is_far(at(1601., 0.)));
        assert!(view().is_far(at(0., -701.)));
        assert!(view().is_far(at(0., 1201.)));
    }

    #[test]
    fn jump_eases_out_and_lands_exactly_on_its_target() {
        let target = Camera { x: 40., y: -20. };
        let jump = CanvasJump {
            id: 1,
            from: (Camera::default(), 0.5),
            to: (target, 1.),
            started: Instant::now(),
        };
        assert_eq!(jump.at(Duration::ZERO), (Camera::default(), 0.5, false));
        let (halfway, zoom, finished) = jump.at(Duration::from_millis(110));
        assert!(halfway.x > 20. && halfway.x < 40. && zoom > 0.75);
        assert!(!finished);
        assert_eq!(jump.at(Duration::from_secs(5)), (target, 1., true));
    }
}
