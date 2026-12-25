//! Blender's navigation: middle- (or left-) drag orbits, Shift pans, Ctrl
//! zooms, the wheel zooms, numpad views, and Shift+right-click places the
//! stand-in player like the 3D cursor.
use super::*;
use veyveytool_inspector::model::View;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drag {
    Navigate,
    Pan,
    Zoom,
    /// An axis of the gizmo, and whether the pointer moved: a click without
    /// moving snaps to that axis.
    Axis(usize, bool),
    Place,
}

impl View3d {
    pub(super) fn focus_in(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(f) = &self.focus {
            window.focus(f, cx);
        }
    }

    fn zoom_at(&mut self, steps: f32, at: Point<Pixels>) {
        let b = *self.bounds.borrow();
        let (width, height) = (f32::from(b.size.width), f32::from(b.size.height));
        let (x, y) = (at.x - b.origin.x, at.y - b.origin.y);
        self.move_shown(|camera| {
            camera.zoom_at(steps, f32::from(x), f32::from(y), width, height);
        });
    }

    fn pan(&mut self, dx: f32, dy: f32) {
        let height = f32::from(self.bounds.borrow().size.height);
        self.move_shown(|camera| camera.pan(dx, dy, height));
    }

    /// Moves the camera as it's seen in the view.
    fn move_shown(&mut self, by: impl FnOnce(&mut Camera)) {
        let size = self.bounds.borrow().size;
        let mut shown = (self.camera).shown_in(size.width.into(), size.height.into());
        by(&mut shown);
        shown.fov = self.camera.fov;
        self.camera = shown;
    }

    /// Follow the pointer with the current drag. `Drag::Place` moves the
    /// player instead of the camera and is the caller's.
    fn drag_camera(&mut self, from: Point<Pixels>, kind: Drag, e: &MouseMoveEvent) {
        let dx = f32::from(e.position.x - from.x);
        let dy = f32::from(e.position.y - from.y);
        match kind {
            Drag::Place => {}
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
        self.last_input = Some(std::time::Instant::now());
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
}

impl Desktop {
    /// Let the pointer and keyboard drive the camera from `surface`.
    pub(super) fn viewport_input(surface: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        surface
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.inspector.view3d.focus_in(window, cx);
                    this.inspector.view3d.drag = Some((e.position, Drag::Navigate));
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.inspector.view3d.focus_in(window, cx);
                    this.inspector.view3d.drag = Some((e.position, Drag::Navigate));
                    // Orbiting here must not also pan a canvas workspace.
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.inspector.view3d.focus_in(window, cx);
                    if e.modifiers.shift {
                        this.place_player(e.position);
                        this.inspector.view3d.drag = Some((e.position, Drag::Place));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if let Some((_, Drag::Axis(axis, false))) = this.inspector.view3d.drag {
                        this.inspector.view3d.snap_axis(axis);
                    }
                    this.inspector.view3d.cancel_drag();
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.inspector.view3d.cancel_drag();
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.inspector.view3d.cancel_drag();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                this.viewport_mouse_move(e, cx);
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                let e = &keyhints::scrolled(e, window);
                this.inspector.view3d.scroll(e);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(|this, e: &PinchEvent, _, cx| {
                this.inspector.view3d.last_input = Some(std::time::Instant::now());
                this.inspector.view3d.zoom_at(e.delta * 10.0, e.position);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                if !Self::typing(window)
                    && this.view3d_key(&e.keystroke.key, e.keystroke.modifiers.control)
                {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
    }

    fn viewport_mouse_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.workspaces.pan.is_some() || self.workspaces.drag.is_some() {
            self.inspector.view3d.cancel_drag();
            return;
        }
        let v = &mut self.inspector.view3d;
        let Some((from, kind)) = v.drag else {
            return;
        };
        if e.pressed_button.is_none() {
            v.cancel_drag();
            return;
        }
        v.drag = Some((e.position, kind));
        v.last_input = Some(std::time::Instant::now());
        if kind == Drag::Place {
            self.place_player(e.position);
        } else {
            v.drag_camera(from, kind, e);
        }
        cx.notify();
    }

    /// Blender's numpad keys (the digit row works too): 1/3/7 front, right,
    /// top (Ctrl for the opposite side), 5 perspective/ortho, 0 the view from
    /// the stand-in player, 4/6/8/2 orbit, +/- zoom, Home and . frame.
    fn view3d_key(&mut self, key: &str, ctrl: bool) -> bool {
        let shown = self.inspector.view3d.view_of.and_then(|k| {
            match self.inspector.view3d.models.get(&k) {
                Some(Load::Ready(m)) => Some(m.clone()),
                _ => None,
            }
        });
        let Some((title, _)) = self.inspector.view3d.view_of else {
            return false;
        };
        let (stand, angle) = {
            let player = &self.inspector.encounters[title].player;
            (player.distance, player.angle)
        };
        let v = &mut self.inspector.view3d;
        let step = 15f32.to_radians();
        match key.trim_start_matches("numpad") {
            "1" => v
                .camera
                .set_view(if ctrl { View::Back } else { View::Front }),
            "3" => v
                .camera
                .set_view(if ctrl { View::Left } else { View::Right }),
            "7" => v
                .camera
                .set_view(if ctrl { View::Bottom } else { View::Top }),
            "5" => v.camera.ortho = !v.camera.ortho,
            "4" => v.camera.yaw += step,
            "6" => v.camera.yaw -= step,
            "8" => v.camera.orbit(0.0, step.to_degrees() * 1.745),
            "2" => v.camera.orbit(0.0, -step.to_degrees() * 1.745),
            "+" | "=" | "plus" => v.camera.zoom(1.0),
            "-" | "minus" => v.camera.zoom(-1.0),
            "0" => {
                let feet = model::player_position(stand, angle);
                let height = shown
                    .map(|m| m.rig.bounds(&v.overlay.masks).1.y)
                    .unwrap_or(2.0);
                v.camera
                    .look_from(feet + Vec3::Y * 1.6, Vec3::Y * (height * 0.5));
            }
            "home" | "." | "period" | "decimal" => match shown {
                Some(m) => v.frame(&m),
                None => return false,
            },
            _ => return false,
        }
        v.last_input = Some(std::time::Instant::now());
        true
    }

    /// Move the stand-in player to the ground point under the cursor.
    fn place_player(&mut self, at: Point<Pixels>) {
        let v = &self.inspector.view3d;
        let b = *v.bounds.borrow();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        if w < 1.0 || h < 1.0 {
            return;
        }
        let x = f32::from(at.x - b.origin.x);
        let y = f32::from(at.y - b.origin.y);
        if let Some(p) = v.camera.shown_in(w, h).ground_point(x, y, w, h)
            && let Some((title, _)) = v.view_of
        {
            let (d, a) = model::player_polar(p);
            let player = &mut self.inspector.encounters[title].player;
            player.distance = (d * 10.0).round() / 10.0;
            player.angle = a.round();
        }
    }
}
