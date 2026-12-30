//! Moving the 3D map camera with the mouse, and the saved preferences for it.
use super::*;
use crate::settings;

impl Desktop {
    /// Load the saved navigation preferences once.
    pub(super) fn ensure_map3d_navigation(&mut self, cx: &mut Context<Self>) {
        if self.maps.map3d.nav_state != NavLoad::Unloaded {
            return;
        }
        self.maps.map3d.nav_state = NavLoad::Loading;
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async { config::load::<MapNavigation>(settings::MAP3D.file) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.maps.map3d.nav_state = NavLoad::Loaded;
                match loaded {
                    Ok(nav) => this.maps.map3d.nav = nav.checked(),
                    Err(error) => this.feedback.status = format!("Load 3D map settings: {error:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes over what's in another layer than `before`.
    #[cfg(feature = "lua")]
    pub(in crate::app) fn read_map3d_navigation_again(
        &mut self,
        before: &config::Layer,
    ) -> anyhow::Result<()> {
        if self.maps.map3d.nav_state == NavLoad::Loaded {
            let nav = config::load_again(settings::MAP3D.file, &self.maps.map3d.nav, before)?;
            self.maps.map3d.nav = nav.checked();
        }
        Ok(())
    }

    pub(super) fn save_map3d_navigation(&mut self, cx: &mut Context<Self>) {
        let nav = self.maps.map3d.nav;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { config::save(settings::MAP3D.file, &nav) })
                .await;
            if let Err(error) = result {
                let _ = this.update(cx, |this, _| {
                    this.set_status(format!("Save 3D map settings: {error:#}"), true);
                });
            }
        })
        .detach();
    }

    /// Wheel and trackpad input over the viewport: zoom (toward the surface
    /// under the cursor by default), Alt+wheel adjusts ceiling/floor slice,
    /// or pan with Ctrl (sideways) / Shift (up and down).
    pub(super) fn map3d_scroll(&mut self, e: &ScrollEvent, scene: &MapScene) {
        let (dx, dy) = match e.delta {
            ScrollDelta::Lines(p) => (p.x, p.y),
            ScrollDelta::Pixels(p) => (f32::from(p.x) / 40.0, f32::from(p.y) / 40.0),
        };
        if e.modifiers.alt && dy != 0.0 {
            let step = dy.signum()
                * if e.modifiers.control {
                    SLICE_STEP_FINE
                } else {
                    SLICE_STEP
                };
            let (lo, hi) = scene.framing_bounds();
            let m = &mut self.maps.map3d;
            if e.modifiers.shift {
                m.cuts.nudge_bottom(step, (lo.y, hi.y));
            } else {
                m.cuts.nudge_top(step, (lo.y, hi.y));
            }
            m.zoom_pivot = None;
            m.mark_moved();
            return;
        }
        let b = *self.maps.map3d.bounds.borrow();
        let w = f32::from(b.size.width).max(1.0);
        let h = f32::from(b.size.height).max(1.0);
        let m = &mut self.maps.map3d;
        if e.modifiers.control || e.modifiers.shift {
            let amount = if dy != 0.0 { dy } else { dx } * PAN_PER_LINE;
            if e.modifiers.control {
                m.camera.pan(amount, 0.0, h);
            } else {
                m.camera.pan(0.0, amount, h);
            }
            m.zoom_pivot = None;
            m.mark_moved();
            return;
        }
        let lines = if m.nav.invert_zoom { -dy } else { dy };
        if lines == 0.0 {
            return;
        }
        let ratio = (-lines * ZOOM_PER_LINE * m.nav.zoom_speed).exp();
        if !m.nav.zoom_to_mouse {
            let target = game_to_view(m.camera.target);
            m.zoom_about(target, ratio);
            return;
        }
        let local = e.position - b.origin;
        let reuse = m.zoom_pivot.filter(|(at, _)| {
            (f32::from(at.x - local.x)).abs() + (f32::from(at.y - local.y)).abs() < 3.0
        });
        let pivot = reuse.map(|(_, p)| p).or_else(|| {
            let (origin, dir) = screen_ray(&m.camera, f32::from(local.x), f32::from(local.y), w, h);
            scene
                .raycast(origin, dir, m.display.layers.0, m.cuts.bottom, m.cuts.top)
                .map(|t| origin + dir * t)
                .or_else(|| target_plane_point(&m.camera, origin, dir))
        });
        match pivot {
            Some(p) => {
                m.zoom_pivot = Some((local, p));
                m.zoom_about(p, ratio);
            }
            None => {
                let target = game_to_view(m.camera.target);
                m.zoom_about(target, ratio);
            }
        }
    }

    /// Process pointer motion for an active 3D map drag (called from both the
    /// viewport and the root window so dragging past the viewport edge keeps panning).
    pub(in crate::app) fn map3d_drag_move(&mut self, e: &MouseMoveEvent) -> bool {
        let Some((last, mut kind)) = self.maps.map3d.pointer.drag else {
            return false;
        };
        self.maps.map3d.hover.region = None;
        // The button was released somewhere we never heard about
        // (over a pin, a menu, outside the window): stop dragging.
        if e.pressed_button.is_none() {
            self.maps.map3d.cancel_drag();
            return false;
        }
        // Holding Shift while Middle-dragging switches into sticky Pan and keeps
        // pan mode locked for the rest of the hold (even if Shift is later released).
        if kind == MapDrag::Orbit
            && e.modifiers.shift
            && e.pressed_button == Some(MouseButton::Middle)
        {
            kind = MapDrag::Pan;
            self.maps.map3d.pointer.pan_hold = Some((e.position, Instant::now()));
        }
        if let Some((cursor, _)) = &mut self.maps.map3d.pointer.pan_hold {
            *cursor = e.position;
        }
        if let Some((origin, moved)) = &mut self.maps.map3d.pointer.press {
            *moved |= f32::from(e.position.x - origin.x).abs()
                + f32::from(e.position.y - origin.y).abs()
                > 3.0;
        }
        let dx = f32::from(e.position.x - last.x);
        let dy = f32::from(e.position.y - last.y);
        if dx == 0.0 && dy == 0.0 {
            self.maps.map3d.pointer.drag = Some((e.position, kind));
            return false;
        }
        match kind {
            MapDrag::Orbit => {
                self.maps.map3d.pointer.drag = Some((e.position, kind));
                self.maps.map3d.camera.orbit(dx, dy);
            }
            MapDrag::Axis(axis, moved) => {
                let moved = moved || dx.abs() + dy.abs() > 3.0;
                if moved {
                    self.maps.map3d.pointer.drag = Some((e.position, MapDrag::Axis(axis, true)));
                    self.maps.map3d.camera.orbit(dx, dy);
                }
            }
            MapDrag::Pan => {
                self.maps.map3d.pointer.drag = Some((e.position, kind));
                let h = f32::from(self.maps.map3d.bounds.borrow().size.height).max(1.0);
                self.maps.map3d.camera.pan(dx, dy, h);
            }
            MapDrag::Zoom => {
                self.maps.map3d.pointer.drag = Some((e.position, kind));
                let ratio = (dy * 0.01).exp();
                let target = game_to_view(self.maps.map3d.camera.target);
                self.maps.map3d.zoom_about(target, ratio);
            }
        }
        self.maps.map3d.zoom_pivot = None;
        self.maps.map3d.mark_moved();
        true
    }

    /// While sticky Shift+Middle pan is held near or past a viewport edge,
    /// continuously glide the camera in that direction so crossing large maps is fast.
    pub(super) fn map3d_tick_edge_pan(&mut self, window: &mut Window) {
        let Some((cursor, last_tick)) = self.maps.map3d.pointer.pan_hold else {
            return;
        };
        if !matches!(self.maps.map3d.pointer.drag, Some((_, MapDrag::Pan))) {
            self.maps.map3d.pointer.pan_hold = None;
            return;
        }
        let now = Instant::now();
        let b = *self.maps.map3d.bounds.borrow();
        let w = f32::from(b.size.width);
        let h = f32::from(b.size.height);
        if w <= 32.0 || h <= 32.0 {
            self.maps.map3d.pointer.pan_hold = Some((cursor, now));
            return;
        }
        let lx = f32::from(cursor.x - b.origin.x);
        let ly = f32::from(cursor.y - b.origin.y);
        let margin_x = (w * 0.14).clamp(44.0, 110.0);
        let margin_y = (h * 0.14).clamp(44.0, 110.0);
        let ux = if lx < margin_x {
            -((margin_x - lx) / margin_x).clamp(0.0, 2.2)
        } else if lx > w - margin_x {
            ((lx - (w - margin_x)) / margin_x).clamp(0.0, 2.2)
        } else {
            0.0
        };
        let uy = if ly < margin_y {
            -((margin_y - ly) / margin_y).clamp(0.0, 2.2)
        } else if ly > h - margin_y {
            ((ly - (h - margin_y)) / margin_y).clamp(0.0, 2.2)
        } else {
            0.0
        };
        self.maps.map3d.pointer.pan_hold = Some((cursor, now));
        if ux != 0.0 || uy != 0.0 {
            let dt = now.duration_since(last_tick).as_secs_f32().clamp(0.0, 0.05);
            const EDGE_PAN_PX_PER_SEC: f32 = 880.0;
            let pan_dx = -ux.signum() * ux.abs().powf(1.4) * EDGE_PAN_PX_PER_SEC * dt;
            let pan_dy = -uy.signum() * uy.abs().powf(1.4) * EDGE_PAN_PX_PER_SEC * dt;
            self.maps.map3d.camera.pan(pan_dx, pan_dy, h);
            self.maps.map3d.zoom_pivot = None;
            self.maps.map3d.mark_moved();
            window.request_animation_frame();
        }
    }

    /// Double-click: orbit around the surface under the cursor from now on.
    pub(super) fn map3d_center_on_cursor(&mut self, position: Point<Pixels>, scene: &MapScene) {
        let b = *self.maps.map3d.bounds.borrow();
        let w = f32::from(b.size.width).max(1.0);
        let h = f32::from(b.size.height).max(1.0);
        let local = position - b.origin;
        let m = &mut self.maps.map3d;
        let (origin, dir) = screen_ray(&m.camera, f32::from(local.x), f32::from(local.y), w, h);
        if let Some(t) = scene.raycast(origin, dir, m.display.layers.0, m.cuts.bottom, m.cuts.top) {
            let hit = origin + dir * t;
            let eye = game_to_view(m.camera.eye());
            m.camera.target = game_to_view(hit);
            m.camera.distance = eye.distance(hit).clamp(MIN_DISTANCE, MAX_DISTANCE);
            m.zoom_pivot = None;
            m.mark_moved();
        }
    }
}
