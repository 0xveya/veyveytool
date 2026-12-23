//! Canvas mode for custom workspaces: panes sit anywhere on an endless
//! canvas, like shapes in Excalidraw, and the view pans and zooms over them
//! (motion after DriftWM: time-based easing for jumps, direct 1:1 drags).
//!
//! - Pan: hold the middle mouse button and drag anywhere on the canvas (never
//!   moves 3D viewports), scroll over empty space, or Shift+scroll over empty
//!   space. Shift+middle over a map pane still pans inside the map.
//! - Zoom: Alt+scroll anywhere (Ctrl+scroll or a pinch work too), around the
//!   pointer. Far out, panes turn into an overview of cards.
//! - Panes: drag a header to move it (or the whole selection); drag an edge
//!   or corner to resize. Drag on empty space to select several; Shift adds.
//! - Keys: Alt+arrows jump to the neighbouring pane, Alt+Shift+arrows move
//!   the selection, Alt+= / Alt+- / Alt+0 zoom, Alt+F fits everything,
//!   Ctrl+A selects all, Delete removes the selection, Esc clears it.
use super::panes::Scope;
use super::*;
use gpui::component::ElementExt as _;
use std::{cell::Cell, rc::Rc, time::Instant};
use veyveytool_core::custom::Slot;

/// Below this zoom, panes render as overview cards instead of live panes.
const OVERVIEW: f32 = 0.6;
/// Length of an animated camera jump.
const JUMP: std::time::Duration = std::time::Duration::from_millis(220);
/// How far Alt+Shift+arrow moves the selection, in canvas units.
const NUDGE: f32 = 40.;
/// A press must move this far (window px) before it drags.
const SLOP: f32 = 3.;

type Canvas = veyveytool_core::custom::Canvas;
type Frame = veyveytool_core::custom::Frame;

/// Top-left corner of the view, in canvas units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Camera {
    x: f32,
    y: f32,
}

/// A pointer gesture in progress on a canvas.
pub(super) enum CanvasDrag {
    /// Moving panes: their frames when the drag started.
    Move {
        id: u64,
        start: Point<Pixels>,
        frames: Vec<Frame>,
        moved: bool,
    },
    /// Resizing a pane from its right edge, bottom edge or corner.
    Resize {
        id: u64,
        start: Point<Pixels>,
        frame: Frame,
        right: bool,
        bottom: bool,
    },
    /// A selection rectangle, in canvas units.
    Select {
        id: u64,
        from: (f32, f32),
        to: (f32, f32),
        base: Vec<Slot>,
    },
}

/// A middle-button drag panning a canvas.
pub(super) struct CanvasPan {
    id: u64,
    start: Point<Pixels>,
    camera: Camera,
}

/// An animated camera jump.
pub(super) struct CanvasJump {
    id: u64,
    from: (Camera, f32),
    to: (Camera, f32),
    started: Instant,
}

/// Selected panes of one canvas.
#[derive(Default)]
pub(super) struct CanvasSelection {
    id: u64,
    slots: Vec<Slot>,
}

impl Desktop {
    /// Canvas views as stored in the session (`id -> [x, y]`).
    pub(super) fn camera_snapshot(&self) -> HashMap<u64, [f32; 2]> {
        self.workspaces
            .cameras
            .iter()
            .filter(|(id, _)| self.workspaces.store.get(**id).is_some())
            .map(|(id, c)| (*id, [c.x, c.y]))
            .collect()
    }

    pub(super) fn restore_cameras(&mut self, cameras: HashMap<u64, [f32; 2]>) {
        for (id, [x, y]) in cameras {
            if x.is_finite() && y.is_finite() {
                self.workspaces.cameras.insert(id, Camera { x, y });
            }
        }
    }

    fn canvas_viewport(&mut self, id: u64) -> Rc<Cell<Bounds<Pixels>>> {
        self.ui
            .bounds
            .entry(format!("canvas-{id}"))
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone()
    }

    fn camera(&mut self, id: u64) -> Camera {
        *self.workspaces.cameras.entry(id).or_default()
    }

    fn zoom_of(&self, id: u64) -> f32 {
        self.workspaces
            .store
            .get(id)
            .map(|w| w.canvas.zoom)
            .filter(|z| z.is_finite() && *z > 0.)
            .unwrap_or(1.)
    }

    pub(super) fn slots_of(&self, id: u64) -> Vec<Slot> {
        self.workspaces
            .store
            .get(id)
            .and_then(|w| w.layout.as_ref())
            .map(|l| l.values())
            .unwrap_or_default()
    }

    fn frames_of(&self, id: u64) -> Vec<Frame> {
        let slots = self.slots_of(id);
        self.workspaces
            .store
            .get(id)
            .map(|w| w.canvas.frames_for(&slots))
            .unwrap_or_default()
    }

    /// Store where every pane is now, so placing or moving one never shifts
    /// panes that had no frame yet (they are laid out after stored ones).
    fn pin_frames(&mut self, id: u64) {
        let frames = self.frames_of(id);
        if let Some(workspace) = self.workspaces.store.get_mut(id) {
            workspace.canvas.frames = frames;
        }
    }

    pub(super) fn selected(&self, id: u64) -> &[Slot] {
        match &self.workspaces.selection {
            Some(selection) if selection.id == id => &selection.slots,
            _ => &[],
        }
    }

    fn select_panes(&mut self, id: u64, slots: Vec<Slot>) {
        if self.workspaces.open == Some(id) {
            self.saves.has_keys = slots == [Slot::Saves];
            if !self.saves.has_keys {
                self.saves.clear_count();
            }
        }
        self.workspaces.selection = Some(CanvasSelection { id, slots });
    }

    /// Window position -> canvas units.
    fn canvas_point(&mut self, id: u64, position: Point<Pixels>) -> (f32, f32) {
        let view = self.canvas_viewport(id).get();
        let (camera, zoom) = (self.camera(id), self.zoom_of(id));
        (
            camera.x + f32::from(position.x - view.origin.x) / zoom,
            camera.y + f32::from(position.y - view.origin.y) / zoom,
        )
    }

    /// The canvas that is on screen and listening for its keys, if any.
    fn active_canvas(&self) -> Option<u64> {
        self.workspaces.open.filter(|id| {
            self.workspaces
                .store
                .get(*id)
                .is_some_and(|w| w.canvas.enabled)
        })
    }

    /// Zoom by `factor`, keeping the canvas point under `anchor` (window px;
    /// the view's centre when `None`) still.
    pub(super) fn canvas_zoom(&mut self, id: u64, factor: f32, anchor: Option<Point<Pixels>>) {
        let view = self.canvas_viewport(id).get();
        let anchor = anchor.unwrap_or_else(|| view.center());
        let before = self.zoom_of(id);
        let point = self.canvas_point(id, anchor);
        let Some(workspace) = self.workspaces.store.get_mut(id) else {
            return;
        };
        workspace.canvas.set_zoom(before * factor);
        let after = workspace.canvas.zoom;
        self.workspaces.jump = None;
        self.workspaces.cameras.insert(
            id,
            Camera {
                x: point.0 - f32::from(anchor.x - view.origin.x) / after,
                y: point.1 - f32::from(anchor.y - view.origin.y) / after,
            },
        );
    }

    /// Animate the camera to show `target` (canvas units) at `zoom`.
    fn jump_to(&mut self, id: u64, center: (f32, f32), zoom: f32) {
        let view = self.canvas_viewport(id).get();
        let zoom = zoom.clamp(Canvas::MIN_ZOOM, Canvas::MAX_ZOOM);
        let to = Camera {
            x: center.0 - f32::from(view.size.width) / 2. / zoom,
            y: center.1 - f32::from(view.size.height) / 2. / zoom,
        };
        self.workspaces.jump = Some(CanvasJump {
            id,
            from: (self.camera(id), self.zoom_of(id)),
            to: (to, zoom),
            started: Instant::now(),
        });
    }

    /// Animate to show `frame`: centred when it fits, else from its top-left
    /// corner (so its header is always in view).
    fn jump_to_frame(&mut self, id: u64, frame: Frame, zoom: f32) {
        let view = self.canvas_viewport(id).get().size;
        let zoom = zoom.clamp(Canvas::MIN_ZOOM, Canvas::MAX_ZOOM);
        let (view_w, view_h) = (f32::from(view.width) / zoom, f32::from(view.height) / zoom);
        let margin = 16. / zoom;
        let x = if frame.w + 2. * margin > view_w {
            frame.x - margin + view_w / 2.
        } else {
            frame.center().0
        };
        let y = if frame.h + 2. * margin > view_h {
            frame.y - margin + view_h / 2.
        } else {
            frame.center().1
        };
        self.jump_to(id, (x, y), zoom);
    }

    /// Scroll so pane `index` is centred, at zoom 1 when coming from the overview.
    pub(super) fn canvas_focus(&mut self, id: u64, index: usize) {
        let frames = self.frames_of(id);
        if let Some(frame) = frames.get(index) {
            let zoom = self.zoom_of(id);
            let zoom = if zoom < OVERVIEW { 1. } else { zoom };
            let frame = *frame;
            self.select_panes(id, vec![frame.slot]);
            self.jump_to_frame(id, frame, zoom);
        }
    }

    /// Fit every pane into the view.
    fn canvas_fit(&mut self, id: u64) {
        let frames = self.frames_of(id);
        if frames.is_empty() {
            return;
        }
        let left = frames.iter().map(|f| f.x).fold(f32::MAX, f32::min);
        let top = frames.iter().map(|f| f.y).fold(f32::MAX, f32::min);
        let right = frames.iter().map(|f| f.right()).fold(f32::MIN, f32::max);
        let bottom = frames.iter().map(|f| f.bottom()).fold(f32::MIN, f32::max);
        let view = self.canvas_viewport(id).get().size;
        let margin = 48.;
        let zoom = ((f32::from(view.width) - margin) / (right - left))
            .min((f32::from(view.height) - margin) / (bottom - top))
            .min(1.);
        self.jump_to(id, ((left + right) / 2., (top + bottom) / 2.), zoom);
    }

    /// Where a newly added pane goes: centred in the current view.
    pub(super) fn place_new_pane(&mut self, id: u64, slot: Slot) {
        let view = self.canvas_viewport(id).get();
        if view.size.width <= px(1.) {
            return;
        }
        let center = self.canvas_point(id, view.center());
        // The new slot is already in the layout: pin the others first.
        let others: Vec<Frame> = self
            .frames_of(id)
            .into_iter()
            .filter(|f| f.slot != slot)
            .collect();
        if let Some(workspace) = self.workspaces.store.get_mut(id) {
            workspace.canvas.frames.retain(|f| f.slot != slot);
            for frame in others {
                workspace.canvas.set_frame(frame);
            }
            workspace.canvas.set_frame(Frame {
                slot,
                x: center.0 - Canvas::DEFAULT_WIDTH / 2.,
                y: center.1 - Canvas::DEFAULT_HEIGHT / 2.,
                w: Canvas::DEFAULT_WIDTH,
                h: Canvas::DEFAULT_HEIGHT,
            });
        }
    }

    /// A pane header was pressed: select it (Shift adds) and start moving
    /// the selection.
    pub(super) fn canvas_begin_move(
        &mut self,
        id: u64,
        slot: Slot,
        position: Point<Pixels>,
        shift: bool,
    ) {
        self.pin_frames(id);
        let mut selected = self.selected(id).to_vec();
        if !selected.contains(&slot) {
            if !shift {
                selected.clear();
            }
            selected.push(slot);
        }
        let frames = self
            .frames_of(id)
            .into_iter()
            .filter(|f| selected.contains(&f.slot))
            .collect();
        self.select_panes(id, selected);
        self.workspaces.drag = Some(CanvasDrag::Move {
            id,
            start: position,
            frames,
            moved: false,
        });
    }

    /// Pointer moved anywhere in the window. Returns whether to re-render.
    pub(super) fn canvas_pointer(&mut self, position: Point<Pixels>) -> bool {
        if let Some(pan) = &self.workspaces.pan {
            let (id, start, camera) = (pan.id, pan.start, pan.camera);
            let zoom = self.zoom_of(id);
            self.workspaces.cameras.insert(
                id,
                Camera {
                    x: camera.x - f32::from(position.x - start.x) / zoom,
                    y: camera.y - f32::from(position.y - start.y) / zoom,
                },
            );
            return true;
        }
        let Some(drag) = &mut self.workspaces.drag else {
            return false;
        };
        match drag {
            CanvasDrag::Move {
                id,
                start,
                frames,
                moved,
            } => {
                let (dx, dy) = (
                    f32::from(position.x - start.x),
                    f32::from(position.y - start.y),
                );
                if !*moved && dx.abs().max(dy.abs()) < SLOP {
                    return false;
                }
                *moved = true;
                let (id, frames) = (*id, frames.clone());
                let zoom = self.zoom_of(id);
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    for frame in frames {
                        workspace.canvas.set_frame(Frame {
                            x: frame.x + dx / zoom,
                            y: frame.y + dy / zoom,
                            ..frame
                        });
                    }
                }
            }
            CanvasDrag::Resize {
                id,
                start,
                frame,
                right,
                bottom,
            } => {
                let (id, start, frame, right, bottom) = (*id, *start, *frame, *right, *bottom);
                let zoom = self.zoom_of(id);
                let dx = f32::from(position.x - start.x) / zoom;
                let dy = f32::from(position.y - start.y) / zoom;
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    workspace.canvas.set_frame(Frame {
                        w: if right { frame.w + dx } else { frame.w },
                        h: if bottom { frame.h + dy } else { frame.h },
                        ..frame
                    });
                }
            }
            CanvasDrag::Select { id, .. } => {
                let id = *id;
                let point = self.canvas_point(id, position);
                if let Some(CanvasDrag::Select { from, to, base, .. }) = &mut self.workspaces.drag {
                    *to = point;
                    let (from, to, base) = (*from, *to, base.clone());
                    let mut slots = base;
                    for frame in self.frames_of(id) {
                        if frame.intersects(from, to) && !slots.contains(&frame.slot) {
                            slots.push(frame.slot);
                        }
                    }
                    self.select_panes(id, slots);
                }
            }
        }
        true
    }

    /// The left button came up: finish moving, resizing or selecting.
    pub(super) fn canvas_release(&mut self, cx: &mut Context<Self>) {
        match self.workspaces.drag.take() {
            Some(CanvasDrag::Move { moved: true, .. }) | Some(CanvasDrag::Resize { .. }) => {
                self.schedule_custom_save(cx);
                cx.notify();
            }
            Some(_) => cx.notify(),
            None => {}
        }
    }

    /// The middle button came up: stop panning.
    pub(super) fn canvas_pan_end(&mut self, cx: &mut Context<Self>) {
        if self.workspaces.pan.take().is_some() {
            self.schedule_window_save(cx);
            cx.notify();
        }
    }

    fn begin_pan(&mut self, id: u64, position: Point<Pixels>) {
        self.workspaces.jump = None;
        #[cfg(feature = "viewer3d")]
        {
            self.maps.map3d.cancel_drag();
        }
        #[cfg(all(feature = "inspector", feature = "viewer3d"))]
        {
            self.inspector.cancel_3d_drag();
        }
        let camera = self.camera(id);
        self.workspaces.pan = Some(CanvasPan {
            id,
            start: position,
            camera,
        });
    }

    /// Wheel over the canvas. `capture` is the pass before panes see it,
    /// where only Alt+wheel (zoom) is taken.
    fn canvas_wheel(
        &mut self,
        id: u64,
        event: &ScrollEvent,
        capture: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let delta = event.delta.pixel_delta(px(20.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if event.modifiers.alt
            || (!capture && (event.modifiers.control || event.modifiers.platform))
        {
            let step = if dy.abs() >= dx.abs() { dy } else { dx };
            self.canvas_zoom(id, (step * 0.004).exp(), Some(event.position));
            self.schedule_custom_save(cx);
            self.schedule_window_save(cx);
            return true;
        }
        if capture {
            return false;
        }
        // Over a pane the wheel belongs to it; over empty space it pans.
        let (x, y) = self.canvas_point(id, event.position);
        let over_pane =
            self.zoom_of(id) >= OVERVIEW && self.frames_of(id).iter().any(|f| f.contains(x, y));
        let (dx, dy) = if event.modifiers.shift && dx == 0. {
            (dy, 0.)
        } else {
            (dx, dy)
        };
        if over_pane && !event.modifiers.shift && dx.abs() <= dy.abs() {
            return false;
        }
        self.workspaces.jump = None;
        let zoom = self.zoom_of(id);
        let camera = self.camera(id);
        self.workspaces.cameras.insert(
            id,
            Camera {
                x: camera.x - dx / zoom,
                y: camera.y - dy / zoom,
            },
        );
        self.schedule_window_save(cx);
        true
    }

    /// Canvas keyboard shortcuts; returns true when the key was used.
    pub(super) fn canvas_key(
        &mut self,
        key: &str,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self.active_canvas() else {
            return false;
        };
        let typing = self.typing(window, cx);
        let alt = Modifiers::ALT;
        let direction = match key {
            "left" => Some((-1., 0.)),
            "right" => Some((1., 0.)),
            "up" => Some((0., -1.)),
            "down" => Some((0., 1.)),
            _ => None,
        };
        let handled = match (modifiers, key) {
            // Alt+arrows move by word in text fields; leave those alone.
            (m, _) if m == alt && direction.is_some() && !typing => {
                let (dx, dy) = direction.unwrap_or_default();
                self.canvas_neighbour(id, dx, dy);
                true
            }
            (m, _) if m == alt | Modifiers::SHIFT && direction.is_some() && !typing => {
                let (dx, dy) = direction.unwrap_or_default();
                self.pin_frames(id);
                let selected = self.selected(id).to_vec();
                let frames = self.frames_of(id);
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    for frame in frames.into_iter().filter(|f| selected.contains(&f.slot)) {
                        workspace.canvas.set_frame(Frame {
                            x: frame.x + dx * NUDGE,
                            y: frame.y + dy * NUDGE,
                            ..frame
                        });
                    }
                }
                self.schedule_custom_save(cx);
                true
            }
            (m, "=" | "+") if m == alt || m == alt | Modifiers::SHIFT => {
                self.canvas_zoom(id, 1.2, None);
                self.schedule_custom_save(cx);
                true
            }
            (m, "-") if m == alt => {
                self.canvas_zoom(id, 1. / 1.2, None);
                self.schedule_custom_save(cx);
                true
            }
            (m, "0") if m == alt => {
                let zoom = self.zoom_of(id);
                self.canvas_zoom(id, 1. / zoom, None);
                self.schedule_custom_save(cx);
                true
            }
            (m, "f") if m == alt => {
                self.canvas_fit(id);
                true
            }
            (m, "a") if m == Modifiers::CTRL && !typing => {
                let slots = self.slots_of(id);
                self.select_panes(id, slots);
                true
            }
            (m, "delete" | "backspace") if m.is_empty() && !typing => {
                let selected = self.selected(id).to_vec();
                if selected.is_empty() {
                    return false;
                }
                for slot in &selected {
                    self.workspaces.store.remove_slot(id, *slot);
                }
                self.workspaces.selection = None;
                self.save_now(saver::SaveTarget::Workspaces, cx);
                self.set_status(
                    match selected.len() {
                        1 => format!("Removed {}", selected[0].label()),
                        n => format!("Removed {n} panes"),
                    },
                    false,
                );
                true
            }
            (m, "escape") if m.is_empty() && !typing && !self.selected(id).is_empty() => {
                self.workspaces.selection = None;
                true
            }
            _ => false,
        };
        if handled {
            self.schedule_window_save(cx);
            cx.notify();
        }
        handled
    }

    /// Select and centre the nearest pane in direction `(dx, dy)` from the
    /// selected one (or the view's centre).
    fn canvas_neighbour(&mut self, id: u64, dx: f32, dy: f32) {
        let frames = self.frames_of(id);
        let selected = self.selected(id).first().copied();
        let view = self.canvas_viewport(id).get();
        let from = selected
            .and_then(|slot| frames.iter().find(|f| f.slot == slot))
            .map(Frame::center)
            .unwrap_or_else(|| self.canvas_point(id, view.center()));
        let best = frames
            .iter()
            .filter(|f| Some(f.slot) != selected)
            .filter_map(|f| {
                let (cx, cy) = f.center();
                let (vx, vy) = (cx - from.0, cy - from.1);
                let along = vx * dx + vy * dy;
                if along <= 1. {
                    return None;
                }
                let across = (vx * dy - vy * dx).abs();
                // Prefer panes straight ahead over closer ones off to the side.
                Some((along + across * 2., f))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, f)| *f);
        if let Some(frame) = best {
            self.select_panes(id, vec![frame.slot]);
            let zoom = self.zoom_of(id).max(OVERVIEW);
            self.jump_to_frame(id, frame, zoom);
        }
    }

    pub(super) fn custom_canvas_view(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Advance an animated jump.
        if let Some(jump) = self.workspaces.jump.as_ref().filter(|j| j.id == id) {
            let t = (jump.started.elapsed().as_secs_f32() / JUMP.as_secs_f32()).min(1.);
            let ease = 1. - (1. - t).powi(3);
            let lerp = |a: f32, b: f32| a + (b - a) * ease;
            let (from, to) = (jump.from, jump.to);
            let camera = Camera {
                x: lerp(from.0.x, to.0.x),
                y: lerp(from.0.y, to.0.y),
            };
            let zoom = lerp(from.1, to.1);
            self.workspaces.cameras.insert(id, camera);
            if let Some(workspace) = self.workspaces.store.get_mut(id) {
                workspace.canvas.set_zoom(zoom);
            }
            if t >= 1. {
                self.workspaces.jump = None;
                self.schedule_custom_save(cx);
                self.schedule_window_save(cx);
            } else {
                window.request_animation_frame();
            }
        }
        let Some(workspace) = self.workspaces.store.get(id) else {
            return div().into_any_element();
        };
        let mut model = workspace.canvas.clone();
        if !model.zoom.is_finite() || model.zoom <= 0. {
            model.zoom = 1.;
        }
        model.set_zoom(model.zoom);
        let zoom = model.zoom;
        let slots = self.slots_of(id);
        if slots.is_empty() {
            return self.custom_empty(id, cx);
        }
        let frames = model.frames_for(&slots);
        let camera = self.camera(id);
        let viewport = self.canvas_viewport(id);
        let measured = viewport.get().size;
        // Before the first layout the size is unknown; draw everything once.
        let (view_w, view_h) = if measured.width > px(1.) {
            (f32::from(measured.width), f32::from(measured.height))
        } else {
            (10_000., 10_000.)
        };
        let overview = zoom < OVERVIEW;
        let accent = self.ui.appearance.accent();
        let selected = self.selected(id).to_vec();
        let mut strip = div().relative().size_full();
        for (index, frame) in frames.iter().enumerate() {
            let left = (frame.x - camera.x) * zoom;
            let top = (frame.y - camera.y) * zoom;
            let (width, height) = (frame.w * zoom, frame.h * zoom);
            // Skip panes far outside the view; panes are not free to render.
            if left + width < -view_w
                || left > view_w * 2.
                || top + height < -view_h
                || top > view_h * 2.
            {
                continue;
            }
            let slot = frame.slot;
            let is_selected = selected.contains(&slot);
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
                    .child(
                        icon(glyph)
                            .size(px((28. * zoom / OVERVIEW).max(14.)))
                            .text_color(rgb(accent)),
                    )
                    .when(zoom > 0.25, |s| {
                        s.child(
                            label(title)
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
            } else {
                self.leaf_view(Scope::Custom(id), slot, window, cx)
            };
            let handle = |name: &str, right: bool, bottom: bool| {
                let base = div()
                    .id(SharedString::from(format!("canvas-{name}-{id}-{index}")))
                    .absolute();
                let base = match (right, bottom) {
                    (true, false) => base
                        .top_0()
                        .right(px(-5.))
                        .w(px(10.))
                        .h_full()
                        .cursor_col_resize(),
                    (false, true) => base
                        .left_0()
                        .bottom(px(-5.))
                        .h(px(10.))
                        .w_full()
                        .cursor_row_resize(),
                    _ => base
                        .right(px(-7.))
                        .bottom(px(-7.))
                        .size(px(14.))
                        .cursor_nwse_resize(),
                };
                base.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.pin_frames(id);
                        if let Some(frame) = this.frames_of(id).into_iter().find(|f| f.slot == slot)
                        {
                            this.workspaces.drag = Some(CanvasDrag::Resize {
                                id,
                                start: event.position,
                                frame,
                                right,
                                bottom,
                            });
                        }
                        cx.stop_propagation();
                    }),
                )
            };
            strip = strip.child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .child(body)
                    .when(is_selected, |s| {
                        s.child(
                            div()
                                .absolute()
                                .top(px(-3.))
                                .left(px(-3.))
                                .right(px(-3.))
                                .bottom(px(-3.))
                                .rounded_lg()
                                .border_2()
                                .border_color(rgb(accent)),
                        )
                    })
                    .when(!overview, |s| {
                        s.child(handle("right", true, false))
                            .child(handle("bottom", false, true))
                            .child(handle("corner", true, true))
                    }),
            );
        }
        // The selection rectangle being dragged.
        let band = match &self.workspaces.drag {
            Some(CanvasDrag::Select {
                id: drag, from, to, ..
            }) if *drag == id => {
                let (x0, y0) = (
                    (from.0.min(to.0) - camera.x) * zoom,
                    (from.1.min(to.1) - camera.y) * zoom,
                );
                let (w, h) = ((from.0 - to.0).abs() * zoom, (from.1 - to.1).abs() * zoom);
                Some(
                    div()
                        .absolute()
                        .left(px(x0))
                        .top(px(y0))
                        .w(px(w))
                        .h(px(h))
                        .border_1()
                        .border_color(rgb(accent))
                        .bg(rgba((accent << 8) | 0x22)),
                )
            }
            _ => None,
        };
        let capture = viewport.clone();
        let desktop = cx.entity().downgrade();
        // Alt+wheel and Middle-drag (without Shift, or with Alt) reach the canvas
        // before any pane does so panning a workspace never moves a 3D viewport.
        // Shift+middle without Alt passes through to map panes for sticky pan.
        let hooks = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                let wheel = desktop.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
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
                    if phase != DispatchPhase::Capture
                        || event.button != MouseButton::Middle
                        || (event.modifiers.shift && !event.modifiers.alt)
                        || !bounds.contains(&event.position)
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
        .size_full();
        div()
            .id(SharedString::from(format!("canvas-{id}")))
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(hooks)
            .child(strip)
            .children(band)
            .on_prepaint(move |bounds, _, _| capture.set(bounds))
            .on_mouse_down(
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
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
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
            .into_any_element()
    }
}
