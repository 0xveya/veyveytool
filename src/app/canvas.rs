//! Canvas mode for custom workspaces: panes become a niri-style strip of
//! columns that scrolls sideways and zooms. Holding the middle mouse button
//! and dragging, two-finger horizontal swipes or Shift+scroll pan; pinch or
//! Ctrl+scroll zoom around the pointer. Zooming far out turns the strip into
//! an overview of pane cards.
use super::panes::Scope;
use super::*;
use gpui::component::ElementExt as _;
use std::{cell::Cell, rc::Rc};
use veyveytool_core::custom::Slot;

const GAP: f32 = 12.;
/// Below this zoom, columns render as overview cards instead of live panes.
const OVERVIEW: f32 = 0.6;

type Canvas = veyveytool_core::custom::Canvas;

pub(super) struct ColumnResize {
    id: u64,
    slot: Slot,
    start: f32,
    width: f32,
    zoom: f32,
}

/// A middle-button drag panning a canvas: where it started and the offset then.
pub(super) struct CanvasPan {
    id: u64,
    start: f32,
    offset: f32,
}

impl Desktop {
    fn canvas_viewport(&mut self, id: u64) -> Rc<Cell<Bounds<Pixels>>> {
        self.bounds
            .entry(format!("canvas-{id}"))
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone()
    }

    /// Left edge and width (zoomed pixels) of every column.
    fn columns(canvas: &Canvas, slots: &[Slot]) -> Vec<(f32, f32)> {
        let mut x = GAP * canvas.zoom;
        slots
            .iter()
            .map(|slot| {
                let width = canvas.width(*slot) * canvas.zoom;
                let column = (x, width);
                x += width + GAP * canvas.zoom;
                column
            })
            .collect()
    }

    fn clamp_offset(&mut self, id: u64) {
        let Some(workspace) = self.custom.get(id) else {
            return;
        };
        let slots = workspace
            .layout
            .as_ref()
            .map(|l| l.values())
            .unwrap_or_default();
        let columns = Self::columns(&workspace.canvas, &slots);
        let total = columns
            .last()
            .map_or(0., |(x, w)| x + w + GAP * workspace.canvas.zoom);
        let view = f32::from(self.canvas_viewport(id).get().size.width);
        let offset = self.canvas_offsets.entry(id).or_insert(0.);
        *offset = offset.clamp(0., (total - view).max(0.));
    }

    /// Zoom by `factor`, keeping the content under `anchor_x` (window px) still.
    pub(super) fn canvas_zoom(&mut self, id: u64, factor: f32, anchor_x: Option<Pixels>) {
        let viewport = self.canvas_viewport(id).get();
        let Some(workspace) = self.custom.get_mut(id) else {
            return;
        };
        if !workspace.canvas.zoom.is_finite() || workspace.canvas.zoom <= 0. {
            workspace.canvas.zoom = 1.;
        }
        let before = workspace.canvas.zoom;
        workspace.canvas.set_zoom(before * factor);
        let after = workspace.canvas.zoom;
        let anchor = anchor_x.map_or(f32::from(viewport.size.width) / 2., |x| {
            f32::from(x - viewport.origin.x)
        });
        let offset = self.canvas_offsets.entry(id).or_insert(0.);
        *offset = (*offset + anchor) * (after / before) - anchor;
        self.clamp_offset(id);
    }

    /// Scroll so column `index` is in view, at zoom 1 when coming from the overview.
    pub(super) fn canvas_focus(&mut self, id: u64, index: usize) {
        let viewport = self.canvas_viewport(id).get();
        let Some(workspace) = self.custom.get_mut(id) else {
            return;
        };
        if workspace.canvas.zoom < OVERVIEW {
            workspace.canvas.set_zoom(1.);
        }
        let slots = workspace
            .layout
            .as_ref()
            .map(|l| l.values())
            .unwrap_or_default();
        let columns = Self::columns(&workspace.canvas, &slots);
        if let Some((x, width)) = columns.get(index) {
            let view = f32::from(viewport.size.width);
            self.canvas_offsets
                .insert(id, (x + width / 2. - view / 2.).max(0.));
        }
        self.clamp_offset(id);
    }

    pub(super) fn canvas_pointer(&mut self, position: Point<Pixels>) -> bool {
        if let Some(pan) = &self.canvas_pan {
            let (id, offset) = (pan.id, pan.offset - (f32::from(position.x) - pan.start));
            self.canvas_offsets.insert(id, offset);
            self.clamp_offset(id);
            return true;
        }
        let Some(resize) = &self.column_resize else {
            return false;
        };
        let width = resize.width + (f32::from(position.x) - resize.start) / resize.zoom;
        let (id, slot) = (resize.id, resize.slot);
        if let Some(workspace) = self.custom.get_mut(id) {
            workspace.canvas.set_width(slot, width);
        }
        true
    }

    /// The middle button came up: stop panning.
    pub(super) fn canvas_pan_end(&mut self, cx: &mut Context<Self>) {
        if self.canvas_pan.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn canvas_release(&mut self, cx: &mut Context<Self>) {
        if self.column_resize.take().is_some() {
            self.schedule_custom_save(cx);
        }
    }

    pub(super) fn custom_canvas_view(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(workspace) = self.custom.get(id) else {
            return div().into_any_element();
        };
        let mut canvas = workspace.canvas.clone();
        if !canvas.zoom.is_finite() || canvas.zoom <= 0. {
            canvas.zoom = 1.;
        }
        canvas.set_zoom(canvas.zoom);
        let slots = workspace
            .layout
            .as_ref()
            .map(|l| l.values())
            .unwrap_or_default();
        if slots.is_empty() {
            return self.custom_empty(id, cx);
        }
        let columns = Self::columns(&canvas, &slots);
        let offset = *self.canvas_offsets.entry(id).or_insert(0.);
        let viewport = self.canvas_viewport(id);
        // Before the first layout the width is unknown; draw everything once.
        let measured = f32::from(viewport.get().size.width);
        let view_width = if measured > 1. { measured } else { 10_000. };
        let overview = canvas.zoom < OVERVIEW;
        let accent = self.appearance.accent();
        let mut strip = div().relative().size_full();
        for (index, (slot, (x, width))) in slots.iter().zip(&columns).enumerate() {
            let left = x - offset;
            // Skip columns far outside the viewport; panes are not free.
            if left + width < -view_width || left > view_width * 2. {
                continue;
            }
            let body = if overview {
                let title = slot.label();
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
                    .child(icon(glyph).size(px(28.)).text_color(rgb(accent)))
                    .child(
                        label(title)
                            .text_size(px(13.))
                            .text_center()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.canvas_focus(id, index);
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                self.leaf_view(Scope::Custom(id), *slot, window, cx)
            };
            let slot = *slot;
            let zoom = canvas.zoom;
            let resize = div()
                .id(SharedString::from(format!("canvas-resize-{id}-{index}")))
                .absolute()
                .top_0()
                .right(px(-GAP * zoom / 2. - 4.))
                .w(px(8.))
                .h_full()
                .cursor_col_resize()
                .group("canvas-resize")
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(2.))
                        .h(px(32.))
                        .rounded_full()
                        .bg(rgb(BORDER))
                        .group_hover("canvas-resize", |s| s.bg(rgb(accent))),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        let width = this
                            .custom
                            .get(id)
                            .map_or(Canvas::DEFAULT_WIDTH, |w| w.canvas.width(slot));
                        this.column_resize = Some(ColumnResize {
                            id,
                            slot,
                            start: f32::from(event.position.x),
                            width,
                            zoom,
                        });
                        cx.stop_propagation();
                    }),
                );
            strip = strip.child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(if overview { 40. } else { 0. }))
                    .w(px(*width))
                    .when(overview, |s| s.h(px(220. * canvas.zoom / OVERVIEW)))
                    .when(!overview, |s| s.h_full())
                    .child(body)
                    .when(!overview, |s| s.child(resize)),
            );
        }
        // A thin scrollbar shows where the viewport sits on the strip.
        let total = columns
            .last()
            .map_or(0., |(x, w)| x + w + GAP * canvas.zoom);
        let indicator = (total > view_width).then(|| {
            let thumb = (view_width / total * view_width).max(40.);
            let at = offset / (total - view_width).max(1.) * (view_width - thumb);
            div()
                .absolute()
                .bottom(px(2.))
                .left(px(at))
                .w(px(thumb))
                .h(px(3.))
                .rounded_full()
                .bg(rgba((accent << 8) | 0x90))
        });
        let capture = viewport.clone();
        div()
            .id(SharedString::from(format!("canvas-{id}")))
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(strip)
            .children(indicator)
            .on_prepaint(move |bounds, _, _| capture.set(bounds))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let offset = *this.canvas_offsets.entry(id).or_insert(0.);
                    this.canvas_pan = Some(CanvasPan {
                        id,
                        start: f32::from(event.position.x),
                        offset,
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(20.));
                if event.modifiers.control || event.modifiers.platform {
                    this.canvas_zoom(
                        id,
                        (f32::from(delta.y) * 0.004).exp(),
                        Some(event.position.x),
                    );
                    this.schedule_custom_save(cx);
                } else {
                    let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
                    // Horizontal swipes always pan; vertical wheels pan in the
                    // overview or with Shift, and otherwise scroll the pane.
                    let pan = if dx.abs() > dy.abs() {
                        dx
                    } else if event.modifiers.shift || overview {
                        dy
                    } else {
                        return;
                    };
                    *this.canvas_offsets.entry(id).or_insert(0.) -= pan;
                    this.clamp_offset(id);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
                this.canvas_zoom(id, 1. + event.delta, Some(event.position.x));
                if matches!(event.phase, TouchPhase::Ended) {
                    this.schedule_custom_save(cx);
                }
                cx.notify();
            }))
            .into_any_element()
    }
}
