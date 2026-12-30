//! Blender's navigation with the pointer: middle- (or left-) drag orbits, Shift pans, Ctrl
//! zooms, the wheel zooms.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Drag {
    Navigate,
    Pan,
    Zoom,
    /// An axis of a gizmo, and whether the pointer moved: a click without
    /// moving snaps to that axis.
    Axis(usize, bool),
}

impl Stage {
    pub fn focus_in(&self, window: &mut Window, cx: &mut App) {
        if let Some(focus) = &self.focus {
            window.focus(focus, cx);
        }
    }

    /// Begins to follow the pointer.
    pub fn grab(&mut self, at: Point<Pixels>, drag: Drag, window: &mut Window, cx: &mut App) {
        self.focus_in(window, cx);
        self.drag = Some((at, drag));
    }

    /// Keeps frames coming for a moment, as the camera or something in view was just moved.
    pub fn touch(&mut self) {
        self.last_input = Some(Instant::now());
    }

    fn zoom_at(&mut self, steps: f32, at: Point<Pixels>) {
        let b = self.bounds();
        let (width, height) = (f32::from(b.size.width), f32::from(b.size.height));
        let (x, y) = (at.x - b.origin.x, at.y - b.origin.y);
        self.move_shown(|camera| {
            camera.zoom_at(steps, f32::from(x), f32::from(y), width, height);
        });
    }

    fn pan(&mut self, dx: f32, dy: f32) {
        let height = f32::from(self.bounds().size.height);
        self.move_shown(|camera| camera.pan(dx, dy, height));
    }

    /// Moves the camera as it's seen in the view.
    fn move_shown(&mut self, by: impl FnOnce(&mut Camera)) {
        let size = self.bounds().size;
        let mut shown = (self.camera).shown_in(size.width.into(), size.height.into());
        by(&mut shown);
        shown.fov = self.camera.fov;
        self.camera = shown;
    }

    /// Follows the pointer with the current drag.
    fn drag_camera(&mut self, from: Point<Pixels>, kind: Drag, e: &MouseMoveEvent) {
        let dx = f32::from(e.position.x - from.x);
        let dy = f32::from(e.position.y - from.y);
        match kind {
            Drag::Pan => self.pan(dx, dy),
            Drag::Zoom => self.zoom_at(-dy / 20., from),
            Drag::Axis(axis, moved) => {
                let moved = moved || dx.abs() + dy.abs() > 0.5;
                self.drag = Some((e.position, Drag::Axis(axis, moved)));
                if moved {
                    self.camera.orbit(dx, dy);
                }
            }
            Drag::Navigate if e.modifiers.shift => self.pan(dx, dy),
            Drag::Navigate if e.modifiers.control => self.zoom_at(-dy / 20., e.position),
            Drag::Navigate => self.camera.orbit(dx, dy),
        }
    }

    fn scroll(&mut self, e: &ScrollEvent) {
        let d = e.delta.pixel_delta(px(16.));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        self.touch();
        if e.modifiers.control {
            self.zoom_at(dy / 40., e.position);
        } else if e.modifiers.shift {
            self.pan(dx, dy);
        } else if e.delta.precise() {
            self.camera.orbit(dx * 0.35, dy * 0.35);
        } else {
            self.zoom_at(dy / 40., e.position);
        }
    }

    fn snap_axis(&mut self, axis: usize) {
        self.touch();
        let (front, back) = match axis {
            0 => (View::Right, View::Left),
            1 => (View::Top, View::Bottom),
            _ => (View::Front, View::Back),
        };
        let mut preset = self.camera;
        preset.set_view(front);
        let opposite = (self.camera.yaw - preset.yaw).sin().abs() < 0.01
            && (self.camera.yaw - preset.yaw).cos() > 0.99
            && (self.camera.pitch - preset.pitch).abs() < 0.01;
        self.camera.set_view(if opposite { back } else { front });
    }
}

impl Desktop {
    /// Lets the pointer move the camera of a stage from `surface`.
    pub(in crate::app) fn stage_input(
        surface: Stateful<Div>,
        of: Of,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        surface
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    of(this).grab(e.position, Drag::Navigate, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    of(this).grab(e.position, Drag::Navigate, window, cx);
                    // Orbiting here must not also pan a canvas workspace.
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseUpEvent, _, cx| {
                    let stage = of(this);
                    if let Some((_, Drag::Axis(axis, false))) = stage.drag {
                        stage.snap_axis(axis);
                    }
                    stage.cancel_drag();
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |this, _: &MouseUpEvent, _, cx| {
                    of(this).cancel_drag();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                this.stage_mouse_move(of, e, cx);
            }))
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, window, cx| {
                let e = &keyhints::scrolled(e, window);
                of(this).scroll(e);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(move |this, e: &PinchEvent, _, cx| {
                let stage = of(this);
                stage.touch();
                stage.zoom_at(e.delta * 10.0, e.position);
                cx.stop_propagation();
                cx.notify();
            }))
    }

    fn stage_mouse_move(&mut self, of: Of, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let is_elsewhere = self.workspaces.pan.is_some() || self.workspaces.drag.is_some();
        let stage = of(self);
        if is_elsewhere {
            stage.cancel_drag();
            return;
        }
        let Some((from, kind)) = stage.drag else {
            return;
        };
        if e.pressed_button.is_none() {
            stage.cancel_drag();
            return;
        }
        stage.drag = Some((e.position, kind));
        stage.touch();
        stage.drag_camera(from, kind, e);
        cx.notify();
    }
}
