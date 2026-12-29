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
//!   or corner to resize. With Alt held, drag anywhere in a pane to move it,
//!   and with the right button to resize it. Drag on empty space to select
//!   several; Shift adds.
//! - Keys: Alt+arrows jump to the neighbouring pane, Alt+Shift+arrows move
//!   the selection, Alt+= / Alt+- / Alt+0 zoom, Alt+F fits everything,
//!   Ctrl+A selects all, Delete removes the selection, Esc clears it.
mod view;

use super::*;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use veyveytool_core::custom::Slot;

/// Below this zoom, panes render as overview cards instead of live panes.
const OVERVIEW: f32 = 0.25;
/// Length of an animated camera jump.
const JUMP: Duration = Duration::from_millis(220);
/// How far Alt+Shift+arrow moves the selection, in canvas units.
const NUDGE: f32 = 40.;
/// A new pane is no taller than this, however much is in it.
const TALLEST: f32 = 1100.;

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
    /// Resizing a pane by an edge or a corner: -1 is its left or top one, 1
    /// its right or bottom one, and 0 neither.
    Resize {
        id: u64,
        start: Point<Pixels>,
        frame: Frame,
        edges: (i8, i8),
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

impl CanvasJump {
    /// Camera and zoom at `elapsed`, eased out, and whether the jump is over.
    fn at(&self, elapsed: Duration) -> (Camera, f32, bool) {
        let t = (elapsed.as_secs_f32() / JUMP.as_secs_f32()).min(1.);
        let ease = 1. - (1. - t).powi(3);
        let lerp = |a: f32, b: f32| a + (b - a) * ease;
        let (from, to) = (self.from, self.to);
        let camera = Camera {
            x: lerp(from.0.x, to.0.x),
            y: lerp(from.0.y, to.0.y),
        };
        (camera, lerp(from.1, to.1), t >= 1.)
    }
}

/// `frame` with these edges moved, the others staying where they are.
fn resized(frame: Frame, (x, y): (i8, i8), (dx, dy): (f32, f32)) -> Frame {
    let along = |edge: i8, at: f32, length: f32, by: f32, least: f32| match edge {
        1 => (at, (length + by).max(least)),
        -1 => {
            let to = (length - by).max(least);
            (at + length - to, to)
        }
        _ => (at, length),
    };
    let (left, w) = along(x, frame.x, frame.w, dx, Canvas::MIN_WIDTH);
    let (top, h) = along(y, frame.y, frame.h, dy, Canvas::MIN_HEIGHT);
    Frame {
        x: left,
        y: top,
        w,
        h,
        ..frame
    }
}

/// The place nearest to `center` where a pane of this size covers no other:
/// there, or beside, above or below one of them.
fn free_spot(slot: Slot, (w, h): (f32, f32), center: (f32, f32), others: &[Frame]) -> Frame {
    let gap = Canvas::GAP;
    let at = |x, y| Frame { slot, x, y, w, h };
    let beside = others.iter().flat_map(|other| {
        [
            at(other.right() + gap, other.y),
            at(other.x - gap - w, other.y),
            at(other.x, other.bottom() + gap),
            at(other.x, other.y - gap - h),
        ]
    });
    let is_free = |frame: &Frame| {
        let (from, to) = ((frame.x, frame.y), (frame.right(), frame.bottom()));
        !others.iter().any(|other| other.intersects(from, to))
    };
    let middle = at(center.0 - w / 2., center.1 - h / 2.);
    if is_free(&middle) {
        return middle;
    }
    let distance = |frame: &Frame| {
        let (x, y) = frame.center();
        (x - center.0).hypot(y - center.1)
    };
    (beside.filter(is_free))
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(middle)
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
        (self.workspaces.open)
            .or_else(|| self.shown_home_workspace())
            .filter(|id| self.shows_canvas(*id))
    }

    /// Whether workspace `id` is a canvas, and not hidden by a maximized pane.
    pub(super) fn shows_canvas(&self, id: u64) -> bool {
        let maximized = self.panes.zoomed.is_some_and(|(scope, slot)| {
            scope == panes::Scope::Custom(id) && self.slots_of(id).contains(&slot)
        });
        !maximized
            && (self.workspaces.store.get(id)).is_some_and(|workspace| workspace.canvas.enabled)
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

    /// Put a newly added pane where there's room for it, as near to the middle
    /// of the view as that is, and show it.
    pub(super) fn place_new_pane(&mut self, id: u64, slot: Slot) {
        let view = self.canvas_viewport(id).get();
        if view.size.width <= px(1.) {
            return;
        }
        let center = self.canvas_point(id, view.center());
        let from = self.canvas_point(id, view.origin);
        let to = self.canvas_point(id, view.bottom_right());
        // The new slot is already in the layout: pin the others first.
        let mut others = self.frames_of(id);
        others.retain(|frame| frame.slot != slot);
        let size = (Canvas::DEFAULT_WIDTH, self.first_height(slot));
        let frame = free_spot(slot, size, center, &others);
        if let Some(workspace) = self.workspaces.store.get_mut(id) {
            for other in others {
                workspace.canvas.set_frame(other);
            }
            workspace.canvas.set_frame(frame);
        }
        self.workspaces.fresh.push((id, slot));
        self.select_panes(id, vec![slot]);
        let is_in_view = frame.x >= from.0
            && frame.y >= from.1
            && frame.right() <= to.0
            && frame.bottom() <= to.1;
        if !is_in_view {
            self.jump_to_frame(id, frame, self.zoom_of(id));
        }
    }

    /// How tall a pane is before its contents were ever drawn.
    fn first_height(&self, slot: Slot) -> f32 {
        match slot.context() {
            Some((_, Pane::Control(_))) => 360.,
            _ => Canvas::DEFAULT_HEIGHT,
        }
    }

    /// Makes panes that were just added as tall as what is in them, once that
    /// was drawn at their width.
    fn settle_fresh(&mut self, id: u64) {
        if self.workspaces.fresh.is_empty() || self.zoom_of(id) < OVERVIEW {
            return;
        }
        let zoom = self.zoom_of(id);
        let frames = self.frames_of(id);
        let mut fresh = std::mem::take(&mut self.workspaces.fresh);
        fresh.retain(|(of, slot)| {
            let Some(mut frame) = frames
                .iter()
                .find(|f| f.slot == *slot && *of == id)
                .copied()
            else {
                return *of != id;
            };
            let Some((context, pane @ Pane::Control(_))) = slot.context() else {
                return false;
            };
            let drawn = self.ui.contents.get(&(context, pane));
            let drawn = drawn.map(|measured| measured.get().0).unwrap_or_default();
            let width = f32::from(drawn.width) / zoom;
            if (width - frame.w).abs() > 60. {
                return true;
            }
            let needed = f32::from(drawn.height) / zoom + 48. * scale::factor();
            frame.h = needed.min(TALLEST);
            if let Some(workspace) = self.workspaces.store.get_mut(id) {
                workspace.canvas.set_frame(frame);
            }
            false
        });
        self.workspaces.fresh = fresh;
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

    /// Alt and a button were pressed: move the pane under the pointer with the
    /// left one, or resize it by its nearest corner with the right one.
    fn canvas_grab(&mut self, id: u64, event: &MouseDownEvent) -> bool {
        let (x, y) = self.canvas_point(id, event.position);
        let frames = self.frames_of(id);
        let Some(frame) = frames.into_iter().rfind(|frame| frame.contains(x, y)) else {
            return false;
        };
        if event.button == MouseButton::Left {
            self.canvas_begin_move(id, frame.slot, event.position, event.modifiers.shift);
            return true;
        }
        self.pin_frames(id);
        self.select_panes(id, vec![frame.slot]);
        let center = frame.center();
        self.workspaces.drag = Some(CanvasDrag::Resize {
            id,
            start: event.position,
            frame,
            edges: (
                if x < center.0 { -1 } else { 1 },
                if y < center.1 { -1 } else { 1 },
            ),
        });
        true
    }

    /// Clicking in a pane selects it, and only it.
    pub(super) fn canvas_click(&mut self, id: u64, slot: Slot, shift: bool) {
        if !shift && !self.selected(id).contains(&slot) {
            self.select_panes(id, vec![slot]);
        }
    }

    /// Put `slot` to the right of `beside`, or of everything if there's
    /// something else already.
    pub(super) fn place_beside(&mut self, id: u64, slot: Slot, beside: Slot) {
        let mut others = self.frames_of(id);
        others.retain(|frame| frame.slot != slot);
        let Some(at) = others.iter().find(|frame| frame.slot == beside).copied() else {
            return;
        };
        let mut frame = Frame {
            slot,
            x: at.right() + Canvas::GAP,
            y: at.y,
            w: Canvas::DEFAULT_WIDTH,
            h: self.first_height(slot),
        };
        let (from, to) = ((frame.x, frame.y), (frame.right(), frame.bottom()));
        if others.iter().any(|other| other.intersects(from, to)) {
            frame.x = others.iter().map(Frame::right).fold(f32::MIN, f32::max) + Canvas::GAP;
        }
        if let Some(workspace) = self.workspaces.store.get_mut(id) {
            for other in others {
                workspace.canvas.set_frame(other);
            }
            workspace.canvas.set_frame(frame);
        }
        self.workspaces.fresh.push((id, slot));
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
                if !*moved && dx.abs() + dy.abs() < DRAG_STARTS {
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
                edges,
            } => {
                let (id, start, frame, edges) = (*id, *start, *frame, *edges);
                let zoom = self.zoom_of(id);
                let dx = f32::from(position.x - start.x) / zoom;
                let dy = f32::from(position.y - start.y) / zoom;
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    workspace.canvas.set_frame(resized(frame, edges, (dx, dy)));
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

    /// The left or right button came up: finish moving, resizing or selecting.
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

    /// Puts back what is being moved, resized or selected; whether something was.
    pub(super) fn cancel_canvas_drag(&mut self) -> bool {
        let (id, frames) = match self.workspaces.drag.take() {
            Some(CanvasDrag::Move { id, frames, .. }) => (id, frames),
            Some(CanvasDrag::Resize { id, frame, .. }) => (id, vec![frame]),
            Some(CanvasDrag::Select { id, base, .. }) => {
                self.select_panes(id, base);
                return true;
            }
            None => return false,
        };
        if let Some(workspace) = self.workspaces.store.get_mut(id) {
            for frame in frames {
                workspace.canvas.set_frame(frame);
            }
        }
        true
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
            self.fights.film.cancel_drag();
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
        // A pane's own window doesn't show the canvas.
        let is_main = window.window_handle().window_id() == self.ui.main_window.window_id();
        let Some(id) = self.active_canvas().filter(|_| is_main) else {
            return false;
        };
        let typing = Self::typing(window);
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
        let Some(first) = frames.first() else {
            return;
        };
        let (x, y) = self.canvas_point(id, view.center());
        let (w, h) = (0., 0.);
        let from = selected
            .and_then(|slot| frames.iter().find(|f| f.slot == slot).copied())
            .unwrap_or(Frame {
                x,
                y,
                w,
                h,
                ..*first
            });
        let best = frames
            .iter()
            .filter(|f| Some(f.slot) != selected)
            .filter_map(|f| Some((from.towards(f, (dx, dy))?, f)))
            .min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, f)| *f);
        if let Some(frame) = best {
            self.select_panes(id, vec![frame.slot]);
            let zoom = self.zoom_of(id).max(OVERVIEW);
            self.jump_to_frame(id, frame, zoom);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Canvas, Frame, Slot, free_spot, resized};

    #[test]
    fn resizing_keeps_the_other_edges_and_a_least_size() {
        let frame = Frame {
            slot: Slot::Notes,
            x: 100.,
            y: 100.,
            w: 500.,
            h: 400.,
        };
        let sides = |frame: Frame| (frame.x, frame.y, frame.right(), frame.bottom());
        let by = (30., -20.);
        assert_eq!(sides(resized(frame, (1, 1), by)), (100., 100., 630., 480.));
        assert_eq!(sides(resized(frame, (-1, -1), by)), (130., 80., 600., 500.));
        assert_eq!(sides(resized(frame, (0, 1), by)), (100., 100., 600., 480.));
        let least = resized(frame, (-1, 0), (900., 0.));
        assert_eq!((least.w, least.right()), (Canvas::MIN_WIDTH, 600.));
    }

    #[test]
    fn a_new_pane_covers_no_other() {
        let new = |others: &[Frame]| {
            let frame = free_spot(Slot::Notes, (200., 100.), (0., 0.), others);
            (frame.x, frame.y)
        };
        let frame = |x, y, w, h| Frame {
            slot: Slot::Saves,
            x,
            y,
            w,
            h,
        };
        assert_eq!(new(&[]), (-100., -50.));
        let middle = frame(-100., -50., 200., 100.);
        // Above it and below it are nearer than beside it.
        assert_eq!(new(&[middle]), (-100., 74.));
        let below = frame(-100., 74., 200., 100.);
        assert_eq!(new(&[middle, below]), (-100., -174.));
    }
}
