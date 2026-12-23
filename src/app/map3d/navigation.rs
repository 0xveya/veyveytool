use super::*;

impl Desktop {
    pub(in crate::app) fn map3d_action(&mut self, action: Map3dAction, cx: &mut Context<Self>) {
        match action {
            Map3dAction::LookThrough(key) => self.map3d_look_through(key),
            Map3dAction::RetryRender => {
                self.maps.map3d.presentation.borrow_mut().clear_for_retry();
                self.maps.map3d.pipeline.clear_error();
            }
            Map3dAction::Toggle3d(game) => {
                let view = self.map_view(game);
                view.view_3d = !view.view_3d;
            }
            Map3dAction::SelectMap(title, id) => {
                self.maps.map3d.selected_map.insert(title, id);
                self.maps.map3d.camera_for = None;
                self.maps.map3d.selected = None;
                self.maps.map3d.hovered_region = None;
                self.maps.map3d.cut_top = None;
                self.maps.map3d.cut_bottom = None;
                self.maps.map3d.map_picker_open = false;
            }
            Map3dAction::ToggleMapPicker => {
                let open = !self.maps.map3d.map_picker_open;
                self.maps.map3d.map_picker_open = open;
                if open {
                    self.maps.map3d.show_help = false;
                    self.maps.map3d.map_picker_query.clear();
                    self.maps.map3d.map_picker_cursor = 0;
                    self.maps.map3d.map_picker_focus_pending = true;
                }
            }
            Map3dAction::CloseMapPicker => {
                self.maps.map3d.map_picker_open = false;
            }
            Map3dAction::ToggleHelp => {
                self.maps.map3d.show_help = !self.maps.map3d.show_help;
                if self.maps.map3d.show_help {
                    self.maps.map3d.map_picker_open = false;
                }
            }
            Map3dAction::CloseHelp => {
                self.maps.map3d.show_help = false;
            }
            Map3dAction::SetDetail(detail) => {
                self.maps.map3d.detail = detail;
                self.maps.map3d.shading = match detail {
                    MapDetail::Simplified => MapShading::MatCap,
                    MapDetail::FullRes { .. } => MapShading::Textured,
                };
            }
            Map3dAction::SetShading(shading) => {
                self.maps.map3d.shading = shading;
                if shading == MapShading::Textured
                    && matches!(self.maps.map3d.detail, MapDetail::Simplified)
                {
                    self.maps.map3d.detail = MapDetail::FullRes { max_texture: 512 };
                }
            }
            Map3dAction::ToggleLayer(flag) => {
                self.maps.map3d.layers.toggle(flag);
                if flag == MapLayers::REGIONS && !self.maps.map3d.layers.has(MapLayers::REGIONS) {
                    self.maps.map3d.hovered_region = None;
                }
            }
            Map3dAction::ToggleMarkers => {
                self.maps.map3d.show_markers = !self.maps.map3d.show_markers;
            }
            Map3dAction::ToggleLabels => {
                self.maps.map3d.show_labels = !self.maps.map3d.show_labels;
            }
            Map3dAction::ToggleGizmo => {
                self.maps.map3d.show_gizmo = !self.maps.map3d.show_gizmo;
            }
            Map3dAction::ToggleCutTop(game) => {
                if self.maps.map3d.cut_top.is_some() {
                    self.maps.map3d.cut_top = None;
                } else {
                    let (lo_y, hi_y) = self.map3d_y_bounds(game);
                    let initial = if self.snapshot.game == Some(game)
                        && let Some(player) = self.snapshot.player.as_ref()
                    {
                        player.coords[1] + 3.0
                    } else {
                        let target_y = self.maps.map3d.camera.target.y + 3.0;
                        if target_y > lo_y + 1.0 && target_y < hi_y - 1.0 {
                            target_y
                        } else {
                            lo_y + (hi_y - lo_y) * 0.65
                        }
                    };
                    let min_allowed = self.maps.map3d.cut_bottom.map_or(lo_y - 5.0, |b| b + 0.5);
                    self.maps.map3d.cut_top = Some(initial.max(min_allowed));
                }
            }
            Map3dAction::ToggleCutBottom(game) => {
                if self.maps.map3d.cut_bottom.is_some() {
                    self.maps.map3d.cut_bottom = None;
                } else {
                    let (lo_y, hi_y) = self.map3d_y_bounds(game);
                    let initial = lo_y + (hi_y - lo_y) * 0.25;
                    let max_allowed = self.maps.map3d.cut_top.map_or(hi_y + 5.0, |t| t - 0.5);
                    self.maps.map3d.cut_bottom = Some(initial.min(max_allowed));
                }
            }
            Map3dAction::NudgeCutTop(game, delta) => {
                let (lo_y, hi_y) = self.map3d_y_bounds(game);
                let cur = self.maps.map3d.cut_top.unwrap_or(hi_y);
                let next = (cur + delta).clamp(lo_y - 5.0, hi_y + 5.0);
                if next >= hi_y + 2.0 && delta > 0.0 {
                    self.maps.map3d.cut_top = None;
                } else {
                    let min_allowed = self.maps.map3d.cut_bottom.map_or(lo_y - 5.0, |b| b + 0.5);
                    self.maps.map3d.cut_top = Some(next.max(min_allowed));
                }
            }
            Map3dAction::NudgeCutBottom(game, delta) => {
                let (lo_y, hi_y) = self.map3d_y_bounds(game);
                let cur = self.maps.map3d.cut_bottom.unwrap_or(lo_y);
                let next = (cur + delta).clamp(lo_y - 5.0, hi_y + 5.0);
                if next <= lo_y - 2.0 && delta < 0.0 {
                    self.maps.map3d.cut_bottom = None;
                } else {
                    let max_allowed = self.maps.map3d.cut_top.map_or(hi_y + 5.0, |t| t - 0.5);
                    self.maps.map3d.cut_bottom = Some(next.min(max_allowed));
                }
            }
            Map3dAction::ResetCuts => {
                self.maps.map3d.cut_top = None;
                self.maps.map3d.cut_bottom = None;
            }
            Map3dAction::ToggleOrtho => {
                self.maps.map3d.camera.ortho = !self.maps.map3d.camera.ortho;
            }
            Map3dAction::FitCamera => {
                self.maps.map3d.camera_for = None;
                self.maps.map3d.mark_moved();
            }
            Map3dAction::FrameSelected(game) => {
                if let Some(point) = self.map3d_selection_point(game) {
                    self.map3d_action(Map3dAction::FocusPoint(point.to_array()), cx);
                } else {
                    self.map3d_action(Map3dAction::FitCamera, cx);
                }
            }
            Map3dAction::SetZoomSpeed(speed) => {
                self.maps.map3d.nav.zoom_speed = speed;
                self.save_map3d_navigation(cx);
            }
            Map3dAction::ToggleInvertZoom => {
                self.maps.map3d.nav.invert_zoom = !self.maps.map3d.nav.invert_zoom;
                self.save_map3d_navigation(cx);
            }
            Map3dAction::ToggleZoomToMouse => {
                self.maps.map3d.nav.zoom_to_mouse = !self.maps.map3d.nav.zoom_to_mouse;
                self.save_map3d_navigation(cx);
            }
            Map3dAction::Select(game, selection) => {
                self.map_view(game).selected = None;
                self.maps.map3d.selected = selection;
            }
            Map3dAction::FocusPoint(p) => {
                self.maps.map3d.camera.target = game_to_view(Vec3::from_array(p));
                self.maps.map3d.camera.distance = self.maps.map3d.camera.distance.clamp(8.0, 32.0);
                self.maps.map3d.mark_moved();
            }
            Map3dAction::JumpToPlayer(game) => {
                if self.snapshot.game == Some(game)
                    && self.snapshot.connection.is_some()
                    && let Some(player) = self.snapshot.player
                    && let Some(title) = game_to_title(game)
                {
                    let maps = self
                        .inspector_catalog_arc(title)
                        .map(|c| c.maps())
                        .unwrap_or_default();
                    let map_id = resolve_player_map_id(&maps, player.map)
                        .unwrap_or_else(|| format_map_id(player.map));
                    let target = Vec3::from_array(player.coords);
                    self.maps.map3d.selected_map.insert(title, map_id.clone());
                    if self.maps.map3d.camera_for.as_ref() == Some(&(title, map_id.clone())) {
                        frame_player(&mut self.maps.map3d.camera, target);
                    } else {
                        self.maps.map3d.pending_focus = Some((title, map_id, target, true));
                    }
                } else {
                    self.feedback.status = "Player position is not available yet".into();
                }
            }
            Map3dAction::OpenAt(game, map_id, coords, selection) => {
                self.map_view(game).view_3d = true;
                if let Some(title) = game_to_title(game) {
                    self.maps.map3d.selected_map.insert(title, map_id.clone());
                    let target = Vec3::from_array(coords);
                    if self.maps.map3d.camera_for.as_ref() == Some(&(title, map_id.clone())) {
                        self.maps.map3d.camera.target = game_to_view(target);
                        self.maps.map3d.camera.distance =
                            self.maps.map3d.camera.distance.clamp(8.0, 32.0);
                    } else {
                        self.maps.map3d.pending_focus = Some((title, map_id, target, false));
                    }
                }
                if let Some(sel) = selection {
                    self.map_view(game).selected = None;
                    self.maps.map3d.selected = Some(sel);
                }
            }
            Map3dAction::PinNoteAtCamera(game) => {
                if let Some(title) = game_to_title(game)
                    && let Some(map_id) = self.maps.map3d.selected_map.get(&title).cloned()
                {
                    let t = game_to_view(self.maps.map3d.camera.target);
                    let coordinates = [
                        (f64::from(t.x) * 10.0).round() / 10.0,
                        (f64::from(t.y) * 10.0).round() / 10.0,
                        (f64::from(t.z) * 10.0).round() / 10.0,
                    ];
                    let label = format!(
                        "{map_id} ({:.1}, {:.1}, {:.1})",
                        coordinates[0], coordinates[1], coordinates[2]
                    );
                    self.map_view(game).selected = None;
                    self.maps.map3d.selected = Some(Map3dSelection::Note {
                        map_id,
                        coordinates,
                        label,
                    });
                }
            }
        }
        cx.notify();
    }

    /// Playable vertical (Y) bounds of the currently loaded 3D map scene.
    pub(super) fn map3d_y_bounds(&self, game: Game) -> (f32, f32) {
        let Some(title) = game_to_title(game) else {
            return (-50.0, 50.0);
        };
        let full_res = matches!(self.maps.map3d.detail, MapDetail::FullRes { .. });
        let map_id = self
            .maps
            .map3d
            .selected_map
            .get(&title)
            .cloned()
            .or_else(|| {
                self.maps
                    .map3d
                    .camera_for
                    .as_ref()
                    .filter(|(t, _)| *t == title)
                    .map(|(_, id)| id.clone())
            });
        if let Some(id) = map_id {
            for res in [full_res, !full_res] {
                if let Some(SceneLoad::Ready(_, scene)) =
                    self.maps.map3d.scenes.get(&(title, id.clone(), res))
                {
                    let (lo, hi) = scene.framing_bounds();
                    if lo.y.is_finite() && hi.y.is_finite() && hi.y > lo.y {
                        return (lo.y, hi.y);
                    }
                }
            }
        }
        let y = self.maps.map3d.camera.target.y;
        (y - 30.0, y + 30.0)
    }

    /// Game-space position of the selected 3D enemy, trigger, note or map place.
    pub(super) fn map3d_selection_point(&mut self, game: Game) -> Option<Vec3> {
        let title = game_to_title(game)?;
        let full_res = matches!(self.maps.map3d.detail, MapDetail::FullRes { .. });
        let scene = |map_id: &str| {
            [full_res, !full_res].into_iter().find_map(|res| {
                match self.maps.map3d.scenes.get(&(title, map_id.to_owned(), res)) {
                    Some(SceneLoad::Ready(_, scene)) => Some(scene.clone()),
                    _ => None,
                }
            })
        };
        match &self.maps.map3d.selected {
            Some(Map3dSelection::Enemy { map_id, index }) => {
                Some(scene(map_id)?.enemies.get(*index)?.position)
            }
            Some(Map3dSelection::Region { map_id, index }) => {
                Some(scene(map_id)?.regions.get(*index)?.position)
            }
            Some(Map3dSelection::Note { coordinates, .. }) => Some(Vec3::new(
                coordinates[0] as f32,
                coordinates[1] as f32,
                coordinates[2] as f32,
            )),
            None => {
                let index = self
                    .maps
                    .views
                    .get(veyveytool_core::route::game_id(game))?
                    .selected?;
                let geometry = self.geometry(game)?;
                let (_, dest) = geometry.anchors.iter().find(|(i, _)| *i == index)?;
                let c = dest.coordinates?;
                Some(Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32))
            }
        }
    }

    /// Load the saved navigation preferences once.
    pub(super) fn ensure_map3d_navigation(&mut self, cx: &mut Context<Self>) {
        if self.maps.map3d.nav_state != NavLoad::Unloaded {
            return;
        }
        self.maps.map3d.nav_state = NavLoad::Loading;
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async { config::load::<serde_json::Value>("map3d.toml") })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.maps.map3d.nav_state = NavLoad::Loaded;
                match loaded {
                    Ok(value) => this.maps.map3d.nav = MapNavigation::from_json(&value),
                    Err(error) => this.feedback.status = format!("Load 3D map settings: {error:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_map3d_navigation(&mut self, cx: &mut Context<Self>) {
        let value = self.maps.map3d.nav.to_json();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { config::save("map3d.toml", &value) })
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
            let (lo_y, hi_y) = scene.framing_bounds();
            let (lo_y, hi_y) = (lo_y.y, hi_y.y);
            let m = &mut self.maps.map3d;
            if e.modifiers.shift {
                let cur = m.cut_bottom.unwrap_or(lo_y);
                let next = (cur + step).clamp(lo_y - 5.0, hi_y + 5.0);
                if next <= lo_y - 2.0 && step < 0.0 {
                    m.cut_bottom = None;
                } else {
                    let max_allowed = m.cut_top.map_or(hi_y + 5.0, |t| t - 0.5);
                    m.cut_bottom = Some(next.min(max_allowed));
                }
            } else {
                let cur = m.cut_top.unwrap_or(hi_y);
                let next = (cur + step).clamp(lo_y - 5.0, hi_y + 5.0);
                if next >= hi_y + 2.0 && step > 0.0 {
                    m.cut_top = None;
                } else {
                    let min_allowed = m.cut_bottom.map_or(lo_y - 5.0, |b| b + 0.5);
                    m.cut_top = Some(next.max(min_allowed));
                }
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
                .raycast(origin, dir, m.layers.0, m.cut_bottom, m.cut_top)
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
        let Some((last, mut kind)) = self.maps.map3d.drag else {
            return false;
        };
        self.maps.map3d.hovered_region = None;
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
            self.maps.map3d.pan_hold = Some((e.position, Instant::now()));
        }
        if let Some((cursor, _)) = &mut self.maps.map3d.pan_hold {
            *cursor = e.position;
        }
        if let Some((origin, moved)) = &mut self.maps.map3d.press {
            *moved |= f32::from(e.position.x - origin.x).abs()
                + f32::from(e.position.y - origin.y).abs()
                > 3.0;
        }
        let dx = f32::from(e.position.x - last.x);
        let dy = f32::from(e.position.y - last.y);
        if dx == 0.0 && dy == 0.0 {
            self.maps.map3d.drag = Some((e.position, kind));
            return false;
        }
        match kind {
            MapDrag::Orbit => {
                self.maps.map3d.drag = Some((e.position, kind));
                self.maps.map3d.camera.orbit(dx, dy);
            }
            MapDrag::Axis(axis, moved) => {
                let moved = moved || dx.abs() + dy.abs() > 3.0;
                if moved {
                    self.maps.map3d.drag = Some((e.position, MapDrag::Axis(axis, true)));
                    self.maps.map3d.camera.orbit(dx, dy);
                }
            }
            MapDrag::Pan => {
                self.maps.map3d.drag = Some((e.position, kind));
                let h = f32::from(self.maps.map3d.bounds.borrow().size.height).max(1.0);
                self.maps.map3d.camera.pan(dx, dy, h);
            }
            MapDrag::Zoom => {
                self.maps.map3d.drag = Some((e.position, kind));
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
        let Some((cursor, last_tick)) = self.maps.map3d.pan_hold else {
            return;
        };
        if !matches!(self.maps.map3d.drag, Some((_, MapDrag::Pan))) {
            self.maps.map3d.pan_hold = None;
            return;
        }
        let now = Instant::now();
        let b = *self.maps.map3d.bounds.borrow();
        let w = f32::from(b.size.width);
        let h = f32::from(b.size.height);
        if w <= 32.0 || h <= 32.0 {
            self.maps.map3d.pan_hold = Some((cursor, now));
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
        self.maps.map3d.pan_hold = Some((cursor, now));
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
        if let Some(t) = scene.raycast(origin, dir, m.layers.0, m.cut_bottom, m.cut_top) {
            let hit = origin + dir * t;
            let eye = game_to_view(m.camera.eye());
            m.camera.target = game_to_view(hit);
            m.camera.distance = eye.distance(hit).clamp(MIN_DISTANCE, MAX_DISTANCE);
            m.zoom_pivot = None;
            m.mark_moved();
        }
    }
}
