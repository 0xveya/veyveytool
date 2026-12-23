use super::*;

impl Desktop {
    pub(in crate::app) fn map3d_canvas(
        &mut self,
        game: Game,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(title) = game_to_title(game) else {
            return column()
                .size_full()
                .items_center()
                .justify_center()
                .child(muted("3D map view is not available for this game."))
                .into_any_element();
        };
        self.ensure_catalog_for(title, cx);
        self.ensure_map3d_navigation(cx);
        let Some(catalog) = self.inspector_catalog_arc(title) else {
            return column()
                .size_full()
                .items_center()
                .justify_center()
                .child(muted(format!("Reading {}…", title.label())))
                .into_any_element();
        };
        let maps = catalog.maps();
        if maps.is_empty() {
            return column()
                .size_full()
                .items_center()
                .justify_center()
                .child(muted("No MSB maps found in this game installation."))
                .into_any_element();
        }
        let attached_player =
            if self.snapshot.game == Some(game) && self.snapshot.connection.is_some() {
                self.snapshot.player
            } else {
                None
            };
        let map_id = if let Some(existing) = self.maps.map3d.selected_map.get(&title) {
            existing.clone()
        } else {
            let initial = attached_player
                .as_ref()
                .and_then(|p| resolve_player_map_id(&maps, p.map))
                .unwrap_or_else(|| maps[0].id.clone());
            if let Some(p) = &attached_player
                && resolve_player_map_id(&maps, p.map).as_deref() == Some(initial.as_str())
            {
                self.maps.map3d.pending_focus =
                    Some((title, initial.clone(), Vec3::from_array(p.coords), true));
            }
            self.maps.map3d.selected_map.insert(title, initial.clone());
            initial
        };

        let full_res = matches!(self.maps.map3d.detail, MapDetail::FullRes { .. });
        let scene_key = (title, map_id.clone(), full_res);
        let picker_overlay = self.map3d_picker_overlay(title, &maps, &map_id, window, cx);
        let loaded = self.ensure_map3d_scene(title, &map_id, cx);
        let Some((scene_id, scene)) = loaded else {
            let status = match self.maps.map3d.scenes.get(&scene_key) {
                Some(SceneLoad::Failed(err)) => format!("Failed to load {map_id}: {err}"),
                _ => format!("Unpacking {map_id}…"),
            };
            return div()
                .relative()
                .size_full()
                .child(
                    column()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .child(muted(status)),
                )
                .children(picker_overlay)
                .into_any_element();
        };

        if self.maps.map3d.camera_for.as_ref() != Some(&(title, map_id.clone())) {
            self.maps.map3d.camera = fit_scene(&scene);
            if let Some((t, m, target, player)) = self.maps.map3d.pending_focus.take() {
                if t == title && m == map_id {
                    if player {
                        frame_player(&mut self.maps.map3d.camera, target);
                    } else {
                        self.maps.map3d.camera.target = game_to_view(target);
                        self.maps.map3d.camera.distance =
                            self.maps.map3d.camera.distance.clamp(8.0, 32.0);
                    }
                } else {
                    self.maps.map3d.pending_focus = Some((t, m, target, player));
                }
            }
            self.maps.map3d.camera_for = Some((title, map_id.clone()));
        }

        self.map3d_tick_edge_pan(window);

        let camera = self.maps.map3d.camera;
        let cut_top = self.maps.map3d.cut_top;
        let cut_bottom = self.maps.map3d.cut_bottom;
        let layers = self.maps.map3d.layers;
        let shading = self.maps.map3d.shading;
        let pipeline = self.maps.map3d.pipeline.clone();
        let presentation = self.maps.map3d.presentation.clone();
        let painted_bounds = self.maps.map3d.bounds.clone();
        let paint_scene = scene.clone();
        let moved_at = self.maps.map3d.moved_at.clone();

        struct Marker3d {
            idx: usize,
            name: String,
            kind: String,
            color: u32,
            done: bool,
            goal: bool,
            selected: bool,
            coords: [f32; 3],
        }
        struct NotePin3d {
            coordinates: [f64; 3],
            label: String,
            preview: String,
            selected: bool,
        }
        // Project matching 2D map places (bonfires, bosses, items, progress),
        // saved location notes, enemy positions, triggers & live player into 3D.
        let map_bytes = parse_map_id_bytes(&scene.map_id);
        let edition = veyveytool_core::maps::GameEdition::from(game);
        let active_sel = self.maps.map3d.selected.clone();
        let mut projected_markers: Vec<Marker3d> = Vec::new();
        let mut note_pins: Vec<NotePin3d> = Vec::new();
        if self.maps.map3d.show_markers {
            if let Some(target_map) = map_bytes
                && let Some(geometry) = self.geometry(game)
            {
                let visible = self.visible_places(game, &geometry);
                let visible_set: std::collections::HashSet<usize> = visible.into_iter().collect();
                let selected_place = self.map_view(game).selected;
                for &(place_idx, ref dest) in &geometry.anchors {
                    if !visible_set.contains(&place_idx) {
                        continue;
                    }
                    if dest.map != Some(target_map) {
                        continue;
                    }
                    let Some(coords) = dest.coordinates else {
                        continue;
                    };
                    let place = &geometry.pack.places[place_idx];
                    let done = matches!(
                        self.effective(&geometry, place_idx),
                        Some(
                            veyveytool_core::maps::ProgressState::Dead
                                | veyveytool_core::maps::ProgressState::Collected
                                | veyveytool_core::maps::ProgressState::Unlocked
                        )
                    );
                    let goal = self.manual(&geometry, place_idx).1;
                    let selected = selected_place == Some(place_idx);
                    projected_markers.push(Marker3d {
                        idx: place_idx,
                        name: place.name.clone(),
                        kind: place.kind.clone(),
                        color: super::super::map::tint(place.icon),
                        done,
                        goal,
                        selected,
                        coords: [coords[0] as f32, coords[1] as f32, coords[2] as f32],
                    });
                }
            }
            if let Some(instance) = self.maps.instances.active(edition) {
                for note in &instance.notes {
                    if let veyveytool_core::maps::AnnotationTarget::Position { position } =
                        &note.target
                        && position.space_id == scene.map_id
                    {
                        let title_label = if note.label.is_empty() {
                            format!(
                                "{:.1}, {:.1}, {:.1}",
                                position.coordinates[0],
                                position.coordinates[1],
                                position.coordinates[2]
                            )
                        } else {
                            note.label.clone()
                        };
                        let preview = note.note.lines().next().unwrap_or_default().to_string();
                        let selected = matches!(
                            &active_sel,
                            Some(Map3dSelection::Note {
                                map_id: m,
                                coordinates: c,
                                ..
                            }) if m == &scene.map_id && *c == position.coordinates
                        );
                        note_pins.push(NotePin3d {
                            coordinates: position.coordinates,
                            label: title_label,
                            preview,
                            selected,
                        });
                    }
                }
            }
        }
        let camera_scene =
            self.map3d_camera_scene(game, live_player_coords(&attached_player, map_bytes));
        let has_live_player = attached_player.is_some();
        let live_player: Option<[f32; 3]> = attached_player.as_ref().and_then(|p| {
            let target_map = map_bytes?;
            (p.map == target_map || (p.map[0] == target_map[0] && p.map[1] == target_map[1]))
                .then_some(p.coords)
        });

        let (render_stats, render_error, has_rendered_image) = {
            let shown = presentation.borrow();
            (
                shown.stats,
                shown.error.clone().or_else(|| pipeline.error()),
                shown.image.is_some(),
            )
        };
        let load_stats = &scene.stats;
        let readout = format!(
            "{} · {:.0} ms load (io {:.0} / parse {:.0}{}) · {:.1} ms frame · {}k tris · {} enemies · {} triggers",
            shading.label(),
            load_stats.total_ms,
            load_stats.io_ms,
            load_stats.parse_ms,
            if full_res {
                format!(" / tex {:.0}", load_stats.texture_ms)
            } else {
                String::new()
            },
            render_stats.frame_ms,
            render_stats.visible_triangles / 1000,
            load_stats.enemies,
            load_stats.regions,
        );
        let _ = window;

        let view_canvas = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                *painted_bounds.borrow_mut() = bounds;
                // Half resolution while the camera moves keeps dragging and
                // zooming smooth; the full frame follows once it settles.
                let moving = moved_at.get().is_some_and(|at| at.elapsed() < SETTLE);
                if !moving {
                    moved_at.set(None);
                }
                let scale = window.scale_factor() * if moving { 0.5 } else { 1.0 };
                let fw = (f32::from(bounds.size.width) * scale).min(MAX_MAP_FRAME[0]);
                let fh = (f32::from(bounds.size.height) * scale).min(MAX_MAP_FRAME[1]);
                let w = fw as u32;
                let h = fh as u32;
                if w < 16 || h < 16 {
                    return;
                }
                let key = RenderKey {
                    scene_id,
                    camera,
                    layers: layers.0
                        & (MapLayers::MAP_PIECES
                            | MapLayers::OBJECTS
                            | MapLayers::ENEMIES
                            | MapLayers::COLLISIONS),
                    shading,
                    show_grid: layers.has(MapLayers::GRID),
                    show_regions: layers.has(MapLayers::REGIONS),
                    clip_below: cut_bottom,
                    clip_above: cut_top,
                    size: [w, h],
                };
                let mut shown = presentation.borrow_mut();
                let mut error_changed = false;
                if shown.scene_id != Some(scene_id) {
                    if let Some(old) = shown.image.take() {
                        let _ = window.drop_image(old);
                    }
                    shown.scene_id = Some(scene_id);
                    if shown.error.take().is_some() {
                        error_changed = true;
                    }
                    pipeline.clear_error();
                }
                if shown.submitted.as_ref() != Some(&key) {
                    pipeline.submit(RenderReq {
                        key: key.clone(),
                        scene: paint_scene.clone(),
                    });
                    shown.submitted = Some(key.clone());
                }
                let (ready, active, err) = pipeline.take();
                let mut frame_applied = false;
                let mut decode_err: Option<String> = None;
                if let Some(frame) = ready
                    && frame.key.scene_id == scene_id
                {
                    if let Some(buf) = image::RgbaImage::from_raw(
                        frame.key.size[0],
                        frame.key.size[1],
                        frame.pixels,
                    ) {
                        let img = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
                        if let Some(old) = shown.image.replace(img) {
                            let _ = window.drop_image(old);
                        }
                        shown.stats = frame.stats;
                        frame_applied = true;
                    } else {
                        decode_err = Some(format!(
                            "Invalid render frame buffer for {}x{}",
                            frame.key.size[0], frame.key.size[1]
                        ));
                    }
                }
                if shown.apply_error_state(frame_applied, decode_err.or(err)) {
                    error_changed = true;
                }
                if let Some(img) = &shown.image {
                    let _ = window.paint_image(
                        bounds,
                        bounds,
                        Corners::default(),
                        img.clone(),
                        0,
                        false,
                    );
                }
                if error_changed {
                    window.refresh();
                }
                if active || moving {
                    window.request_animation_frame();
                }
            },
        )
        .size_full();
        let scroll_scene = scene.clone();
        let click_scene = scene.clone();
        let move_scene = scene.clone();
        let up_scene = scene.clone();

        // Highlight canvas for hovered / selected trigger wireframes (instant 0ms response).
        let highlight_overlay: Option<AnyElement> = if layers.has(MapLayers::REGIONS) {
            let hovered_idx = self.maps.map3d.hovered_region.map(|(i, _)| i).or_else(|| {
                self.maps
                    .map3d
                    .hovered_pin
                    .as_deref()
                    .and_then(|k| k.strip_prefix("map3d-reg-"))
                    .and_then(|s| s.parse::<usize>().ok())
            });
            let selected_idx = match &active_sel {
                Some(Map3dSelection::Region { map_id: m, index }) if m == &scene.map_id => {
                    Some(*index)
                }
                _ => None,
            };
            if hovered_idx.is_some() || selected_idx.is_some() {
                type WireItem = (Vec<(Vec3, Vec3)>, u32, bool);
                let mut draw_list: Vec<WireItem> = Vec::new();
                if let Some(idx) = selected_idx
                    && Some(idx) != hovered_idx
                    && let Some(reg) = scene.regions.get(idx)
                {
                    draw_list.push((reg.wire_segments(), reg.kind.rgb_hex(), false));
                }
                if let Some(idx) = hovered_idx
                    && let Some(reg) = scene.regions.get(idx)
                {
                    draw_list.push((reg.wire_segments(), reg.kind.rgb_hex(), true));
                }
                if !draw_list.is_empty() {
                    Some(
                        div()
                            .absolute()
                            .inset_0()
                            .child(
                                canvas(
                                    move |bounds, _, _| bounds,
                                    move |bounds, _, window, _| {
                                        let w = f32::from(bounds.size.width);
                                        let h = f32::from(bounds.size.height);
                                        if w <= 16.0 || h <= 16.0 {
                                            return;
                                        }
                                        let vp = camera.view_proj(w / h);
                                        for (segs, hex, is_hover) in &draw_list {
                                            for &(a, b) in segs {
                                                let Some((p0, p1, _)) =
                                                    project_segment(vp, [w, h], a, b)
                                                else {
                                                    continue;
                                                };
                                                let a_pt =
                                                    bounds.origin + point(px(p0[0]), px(p0[1]));
                                                let b_pt =
                                                    bounds.origin + point(px(p1[0]), px(p1[1]));
                                                if *is_hover {
                                                    let mut glow = PathBuilder::stroke(px(4.0));
                                                    glow.move_to(a_pt);
                                                    glow.line_to(b_pt);
                                                    if let Ok(path) = glow.build() {
                                                        window.paint_path(
                                                            path,
                                                            rgba((*hex << 8) | 0x66),
                                                        );
                                                    }
                                                }
                                                let mut line =
                                                    PathBuilder::stroke(px(if *is_hover {
                                                        2.2
                                                    } else {
                                                        2.0
                                                    }));
                                                line.move_to(a_pt);
                                                line.line_to(b_pt);
                                                if let Ok(path) = line.build() {
                                                    window.paint_path(
                                                        path,
                                                        rgb(if *is_hover {
                                                            0xffffff
                                                        } else {
                                                            *hex
                                                        }),
                                                    );
                                                }
                                            }
                                        }
                                    },
                                )
                                .size_full(),
                            )
                            .into_any_element(),
                    )
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        // Floating edge-hover tooltip for the trigger volume under the cursor.
        let region_hover_callout: Option<AnyElement> = if layers.has(MapLayers::REGIONS)
            && !self.maps.map3d.map_picker_open
            && !self.maps.map3d.show_help
            && let Some((idx, cursor_local)) = self.maps.map3d.hovered_region
            && let Some(reg) = scene.regions.get(idx)
        {
            let b = *self.maps.map3d.bounds.borrow();
            let w = f32::from(b.size.width).max(320.0);
            let h = f32::from(b.size.height).max(200.0);
            let accent = reg.kind.rgb_hex();
            let title_text = if reg.name.is_empty() {
                format!("{} #{idx}", reg.kind.label())
            } else {
                reg.name.clone()
            };
            let mut meta = reg.shape_label();
            if let Some(msb_ty) = reg.msb_type {
                meta = format!("{msb_ty} · {meta}");
            }
            if let Some(eid) = reg.entity_id {
                meta = format!("{meta} · ID {eid}");
            }
            let est_w = 240.0f32;
            let est_h = 46.0f32;
            let lx = (f32::from(cursor_local.x) + 14.0).min((w - est_w - 8.0).max(8.0));
            let ly = (f32::from(cursor_local.y) - 10.0).clamp(8.0, (h - est_h - 8.0).max(8.0));
            Some(
                div()
                    .absolute()
                    .left(px(lx))
                    .top(px(ly))
                    .max_w(px(280.))
                    .px_2()
                    .py(px(5.))
                    .rounded(px(5.))
                    .bg(rgba(0x111114ee))
                    .border_1()
                    .border_color(rgb(accent))
                    .shadow_md()
                    .child(
                        row()
                            .gap(px(6.))
                            .items_center()
                            .child(div().size(px(8.)).rounded_full().bg(rgb(accent)))
                            .child(
                                label(title_text)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate(),
                            )
                            .child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(3.))
                                    .bg(rgba((accent << 8) | 0x2a))
                                    .text_size(px(10.))
                                    .text_color(rgb(accent))
                                    .whitespace_nowrap()
                                    .child(reg.kind.label()),
                            ),
                    )
                    .child(muted(meta).text_size(px(10.5)).truncate())
                    .into_any_element(),
            )
        } else {
            None
        };

        let edge_hovered = self.maps.map3d.hovered_region.is_some();
        let focus_handle = self.maps.map3d.focus_handle(cx);
        div()
            .id("map3d-viewport")
            .track_focus(&focus_handle)
            .relative()
            .size_full()
            .bg(rgb(SURFACE))
            .overflow_hidden()
            .when(edge_hovered, |el| el.cursor_pointer())
            .on_hover(cx.listener(|this, is_over: &bool, _, cx| {
                if !*is_over && this.maps.map3d.hovered_region.is_some() {
                    this.maps.map3d.hovered_region = None;
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                let key = e.keystroke.key.as_str();
                let ctrl = e.keystroke.modifiers.control;
                let shift = e.keystroke.modifiers.shift;
                let alt = e.keystroke.modifiers.alt;
                let step = if alt {
                    SLICE_STEP_COARSE
                } else if ctrl {
                    SLICE_STEP_FINE
                } else {
                    SLICE_STEP
                };
                let handled = match key.trim_start_matches("numpad") {
                    "escape" if this.maps.map3d.map_picker_open => {
                        this.map3d_action(Map3dAction::CloseMapPicker, cx);
                        true
                    }
                    "escape" if this.maps.map3d.show_help => {
                        this.map3d_action(Map3dAction::CloseHelp, cx);
                        true
                    }
                    "?" | "f1" => {
                        this.map3d_action(Map3dAction::ToggleHelp, cx);
                        true
                    }
                    "/" if shift => {
                        this.map3d_action(Map3dAction::ToggleHelp, cx);
                        true
                    }
                    "h" | "H" if !ctrl && !alt => {
                        this.map3d_action(Map3dAction::ToggleHelp, cx);
                        true
                    }
                    "m" | "M" if !ctrl && !alt => {
                        this.map3d_action(Map3dAction::ToggleMapPicker, cx);
                        true
                    }
                    "p" | "P" if ctrl => {
                        this.map3d_action(Map3dAction::ToggleMapPicker, cx);
                        true
                    }
                    "p" | "P" | "0" => {
                        this.map3d_action(Map3dAction::JumpToPlayer(game), cx);
                        true
                    }
                    "c" | "C" if !ctrl => {
                        if shift {
                            this.map3d_action(Map3dAction::ToggleCutBottom(game), cx);
                        } else {
                            this.map3d_action(Map3dAction::ToggleCutTop(game), cx);
                        }
                        true
                    }
                    "b" | "B" if !ctrl => {
                        this.map3d_action(Map3dAction::ToggleCutBottom(game), cx);
                        true
                    }
                    "t" | "T" if !ctrl && !alt => {
                        this.map3d_action(Map3dAction::ToggleLayer(MapLayers::REGIONS), cx);
                        true
                    }
                    "[" | "pagedown" if !shift => {
                        this.map3d_action(Map3dAction::NudgeCutTop(game, -step), cx);
                        true
                    }
                    "]" | "pageup" if !shift => {
                        this.map3d_action(Map3dAction::NudgeCutTop(game, step), cx);
                        true
                    }
                    "{" => {
                        this.map3d_action(Map3dAction::NudgeCutBottom(game, -step), cx);
                        true
                    }
                    "}" => {
                        this.map3d_action(Map3dAction::NudgeCutBottom(game, step), cx);
                        true
                    }
                    "[" | "pagedown" if shift => {
                        this.map3d_action(Map3dAction::NudgeCutBottom(game, -step), cx);
                        true
                    }
                    "]" | "pageup" if shift => {
                        this.map3d_action(Map3dAction::NudgeCutBottom(game, step), cx);
                        true
                    }
                    "\\" => {
                        this.map3d_action(Map3dAction::ResetCuts, cx);
                        true
                    }
                    "home" => {
                        this.map3d_action(Map3dAction::FitCamera, cx);
                        true
                    }
                    "." | "period" | "decimal" | "f" | "F" => {
                        this.map3d_action(Map3dAction::FrameSelected(game), cx);
                        true
                    }
                    "+" | "=" | "add" | "plus" => {
                        let target = game_to_view(this.maps.map3d.camera.target);
                        this.maps.map3d.zoom_about(target, 0.8);
                        true
                    }
                    "-" | "subtract" | "minus" => {
                        let target = game_to_view(this.maps.map3d.camera.target);
                        this.maps.map3d.zoom_about(target, 1.25);
                        true
                    }
                    "5" => {
                        this.map3d_action(Map3dAction::ToggleOrtho, cx);
                        true
                    }
                    "1" => {
                        this.maps.map3d.camera.set_view(if ctrl {
                            View::Back
                        } else {
                            View::Front
                        });
                        true
                    }
                    "3" => {
                        this.maps.map3d.camera.set_view(if ctrl {
                            View::Left
                        } else {
                            View::Right
                        });
                        true
                    }
                    "7" => {
                        this.maps.map3d.camera.set_view(if ctrl {
                            View::Bottom
                        } else {
                            View::Top
                        });
                        true
                    }
                    _ => false,
                };
                if handled {
                    this.maps.map3d.mark_moved();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    this.maps.map3d.focus_in(window, cx);
                    if e.click_count >= 2 {
                        this.maps.map3d.drag = None;
                        this.maps.map3d.press = None;
                        this.map3d_center_on_cursor(e.position, &click_scene);
                        cx.notify();
                        return;
                    }
                    let kind = if e.modifiers.control {
                        MapDrag::Zoom
                    } else if e.modifiers.shift {
                        MapDrag::Pan
                    } else {
                        MapDrag::Orbit
                    };
                    this.maps.map3d.drag = Some((e.position, kind));
                    this.maps.map3d.press = Some((e.position, false));
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    if this.workspaces.pan.is_some() {
                        return;
                    }
                    this.maps.map3d.focus_in(window, cx);
                    let kind = if e.modifiers.control {
                        MapDrag::Zoom
                    } else if e.modifiers.shift {
                        MapDrag::Pan
                    } else {
                        MapDrag::Orbit
                    };
                    this.maps.map3d.drag = Some((e.position, kind));
                    this.maps.map3d.pan_hold =
                        e.modifiers.shift.then(|| (e.position, Instant::now()));
                    this.maps.map3d.press = None;
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseUpEvent, _, cx| {
                    if this.map3d_camera_drop(cx) {
                        cx.notify();
                        return;
                    }
                    let drag = this.maps.map3d.drag.take();
                    this.maps.map3d.pan_hold = None;
                    let press = this.maps.map3d.press.take();
                    match drag {
                        Some((_, MapDrag::Axis(axis, false))) => this.maps.map3d.snap_axis(axis),
                        // A non-drag click selects a trigger if on an edge, otherwise clears selection.
                        Some((_, MapDrag::Orbit)) if matches!(press, Some((_, false))) => {
                            let picked = if this.maps.map3d.layers.has(MapLayers::REGIONS) {
                                let b = *this.maps.map3d.bounds.borrow();
                                let w = f32::from(b.size.width);
                                let h = f32::from(b.size.height);
                                if w > 16.0 && h > 16.0 {
                                    let vp = this.maps.map3d.camera.view_proj(w / h);
                                    let cx_px = f32::from(e.position.x - b.origin.x);
                                    let cy_px = f32::from(e.position.y - b.origin.y);
                                    up_scene.pick_region_edge(vp, [w, h], [cx_px, cy_px], 9.0)
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            if let Some(index) = picked {
                                this.map3d_action(
                                    Map3dAction::Select(
                                        game,
                                        Some(Map3dSelection::Region {
                                            map_id: up_scene.map_id.clone(),
                                            index,
                                        }),
                                    ),
                                    cx,
                                );
                            } else {
                                this.map3d_action(Map3dAction::Select(game, None), cx);
                            }
                        }
                        _ => {}
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| {
                    this.maps.map3d.drag = None;
                    this.maps.map3d.pan_hold = None;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if this.maps.map3d.camera_drag.is_some() {
                    if e.pressed_button.is_none() {
                        this.map3d_camera_drop(cx);
                        cx.notify();
                    } else if this.map3d_camera_drag_move(e.position) {
                        cx.notify();
                    }
                    return;
                }
                if this.workspaces.pan.is_some() || this.workspaces.drag.is_some() {
                    this.maps.map3d.cancel_drag();
                    return;
                }
                if this.maps.map3d.drag.is_some() {
                    if this.map3d_drag_move(e) {
                        cx.notify();
                    }
                    return;
                }
                if !this.maps.map3d.layers.has(MapLayers::REGIONS)
                    || this.maps.map3d.hovered_pin.is_some()
                    || this.maps.map3d.map_picker_open
                    || this.maps.map3d.show_help
                {
                    if this.maps.map3d.hovered_region.take().is_some() {
                        cx.notify();
                    }
                    return;
                }
                let b = *this.maps.map3d.bounds.borrow();
                let w = f32::from(b.size.width);
                let h = f32::from(b.size.height);
                if w <= 16.0 || h <= 16.0 {
                    return;
                }
                let local_x = f32::from(e.position.x - b.origin.x);
                let local_y = f32::from(e.position.y - b.origin.y);
                let vp = this.maps.map3d.camera.view_proj(w / h);
                let hit = move_scene.pick_region_edge(vp, [w, h], [local_x, local_y], 9.0);
                let next = hit.map(|idx| (idx, point(px(local_x), px(local_y))));
                if this.maps.map3d.hovered_region != next {
                    this.maps.map3d.hovered_region = next;
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                this.map3d_scroll(e, &scroll_scene);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(view_canvas)
            .children(highlight_overlay)
            .children({
                // Project tracked 2D map places & live player position onto screen space.
                let b = *self.maps.map3d.bounds.borrow();
                let w = f32::from(b.size.width);
                let h = f32::from(b.size.height);
                let mut pins: Vec<AnyElement> = Vec::new();
                let show_labels = self.maps.map3d.show_labels;
                let hovered_pin = self.maps.map3d.hovered_pin.clone();
                if w > 16.0 && h > 16.0 {
                    let vp = camera.view_proj(w / h);
                    let project = |p: [f32; 3]| -> Option<(f32, f32)> {
                        let c = vp.x_axis * p[0] + vp.y_axis * p[1] + vp.z_axis * p[2] + vp.w_axis;
                        if c.w <= 0.01 {
                            return None;
                        }
                        let nx = c.x / c.w;
                        let ny = c.y / c.w;
                        let nz = c.z / c.w;
                        if !(0.0..=1.0).contains(&nz) || nx.abs() > 1.02 || ny.abs() > 1.02 {
                            return None;
                        }
                        let sx = (nx * 0.5 + 0.5) * w;
                        let sy = (0.5 - ny * 0.5) * h;
                        Some((sx, sy))
                    };
                    // Screen-space collision tracker for floating labels above pins.
                    let mut label_boxes: Vec<(f32, f32, f32, f32)> = Vec::new();
                    let mut floating_tags: Vec<AnyElement> = Vec::new();
                    let mut push_tag = |sx: f32,
                                        sy: f32,
                                        text: &str,
                                        accent_hex: u32,
                                        force: bool| {
                        let est_w = (text.chars().count() as f32 * 6.4 + 12.0).clamp(36.0, 220.0);
                        let tag_h = 18.0f32;
                        let x0 = (sx - est_w * 0.5).clamp(4.0, (w - est_w - 4.0).max(4.0));
                        let y0 = (sy - 24.0).clamp(4.0, (h - tag_h - 4.0).max(4.0));
                        let x1 = x0 + est_w;
                        let y1 = y0 + tag_h;
                        if !force
                            && label_boxes.iter().any(|&(bx0, by0, bx1, by1)| {
                                x0 < bx1 + 2.0 && x1 + 2.0 > bx0 && y0 < by1 + 2.0 && y1 + 2.0 > by0
                            })
                        {
                            return;
                        }
                        label_boxes.push((x0, y0, x1, y1));
                        floating_tags.push(
                            div()
                                .absolute()
                                .left(px(x0))
                                .top(px(y0))
                                .px(px(5.0))
                                .py(px(1.5))
                                .rounded(px(3.0))
                                .bg(rgba(if force { 0x111114ee } else { 0x111114c4 }))
                                .border_1()
                                .border_color(rgb(if force { accent_hex } else { BORDER }))
                                .text_size(px(10.5))
                                .text_color(rgb(if force { 0xf4f1f5 } else { 0xd0cdd6 }))
                                .whitespace_nowrap()
                                .child(text.to_owned())
                                .into_any_element(),
                        );
                    };
                    // Enemy position pins (toggleable with Enemies layer).
                    // Prioritized after tracked map places & notes so item/bonfire names win label slots.
                    for Marker3d {
                        idx,
                        name,
                        kind,
                        color,
                        done,
                        goal,
                        selected,
                        coords,
                    } in projected_markers
                    {
                        if let Some((sx, sy)) = project(coords) {
                            let pin_key = format!("map3d-pin-{idx}");
                            let hovered = hovered_pin.as_deref() == Some(pin_key.as_str());
                            let tip = format!("{name} · {kind}");
                            if hovered || selected {
                                push_tag(sx, sy, &tip, color, true);
                            } else if show_labels {
                                push_tag(sx, sy, &name, color, false);
                            }
                            let hover_id = pin_key.clone();
                            pins.push(
                                div()
                                    .id(SharedString::from(pin_key))
                                    .absolute()
                                    .left(px(sx - 5.0))
                                    .top(px(sy - 5.0))
                                    .size(px(if selected || hovered { 12.0 } else { 9.0 }))
                                    .rounded_full()
                                    .bg(rgb(if done { 0x3fb950 } else { color }))
                                    .border_1()
                                    .border_color(rgb(if selected || hovered {
                                        0xffffff
                                    } else if goal {
                                        0xf0c040
                                    } else {
                                        0x09090b
                                    }))
                                    .when(done && !selected && !hovered, |d| d.opacity(0.55))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_hover(cx.listener(move |this, is_over: &bool, _, cx| {
                                        if *is_over {
                                            this.maps.map3d.hovered_pin = Some(hover_id.clone());
                                        } else if this.maps.map3d.hovered_pin.as_deref()
                                            == Some(hover_id.as_str())
                                        {
                                            this.maps.map3d.hovered_pin = None;
                                        }
                                        cx.notify();
                                    }))
                                    .tooltip(move |window, cx| {
                                        gpui::component::tooltip::Tooltip::new(tip.clone())
                                            .build(window, cx)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.map_action(
                                            super::super::map::MapAction::Select(
                                                game,
                                                Some(idx),
                                                false,
                                            ),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .into_any_element(),
                            );
                        }
                    }
                    if layers.has(MapLayers::ENEMIES) {
                        let cam_eye = game_to_view(camera.target);
                        let mut ordered: Vec<(usize, bool, f32)> = scene
                            .enemies
                            .iter()
                            .enumerate()
                            .map(|(i, e)| (i, e.is_boss, e.position.distance_squared(cam_eye)))
                            .collect();
                        ordered.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.total_cmp(&b.2)));
                        for (idx, _, _) in ordered.into_iter().take(120) {
                            let enemy = &scene.enemies[idx];
                            let pos = enemy.position + Vec3::Y * 1.4;
                            if let Some((sx, sy)) = project(pos.to_array()) {
                                let pin_key = format!("map3d-enemy-{idx}");
                                let hovered = hovered_pin.as_deref() == Some(pin_key.as_str());
                                let selected = matches!(
                                    &active_sel,
                                    Some(Map3dSelection::Enemy { map_id: m, index })
                                        if m == &scene.map_id && *index == idx
                                );
                                let sz = if selected || hovered {
                                    11.0
                                } else if enemy.is_boss {
                                    9.5
                                } else {
                                    7.5
                                };
                                let accent = if enemy.is_boss { 0xf5b83d } else { 0xe5534b };
                                let kind_str = if enemy.is_boss { "Boss" } else { "Enemy" };
                                let tip = if enemy.display_name == enemy.model_name {
                                    format!(
                                        "{} · {} ({})",
                                        enemy.display_name, kind_str, enemy.name
                                    )
                                } else {
                                    format!(
                                        "{} ({}) · {}",
                                        enemy.display_name, enemy.model_name, kind_str
                                    )
                                };
                                if hovered || selected {
                                    push_tag(sx, sy, &tip, accent, true);
                                } else if show_labels {
                                    push_tag(sx, sy, &enemy.display_name, accent, false);
                                }
                                let sel_map = scene.map_id.clone();
                                let hover_id = pin_key.clone();
                                pins.push(
                                    div()
                                        .id(SharedString::from(pin_key))
                                        .absolute()
                                        .left(px(sx - sz * 0.5))
                                        .top(px(sy - sz * 0.5))
                                        .size(px(sz))
                                        .rounded_full()
                                        .bg(rgb(accent))
                                        .border_1()
                                        .border_color(rgb(if selected || hovered {
                                            0xffffff
                                        } else {
                                            0x160a0a
                                        }))
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_hover(cx.listener(
                                            move |this, is_over: &bool, _, cx| {
                                                if *is_over {
                                                    this.maps.map3d.hovered_pin =
                                                        Some(hover_id.clone());
                                                } else if this.maps.map3d.hovered_pin.as_deref()
                                                    == Some(hover_id.as_str())
                                                {
                                                    this.maps.map3d.hovered_pin = None;
                                                }
                                                cx.notify();
                                            },
                                        ))
                                        .tooltip(move |window, cx| {
                                            gpui::component::tooltip::Tooltip::new(tip.clone())
                                                .build(window, cx)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.map3d_action(
                                                Map3dAction::Select(
                                                    game,
                                                    Some(Map3dSelection::Enemy {
                                                        map_id: sel_map.clone(),
                                                        index: idx,
                                                    }),
                                                ),
                                                cx,
                                            );
                                        }))
                                        .into_any_element(),
                                );
                            }
                        }
                    }
                    // Trigger / Region pins (toggleable with Triggers layer).
                    if layers.has(MapLayers::REGIONS) {
                        let cam_eye = game_to_view(camera.target);
                        let mut ordered: Vec<(usize, f32)> = scene
                            .regions
                            .iter()
                            .enumerate()
                            .map(|(i, r)| (i, r.position.distance_squared(cam_eye)))
                            .collect();
                        ordered.sort_by(|a, b| a.1.total_cmp(&b.1));
                        for (idx, _) in ordered.into_iter().take(90) {
                            let reg = &scene.regions[idx];
                            if let Some((sx, sy)) = project(reg.position.to_array()) {
                                let pin_key = format!("map3d-reg-{idx}");
                                let hovered = hovered_pin.as_deref() == Some(pin_key.as_str());
                                let selected = matches!(
                                    &active_sel,
                                    Some(Map3dSelection::Region { map_id: m, index })
                                        if m == &scene.map_id && *index == idx
                                );
                                let sz = if selected || hovered { 10.0 } else { 7.5 };
                                let accent = reg.kind.rgb_hex();
                                let short_name = if reg.name.is_empty() {
                                    format!("{} #{idx}", reg.kind.label())
                                } else {
                                    reg.name.clone()
                                };
                                let label_name = format!("{short_name} · {}", reg.kind.label());
                                if hovered || selected {
                                    push_tag(sx, sy, &label_name, accent, true);
                                } else if show_labels && reg.kind != RegionKind::Environment {
                                    push_tag(sx, sy, &short_name, accent, false);
                                }
                                let sel_map = scene.map_id.clone();
                                let hover_id = pin_key.clone();
                                pins.push(
                                    div()
                                        .id(SharedString::from(pin_key))
                                        .absolute()
                                        .left(px(sx - sz * 0.5))
                                        .top(px(sy - sz * 0.5))
                                        .size(px(sz))
                                        .rounded(px(2.0))
                                        .bg(rgb(accent))
                                        .border_1()
                                        .border_color(rgb(if selected || hovered {
                                            0xffffff
                                        } else {
                                            0x090c10
                                        }))
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_hover(cx.listener(
                                            move |this, is_over: &bool, _, cx| {
                                                if *is_over {
                                                    this.maps.map3d.hovered_pin =
                                                        Some(hover_id.clone());
                                                } else if this.maps.map3d.hovered_pin.as_deref()
                                                    == Some(hover_id.as_str())
                                                {
                                                    this.maps.map3d.hovered_pin = None;
                                                }
                                                cx.notify();
                                            },
                                        ))
                                        .tooltip(move |window, cx| {
                                            gpui::component::tooltip::Tooltip::new(
                                                label_name.clone(),
                                            )
                                            .build(window, cx)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.map3d_action(
                                                Map3dAction::Select(
                                                    game,
                                                    Some(Map3dSelection::Region {
                                                        map_id: sel_map.clone(),
                                                        index: idx,
                                                    }),
                                                ),
                                                cx,
                                            );
                                        }))
                                        .into_any_element(),
                                );
                            }
                        }
                    }
                    // Saved location-referenced notes on this map.
                    for (idx, note) in note_pins.into_iter().enumerate() {
                        let p = [
                            note.coordinates[0] as f32,
                            note.coordinates[1] as f32,
                            note.coordinates[2] as f32,
                        ];
                        if let Some((sx, sy)) = project(p) {
                            let pin_key = format!("map3d-note-{idx}");
                            let hovered = hovered_pin.as_deref() == Some(pin_key.as_str());
                            let sz = if note.selected || hovered { 12.0 } else { 9.5 };
                            let tip = if note.preview.is_empty() {
                                format!("{} · Note", note.label)
                            } else {
                                format!("{} — {}", note.label, note.preview)
                            };
                            if hovered || note.selected {
                                push_tag(sx, sy, &tip, 0xf0c27a, true);
                            } else if show_labels {
                                push_tag(sx, sy, &note.label, 0xf0c27a, false);
                            }
                            let sel_map = scene.map_id.clone();
                            let coords = note.coordinates;
                            let lbl = note.label;
                            let hover_id = pin_key.clone();
                            pins.push(
                                div()
                                    .id(SharedString::from(pin_key))
                                    .absolute()
                                    .left(px(sx - sz * 0.5))
                                    .top(px(sy - sz * 0.5))
                                    .size(px(sz))
                                    .rounded(px(2.5))
                                    .bg(rgb(0xf0c27a))
                                    .border_1()
                                    .border_color(rgb(if note.selected || hovered {
                                        0xffffff
                                    } else {
                                        0x1a1408
                                    }))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_hover(cx.listener(move |this, is_over: &bool, _, cx| {
                                        if *is_over {
                                            this.maps.map3d.hovered_pin = Some(hover_id.clone());
                                        } else if this.maps.map3d.hovered_pin.as_deref()
                                            == Some(hover_id.as_str())
                                        {
                                            this.maps.map3d.hovered_pin = None;
                                        }
                                        cx.notify();
                                    }))
                                    .tooltip(move |window, cx| {
                                        gpui::component::tooltip::Tooltip::new(tip.clone())
                                            .build(window, cx)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.map3d_action(
                                            Map3dAction::Select(
                                                game,
                                                Some(Map3dSelection::Note {
                                                    map_id: sel_map.clone(),
                                                    coordinates: coords,
                                                    label: lbl.clone(),
                                                }),
                                            ),
                                            cx,
                                        );
                                    }))
                                    .into_any_element(),
                            );
                        }
                    }
                    pins.extend(floating_tags);
                    if let Some(p) = live_player
                        && let Some((sx, sy)) = project(p)
                    {
                        pins.push(
                            div()
                                .id("map3d-live-player-halo")
                                .absolute()
                                .left(px(sx - 13.0))
                                .top(px(sy - 13.0))
                                .size(px(26.0))
                                .rounded_full()
                                .bg(rgba(0x58a6ff44))
                                .into_any_element(),
                        );
                        pins.push(
                            div()
                                .id("map3d-live-player")
                                .absolute()
                                .left(px(sx - 6.5))
                                .top(px(sy - 6.5))
                                .size(px(13.0))
                                .rounded_full()
                                .bg(rgb(0x58a6ff))
                                .border_2()
                                .border_color(rgb(0xffffff))
                                .into_any_element(),
                        );
                        pins.push(
                            div()
                                .id("map3d-live-player-label")
                                .absolute()
                                .left(px((sx - 18.0).clamp(4.0, (w - 40.0).max(4.0))))
                                .top(px((sy - 29.0).clamp(4.0, (h - 22.0).max(4.0))))
                                .px(px(6.0))
                                .py(px(1.5))
                                .rounded(px(3.0))
                                .bg(rgba(0x111114ee))
                                .border_1()
                                .border_color(rgb(0x58a6ff))
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xffffff))
                                .child("You")
                                .into_any_element(),
                        );
                    }
                    if let Some(scene) = &camera_scene {
                        pins.extend(self.map3d_camera_layer(scene, vp, w, h, cx));
                    }
                }
                pins
            })
            .children(
                camera_scene
                    .as_ref()
                    .and_then(|scene| self.map3d_camera_controls(scene, cx)),
            )
            .child(self.map3d_viewport_toolbar(game, cx))
            .child(self.map3d_navigation_gizmo(game, has_live_player, cx))
            .children((cut_top.is_some() || cut_bottom.is_some()).then(|| {
                row()
                    .absolute()
                    .bottom_2()
                    .right_2()
                    .gap_2()
                    .items_center()
                    .px_2()
                    .py_1()
                    .rounded(px(4.))
                    .bg(rgba(0x111114dd))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(cut_top.map(|y| {
                        row()
                            .gap_1()
                            .items_center()
                            .child(muted(format!("Ceiling ≤ {y:.1}m")).text_size(px(11.)))
                            .child(
                                self.button(
                                    "map3d-cut-top-down",
                                    "−",
                                    Action::Map3d(Map3dAction::NudgeCutTop(game, -SLICE_STEP)),
                                    true,
                                    cx,
                                )
                                .xsmall()
                                .ghost()
                                .tooltip("Lower ceiling cut · ["),
                            )
                            .child(
                                self.button(
                                    "map3d-cut-top-up",
                                    "+",
                                    Action::Map3d(Map3dAction::NudgeCutTop(game, SLICE_STEP)),
                                    true,
                                    cx,
                                )
                                .xsmall()
                                .ghost()
                                .tooltip("Raise ceiling cut · ]"),
                            )
                    }))
                    .children(cut_bottom.map(|y| {
                        row()
                            .gap_1()
                            .items_center()
                            .child(muted(format!("Floor ≥ {y:.1}m")).text_size(px(11.)))
                            .child(
                                self.button(
                                    "map3d-cut-bot-down",
                                    "−",
                                    Action::Map3d(Map3dAction::NudgeCutBottom(game, -SLICE_STEP)),
                                    true,
                                    cx,
                                )
                                .xsmall()
                                .ghost()
                                .tooltip("Lower floor cut · Shift+["),
                            )
                            .child(
                                self.button(
                                    "map3d-cut-bot-up",
                                    "+",
                                    Action::Map3d(Map3dAction::NudgeCutBottom(game, SLICE_STEP)),
                                    true,
                                    cx,
                                )
                                .xsmall()
                                .ghost()
                                .tooltip("Raise floor cut · Shift+]"),
                            )
                    }))
                    .child(
                        self.button(
                            "map3d-cut-reset",
                            "Reset",
                            Action::Map3d(Map3dAction::ResetCuts),
                            true,
                            cx,
                        )
                        .xsmall()
                        .ghost()
                        .tooltip("Clear ceiling and floor cuts · \\"),
                    )
            }))
            .child(
                div()
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .px_2()
                    .py_1()
                    .rounded(px(4.))
                    .bg(rgba(0x111114cc))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(muted(readout).text_size(px(11.))),
            )
            .children(render_error.map(|err| {
                let danger = Theme::global(cx).danger;
                let banner = row()
                    .gap_2()
                    .items_center()
                    .max_w(px(560.))
                    .px_3()
                    .py_2()
                    .rounded(px(6.))
                    .bg(rgba(0x111114ee))
                    .border_1()
                    .border_color(danger)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        label(format!("3D render failed: {err}"))
                            .text_size(px(12.))
                            .text_color(danger)
                            .flex_1(),
                    )
                    .child(
                        self.button(
                            "map3d-retry-render",
                            "Retry",
                            Action::Map3d(Map3dAction::RetryRender),
                            true,
                            cx,
                        )
                        .xsmall(),
                    );
                if has_rendered_image {
                    div()
                        .absolute()
                        .top(px(48.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(banner)
                } else {
                    column()
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .child(banner)
                }
            }))
            .children(region_hover_callout)
            .children(self.map3d_help_overlay(cx))
            .children(picker_overlay)
            .into_any_element()
    }
}

/// The attached player's coordinates while they stand in the shown map.
fn live_player_coords(
    player: &Option<veyveytool_core::maps::tracking::PlayerPosition>,
    map: Option<[u8; 4]>,
) -> Option<[f32; 3]> {
    let p = player.as_ref()?;
    let target = map?;
    (p.map == target || (p.map[0] == target[0] && p.map[1] == target[1])).then_some(p.coords)
}
