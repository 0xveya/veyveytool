use super::*;
use veyveytool_inspector::map3d::MapLoadStats;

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

enum ResolvedMap3dScene {
    Empty(AnyElement),
    Ready {
        scene_id: u64,
        scene: Arc<MapScene>,
        picker_overlay: Option<AnyElement>,
        full_res: bool,
        attached_player: Option<veyveytool_core::maps::tracking::PlayerPosition>,
    },
}

#[derive(Debug, PartialEq)]
enum Map3dKeyCommand {
    Action(Map3dAction),
    ZoomFactor(f32),
    SetView(View),
}

fn drag_kind_for_modifiers(modifiers: gpui::Modifiers) -> MapDrag {
    if modifiers.control {
        MapDrag::Zoom
    } else if modifiers.shift {
        MapDrag::Pan
    } else {
        MapDrag::Orbit
    }
}

/// Projects a 3D world point through `vp` into viewport pixel coordinates,
/// returning `None` when behind the camera or outside the clip bounds.
fn project_world_point(vp: Mat4, viewport: [f32; 2], p: [f32; 3]) -> Option<(f32, f32)> {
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
    let sx = (nx * 0.5 + 0.5) * viewport[0];
    let sy = (0.5 - ny * 0.5) * viewport[1];
    Some((sx, sy))
}

/// Screen-space collision tracker for floating pin labels above 3D markers.
struct LabelPlacer {
    viewport: [f32; 2],
    boxes: Vec<(f32, f32, f32, f32)>,
}

impl LabelPlacer {
    fn new(viewport: [f32; 2]) -> Self {
        Self {
            viewport,
            boxes: Vec::new(),
        }
    }

    /// Computes clamped `(x0, y0)` for a floating label or returns `None` when
    /// an existing label overlaps and `force` is false.
    fn place(&mut self, sx: f32, sy: f32, text: &str, force: bool) -> Option<(f32, f32)> {
        let est_w = (text.chars().count() as f32 * 6.4 + 12.0).clamp(36.0, 220.0);
        let tag_h = 18.0f32;
        let x0 = (sx - est_w * 0.5).clamp(4.0, (self.viewport[0] - est_w - 4.0).max(4.0));
        let y0 = (sy - 24.0).clamp(4.0, (self.viewport[1] - tag_h - 4.0).max(4.0));
        let x1 = x0 + est_w;
        let y1 = y0 + tag_h;
        if !force
            && self.boxes.iter().any(|&(bx0, by0, bx1, by1)| {
                x0 < bx1 + 2.0 && x1 + 2.0 > bx0 && y0 < by1 + 2.0 && y1 + 2.0 > by0
            })
        {
            return None;
        }
        self.boxes.push((x0, y0, x1, y1));
        Some((x0, y0))
    }
}

/// Computes the clamped top-left position for the trigger hover callout.
fn region_callout_position(cursor: [f32; 2], viewport: [f32; 2]) -> (f32, f32) {
    let w = viewport[0].max(320.0);
    let h = viewport[1].max(200.0);
    let est_w = 240.0f32;
    let est_h = 46.0f32;
    let lx = (cursor[0] + 14.0).min((w - est_w - 8.0).max(8.0));
    let ly = (cursor[1] - 10.0).clamp(8.0, (h - est_h - 8.0).max(8.0));
    (lx, ly)
}

fn format_map3d_readout(
    shading: MapShading,
    load_stats: &MapLoadStats,
    full_res: bool,
    render_stats: MapRenderStats,
) -> String {
    format!(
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
    )
}

/// Maps a 3D map viewport keystroke to a viewport command.
fn map3d_key_command(
    key: &str,
    ctrl: bool,
    shift: bool,
    alt: bool,
    picker_open: bool,
    help_open: bool,
    game: Game,
) -> Option<Map3dKeyCommand> {
    let step = if alt {
        SLICE_STEP_COARSE
    } else if ctrl {
        SLICE_STEP_FINE
    } else {
        SLICE_STEP
    };
    let cmd = match key.trim_start_matches("numpad") {
        "escape" if picker_open => Map3dKeyCommand::Action(Map3dAction::CloseMapPicker),
        "escape" if help_open => Map3dKeyCommand::Action(Map3dAction::CloseHelp),
        "?" | "f1" => Map3dKeyCommand::Action(Map3dAction::ToggleHelp),
        "/" if shift => Map3dKeyCommand::Action(Map3dAction::ToggleHelp),
        "h" | "H" if !ctrl && !alt => Map3dKeyCommand::Action(Map3dAction::ToggleHelp),
        "m" | "M" if !ctrl && !alt => Map3dKeyCommand::Action(Map3dAction::ToggleMapPicker),
        "p" | "P" if ctrl => Map3dKeyCommand::Action(Map3dAction::ToggleMapPicker),
        "p" | "P" | "0" => Map3dKeyCommand::Action(Map3dAction::JumpToPlayer(game)),
        "c" | "C" if !ctrl => Map3dKeyCommand::Action(if shift {
            Map3dAction::ToggleCutBottom(game)
        } else {
            Map3dAction::ToggleCutTop(game)
        }),
        "b" | "B" if !ctrl => Map3dKeyCommand::Action(Map3dAction::ToggleCutBottom(game)),
        "t" | "T" if !ctrl && !alt => {
            Map3dKeyCommand::Action(Map3dAction::ToggleLayer(MapLayers::REGIONS))
        }
        "[" | "pagedown" if !shift => {
            Map3dKeyCommand::Action(Map3dAction::NudgeCutTop(game, -step))
        }
        "]" | "pageup" if !shift => Map3dKeyCommand::Action(Map3dAction::NudgeCutTop(game, step)),
        "{" => Map3dKeyCommand::Action(Map3dAction::NudgeCutBottom(game, -step)),
        "}" => Map3dKeyCommand::Action(Map3dAction::NudgeCutBottom(game, step)),
        "[" | "pagedown" if shift => {
            Map3dKeyCommand::Action(Map3dAction::NudgeCutBottom(game, -step))
        }
        "]" | "pageup" if shift => Map3dKeyCommand::Action(Map3dAction::NudgeCutBottom(game, step)),
        "\\" => Map3dKeyCommand::Action(Map3dAction::ResetCuts),
        "home" => Map3dKeyCommand::Action(Map3dAction::FitCamera),
        "." | "period" | "decimal" | "f" | "F" => {
            Map3dKeyCommand::Action(Map3dAction::FrameSelected(game))
        }
        "+" | "=" | "add" | "plus" => Map3dKeyCommand::ZoomFactor(0.8),
        "-" | "subtract" | "minus" => Map3dKeyCommand::ZoomFactor(1.25),
        "5" => Map3dKeyCommand::Action(Map3dAction::ToggleOrtho),
        "1" => Map3dKeyCommand::SetView(if ctrl { View::Back } else { View::Front }),
        "3" => Map3dKeyCommand::SetView(if ctrl { View::Left } else { View::Right }),
        "7" => Map3dKeyCommand::SetView(if ctrl { View::Bottom } else { View::Top }),
        _ => return None,
    };
    Some(cmd)
}

fn floating_label_element(
    x0: f32,
    y0: f32,
    text: &str,
    accent_hex: u32,
    force: bool,
) -> AnyElement {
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
        .into_any_element()
}

impl Desktop {
    pub(in crate::app) fn map3d_canvas(
        &mut self,
        game: Game,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (scene_id, scene, picker_overlay, full_res, attached_player) =
            match self.resolve_map3d_scene(game, window, cx) {
                ResolvedMap3dScene::Empty(el) => return el,
                ResolvedMap3dScene::Ready {
                    scene_id,
                    scene,
                    picker_overlay,
                    full_res,
                    attached_player,
                } => (scene_id, scene, picker_overlay, full_res, attached_player),
            };

        self.map3d_tick_edge_pan(window);

        let camera = self.maps.map3d.camera;
        let cut_top = self.maps.map3d.cut_top;
        let cut_bottom = self.maps.map3d.cut_bottom;
        let layers = self.maps.map3d.layers;
        let shading = self.maps.map3d.shading;
        let map_bytes = parse_map_id_bytes(&scene.map_id);
        let active_sel = self.maps.map3d.selected.clone();

        let projected_markers = self.collect_map3d_markers(game, map_bytes);
        let note_pins = self.collect_map3d_note_pins(game, &scene.map_id, &active_sel);
        let live_player = live_player_coords(&attached_player, map_bytes);
        let camera_scene = self.map3d_camera_scene(game, live_player);
        let has_live_player = attached_player.is_some();

        let (render_stats, render_error, has_rendered_image) = {
            let shown = self.maps.map3d.presentation.borrow();
            (
                shown.stats,
                shown
                    .error
                    .clone()
                    .or_else(|| self.maps.map3d.pipeline.error()),
                shown.image.is_some(),
            )
        };
        let readout = format_map3d_readout(shading, &scene.stats, full_res, render_stats);

        let view_canvas = self.map3d_render_canvas(scene_id, scene.clone());
        let highlight_overlay =
            self.map3d_region_highlight_overlay(&scene, camera, layers, &active_sel);
        let region_hover_callout = self.map3d_region_hover_callout(&scene, layers);
        let pins = self.map3d_projected_pins(
            game,
            &scene,
            camera,
            layers,
            &active_sel,
            projected_markers,
            note_pins,
            live_player,
            camera_scene.as_ref(),
            cx,
        );

        let scroll_scene = scene.clone();
        let click_scene = scene.clone();
        let move_scene = scene.clone();
        let up_scene = scene.clone();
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
                this.map3d_handle_key_down(game, e, cx);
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
                    let kind = drag_kind_for_modifiers(e.modifiers);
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
                    let kind = drag_kind_for_modifiers(e.modifiers);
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
                    this.map3d_handle_left_up(game, e, &up_scene, cx);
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
                this.map3d_handle_mouse_move(e, &move_scene, cx);
            }))
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                this.map3d_scroll(e, &scroll_scene);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(view_canvas)
            .children(highlight_overlay)
            .children(pins)
            .children(
                camera_scene
                    .as_ref()
                    .and_then(|scene| self.map3d_camera_controls(scene, cx)),
            )
            .child(self.map3d_viewport_toolbar(game, cx))
            .child(self.map3d_navigation_gizmo(game, has_live_player, cx))
            .children(self.map3d_cut_bar(game, cut_top, cut_bottom, cx))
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
            .children(self.map3d_render_error_overlay(render_error, has_rendered_image, cx))
            .children(region_hover_callout)
            .children(self.map3d_help_overlay(cx))
            .children(picker_overlay)
            .into_any_element()
    }

    fn resolve_map3d_scene(
        &mut self,
        game: Game,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ResolvedMap3dScene {
        let Some(title) = game_to_title(game) else {
            return ResolvedMap3dScene::Empty(
                column()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(muted("3D map view is not available for this game."))
                    .into_any_element(),
            );
        };
        self.ensure_catalog_for(title, cx);
        self.ensure_map3d_navigation(cx);
        let Some(catalog) = self.inspector_catalog_arc(title) else {
            return ResolvedMap3dScene::Empty(
                column()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(muted(format!("Reading {}…", title.label())))
                    .into_any_element(),
            );
        };
        let maps = catalog.maps();
        if maps.is_empty() {
            return ResolvedMap3dScene::Empty(
                column()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(muted("No MSB maps found in this game installation."))
                    .into_any_element(),
            );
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
        let Some((scene_id, scene)) = self.ensure_map3d_scene(title, &map_id, cx) else {
            let status = match self.maps.map3d.scenes.get(&scene_key) {
                Some(SceneLoad::Failed(err)) => format!("Failed to load {map_id}: {err}"),
                _ => format!("Unpacking {map_id}…"),
            };
            return ResolvedMap3dScene::Empty(
                div()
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
                    .into_any_element(),
            );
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
            self.maps.map3d.camera_for = Some((title, map_id));
        }

        ResolvedMap3dScene::Ready {
            scene_id,
            scene,
            picker_overlay,
            full_res,
            attached_player,
        }
    }

    fn collect_map3d_markers(&mut self, game: Game, map_bytes: Option<[u8; 4]>) -> Vec<Marker3d> {
        let mut projected_markers = Vec::new();
        if !self.maps.map3d.show_markers {
            return projected_markers;
        }
        let Some(target_map) = map_bytes else {
            return projected_markers;
        };
        let Some(geometry) = self.geometry(game) else {
            return projected_markers;
        };
        let visible = self.visible_places(game, &geometry);
        let visible_set: std::collections::HashSet<usize> = visible.into_iter().collect();
        let selected_place = self.map_view(game).selected;
        for &(place_idx, ref dest) in &geometry.anchors {
            if !visible_set.contains(&place_idx) || dest.map != Some(target_map) {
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
            projected_markers.push(Marker3d {
                idx: place_idx,
                name: place.name.clone(),
                kind: place.kind.clone(),
                color: super::super::map::tint(place.icon),
                done,
                goal,
                selected: selected_place == Some(place_idx),
                coords: [coords[0] as f32, coords[1] as f32, coords[2] as f32],
            });
        }
        projected_markers
    }

    fn collect_map3d_note_pins(
        &self,
        game: Game,
        scene_map_id: &str,
        active_sel: &Option<Map3dSelection>,
    ) -> Vec<NotePin3d> {
        let mut note_pins = Vec::new();
        if !self.maps.map3d.show_markers {
            return note_pins;
        }
        let edition = veyveytool_core::maps::GameEdition::from(game);
        let Some(instance) = self.maps.instances.active(edition) else {
            return note_pins;
        };
        for note in &instance.notes {
            let veyveytool_core::maps::AnnotationTarget::Position { position } = &note.target
            else {
                continue;
            };
            if position.space_id != scene_map_id {
                continue;
            }
            let title_label = if note.label.is_empty() {
                format!(
                    "{:.1}, {:.1}, {:.1}",
                    position.coordinates[0], position.coordinates[1], position.coordinates[2]
                )
            } else {
                note.label.clone()
            };
            let preview = note.note.lines().next().unwrap_or_default().to_string();
            let selected = matches!(
                active_sel,
                Some(Map3dSelection::Note {
                    map_id: m,
                    coordinates: c,
                    ..
                }) if m == scene_map_id && *c == position.coordinates
            );
            note_pins.push(NotePin3d {
                coordinates: position.coordinates,
                label: title_label,
                preview,
                selected,
            });
        }
        note_pins
    }

    fn map3d_render_canvas(&self, scene_id: u64, paint_scene: Arc<MapScene>) -> AnyElement {
        let camera = self.maps.map3d.camera;
        let cut_top = self.maps.map3d.cut_top;
        let cut_bottom = self.maps.map3d.cut_bottom;
        let layers = self.maps.map3d.layers;
        let shading = self.maps.map3d.shading;
        let pipeline = self.maps.map3d.pipeline.clone();
        let presentation = self.maps.map3d.presentation.clone();
        let painted_bounds = self.maps.map3d.bounds.clone();
        let moved_at = self.maps.map3d.moved_at.clone();

        canvas(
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
                let w = ((f32::from(bounds.size.width) * scale).min(MAX_MAP_FRAME[0])) as u32;
                let h = ((f32::from(bounds.size.height) * scale).min(MAX_MAP_FRAME[1])) as u32;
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
        .size_full()
        .into_any_element()
    }

    fn map3d_region_highlight_overlay(
        &self,
        scene: &MapScene,
        camera: Camera,
        layers: MapLayers,
        active_sel: &Option<Map3dSelection>,
    ) -> Option<AnyElement> {
        if !layers.has(MapLayers::REGIONS) {
            return None;
        }
        let hovered_idx = self.maps.map3d.hovered_region.map(|(i, _)| i).or_else(|| {
            self.maps
                .map3d
                .hovered_pin
                .as_deref()
                .and_then(|k| k.strip_prefix("map3d-reg-"))
                .and_then(|s| s.parse::<usize>().ok())
        });
        let selected_idx = match active_sel {
            Some(Map3dSelection::Region { map_id: m, index }) if m == &scene.map_id => Some(*index),
            _ => None,
        };
        if hovered_idx.is_none() && selected_idx.is_none() {
            return None;
        }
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
        if draw_list.is_empty() {
            return None;
        }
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
                                    let Some((p0, p1, _)) = project_segment(vp, [w, h], a, b)
                                    else {
                                        continue;
                                    };
                                    let a_pt = bounds.origin + point(px(p0[0]), px(p0[1]));
                                    let b_pt = bounds.origin + point(px(p1[0]), px(p1[1]));
                                    if *is_hover {
                                        let mut glow = PathBuilder::stroke(px(4.0));
                                        glow.move_to(a_pt);
                                        glow.line_to(b_pt);
                                        if let Ok(path) = glow.build() {
                                            window.paint_path(path, rgba((*hex << 8) | 0x66));
                                        }
                                    }
                                    let mut line =
                                        PathBuilder::stroke(px(if *is_hover { 2.2 } else { 2.0 }));
                                    line.move_to(a_pt);
                                    line.line_to(b_pt);
                                    if let Ok(path) = line.build() {
                                        window.paint_path(
                                            path,
                                            rgb(if *is_hover { 0xffffff } else { *hex }),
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
    }

    fn map3d_region_hover_callout(
        &self,
        scene: &MapScene,
        layers: MapLayers,
    ) -> Option<AnyElement> {
        if !layers.has(MapLayers::REGIONS)
            || self.maps.map3d.map_picker_open
            || self.maps.map3d.show_help
        {
            return None;
        }
        let (idx, cursor_local) = self.maps.map3d.hovered_region?;
        let reg = scene.regions.get(idx)?;
        let b = *self.maps.map3d.bounds.borrow();
        let (lx, ly) = region_callout_position(
            [f32::from(cursor_local.x), f32::from(cursor_local.y)],
            [f32::from(b.size.width), f32::from(b.size.height)],
        );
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
    }

    fn map3d_handle_key_down(&mut self, game: Game, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(cmd) = map3d_key_command(
            e.keystroke.key.as_str(),
            e.keystroke.modifiers.control,
            e.keystroke.modifiers.shift,
            e.keystroke.modifiers.alt,
            self.maps.map3d.map_picker_open,
            self.maps.map3d.show_help,
            game,
        ) else {
            return;
        };
        match cmd {
            Map3dKeyCommand::Action(action) => self.map3d_action(action, cx),
            Map3dKeyCommand::ZoomFactor(factor) => {
                let target = game_to_view(self.maps.map3d.camera.target);
                self.maps.map3d.zoom_about(target, factor);
            }
            Map3dKeyCommand::SetView(view) => self.maps.map3d.camera.set_view(view),
        }
        self.maps.map3d.mark_moved();
        cx.stop_propagation();
        cx.notify();
    }

    fn map3d_handle_left_up(
        &mut self,
        game: Game,
        e: &MouseUpEvent,
        scene: &MapScene,
        cx: &mut Context<Self>,
    ) {
        if self.map3d_camera_drop(cx) {
            cx.notify();
            return;
        }
        let drag = self.maps.map3d.drag.take();
        self.maps.map3d.pan_hold = None;
        let press = self.maps.map3d.press.take();
        match drag {
            Some((_, MapDrag::Axis(axis, false))) => self.maps.map3d.snap_axis(axis),
            // A non-drag click selects a trigger if on an edge, otherwise clears selection.
            Some((_, MapDrag::Orbit)) if matches!(press, Some((_, false))) => {
                let picked = self.pick_map3d_region_at(e.position, scene);
                let sel = picked.map(|index| Map3dSelection::Region {
                    map_id: scene.map_id.clone(),
                    index,
                });
                self.map3d_action(Map3dAction::Select(game, sel), cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn map3d_handle_mouse_move(
        &mut self,
        e: &MouseMoveEvent,
        scene: &MapScene,
        cx: &mut Context<Self>,
    ) {
        if self.maps.map3d.camera_drag.is_some() {
            if e.pressed_button.is_none() {
                self.map3d_camera_drop(cx);
                cx.notify();
            } else if self.map3d_camera_drag_move(e.position) {
                cx.notify();
            }
            return;
        }
        if self.workspaces.pan.is_some() || self.workspaces.drag.is_some() {
            self.maps.map3d.cancel_drag();
            return;
        }
        if self.maps.map3d.drag.is_some() {
            if self.map3d_drag_move(e) {
                cx.notify();
            }
            return;
        }
        if !self.maps.map3d.layers.has(MapLayers::REGIONS)
            || self.maps.map3d.hovered_pin.is_some()
            || self.maps.map3d.map_picker_open
            || self.maps.map3d.show_help
        {
            if self.maps.map3d.hovered_region.take().is_some() {
                cx.notify();
            }
            return;
        }
        let b = *self.maps.map3d.bounds.borrow();
        let next = self.pick_map3d_region_at(e.position, scene).map(|idx| {
            let local_x = f32::from(e.position.x - b.origin.x);
            let local_y = f32::from(e.position.y - b.origin.y);
            (idx, point(px(local_x), px(local_y)))
        });
        if self.maps.map3d.hovered_region != next {
            self.maps.map3d.hovered_region = next;
            cx.notify();
        }
    }

    fn pick_map3d_region_at(&self, position: Point<Pixels>, scene: &MapScene) -> Option<usize> {
        if !self.maps.map3d.layers.has(MapLayers::REGIONS) {
            return None;
        }
        let b = *self.maps.map3d.bounds.borrow();
        let w = f32::from(b.size.width);
        let h = f32::from(b.size.height);
        if w <= 16.0 || h <= 16.0 {
            return None;
        }
        let vp = self.maps.map3d.camera.view_proj(w / h);
        let lx = f32::from(position.x - b.origin.x);
        let ly = f32::from(position.y - b.origin.y);
        scene.pick_region_edge(vp, [w, h], [lx, ly], 9.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn map3d_projected_pins(
        &self,
        game: Game,
        scene: &MapScene,
        camera: Camera,
        layers: MapLayers,
        active_sel: &Option<Map3dSelection>,
        projected_markers: Vec<Marker3d>,
        note_pins: Vec<NotePin3d>,
        live_player: Option<[f32; 3]>,
        camera_scene: Option<&camera_path::CameraScene>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let b = *self.maps.map3d.bounds.borrow();
        let w = f32::from(b.size.width);
        let h = f32::from(b.size.height);
        if w <= 16.0 || h <= 16.0 {
            return Vec::new();
        }
        let viewport = [w, h];
        let vp = camera.view_proj(w / h);
        let show_labels = self.maps.map3d.show_labels;
        let hovered_pin = self.maps.map3d.hovered_pin.as_deref();
        let mut placer = LabelPlacer::new(viewport);
        let mut pins = Vec::new();
        let mut floating_tags = Vec::new();

        self.push_map3d_place_pins(
            game,
            projected_markers,
            vp,
            viewport,
            show_labels,
            hovered_pin,
            &mut placer,
            &mut pins,
            &mut floating_tags,
            cx,
        );
        if layers.has(MapLayers::ENEMIES) {
            self.push_map3d_enemy_pins(
                game,
                scene,
                camera,
                vp,
                viewport,
                active_sel,
                show_labels,
                hovered_pin,
                &mut placer,
                &mut pins,
                &mut floating_tags,
                cx,
            );
        }
        if layers.has(MapLayers::REGIONS) {
            self.push_map3d_region_pins(
                game,
                scene,
                camera,
                vp,
                viewport,
                active_sel,
                show_labels,
                hovered_pin,
                &mut placer,
                &mut pins,
                &mut floating_tags,
                cx,
            );
        }
        self.push_map3d_note_pins(
            game,
            &scene.map_id,
            note_pins,
            vp,
            viewport,
            show_labels,
            hovered_pin,
            &mut placer,
            &mut pins,
            &mut floating_tags,
            cx,
        );
        pins.extend(floating_tags);
        if let Some(p) = live_player
            && let Some((sx, sy)) = project_world_point(vp, viewport, p)
        {
            push_live_player_pins(sx, sy, viewport, &mut pins);
        }
        if let Some(scene) = camera_scene {
            pins.extend(self.map3d_camera_layer(scene, vp, w, h, cx));
        }
        pins
    }

    #[allow(clippy::too_many_arguments)]
    fn push_map3d_place_pins(
        &self,
        game: Game,
        projected_markers: Vec<Marker3d>,
        vp: Mat4,
        viewport: [f32; 2],
        show_labels: bool,
        hovered_pin: Option<&str>,
        placer: &mut LabelPlacer,
        pins: &mut Vec<AnyElement>,
        floating_tags: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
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
            let Some((sx, sy)) = project_world_point(vp, viewport, coords) else {
                continue;
            };
            let pin_key = format!("map3d-pin-{idx}");
            let hovered = hovered_pin == Some(pin_key.as_str());
            let tip = format!("{name} · {kind}");
            let label_spec = if hovered || selected {
                Some((tip.as_str(), true))
            } else if show_labels {
                Some((name.as_str(), false))
            } else {
                None
            };
            if let Some((text, force)) = label_spec
                && let Some((x0, y0)) = placer.place(sx, sy, text, force)
            {
                floating_tags.push(floating_label_element(x0, y0, text, color, force));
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
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_hover(cx.listener(move |this, is_over: &bool, _, cx| {
                        set_hovered_pin(&mut this.maps.map3d.hovered_pin, &hover_id, *is_over);
                        cx.notify();
                    }))
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.map_action(
                            super::super::map::MapAction::Select(game, Some(idx), false),
                            window,
                            cx,
                        );
                    }))
                    .into_any_element(),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_map3d_enemy_pins(
        &self,
        game: Game,
        scene: &MapScene,
        camera: Camera,
        vp: Mat4,
        viewport: [f32; 2],
        active_sel: &Option<Map3dSelection>,
        show_labels: bool,
        hovered_pin: Option<&str>,
        placer: &mut LabelPlacer,
        pins: &mut Vec<AnyElement>,
        floating_tags: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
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
            let Some((sx, sy)) = project_world_point(vp, viewport, pos.to_array()) else {
                continue;
            };
            let pin_key = format!("map3d-enemy-{idx}");
            let hovered = hovered_pin == Some(pin_key.as_str());
            let selected = matches!(
                active_sel,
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
                format!("{} · {} ({})", enemy.display_name, kind_str, enemy.name)
            } else {
                format!(
                    "{} ({}) · {}",
                    enemy.display_name, enemy.model_name, kind_str
                )
            };
            let label_spec = if hovered || selected {
                Some((tip.as_str(), true))
            } else if show_labels {
                Some((enemy.display_name.as_str(), false))
            } else {
                None
            };
            if let Some((text, force)) = label_spec
                && let Some((x0, y0)) = placer.place(sx, sy, text, force)
            {
                floating_tags.push(floating_label_element(x0, y0, text, accent, force));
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
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_hover(cx.listener(move |this, is_over: &bool, _, cx| {
                        set_hovered_pin(&mut this.maps.map3d.hovered_pin, &hover_id, *is_over);
                        cx.notify();
                    }))
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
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

    #[allow(clippy::too_many_arguments)]
    fn push_map3d_region_pins(
        &self,
        game: Game,
        scene: &MapScene,
        camera: Camera,
        vp: Mat4,
        viewport: [f32; 2],
        active_sel: &Option<Map3dSelection>,
        show_labels: bool,
        hovered_pin: Option<&str>,
        placer: &mut LabelPlacer,
        pins: &mut Vec<AnyElement>,
        floating_tags: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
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
            let Some((sx, sy)) = project_world_point(vp, viewport, reg.position.to_array()) else {
                continue;
            };
            let pin_key = format!("map3d-reg-{idx}");
            let hovered = hovered_pin == Some(pin_key.as_str());
            let selected = matches!(
                active_sel,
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
            let label_spec = if hovered || selected {
                Some((label_name.as_str(), true))
            } else if show_labels && reg.kind != RegionKind::Environment {
                Some((short_name.as_str(), false))
            } else {
                None
            };
            if let Some((text, force)) = label_spec
                && let Some((x0, y0)) = placer.place(sx, sy, text, force)
            {
                floating_tags.push(floating_label_element(x0, y0, text, accent, force));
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
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_hover(cx.listener(move |this, is_over: &bool, _, cx| {
                        set_hovered_pin(&mut this.maps.map3d.hovered_pin, &hover_id, *is_over);
                        cx.notify();
                    }))
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(label_name.clone()).build(window, cx)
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

    #[allow(clippy::too_many_arguments)]
    fn push_map3d_note_pins(
        &self,
        game: Game,
        scene_map_id: &str,
        note_pins: Vec<NotePin3d>,
        vp: Mat4,
        viewport: [f32; 2],
        show_labels: bool,
        hovered_pin: Option<&str>,
        placer: &mut LabelPlacer,
        pins: &mut Vec<AnyElement>,
        floating_tags: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        for (idx, note) in note_pins.into_iter().enumerate() {
            let p = [
                note.coordinates[0] as f32,
                note.coordinates[1] as f32,
                note.coordinates[2] as f32,
            ];
            let Some((sx, sy)) = project_world_point(vp, viewport, p) else {
                continue;
            };
            let pin_key = format!("map3d-note-{idx}");
            let hovered = hovered_pin == Some(pin_key.as_str());
            let sz = if note.selected || hovered { 12.0 } else { 9.5 };
            let tip = if note.preview.is_empty() {
                format!("{} · Note", note.label)
            } else {
                format!("{} — {}", note.label, note.preview)
            };
            let label_spec = if hovered || note.selected {
                Some((tip.as_str(), true))
            } else if show_labels {
                Some((note.label.as_str(), false))
            } else {
                None
            };
            if let Some((text, force)) = label_spec
                && let Some((x0, y0)) = placer.place(sx, sy, text, force)
            {
                floating_tags.push(floating_label_element(x0, y0, text, 0xf0c27a, force));
            }
            let sel_map = scene_map_id.to_owned();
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
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_hover(cx.listener(move |this, is_over: &bool, _, cx| {
                        set_hovered_pin(&mut this.maps.map3d.hovered_pin, &hover_id, *is_over);
                        cx.notify();
                    }))
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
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

    fn map3d_cut_bar(
        &self,
        game: Game,
        cut_top: Option<f32>,
        cut_bottom: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if cut_top.is_none() && cut_bottom.is_none() {
            return None;
        }
        Some(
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
                .into_any_element(),
        )
    }

    fn map3d_render_error_overlay(
        &self,
        render_error: Option<String>,
        has_rendered_image: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let err = render_error?;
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
        Some(if has_rendered_image {
            div()
                .absolute()
                .top(px(48.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(banner)
                .into_any_element()
        } else {
            column()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .child(banner)
                .into_any_element()
        })
    }
}

fn set_hovered_pin(hovered_pin: &mut Option<String>, pin_id: &str, is_over: bool) {
    if is_over {
        *hovered_pin = Some(pin_id.to_owned());
    } else if hovered_pin.as_deref() == Some(pin_id) {
        *hovered_pin = None;
    }
}

fn push_live_player_pins(sx: f32, sy: f32, viewport: [f32; 2], pins: &mut Vec<AnyElement>) {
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
            .left(px((sx - 18.0).clamp(4.0, (viewport[0] - 40.0).max(4.0))))
            .top(px((sy - 29.0).clamp(4.0, (viewport[1] - 22.0).max(4.0))))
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

/// The attached player's coordinates while they stand in the shown map.
fn live_player_coords(
    player: &Option<veyveytool_core::maps::tracking::PlayerPosition>,
    map: Option<[u8; 4]>,
) -> Option<[f32; 3]> {
    let p = player.as_ref()?;
    let target = map?;
    (p.map == target || (p.map[0] == target[0] && p.map[1] == target[1])).then_some(p.coords)
}

#[cfg(test)]
mod tests {
    use super::{
        Camera, Game, LabelPlacer, Map3dAction, Map3dKeyCommand, MapLayers, SLICE_STEP,
        SLICE_STEP_COARSE, SLICE_STEP_FINE, Vec3, View, map3d_key_command, project_world_point,
        region_callout_position,
    };

    #[test]
    fn project_world_point_maps_camera_target_to_viewport_center() {
        let mut cam = Camera::fit((Vec3::splat(-10.0), Vec3::splat(10.0)));
        cam.target = Vec3::ZERO;
        let vp = cam.view_proj(16.0 / 9.0);
        let (sx, sy) = project_world_point(vp, [1600.0, 900.0], [0.0, 0.0, 0.0]).unwrap();
        assert!((sx - 800.0).abs() < 1.0, "expected center x, got {sx}");
        assert!((sy - 450.0).abs() < 1.0, "expected center y, got {sy}");
    }

    #[test]
    fn label_placer_avoids_overlaps_unless_forced() {
        let mut placer = LabelPlacer::new([800.0, 600.0]);
        assert!(
            placer
                .place(200.0, 200.0, "Firelink Shrine", false)
                .is_some()
        );
        // Overlapping non-forced label is dropped.
        assert!(placer.place(205.0, 202.0, "Bonfire", false).is_none());
        // Forced (hovered/selected) label is still placed.
        assert!(placer.place(205.0, 202.0, "Bonfire", true).is_some());
        // Non-overlapping label elsewhere succeeds.
        assert!(placer.place(500.0, 400.0, "Undead Burg", false).is_some());
    }

    #[test]
    fn region_callout_stays_inside_viewport_edges() {
        let (x, y) = region_callout_position([795.0, 595.0], [800.0, 600.0]);
        assert!(x <= 800.0 - 240.0 - 8.0 + 0.01);
        assert!(y <= 600.0 - 46.0 - 8.0 + 0.01);
        let (x0, y0) = region_callout_position([0.0, 0.0], [800.0, 600.0]);
        assert!(x0 >= 8.0 && y0 >= 8.0);
    }

    #[test]
    fn map3d_key_command_handles_escape_slices_and_views() {
        assert_eq!(
            map3d_key_command("escape", false, false, false, true, false, Game::DarkSouls1),
            Some(Map3dKeyCommand::Action(Map3dAction::CloseMapPicker))
        );
        assert_eq!(
            map3d_key_command("escape", false, false, false, false, true, Game::DarkSouls1),
            Some(Map3dKeyCommand::Action(Map3dAction::CloseHelp))
        );
        assert_eq!(
            map3d_key_command(
                "escape",
                false,
                false,
                false,
                false,
                false,
                Game::DarkSouls1
            ),
            None
        );
        assert_eq!(
            map3d_key_command("]", false, false, false, false, false, Game::EldenRing),
            Some(Map3dKeyCommand::Action(Map3dAction::NudgeCutTop(
                Game::EldenRing,
                SLICE_STEP
            )))
        );
        assert_eq!(
            map3d_key_command("]", true, false, false, false, false, Game::EldenRing),
            Some(Map3dKeyCommand::Action(Map3dAction::NudgeCutTop(
                Game::EldenRing,
                SLICE_STEP_FINE
            )))
        );
        assert_eq!(
            map3d_key_command("]", false, false, true, false, false, Game::EldenRing),
            Some(Map3dKeyCommand::Action(Map3dAction::NudgeCutTop(
                Game::EldenRing,
                SLICE_STEP_COARSE
            )))
        );
        assert_eq!(
            map3d_key_command("t", false, false, false, false, false, Game::DarkSouls1),
            Some(Map3dKeyCommand::Action(Map3dAction::ToggleLayer(
                MapLayers::REGIONS
            )))
        );
        assert_eq!(
            map3d_key_command(
                "numpad1",
                true,
                false,
                false,
                false,
                false,
                Game::DarkSouls1
            ),
            Some(Map3dKeyCommand::SetView(View::Back))
        );
    }
}
