//! Markers over the 3D map: places, enemies, triggers, notes and the player,
//! each with a floating name when hovered, selected or when labels are on.
use super::*;
use veyveytool_inspector::map3d::MapEnemy;

/// Pins drawn at most, nearest to the camera target first.
const MAX_ENEMY_PINS: usize = 120;
const MAX_REGION_PINS: usize = 90;
const NOTE_COLOR: u32 = 0xf0c27a;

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

fn floating_label_element(
    (x0, y0): (f32, f32),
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

fn set_hovered_pin(hovered_pin: &mut Option<String>, pin_id: &str, is_over: bool) {
    if is_over {
        *hovered_pin = Some(pin_id.to_owned());
    } else if hovered_pin.as_deref() == Some(pin_id) {
        *hovered_pin = None;
    }
}

fn push_live_player_pins((sx, sy): (f32, f32), viewport: [f32; 2], pins: &mut Vec<AnyElement>) {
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

/// Enemies to pin: bosses first, then the ones nearest to `focus`.
fn enemies_to_pin(enemies: &[MapEnemy], focus: Vec3) -> impl Iterator<Item = usize> {
    let mut ordered: Vec<(usize, bool, f32)> = enemies
        .iter()
        .enumerate()
        .map(|(i, e)| (i, e.is_boss, e.position.distance_squared(focus)))
        .collect();
    ordered.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.total_cmp(&b.2)));
    ordered.into_iter().take(MAX_ENEMY_PINS).map(|(i, ..)| i)
}

fn enemy_tooltip(enemy: &MapEnemy) -> String {
    let kind = if enemy.is_boss { "Boss" } else { "Enemy" };
    if enemy.display_name == enemy.model_name {
        format!("{} · {} ({})", enemy.display_name, kind, enemy.name)
    } else {
        format!("{} ({}) · {}", enemy.display_name, enemy.model_name, kind)
    }
}

/// What clicking a pin selects.
enum PinTarget {
    /// A place of the schematic map.
    Place(usize),
    Scene(Map3dSelection),
}

/// A clickable marker centred on a projected point.
struct Pin {
    key: String,
    at: (f32, f32),
    size: f32,
    /// From the marker's corner to the point it marks.
    offset: f32,
    /// Corner radius; round when `None`.
    radius: Option<f32>,
    fill: u32,
    outline: u32,
    faded: bool,
    tooltip: String,
    target: PinTarget,
}

impl Pin {
    fn into_element(self, game: Game, cx: &Context<Desktop>) -> AnyElement {
        let Pin {
            key,
            at: (x, y),
            tooltip,
            target,
            ..
        } = self;
        let hover_key = key.clone();
        div()
            .id(SharedString::from(key))
            .absolute()
            .left(px(x - self.offset))
            .top(px(y - self.offset))
            .size(px(self.size))
            .map(|d| match self.radius {
                Some(radius) => d.rounded(px(radius)),
                None => d.rounded_full(),
            })
            .bg(rgb(self.fill))
            .border_1()
            .border_color(rgb(self.outline))
            .when(self.faded, |d| d.opacity(0.55))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(move |this, is_over: &bool, _, cx| {
                set_hovered_pin(&mut this.maps.map3d.hover.pin, &hover_key, *is_over);
                cx.notify();
            }))
            .tooltip(move |window, cx| {
                gpui::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                match &target {
                    PinTarget::Place(index) => this.map_action(
                        super::super::map::MapAction::Select(game, Some(*index), false),
                        window,
                        cx,
                    ),
                    PinTarget::Scene(selection) => {
                        this.map3d_action(Map3dAction::Select(game, Some(selection.clone())), cx)
                    }
                }
            }))
            .into_any_element()
    }
}

/// Collects the pins of one frame, with their names drawn above all of them.
struct PinLayer<'a> {
    game: Game,
    vp: Mat4,
    viewport: [f32; 2],
    /// What the camera orbits, in game space.
    focus: Vec3,
    selected: Option<&'a Map3dSelection>,
    hovered: Option<&'a str>,
    show_labels: bool,
    placer: LabelPlacer,
    pins: Vec<AnyElement>,
    names: Vec<AnyElement>,
}

impl PinLayer<'_> {
    fn project(&self, p: [f32; 3]) -> Option<(f32, f32)> {
        project_world_point(self.vp, self.viewport, p)
    }

    /// Names a pin: with its full `tooltip` while `active` (hovered or
    /// selected), else with its short `name`, where there is room.
    fn push_name(
        &mut self,
        at: (f32, f32),
        name: Option<&str>,
        tooltip: &str,
        color: u32,
        active: bool,
    ) {
        let text = if active {
            tooltip
        } else if let Some(name) = name.filter(|_| self.show_labels) {
            name
        } else {
            return;
        };
        if let Some(corner) = self.placer.place(at.0, at.1, text, active) {
            self.names
                .push(floating_label_element(corner, text, color, active));
        }
    }

    fn push_pin(&mut self, pin: Pin, cx: &Context<Desktop>) {
        self.pins.push(pin.into_element(self.game, cx));
    }

    fn push_places(&mut self, markers: Vec<Marker3d>, cx: &Context<Desktop>) {
        for marker in markers {
            let Some(at) = self.project(marker.coords) else {
                continue;
            };
            let key = format!("map3d-pin-{}", marker.idx);
            let active = marker.selected || self.hovered == Some(key.as_str());
            let tooltip = format!("{} · {}", marker.name, marker.kind);
            self.push_name(at, Some(&marker.name), &tooltip, marker.color, active);
            self.push_pin(
                Pin {
                    key,
                    at,
                    size: if active { 12.0 } else { 9.0 },
                    offset: 5.0,
                    radius: None,
                    fill: if marker.done { 0x3fb950 } else { marker.color },
                    outline: if active {
                        0xffffff
                    } else if marker.goal {
                        0xf0c040
                    } else {
                        0x09090b
                    },
                    faded: marker.done && !active,
                    tooltip,
                    target: PinTarget::Place(marker.idx),
                },
                cx,
            );
        }
    }

    fn push_enemies(&mut self, scene: &MapScene, cx: &Context<Desktop>) {
        for index in enemies_to_pin(&scene.enemies, self.focus) {
            let enemy = &scene.enemies[index];
            let Some(at) = self.project((enemy.position + Vec3::Y * 1.4).to_array()) else {
                continue;
            };
            let key = format!("map3d-enemy-{index}");
            let selection = Map3dSelection::Enemy {
                map_id: scene.map_id.clone(),
                index,
            };
            let active = self.selected == Some(&selection) || self.hovered == Some(key.as_str());
            let size = if active {
                11.0
            } else if enemy.is_boss {
                9.5
            } else {
                7.5
            };
            let color = if enemy.is_boss { 0xf5b83d } else { 0xe5534b };
            let tooltip = enemy_tooltip(enemy);
            self.push_name(at, Some(&enemy.display_name), &tooltip, color, active);
            self.push_pin(
                Pin {
                    key,
                    at,
                    size,
                    offset: size * 0.5,
                    radius: None,
                    fill: color,
                    outline: if active { 0xffffff } else { 0x160a0a },
                    faded: false,
                    tooltip,
                    target: PinTarget::Scene(selection),
                },
                cx,
            );
        }
    }

    fn push_regions(&mut self, scene: &MapScene, cx: &Context<Desktop>) {
        let mut ordered: Vec<(usize, f32)> = scene
            .regions
            .iter()
            .enumerate()
            .map(|(i, r)| (i, r.position.distance_squared(self.focus)))
            .collect();
        ordered.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (index, _) in ordered.into_iter().take(MAX_REGION_PINS) {
            let region = &scene.regions[index];
            let Some(at) = self.project(region.position.to_array()) else {
                continue;
            };
            let key = format!("map3d-reg-{index}");
            let selection = Map3dSelection::Region {
                map_id: scene.map_id.clone(),
                index,
            };
            let active = self.selected == Some(&selection) || self.hovered == Some(key.as_str());
            let size = if active { 10.0 } else { 7.5 };
            let color = region.kind.rgb_hex();
            let name = region_title(region, index);
            let tooltip = format!("{name} · {}", region.kind.label());
            // Environment volumes are everywhere; name them only on hover.
            let short = (region.kind != RegionKind::Environment).then_some(name.as_str());
            self.push_name(at, short, &tooltip, color, active);
            self.push_pin(
                Pin {
                    key,
                    at,
                    size,
                    offset: size * 0.5,
                    radius: Some(2.0),
                    fill: color,
                    outline: if active { 0xffffff } else { 0x090c10 },
                    faded: false,
                    tooltip,
                    target: PinTarget::Scene(selection),
                },
                cx,
            );
        }
    }

    fn push_notes(&mut self, map_id: &str, notes: Vec<NotePin3d>, cx: &Context<Desktop>) {
        for (index, note) in notes.into_iter().enumerate() {
            let Some(at) = self.project(note.coordinates.map(|v| v as f32)) else {
                continue;
            };
            let key = format!("map3d-note-{index}");
            let active = note.selected || self.hovered == Some(key.as_str());
            let size = if active { 12.0 } else { 9.5 };
            let tooltip = if note.preview.is_empty() {
                format!("{} · Note", note.label)
            } else {
                format!("{} — {}", note.label, note.preview)
            };
            self.push_name(at, Some(&note.label), &tooltip, NOTE_COLOR, active);
            self.push_pin(
                Pin {
                    key,
                    at,
                    size,
                    offset: size * 0.5,
                    radius: Some(2.5),
                    fill: NOTE_COLOR,
                    outline: if active { 0xffffff } else { 0x1a1408 },
                    faded: false,
                    tooltip,
                    target: PinTarget::Scene(Map3dSelection::Note {
                        map_id: map_id.to_owned(),
                        coordinates: note.coordinates,
                        label: note.label,
                    }),
                },
                cx,
            );
        }
    }
}

impl Desktop {
    /// Every marker in the map, projected into the viewport.
    pub(super) fn map3d_pins(
        &mut self,
        game: Game,
        scene: &MapScene,
        live_player: Option<[f32; 3]>,
        camera_scene: Option<&camera_path::CameraScene>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let markers = self.collect_map3d_markers(game, parse_map_id_bytes(&scene.map_id));
        let notes = self.collect_map3d_note_pins(game, &scene.map_id);
        let map = &self.maps.map3d;
        let b = *map.bounds.borrow();
        let w = f32::from(b.size.width);
        let h = f32::from(b.size.height);
        if w <= 16.0 || h <= 16.0 {
            return Vec::new();
        }
        let viewport = [w, h];
        let vp = map.camera.view_proj(w / h);
        let mut layer = PinLayer {
            game,
            vp,
            viewport,
            focus: game_to_view(map.camera.target),
            selected: map.selected.as_ref(),
            hovered: map.hover.pin.as_deref(),
            show_labels: map.display.labels,
            placer: LabelPlacer::new(viewport),
            pins: Vec::new(),
            names: Vec::new(),
        };
        layer.push_places(markers, cx);
        if map.display.layers.has(MapLayers::ENEMIES) {
            layer.push_enemies(scene, cx);
        }
        if map.display.layers.has(MapLayers::REGIONS) {
            layer.push_regions(scene, cx);
        }
        layer.push_notes(&scene.map_id, notes, cx);
        let PinLayer {
            mut pins, names, ..
        } = layer;
        pins.extend(names);
        if let Some(at) = live_player.and_then(|p| project_world_point(vp, viewport, p)) {
            push_live_player_pins(at, viewport, &mut pins);
        }
        if let Some(scene) = camera_scene {
            pins.extend(self.map3d_camera_layer(scene, vp, w, h, cx));
        }
        pins
    }

    fn collect_map3d_markers(&mut self, game: Game, map_bytes: Option<[u8; 4]>) -> Vec<Marker3d> {
        let mut projected_markers = Vec::new();
        if !self.maps.map3d.display.markers {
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

    fn collect_map3d_note_pins(&self, game: Game, scene_map_id: &str) -> Vec<NotePin3d> {
        let mut note_pins = Vec::new();
        if !self.maps.map3d.display.markers {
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
                &self.maps.map3d.selected,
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
}

#[cfg(test)]
mod tests {
    use super::{
        Camera, LabelPlacer, MAX_ENEMY_PINS, MapEnemy, Vec3, enemies_to_pin, enemy_tooltip,
        project_world_point, set_hovered_pin,
    };

    fn enemy(name: &str, is_boss: bool, x: f32) -> MapEnemy {
        MapEnemy {
            name: name.into(),
            model_name: "c2300".into(),
            display_name: "Hollow".into(),
            is_boss,
            position: Vec3::new(x, 0.0, 0.0),
            rotation_deg: Vec3::ZERO,
        }
    }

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
    fn points_behind_the_camera_or_off_screen_have_no_pin() {
        let cam = Camera::fit((Vec3::splat(-10.0), Vec3::splat(10.0)));
        let vp = cam.view_proj(1.0);
        let eye = super::game_to_view(cam.eye());
        let away = (eye * 2.0).to_array();
        assert_eq!(project_world_point(vp, [100.0, 100.0], away), None);
        let aside = (Vec3::Y * 1_000.0).to_array();
        assert_eq!(project_world_point(vp, [100.0, 100.0], aside), None);
    }

    #[test]
    fn far_bosses_are_pinned_before_near_enemies() {
        let enemies = [
            enemy("near", false, 1.0),
            enemy("far boss", true, 900.0),
            enemy("nearest", false, 0.5),
            enemy("boss", true, 50.0),
        ];
        let order: Vec<usize> = enemies_to_pin(&enemies, Vec3::ZERO).collect();
        assert_eq!(order, [3, 1, 2, 0]);
        let crowd = vec![enemy("e", false, 1.0); MAX_ENEMY_PINS + 5];
        assert_eq!(enemies_to_pin(&crowd, Vec3::ZERO).count(), MAX_ENEMY_PINS);
        assert_eq!(enemies_to_pin(&[], Vec3::ZERO).count(), 0);
    }

    #[test]
    fn unnamed_enemies_show_their_map_name_instead_of_the_model_twice() {
        let mut e = enemy("c2300_0001", false, 0.0);
        assert_eq!(enemy_tooltip(&e), "Hollow (c2300) · Enemy");
        e.display_name = "c2300".into();
        assert_eq!(enemy_tooltip(&e), "c2300 · Enemy (c2300_0001)");
    }

    #[test]
    fn leaving_one_pin_does_not_clear_the_hover_of_the_next() {
        let mut hovered = None;
        set_hovered_pin(&mut hovered, "a", true);
        set_hovered_pin(&mut hovered, "b", true);
        set_hovered_pin(&mut hovered, "a", false);
        assert_eq!(hovered.as_deref(), Some("b"));
        set_hovered_pin(&mut hovered, "b", false);
        assert_eq!(hovered, None);
    }
}
