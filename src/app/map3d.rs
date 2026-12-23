//! 3D Map Viewer pane inside the Map tab: unpacks an installed game's MSB
//! environment via `veyveytool_inspector::map3d` and renders it with
//! `veyveytool_gpu::map::MapGpu` (instanced, frustum-culled, toggleable layers,
//! Simplified vs Full-Res modes) on a dedicated background worker thread.
mod camera_path;
mod controls;
mod navigation;
mod selection;
mod viewport;

use super::*;
use gpui::component::menu::DropdownMenu as _;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use veyveytool_gpu::map::{
    LineVertex, MapGpu, MapInstanceInput, MapMeshInput, MapRenderStats, MapShading,
    build_grid_lines,
};
use veyveytool_inspector::Title;
use veyveytool_inspector::map3d::{
    MapDetail, MapInfo, MapLayers, MapScene, RegionKind, project_segment,
};
use veyveytool_inspector::model::{Camera, Mat4, Vec3, View};

const MAX_MAP_FRAME: [f32; 2] = [2560.0, 1600.0];
/// Default height-slice step in meters (`[`/`]` and `{`/`}`).
const SLICE_STEP: f32 = 3.0;
const SLICE_STEP_FINE: f32 = 0.5;
const SLICE_STEP_COARSE: f32 = 12.0;
/// Overhead three-quarter angle and distance used when framing the player.
const PLAYER_VIEW_PITCH: f32 = 0.9;
const PLAYER_VIEW_DISTANCE: f32 = 18.0;
/// Closest and farthest the camera may orbit (meters).
const MIN_DISTANCE: f32 = 0.3;
const MAX_DISTANCE: f32 = 20_000.0;
/// Zoom per scroll line at speed 1 (a wheel notch is 3 lines, about 17%,
/// close to Blender's step).
const ZOOM_PER_LINE: f32 = 0.06;
/// Screen pixels one scroll line pans with Ctrl/Shift held.
const PAN_PER_LINE: f32 = 20.0;
/// Render at reduced resolution until the camera has been still this long.
const SETTLE: Duration = Duration::from_millis(180);
/// Zoom speeds offered in the view menu (Blender's zoom sensitivity).
const ZOOM_SPEEDS: [(&str, f32); 4] = [
    ("Slow", 0.5),
    ("Normal", 1.0),
    ("Fast", 2.0),
    ("Very fast", 3.5),
];

#[derive(Clone, PartialEq)]
struct RenderKey {
    scene_id: u64,
    camera: Camera,
    layers: u32,
    shading: MapShading,
    show_grid: bool,
    show_regions: bool,
    clip_below: Option<f32>,
    clip_above: Option<f32>,
    size: [u32; 2],
}

struct RenderReq {
    key: RenderKey,
    scene: Arc<MapScene>,
}

struct RenderFrame {
    key: RenderKey,
    pixels: Vec<u8>,
    stats: MapRenderStats,
}

#[derive(Default)]
struct WorkerState {
    pending: Option<RenderReq>,
    ready: Option<RenderFrame>,
    busy: bool,
    closed: bool,
    error: Option<String>,
}

struct MapPipeline {
    state: Arc<(Mutex<WorkerState>, Condvar)>,
}

impl Default for MapPipeline {
    fn default() -> Self {
        let state = Arc::new((Mutex::new(WorkerState::default()), Condvar::new()));
        let worker = state.clone();
        let _ = std::thread::Builder::new()
            .name("map3d-gpu".into())
            .spawn(move || {
                let mut gpu: Option<MapGpu> = None;
                let mut uploaded_scene_id: Option<u64> = None;
                loop {
                    let req = {
                        let (mtx, cv) = &*worker;
                        let mut st = mtx.lock().unwrap_or_else(|e| e.into_inner());
                        while st.pending.is_none() && !st.closed {
                            st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                        }
                        if st.closed {
                            return;
                        }
                        st.busy = true;
                        st.pending.take().expect("pending map render")
                    };

                    if gpu.is_none() {
                        match MapGpu::new() {
                            Ok(dev) => gpu = Some(dev),
                            Err(err) => {
                                let (mtx, _) = &*worker;
                                let mut st = mtx.lock().unwrap_or_else(|e| e.into_inner());
                                st.busy = false;
                                st.error = Some(format!("{err:#}"));
                                continue;
                            }
                        }
                    }

                    let Some(dev) = gpu.as_mut() else { continue };
                    if uploaded_scene_id != Some(req.key.scene_id) {
                        let meshes: Vec<MapMeshInput<'_>> = req
                            .scene
                            .meshes
                            .iter()
                            .map(|m| MapMeshInput {
                                positions: &m.positions,
                                uvs: &m.uvs,
                                triangles: &m.triangles,
                                texture: m.texture.as_ref(),
                            })
                            .collect();
                        let instances: Vec<MapInstanceInput> = req
                            .scene
                            .instances
                            .iter()
                            .map(|inst| MapInstanceInput {
                                mesh: inst.mesh,
                                layer: inst.layer,
                                transform: inst.transform,
                                world_aabb: inst.world_aabb,
                                color: inst.color,
                            })
                            .collect();
                        let grid_lines = build_grid_lines(req.scene.bounds);
                        let mut region_lines: Vec<LineVertex> = Vec::new();
                        for reg in &req.scene.regions {
                            let color = reg.kind.color();
                            for (a, b) in reg.wire_segments() {
                                region_lines.push(LineVertex {
                                    pos: a.to_array(),
                                    color,
                                });
                                region_lines.push(LineVertex {
                                    pos: b.to_array(),
                                    color,
                                });
                            }
                        }
                        dev.upload_scene(&meshes, instances, &grid_lines, &region_lines);
                        uploaded_scene_id = Some(req.key.scene_id);
                    }

                    dev.set_clip_range(req.key.clip_below, req.key.clip_above);
                    let res = dev.render(
                        &req.key.camera,
                        req.key.size[0],
                        req.key.size[1],
                        req.key.layers,
                        req.key.shading,
                        req.key.show_grid,
                        req.key.show_regions,
                    );
                    let (mtx, _) = &*worker;
                    let mut st = mtx.lock().unwrap_or_else(|e| e.into_inner());
                    st.busy = false;
                    match res {
                        Ok((pixels, stats)) => {
                            st.error = None;
                            st.ready = Some(RenderFrame {
                                key: req.key,
                                pixels,
                                stats,
                            });
                        }
                        Err(err) => {
                            st.error = Some(format!("{err:#}"));
                        }
                    }
                }
            });
        Self { state }
    }
}

impl MapPipeline {
    fn submit(&self, req: RenderReq) {
        let (mtx, cv) = &*self.state;
        let mut st = mtx.lock().unwrap_or_else(|e| e.into_inner());
        st.pending = Some(req);
        cv.notify_one();
    }

    fn take(&self) -> (Option<RenderFrame>, bool, Option<String>) {
        let (mtx, _) = &*self.state;
        let mut st = mtx.lock().unwrap_or_else(|e| e.into_inner());
        let frame = st.ready.take();
        let active = st.busy || st.pending.is_some();
        let err = st.error.clone();
        (frame, active, err)
    }

    fn error(&self) -> Option<String> {
        let (mtx, _) = &*self.state;
        mtx.lock().unwrap_or_else(|e| e.into_inner()).error.clone()
    }

    fn clear_error(&self) {
        let (mtx, _) = &*self.state;
        mtx.lock().unwrap_or_else(|e| e.into_inner()).error = None;
    }
}

impl Drop for MapPipeline {
    fn drop(&mut self) {
        let (mtx, cv) = &*self.state;
        let mut st = mtx.lock().unwrap_or_else(|e| e.into_inner());
        st.closed = true;
        cv.notify_one();
    }
}

#[derive(Default)]
struct MapPresentation {
    scene_id: Option<u64>,
    submitted: Option<RenderKey>,
    image: Option<Arc<RenderImage>>,
    stats: MapRenderStats,
    error: Option<String>,
}

impl MapPresentation {
    /// Records the latest render poll outcome and returns `true` when the
    /// displayed error state changed so the viewport can repaint its overlay.
    fn apply_error_state(&mut self, frame_applied: bool, err: Option<String>) -> bool {
        let next = if frame_applied {
            None
        } else if err.is_some() {
            err
        } else {
            self.error.clone()
        };
        if self.error != next {
            self.error = next;
            true
        } else {
            false
        }
    }

    fn clear_for_retry(&mut self) {
        self.submitted = None;
        self.error = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MapDrag {
    Orbit,
    Pan,
    Zoom,
    Axis(usize, bool),
}

#[derive(Clone)]
enum SceneLoad {
    Loading,
    Ready(u64, Arc<MapScene>),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Map3dSelection {
    Enemy {
        map_id: String,
        index: usize,
    },
    Region {
        map_id: String,
        index: usize,
    },
    Note {
        map_id: String,
        coordinates: [f64; 3],
        label: String,
    },
}

pub(super) struct Map3dState {
    pub(super) selected_map: HashMap<Title, String>,
    pub(super) detail: MapDetail,
    pub(super) shading: MapShading,
    pub(super) layers: MapLayers,
    pub(super) show_markers: bool,
    pub(super) show_labels: bool,
    pub(super) show_gizmo: bool,
    /// Height slice: hide ceilings above `cut_top` and/or lower floors below `cut_bottom`.
    pub(super) cut_top: Option<f32>,
    pub(super) cut_bottom: Option<f32>,
    pub(super) show_help: bool,
    pub(super) map_picker_open: bool,
    map_picker_title: Option<Title>,
    map_picker_input: Option<Entity<InputState>>,
    map_picker_sub: Option<Subscription>,
    map_picker_query: String,
    map_picker_cursor: usize,
    map_picker_focus_pending: bool,
    map_picker_scroll: ScrollHandle,
    pub(super) selected: Option<Map3dSelection>,
    hovered_pin: Option<String>,
    /// Trigger volume currently hovered by its wireframe edge (`(region_index, viewport_local_pos)`).
    hovered_region: Option<(usize, Point<Pixels>)>,
    /// Map to focus once its scene loads; `true` frames it as the player.
    pending_focus: Option<(Title, String, Vec3, bool)>,
    scenes: HashMap<(Title, String, bool), SceneLoad>,
    next_scene_id: u64,
    camera: Camera,
    camera_for: Option<(Title, String)>,
    drag: Option<(Point<Pixels>, MapDrag)>,
    /// A camera-path key being moved in the map.
    camera_drag: Option<camera_path::KeyDrag>,
    /// Active sticky Shift+Middle pan hold: `(last_cursor, last_edge_pan_tick)`.
    /// Stays in pan mode while Middle is held and glides continuously when the
    /// cursor is held near or past a viewport edge.
    pan_hold: Option<(Point<Pixels>, Instant)>,
    /// Where the current left/middle press started and whether it has moved
    /// far enough to count as a drag rather than a click.
    press: Option<(Point<Pixels>, bool)>,
    /// The surface point last zoomed toward, reused while the cursor stays put.
    zoom_pivot: Option<(Point<Pixels>, Vec3)>,
    /// When the camera last moved; frames render at half resolution until it settles.
    moved_at: Rc<Cell<Option<Instant>>>,
    pub(super) nav: MapNavigation,
    nav_state: NavLoad,
    bounds: Rc<RefCell<Bounds<Pixels>>>,
    focus: Option<FocusHandle>,
    pipeline: Rc<MapPipeline>,
    presentation: Rc<RefCell<MapPresentation>>,
}

/// Blender-style navigation preferences, saved in `map3d.toml`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MapNavigation {
    pub zoom_speed: f32,
    pub invert_zoom: bool,
    /// Zoom toward the surface under the cursor instead of the view center.
    pub zoom_to_mouse: bool,
}

impl Default for MapNavigation {
    fn default() -> Self {
        Self {
            zoom_speed: 1.0,
            invert_zoom: false,
            zoom_to_mouse: true,
        }
    }
}

impl MapNavigation {
    fn from_json(value: &serde_json::Value) -> Self {
        let d = Self::default();
        Self {
            zoom_speed: value["zoom_speed"]
                .as_f64()
                .map_or(d.zoom_speed, |v| (v as f32).clamp(0.1, 10.0)),
            invert_zoom: value["invert_zoom"].as_bool().unwrap_or(d.invert_zoom),
            zoom_to_mouse: value["zoom_to_mouse"].as_bool().unwrap_or(d.zoom_to_mouse),
        }
    }

    fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "zoom_speed": self.zoom_speed,
            "invert_zoom": self.invert_zoom,
            "zoom_to_mouse": self.zoom_to_mouse,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NavLoad {
    Unloaded,
    Loading,
    Loaded,
}

impl Default for Map3dState {
    fn default() -> Self {
        Self {
            selected_map: HashMap::new(),
            detail: MapDetail::Simplified,
            shading: MapShading::MatCap,
            layers: MapLayers::DEFAULT,
            show_markers: true,
            show_labels: false,
            show_gizmo: true,
            cut_top: None,
            cut_bottom: None,
            show_help: false,
            map_picker_open: false,
            map_picker_title: None,
            map_picker_input: None,
            map_picker_sub: None,
            map_picker_query: String::new(),
            map_picker_cursor: 0,
            map_picker_focus_pending: false,
            map_picker_scroll: ScrollHandle::new(),
            selected: None,
            hovered_pin: None,
            hovered_region: None,
            pending_focus: None,
            scenes: HashMap::new(),
            next_scene_id: 1,
            camera: Camera::fit((Default::default(), Default::default())),
            camera_for: None,
            drag: None,
            camera_drag: None,
            pan_hold: None,
            press: None,
            zoom_pivot: None,
            moved_at: Rc::new(Cell::new(None)),
            nav: MapNavigation::default(),
            nav_state: NavLoad::Unloaded,
            bounds: Rc::new(RefCell::new(Bounds::default())),
            focus: None,
            pipeline: Rc::new(MapPipeline::default()),
            presentation: Rc::new(RefCell::new(MapPresentation::default())),
        }
    }
}

impl Map3dState {
    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
        self.pan_hold = None;
        self.press = None;
    }

    fn focus_handle(&mut self, cx: &mut Context<Desktop>) -> FocusHandle {
        self.focus.get_or_insert_with(|| cx.focus_handle()).clone()
    }

    fn focus_in(&mut self, window: &mut Window, cx: &mut Context<Desktop>) {
        let handle = self.focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn mark_moved(&self) {
        self.moved_at.set(Some(Instant::now()));
    }

    /// Move the camera so `pivot` (game space) stays put on screen while the
    /// distance scales by `ratio` (< 1 zooms in).
    fn zoom_about(&mut self, pivot: Vec3, ratio: f32) {
        let camera = &mut self.camera;
        let distance = (camera.distance * ratio).clamp(MIN_DISTANCE, MAX_DISTANCE);
        let k = distance / camera.distance;
        let p = game_to_view(pivot);
        camera.target = p + (camera.target - p) * k;
        camera.distance = distance;
        self.mark_moved();
    }

    fn snap_axis(&mut self, axis: usize) {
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

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Map3dAction {
    Toggle3d(Game),
    SelectMap(Title, String),
    ToggleMapPicker,
    CloseMapPicker,
    ToggleHelp,
    CloseHelp,
    SetDetail(MapDetail),
    SetShading(MapShading),
    ToggleLayer(u32),
    ToggleMarkers,
    ToggleLabels,
    ToggleGizmo,
    ToggleCutTop(Game),
    ToggleCutBottom(Game),
    NudgeCutTop(Game, f32),
    NudgeCutBottom(Game, f32),
    ResetCuts,
    ToggleOrtho,
    FitCamera,
    FrameSelected(Game),
    SetZoomSpeed(f32),
    ToggleInvertZoom,
    ToggleZoomToMouse,
    Select(Game, Option<Map3dSelection>),
    FocusPoint([f32; 3]),
    JumpToPlayer(Game),
    OpenAt(Game, String, [f32; 3], Option<Map3dSelection>),
    PinNoteAtCamera(Game),
    /// Look through a camera-path key, or the live free camera with `None`.
    LookThrough(Option<usize>),
    RetryRender,
}

/// The viewport camera works in a Z-mirrored space (its view matrix flips Z so
/// FromSoftware's left-handed coordinates render the right way round). Convert a
/// game-space point to camera space or back; the mapping is its own inverse.
fn game_to_view(p: Vec3) -> Vec3 {
    Vec3::new(p.x, p.y, -p.z)
}

/// An elevated three-quarter view that frames a whole map of these game-space bounds.
fn fit_map(bounds: (Vec3, Vec3)) -> Camera {
    let (lo, hi) = bounds;
    let radius = ((hi - lo).length() * 0.5).max(1.0);
    let mut camera = Camera::fit(bounds);
    camera.target = game_to_view((lo + hi) * 0.5);
    camera.yaw = 0.7;
    camera.pitch = 0.75;
    // The bounding sphere fits the vertical field of view.
    camera.distance = (radius / (camera.fov * 0.5).sin()).clamp(20.0, MAX_DISTANCE);
    camera
}

/// [`fit_map`] for a loaded scene, steepened or pulled in when geometry
/// (DS2's valley cliffs, a cave ceiling) sits between the view and the map.
fn fit_scene(scene: &MapScene) -> Camera {
    let mut camera = fit_map(scene.framing_bounds());
    let center = game_to_view(camera.target);
    let clear = |camera: &Camera| {
        let eye = game_to_view(camera.eye());
        let origin = center + Vec3::Y * 2.0;
        let dir = (eye - origin).normalize_or_zero();
        scene
            .raycast(
                origin,
                dir,
                MapLayers::MAP_PIECES | MapLayers::OBJECTS,
                None,
                None,
            )
            .filter(|t| *t < eye.distance(origin))
    };
    // Otherwise the angle with the longest clear view, pulled in front of the obstruction.
    let mut best = (0.0f32, 0.75f32);
    for pitch in [0.75, 1.0, 1.25, 1.5] {
        camera.pitch = pitch;
        match clear(&camera) {
            None => return camera,
            Some(t) if t > best.0 => best = (t, pitch),
            Some(_) => {}
        }
    }
    camera.pitch = best.1;
    camera.distance = (best.0 * 0.9).max(MIN_DISTANCE * 10.0);
    camera
}

/// A game-space ray through a pixel of a `width` x `height` viewport.
fn screen_ray(camera: &Camera, x: f32, y: f32, width: f32, height: f32) -> (Vec3, Vec3) {
    let inv = camera.view_proj(width / height).inverse();
    let nx = x / width * 2.0 - 1.0;
    let ny = 1.0 - y / height * 2.0;
    let near = inv.project_point3(Vec3::new(nx, ny, 0.0));
    let far = inv.project_point3(Vec3::new(nx, ny, 1.0));
    (near, (far - near).normalize_or_zero())
}

/// Where a ray crosses the plane through the camera target facing the camera,
/// for zooming toward the cursor when nothing is under it.
fn target_plane_point(camera: &Camera, origin: Vec3, dir: Vec3) -> Option<Vec3> {
    let target = game_to_view(camera.target);
    let normal = game_to_view(camera.eye()) - target;
    let denom = dir.dot(normal);
    if denom.abs() < 1e-6 {
        return None;
    }
    let t = (target - origin).dot(normal) / denom;
    (t > 0.0).then(|| origin + dir * t)
}

/// Look down at the player from an overhead three-quarter angle, close enough
/// to read the surroundings but above most walls and archways.
fn frame_player(camera: &mut Camera, target: Vec3) {
    camera.target = game_to_view(target) + Vec3::Y * 1.0;
    camera.pitch = PLAYER_VIEW_PITCH;
    camera.distance = PLAYER_VIEW_DISTANCE;
}

/// Match a live player's `[area, block, region, index]` map ID to an available MSB map.
/// Exact `mAA_BB_CC_DD` match first, then same `mAA_BB_` area/block fallback.
fn resolve_player_map_id(maps: &[MapInfo], player_map: [u8; 4]) -> Option<String> {
    let exact = format_map_id(player_map);
    if let Some(m) = maps.iter().find(|m| m.id == exact) {
        return Some(m.id.clone());
    }
    let prefix = format!("m{:02}_{:02}_", player_map[0], player_map[1]);
    maps.iter()
        .find(|m| m.id.starts_with(&prefix))
        .map(|m| m.id.clone())
}

/// Parse a FromSoftware map id like `"m10_01_00_00"` into `[10, 1, 0, 0]`.
pub(super) fn parse_map_id_bytes(id: &str) -> Option<[u8; 4]> {
    let rest = id.strip_prefix('m').or_else(|| id.strip_prefix('M'))?;
    let mut parts = rest.split('_');
    let a = parts.next()?.parse::<u8>().ok()?;
    let b = parts.next()?.parse::<u8>().ok()?;
    let c = parts.next()?.parse::<u8>().ok()?;
    let d = parts.next()?.parse::<u8>().ok()?;
    Some([a, b, c, d])
}

pub(super) fn format_map_id(id: [u8; 4]) -> String {
    format!("m{:02}_{:02}_{:02}_{:02}", id[0], id[1], id[2], id[3])
}

pub(super) fn game_to_title(game: Game) -> Option<Title> {
    match game {
        Game::DarkSouls1 => Some(Title::DarkSoulsRemastered),
        Game::DarkSouls2 => Some(Title::DarkSouls2Scholar),
        Game::DarkSouls3 => Some(Title::DarkSouls3),
        Game::EldenRing => Some(Title::EldenRing),
        Game::Bloodborne => None,
    }
}

impl Desktop {
    fn ensure_map3d_scene(
        &mut self,
        title: Title,
        map_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<(u64, Arc<MapScene>)> {
        let full_res = matches!(self.maps.map3d.detail, MapDetail::FullRes { .. });
        let key = (title, map_id.to_owned(), full_res);
        match self.maps.map3d.scenes.get(&key) {
            Some(SceneLoad::Ready(id, scene)) => return Some((*id, scene.clone())),
            Some(SceneLoad::Loading | SceneLoad::Failed(_)) => return None,
            None => {}
        }
        let catalog = self.inspector_catalog_arc(title)?;
        let detail = self.maps.map3d.detail;
        let map_id_owned = map_id.to_owned();
        let scene_id = self.maps.map3d.next_scene_id;
        self.maps.map3d.next_scene_id += 1;
        self.maps
            .map3d
            .scenes
            .insert(key.clone(), SceneLoad::Loading);
        let load_layers =
            MapLayers(MapLayers::MAP_PIECES | MapLayers::OBJECTS | MapLayers::ENEMIES);

        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { catalog.load_map_scene(&map_id_owned, detail, load_layers) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match loaded {
                    Ok(scene) => {
                        this.maps
                            .map3d
                            .scenes
                            .insert(key, SceneLoad::Ready(scene_id, Arc::new(scene)));
                    }
                    Err(err) => {
                        this.maps
                            .map3d
                            .scenes
                            .insert(key, SceneLoad::Failed(format!("{err:#}")));
                    }
                }
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
        None
    }
}

/// Score a single lowercase query token against a lowercase haystack.
/// Higher is better; returns `None` if `needle` is not a fuzzy subsequence.
fn fuzzy_score_token(haystack: &str, needle: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(0);
    }
    if haystack == needle {
        return Some(1000);
    }
    if haystack.starts_with(needle) {
        let extra = (haystack.len().saturating_sub(needle.len()) as i32).min(100);
        return Some(500 - extra);
    }
    if let Some(pos) = haystack.find(needle) {
        let boundary = pos == 0
            || haystack[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| matches!(c, ' ' | '_' | '-' | '/' | '·'));
        let base = if boundary { 350 } else { 200 };
        return Some(base - (pos as i32).min(80));
    }

    let mut need = needle.chars().peekable();
    let mut score = 40i32;
    let mut consecutive = 0i32;
    let mut prev_sep = true;
    let mut gap = 0i32;
    let mut started = false;

    for ch in haystack.chars() {
        let is_sep = matches!(ch, ' ' | '_' | '-' | '/' | '·');
        if need.peek() == Some(&ch) {
            need.next();
            score += 20 + consecutive * 14;
            if prev_sep {
                score += 18;
            }
            if started {
                score -= (gap * 2).min(16);
            }
            started = true;
            consecutive += 1;
            gap = 0;
        } else {
            consecutive = 0;
            if started {
                gap += 1;
            }
        }
        prev_sep = is_sep;
    }

    if need.peek().is_none() {
        Some(score.max(10))
    } else {
        None
    }
}

/// Fuzzy-filter and rank 3D maps by readable name and map ID.
fn fuzzy_filter_maps(maps: &[MapInfo], query: &str) -> Vec<usize> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return (0..maps.len()).collect();
    }
    let mut scored: Vec<(i32, usize)> = Vec::new();
    for (idx, info) in maps.iter().enumerate() {
        let name_l = info.name.as_deref().unwrap_or("").to_ascii_lowercase();
        let id_l = info.id.to_ascii_lowercase();
        let combined = if name_l.is_empty() {
            id_l.clone()
        } else {
            format!("{name_l} {id_l}")
        };
        let mut total = 0i32;
        let mut matched_all = true;
        for tok in &tokens {
            let best = [
                (!name_l.is_empty())
                    .then(|| fuzzy_score_token(&name_l, tok))
                    .flatten(),
                fuzzy_score_token(&id_l, tok),
                fuzzy_score_token(&combined, tok),
            ]
            .into_iter()
            .flatten()
            .max();
            if let Some(s) = best {
                total += s;
            } else {
                matched_all = false;
                break;
            }
        }
        if matched_all {
            scored.push((total, idx));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, idx)| idx).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        Camera, MapInfo, MapPresentation, Vec3, fit_map, frame_player, fuzzy_filter_maps,
        game_to_view,
    };

    #[test]
    fn presentation_tracks_and_clears_render_errors() {
        let mut presentation = MapPresentation::default();
        assert!(!presentation.apply_error_state(false, None));
        assert_eq!(presentation.error, None);

        // Worker reports a GPU error: state transitions and notifies UI.
        assert!(presentation.apply_error_state(false, Some("no Vulkan adapter".into())));
        assert_eq!(presentation.error.as_deref(), Some("no Vulkan adapter"));

        // Repeated identical error does not re-trigger refreshes.
        assert!(!presentation.apply_error_state(false, Some("no Vulkan adapter".into())));

        // A subsequent successful frame clears the error and notifies UI.
        assert!(presentation.apply_error_state(true, None));
        assert_eq!(presentation.error, None);

        // Retry clears both submitted key and stored error.
        assert!(presentation.apply_error_state(false, Some("device lost".into())));
        presentation.clear_for_retry();
        assert_eq!(presentation.error, None);
        assert!(presentation.submitted.is_none());
    }

    #[test]
    fn fuzzy_map_picker_ranks_prefixes_subsequences_and_ids() {
        let maps = vec![
            MapInfo {
                id: "m10_02_00_00".into(),
                name: Some("Forest of Fallen Giants".into()),
                path: String::new(),
            },
            MapInfo {
                id: "m10_04_00_00".into(),
                name: Some("Majula".into()),
                path: String::new(),
            },
            MapInfo {
                id: "m10_00_00_00".into(),
                name: Some("Stormveil Castle".into()),
                path: String::new(),
            },
            MapInfo {
                id: "m10_10_00_00".into(),
                name: Some("Things Betwixt".into()),
                path: String::new(),
            },
        ];

        assert_eq!(fuzzy_filter_maps(&maps, ""), vec![0, 1, 2, 3]);
        assert_eq!(fuzzy_filter_maps(&maps, "maj"), vec![1]);
        assert_eq!(fuzzy_filter_maps(&maps, "stvc"), vec![2]);
        assert_eq!(fuzzy_filter_maps(&maps, "10_02"), vec![0]);
        assert_eq!(fuzzy_filter_maps(&maps, "fall giant"), vec![0]);
        assert!(fuzzy_filter_maps(&maps, "zzzzz").is_empty());
    }

    fn screen_center_offset(camera: &Camera, game_point: Vec3) -> f32 {
        let clip = camera.view_proj(1.5) * game_point.extend(1.0);
        (clip.truncate() / clip.w).truncate().length()
    }

    #[test]
    fn player_framing_centers_game_space_point() {
        let player = Vec3::new(0.1, -10.0, -59.2);
        let mut camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(1.0)));
        frame_player(&mut camera, player);
        assert!(screen_center_offset(&camera, player + Vec3::Y) < 1e-3);
    }

    #[test]
    fn map_fit_centers_bounds() {
        let bounds = (
            Vec3::new(-150.0, -40.0, -260.0),
            Vec3::new(90.0, 60.0, 30.0),
        );
        let camera = fit_map(bounds);
        let center = (bounds.0 + bounds.1) * 0.5;
        assert!(screen_center_offset(&camera, center) < 1e-3);
        assert_eq!(game_to_view(game_to_view(center)), center);
    }
}
