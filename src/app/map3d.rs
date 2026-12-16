//! 3D Map Viewer pane inside the Map tab: unpacks an installed game's MSB
//! environment via `veyveytool_inspector::map3d` and renders it with
//! `veyveytool_gpu::map::MapGpu` (instanced, frustum-culled, toggleable layers,
//! Simplified vs Full-Res modes) on a dedicated background worker thread.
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
use veyveytool_inspector::model::{Camera, Vec3, View};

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

#[derive(Clone, Debug)]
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
    pub(super) fn map3d_action(&mut self, action: Map3dAction, cx: &mut Context<Self>) {
        match action {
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
                        player.coords[1] as f32 + 3.0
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
                    self.status = "Player position is not available yet".into();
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
    fn map3d_y_bounds(&self, game: Game) -> (f32, f32) {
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
    fn map3d_selection_point(&mut self, game: Game) -> Option<Vec3> {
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
    fn ensure_map3d_navigation(&mut self, cx: &mut Context<Self>) {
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
                    Err(error) => this.status = format!("Load 3D map settings: {error:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_map3d_navigation(&mut self, cx: &mut Context<Self>) {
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
    fn map3d_scroll(&mut self, e: &ScrollEvent, scene: &MapScene) {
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
    pub(super) fn map3d_drag_move(&mut self, e: &MouseMoveEvent) -> bool {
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
    fn map3d_tick_edge_pan(&mut self, window: &mut Window) {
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
    fn map3d_center_on_cursor(&mut self, position: Point<Pixels>, scene: &MapScene) {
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

    pub(super) fn map3d_toolbar(&mut self, game: Game, cx: &mut Context<Self>) -> Div {
        let Some(title) = game_to_title(game) else {
            return row().gap_2().child(
                self.button(
                    "map-mode-2d",
                    "2D",
                    Action::Map3d(Map3dAction::Toggle3d(game)),
                    true,
                    cx,
                )
                .small()
                .ghost(),
            );
        };
        self.ensure_catalog_for(title, cx);
        let maps: Arc<[MapInfo]> = self
            .inspector_catalog_arc(title)
            .map(|c| c.maps())
            .unwrap_or_default();
        let player_map = if self.snapshot.game == Some(game) && self.snapshot.connection.is_some() {
            self.snapshot
                .player
                .as_ref()
                .and_then(|p| resolve_player_map_id(&maps, p.map))
        } else {
            None
        };
        let current_map = self
            .maps
            .map3d
            .selected_map
            .get(&title)
            .cloned()
            .or(player_map)
            .or_else(|| maps.first().map(|m| m.id.clone()));

        let map_picker = {
            let label_text = current_map
                .as_deref()
                .map(|id| {
                    maps.iter()
                        .find(|m| m.id == id)
                        .and_then(|m| m.name.clone())
                        .unwrap_or_else(|| id.to_owned())
                })
                .unwrap_or_else(|| "Select map".to_string());
            let picker_open = self.maps.map3d.map_picker_open;
            Button::new("map3d-picker")
                .small()
                .ghost()
                .selected(picker_open)
                .label(label_text)
                .dropdown_caret(true)
                .tooltip("Fuzzy map picker · M")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.map3d_action(Map3dAction::ToggleMapPicker, cx);
                }))
        };

        row()
            .gap_2()
            .child(
                row()
                    .gap_1()
                    .child(
                        self.button(
                            "map-toggle-2d",
                            "2D",
                            Action::Map3d(Map3dAction::Toggle3d(game)),
                            true,
                            cx,
                        )
                        .small()
                        .ghost(),
                    )
                    .child(
                        Button::new("map-toggle-3d-active")
                            .small()
                            .ghost()
                            .selected(true)
                            .label("3D"),
                    ),
            )
            .child(map_picker)
    }

    /// Floating Blender-style viewport overlay (top-left): Settings gear dropdown
    /// for all layers/overlays, shading sphere cluster, and quick Pin Note button.
    fn map3d_viewport_toolbar(&self, game: Game, cx: &Context<Self>) -> AnyElement {
        let desktop = cx.entity();
        let m = &self.maps.map3d;
        let is_simplified = matches!(m.detail, MapDetail::Simplified);
        let accent = self.appearance.accent();

        let view_items: Vec<(&'static str, bool, Map3dAction)> = vec![
            (
                "Map pieces",
                m.layers.has(MapLayers::MAP_PIECES),
                Map3dAction::ToggleLayer(MapLayers::MAP_PIECES),
            ),
            (
                "Objects",
                m.layers.has(MapLayers::OBJECTS),
                Map3dAction::ToggleLayer(MapLayers::OBJECTS),
            ),
            (
                "Enemies",
                m.layers.has(MapLayers::ENEMIES),
                Map3dAction::ToggleLayer(MapLayers::ENEMIES),
            ),
            (
                "Triggers (T)",
                m.layers.has(MapLayers::REGIONS),
                Map3dAction::ToggleLayer(MapLayers::REGIONS),
            ),
            (
                "Grid",
                m.layers.has(MapLayers::GRID),
                Map3dAction::ToggleLayer(MapLayers::GRID),
            ),
            ("Markers", m.show_markers, Map3dAction::ToggleMarkers),
            ("Labels", m.show_labels, Map3dAction::ToggleLabels),
            ("Gizmo", m.show_gizmo, Map3dAction::ToggleGizmo),
            (
                "Cut ceilings (C)",
                m.cut_top.is_some(),
                Map3dAction::ToggleCutTop(game),
            ),
            (
                "Cut floors (B)",
                m.cut_bottom.is_some(),
                Map3dAction::ToggleCutBottom(game),
            ),
            ("Orthographic", m.camera.ortho, Map3dAction::ToggleOrtho),
        ];

        let has_cuts = m.cut_top.is_some() || m.cut_bottom.is_some();
        let nav = m.nav;
        let view_desktop = desktop.clone();
        let settings_btn = Button::new("map3d-view-settings")
            .ghost()
            .small()
            .icon(icon("settings"))
            .tooltip("Layers, grid, gizmo and view options")
            .accessibility_label("View")
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _, _| {
                for (name, checked, action) in &view_items {
                    menu = menu.item(
                        Self::menu_action(
                            &view_desktop,
                            (*name).to_owned(),
                            Action::Map3d(action.clone()),
                        )
                        .checked(*checked),
                    );
                }
                if has_cuts {
                    menu = menu.item(Self::menu_action(
                        &view_desktop,
                        "Reset height cuts (\\)",
                        Action::Map3d(Map3dAction::ResetCuts),
                    ));
                }
                menu = menu
                    .separator()
                    .item(
                        Self::menu_action(
                            &view_desktop,
                            "Simplified (instant)",
                            Action::Map3d(Map3dAction::SetDetail(MapDetail::Simplified)),
                        )
                        .checked(is_simplified),
                    )
                    .item(
                        Self::menu_action(
                            &view_desktop,
                            "Full res (textured)",
                            Action::Map3d(Map3dAction::SetDetail(MapDetail::FullRes {
                                max_texture: 512,
                            })),
                        )
                        .checked(!is_simplified),
                    )
                    .separator();
                for (name, speed) in ZOOM_SPEEDS {
                    menu = menu.item(
                        Self::menu_action(
                            &view_desktop,
                            format!("Zoom speed: {name}"),
                            Action::Map3d(Map3dAction::SetZoomSpeed(speed)),
                        )
                        .checked((nav.zoom_speed - speed).abs() < 0.01),
                    );
                }
                menu = menu
                    .item(
                        Self::menu_action(
                            &view_desktop,
                            "Zoom to mouse position",
                            Action::Map3d(Map3dAction::ToggleZoomToMouse),
                        )
                        .checked(nav.zoom_to_mouse),
                    )
                    .item(
                        Self::menu_action(
                            &view_desktop,
                            "Invert zoom direction",
                            Action::Map3d(Map3dAction::ToggleInvertZoom),
                        )
                        .checked(nav.invert_zoom),
                    )
                    .separator()
                    .item(Self::menu_action(
                        &view_desktop,
                        "Frame all (Home)",
                        Action::Map3d(Map3dAction::FitCamera),
                    ))
                    .item(Self::menu_action(
                        &view_desktop,
                        "Frame selected (F)",
                        Action::Map3d(Map3dAction::FrameSelected(game)),
                    ));
                menu.min_w(px(190.))
            });

        // Blender-style viewport shading sphere buttons (Wireframe, MatCap, Depth, Textured).
        let shading = m.shading;
        let sphere_modes = [
            (MapShading::Wireframe, "Wireframe · hidden-line edges"),
            (MapShading::MatCap, "MatCap · Blender studio clay"),
            (
                MapShading::Depth,
                "Depth · foreground / background separation",
            ),
            (MapShading::Textured, "Textured · full-res map textures"),
        ];
        let mut shading_pill = row()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .items_center()
            .rounded_md()
            .bg(rgba(0x09090bd9));
        for (mode, tip) in sphere_modes {
            let active = shading == mode;
            let sphere: AnyElement = match mode {
                MapShading::Wireframe => div()
                    .relative()
                    .size(px(14.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(if active { 0xffffff } else { 0xa8a4b2 }))
                    .child(
                        div()
                            .absolute()
                            .left(px(5.5))
                            .top(px(0.))
                            .w(px(1.))
                            .h(px(12.))
                            .bg(rgb(if active { 0xffffff } else { 0x8e8a98 })),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(5.5))
                            .w(px(12.))
                            .h(px(1.))
                            .bg(rgb(if active { 0xffffff } else { 0x8e8a98 })),
                    )
                    .into_any_element(),
                MapShading::MatCap => div()
                    .relative()
                    .size(px(14.))
                    .rounded_full()
                    .bg(rgb(0xa39c96))
                    .border_1()
                    .border_color(rgb(if active { 0xffffff } else { 0x5c5856 }))
                    .child(
                        div()
                            .absolute()
                            .left(px(2.5))
                            .top(px(2.))
                            .size(px(5.))
                            .rounded_full()
                            .bg(rgb(0xe8e2db)),
                    )
                    .into_any_element(),
                MapShading::Depth => div()
                    .relative()
                    .size(px(14.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(rgb(0x2d6878))
                    .border_1()
                    .border_color(rgb(if active { 0xffffff } else { 0x457d8c }))
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .w(px(7.))
                            .h(px(14.))
                            .bg(rgb(0xe8c48e)),
                    )
                    .into_any_element(),
                MapShading::Textured => div()
                    .relative()
                    .size(px(14.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(rgb(0x4f6853))
                    .border_1()
                    .border_color(rgb(if active { 0xffffff } else { 0x6f8772 }))
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .w(px(7.))
                            .h(px(7.))
                            .bg(rgb(0x8fa876)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(7.))
                            .top(px(7.))
                            .w(px(7.))
                            .h(px(7.))
                            .bg(rgb(0x8fa876)),
                    )
                    .into_any_element(),
            };
            shading_pill = shading_pill.child(
                div()
                    .id(SharedString::from(format!("map3d-sphere-{mode:?}")))
                    .p(px(3.))
                    .rounded(px(4.))
                    .when(active, |d| d.bg(rgba((accent << 8) | 0x38)))
                    .hover(|d| d.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(tip).build(window, cx)
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.map3d_action(Map3dAction::SetShading(mode), cx);
                    }))
                    .child(sphere),
            );
        }

        let pin_note = self
            .icon_button(
                "map3d-pin-note-btn",
                "pin",
                "Pin a location note at the current 3D focus point",
                Action::Map3d(Map3dAction::PinNoteAtCamera(game)),
                true,
                cx,
            )
            .small();

        let help_btn = Button::new("map3d-help-btn")
            .ghost()
            .small()
            .selected(m.show_help)
            .label("?")
            .tooltip("3D map controls · ?")
            .accessibility_label("3D map controls")
            .on_click(cx.listener(|this, _, _, cx| {
                this.map3d_action(Map3dAction::ToggleHelp, cx);
            }));

        row()
            .absolute()
            .top_2()
            .left_2()
            .gap_1p5()
            .items_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .gap_1()
                    .rounded_md()
                    .bg(rgba(0x09090bd9))
                    .child(settings_btn)
                    .child(pin_note),
            )
            .child(shading_pill)
            .child(div().rounded_md().bg(rgba(0x09090bd9)).child(help_btn))
            .into_any_element()
    }

    /// Floating Blender-style orientation gizmo + camera drag tools (top-right),
    /// matching the Boss 3D viewer's gold UX.
    fn map3d_navigation_gizmo(
        &self,
        game: Game,
        has_live_player: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let bounds = self.maps.map3d.bounds.borrow();
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if height > 0. && height < 150. {
            return div().into_any_element();
        }
        let scale = if width < 420. || height < 300. {
            0.75
        } else {
            1.
        };
        let camera = self.maps.map3d.camera;
        let show_gizmo = self.maps.map3d.show_gizmo;
        let has_selection = self.maps.map3d.selected.is_some()
            || self
                .maps
                .views
                .get(veyveytool_core::route::game_id(game))
                .is_some_and(|v| v.selected.is_some());
        let mut gizmo_el: Option<AnyElement> = None;
        if show_gizmo {
            let forward = (camera.target - camera.eye()).normalize_or_zero();
            let right = Vec3::new(camera.yaw.cos(), 0.0, -camera.yaw.sin());
            let up = right.cross(forward);
            let axes = [
                ("X", Vec3::NEG_X, 0xe36b7a),
                ("Y", Vec3::Y, 0x7ecb85),
                ("Z", Vec3::Z, 0x73a9ed),
            ];
            let points = axes.map(|(_, dir, color)| {
                (
                    (48.0 + dir.dot(right) * 30.0) * scale,
                    (48.0 - dir.dot(up) * 30.0) * scale,
                    color,
                )
            });
            let mut gizmo = div()
                .id("map3d-axis-gizmo")
                .relative()
                .w(px(96. * scale))
                .h(px(96. * scale))
                .cursor_grab()
                .child(
                    canvas(
                        move |bounds, _, _| bounds,
                        move |bounds, _, window, _| {
                            for (x, y, color) in points {
                                let mut line = PathBuilder::stroke(px(2.));
                                line.move_to(
                                    bounds.origin + point(px(48. * scale), px(48. * scale)),
                                );
                                line.line_to(bounds.origin + point(px(x), px(y)));
                                if let Ok(path) = line.build() {
                                    window.paint_path(path, rgb(color));
                                }
                            }
                        },
                    )
                    .size_full(),
                );
            let mut order = [0usize, 1, 2];
            order.sort_by(|a, b| axes[*b].1.dot(forward).total_cmp(&axes[*a].1.dot(forward)));
            for i in order {
                let (name, _, color) = axes[i];
                let (x, y, _) = points[i];
                gizmo = gizmo.child(
                    div()
                        .id(SharedString::from(format!("map3d-axis-{name}")))
                        .absolute()
                        .left(px(x - 10. * scale))
                        .top(px(y - 10. * scale))
                        .size(px(20. * scale))
                        .rounded_full()
                        .bg(rgb(color))
                        .text_color(rgb(BG))
                        .text_size(px(11. * scale))
                        .font_weight(FontWeight::BOLD)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(name)
                        .cursor_pointer()
                        .tooltip(move |window, cx| {
                            gpui::component::tooltip::Tooltip::new(match i {
                                0 => "Right / left · drag to orbit",
                                1 => "Top / bottom · drag to orbit",
                                _ => "Front / back · drag to orbit",
                            })
                            .build(window, cx)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                this.maps.map3d.drag = Some((e.position, MapDrag::Axis(i, false)));
                                cx.stop_propagation();
                            }),
                        ),
                );
            }
            gizmo_el = Some(gizmo.into_any_element());
        }

        let drag_tool = |id: &'static str, glyph: &str, tip: &'static str, drag: MapDrag| {
            div()
                .id(id)
                .rounded_md()
                .bg(rgba(0x09090bb3))
                .cursor_grab()
                .child(
                    Button::new(format!("{id}-btn"))
                        .ghost()
                        .small()
                        .icon(icon(glyph))
                        .accessibility_label(tip)
                        .tooltip(tip),
                )
                .capture_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    if e.button != MouseButton::Left {
                        return;
                    }
                    this.maps.map3d.drag = Some((e.position, drag));
                    cx.stop_propagation();
                }))
        };

        let tools = row()
            .justify_end()
            .gap_1()
            .children(has_live_player.then(|| {
                self.icon_button(
                    "map3d-find-me",
                    "person",
                    "Jump to player location · P / 0",
                    Action::Map3d(Map3dAction::JumpToPlayer(game)),
                    true,
                    cx,
                )
                .small()
                .bg(rgba(0x09090bb3))
            }))
            .child(drag_tool(
                "map3d-pan-tool",
                "pan",
                "Pan · drag",
                MapDrag::Pan,
            ))
            .child(drag_tool(
                "map3d-zoom-tool",
                "search",
                "Zoom · drag",
                MapDrag::Zoom,
            ))
            .child(
                self.icon_button(
                    "map3d-ortho-btn",
                    "target",
                    if camera.ortho {
                        "Orthographic (click for perspective)"
                    } else {
                        "Perspective (click for orthographic)"
                    },
                    Action::Map3d(Map3dAction::ToggleOrtho),
                    true,
                    cx,
                )
                .small()
                .selected(camera.ortho)
                .bg(rgba(0x09090bb3)),
            )
            .children(has_selection.then(|| {
                self.icon_button(
                    "map3d-frame-selected-btn",
                    "fullscreen-exit",
                    "Frame selected · F",
                    Action::Map3d(Map3dAction::FrameSelected(game)),
                    true,
                    cx,
                )
                .small()
                .bg(rgba(0x09090bb3))
            }))
            .child(
                self.icon_button(
                    "map3d-frame-btn",
                    "fullscreen",
                    "Frame all · Home",
                    Action::Map3d(Map3dAction::FitCamera),
                    true,
                    cx,
                )
                .small()
                .bg(rgba(0x09090bb3)),
            );

        column()
            .absolute()
            .top_2()
            .right_2()
            .items_end()
            .gap_1()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(gizmo_el)
            .child(tools)
            .into_any_element()
    }

    pub(super) fn map3d_canvas(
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
                        color: super::map::tint(place.icon),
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
        let has_live_player = attached_player.is_some();
        let live_player: Option<[f32; 3]> = attached_player.as_ref().and_then(|p| {
            let target_map = map_bytes?;
            (p.map == target_map || (p.map[0] == target_map[0] && p.map[1] == target_map[1]))
                .then_some(p.coords)
        });

        let render_stats = presentation.borrow().stats;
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
                if shown.scene_id != Some(scene_id) {
                    if let Some(old) = shown.image.take() {
                        let _ = window.drop_image(old);
                    }
                    shown.scene_id = Some(scene_id);
                }
                if shown.submitted.as_ref() != Some(&key) {
                    pipeline.submit(RenderReq {
                        key: key.clone(),
                        scene: paint_scene.clone(),
                    });
                    shown.submitted = Some(key.clone());
                }
                let (ready, active, _err) = pipeline.take();
                if let Some(frame) = ready
                    && frame.key.scene_id == scene_id
                    && let Some(buf) = image::RgbaImage::from_raw(
                        frame.key.size[0],
                        frame.key.size[1],
                        frame.pixels,
                    )
                {
                    let img = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
                    if let Some(old) = shown.image.replace(img) {
                        let _ = window.drop_image(old);
                    }
                    shown.stats = frame.stats;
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
                let mut draw_list: Vec<(Vec<(Vec3, Vec3)>, u32, bool)> = Vec::new();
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
                    if this.canvas_pan.is_some() {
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
                if this.canvas_pan.is_some() || this.canvas_drag.is_some() {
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
                                            super::map::MapAction::Select(game, Some(idx), false),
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
                }
                pins
            })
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
            .children(region_hover_callout)
            .children(self.map3d_help_overlay(cx))
            .children(picker_overlay)
            .into_any_element()
    }

    /// Floating keyboard & mouse controls cheat-sheet toggled by `?` / `F1` / `H`.
    fn map3d_help_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.maps.map3d.show_help {
            return None;
        }
        let key_row = |keys: &'static str, desc: &'static str| {
            row()
                .gap_2()
                .items_center()
                .justify_between()
                .py(px(2.))
                .child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(3.))
                        .bg(rgba(0xffffff12))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .text_size(px(11.))
                        .text_color(rgb(0xe8e4ec))
                        .whitespace_nowrap()
                        .child(keys),
                )
                .child(muted(desc).text_size(px(11.5)).whitespace_nowrap())
        };

        let camera_col = column()
            .flex_1()
            .gap(px(3.))
            .child(
                label("Camera")
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pb_1(),
            )
            .child(key_row("Left drag", "Orbit"))
            .child(key_row("Shift + drag / Middle", "Pan (edge-glide)"))
            .child(key_row("Ctrl + drag", "Zoom"))
            .child(key_row("Wheel", "Zoom to cursor"))
            .child(key_row("Ctrl / Shift + Wheel", "Pan H / V"))
            .child(key_row("Double-click", "Center on surface"))
            .child(key_row("Home", "Frame all"))
            .child(key_row("F / .", "Frame selected"))
            .child(key_row("P / 0", "Jump to player"))
            .child(key_row("1 / 3 / 7 (+Ctrl)", "Axis views"))
            .child(key_row("5", "Orthographic"));

        let slice_col = column()
            .flex_1()
            .gap(px(3.))
            .child(
                label("Slicing & Map")
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pb_1(),
            )
            .child(key_row("C", "Cut ceilings"))
            .child(key_row("B / Shift+C", "Cut floors"))
            .child(key_row("[ / ]", "Ceiling down / up"))
            .child(key_row("Shift+[ / ]", "Floor down / up"))
            .child(key_row("Ctrl / Alt + slice", "0.5 m / 12 m step"))
            .child(key_row("Alt + Wheel", "Ceiling slice"))
            .child(key_row("Alt+Shift + Wheel", "Floor slice"))
            .child(key_row("\\", "Reset cuts"))
            .child(key_row("T", "Toggle triggers"))
            .child(key_row("M / Ctrl+P", "Fuzzy map picker"))
            .child(key_row("? / F1 / H", "Controls"));

        let mut legend = row()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1()
            .pt_2()
            .border_t_1()
            .border_color(rgb(BORDER));
        for kind in [
            RegionKind::Boss,
            RegionKind::Hazard,
            RegionKind::Transition,
            RegionKind::Spawn,
            RegionKind::Invasion,
            RegionKind::Enemy,
            RegionKind::Trigger,
            RegionKind::Environment,
            RegionKind::Other,
        ] {
            legend = legend.child(
                row()
                    .gap(px(5.))
                    .items_center()
                    .child(div().size(px(8.)).rounded_full().bg(rgb(kind.rgb_hex())))
                    .child(muted(kind.label()).text_size(px(11.))),
            );
        }

        let card = div()
            .id("map3d-help-card")
            .w(px(560.))
            .max_w(px(620.))
            .p_3()
            .rounded_lg()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .pb_2()
                    .mb_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(label("3D Map Controls").font_weight(FontWeight::SEMIBOLD))
                    .child(
                        Button::new("map3d-help-close")
                            .xsmall()
                            .ghost()
                            .label("×")
                            .tooltip("Close · Esc")
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.maps.map3d.show_help = false;
                                this.maps.map3d.focus_in(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                row()
                    .gap_4()
                    .items_start()
                    .child(camera_col)
                    .child(slice_col),
            )
            .child(div().mt_3().child(legend));

        Some(
            div()
                .id("map3d-help-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x00000055))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.maps.map3d.show_help = false;
                        this.maps.map3d.focus_in(window, cx);
                        cx.notify();
                    }),
                )
                .child(card)
                .into_any_element(),
        )
    }

    /// Floating fuzzy-searchable map picker overlay inside the 3D viewport.
    fn map3d_picker_overlay(
        &mut self,
        title: Title,
        maps: &Arc<[MapInfo]>,
        current_map: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.maps.map3d.map_picker_open {
            return None;
        }
        self.maps.map3d.map_picker_title = Some(title);
        if self.maps.map3d.map_picker_input.is_none() {
            let input =
                cx.new(|cx| InputState::new(window, cx).placeholder("Search maps by name or ID…"));
            let sub = cx.subscribe_in(
                &input,
                window,
                |this, state, event, window, cx| match event {
                    InputEvent::Change => {
                        this.maps.map3d.map_picker_query = state.read(cx).value().to_string();
                        this.maps.map3d.map_picker_cursor = 0;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        let Some(active_title) = this.maps.map3d.map_picker_title else {
                            return;
                        };
                        let Some(cat) = this.inspector_catalog_arc(active_title) else {
                            return;
                        };
                        let maps = cat.maps();
                        let matches = fuzzy_filter_maps(&maps, &this.maps.map3d.map_picker_query);
                        let idx = this
                            .maps
                            .map3d
                            .map_picker_cursor
                            .min(matches.len().saturating_sub(1));
                        if let Some(&map_idx) = matches.get(idx)
                            && let Some(info) = maps.get(map_idx)
                        {
                            let id = info.id.clone();
                            this.map3d_action(Map3dAction::SelectMap(active_title, id), cx);
                            this.maps.map3d.focus_in(window, cx);
                        }
                    }
                    _ => {}
                },
            );
            self.maps.map3d.map_picker_input = Some(input);
            self.maps.map3d.map_picker_sub = Some(sub);
        }

        let input = self.maps.map3d.map_picker_input.clone()?;
        if self.maps.map3d.map_picker_focus_pending {
            self.maps.map3d.map_picker_focus_pending = false;
            input.update(cx, |st, cx| {
                if !st.value().is_empty() {
                    st.set_value("", window, cx);
                }
                st.focus(window, cx);
            });
        }

        let query = self.maps.map3d.map_picker_query.clone();
        let filtered = fuzzy_filter_maps(maps, &query);
        let match_count = filtered.len();
        let total_count = maps.len();
        if match_count == 0 {
            self.maps.map3d.map_picker_cursor = 0;
        } else if self.maps.map3d.map_picker_cursor >= match_count {
            self.maps.map3d.map_picker_cursor = match_count - 1;
        }
        let cursor = self.maps.map3d.map_picker_cursor;
        let accent = self.appearance.accent();
        let scroll = self.maps.map3d.map_picker_scroll.clone();

        let count_text = if query.trim().is_empty() {
            format!("{total_count}")
        } else {
            format!("{match_count}/{total_count}")
        };

        let mut list = column()
            .id("map3d-picker-list")
            .track_scroll(&scroll)
            .overflow_y_scroll()
            .max_h(px(360.))
            .gap(px(2.))
            .p_1();

        if filtered.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_3()
                    .child(muted("No matching maps").text_size(px(12.))),
            );
        } else {
            for (row_idx, &map_idx) in filtered.iter().take(200).enumerate() {
                let info = &maps[map_idx];
                let is_current = info.id == current_map;
                let is_cursor = row_idx == cursor;
                let map_id_click = info.id.clone();
                let display_name = info.name.clone().unwrap_or_else(|| info.id.clone());
                let show_id = info.name.is_some();

                list = list.child(
                    div()
                        .id(SharedString::from(format!("map3d-pick-row-{row_idx}")))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py(px(5.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .bg(if is_cursor {
                            rgba(0xffffff18)
                        } else {
                            rgba(0x00000000)
                        })
                        .hover(|s| s.bg(rgba(0xffffff14)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.map3d_action(
                                Map3dAction::SelectMap(title, map_id_click.clone()),
                                cx,
                            );
                            this.maps.map3d.focus_in(window, cx);
                        }))
                        .child(div().size(px(6.)).rounded_full().bg(if is_current {
                            rgb(accent)
                        } else {
                            rgba(0x00000000)
                        }))
                        .child(
                            label(display_name)
                                .text_size(px(12.5))
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .when(show_id, |el| {
                            el.child(muted(info.id.clone()).text_size(px(11.)))
                        }),
                );
            }
        }

        let picker_card = div()
            .id("map3d-picker-card")
            .absolute()
            .top_2()
            .left_2()
            .w(px(360.))
            .rounded_lg()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => {
                        this.maps.map3d.map_picker_open = false;
                        this.maps.map3d.focus_in(window, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "down" => {
                        if match_count > 0 {
                            let next = (this.maps.map3d.map_picker_cursor + 1) % match_count;
                            this.maps.map3d.map_picker_cursor = next;
                            this.maps.map3d.map_picker_scroll.scroll_to_item(next);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "up" => {
                        if match_count > 0 {
                            let next = this
                                .maps
                                .map3d
                                .map_picker_cursor
                                .checked_sub(1)
                                .unwrap_or(match_count - 1);
                            this.maps.map3d.map_picker_cursor = next;
                            this.maps.map3d.map_picker_scroll.scroll_to_item(next);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .p_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(Input::new(&input).small().flex_1())
                    .child(muted(count_text).text_size(px(11.))),
            )
            .child(list);

        Some(
            div()
                .id("map3d-picker-backdrop")
                .absolute()
                .inset_0()
                .bg(rgba(0x00000040))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.maps.map3d.map_picker_open = false;
                        this.maps.map3d.focus_in(window, cx);
                        cx.notify();
                    }),
                )
                .child(picker_card)
                .into_any_element(),
        )
    }

    /// Detail panel for a selected 3D enemy, trigger/region, or pinned location note.
    pub(super) fn map3d_selection_detail(
        &mut self,
        game: Game,
        selection: &Map3dSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let edition = veyveytool_core::maps::GameEdition::from(game);
        let title = game_to_title(game);
        let full_res = matches!(self.maps.map3d.detail, MapDetail::FullRes { .. });

        let lookup_scene = |map_id: &str| -> Option<Arc<MapScene>> {
            let t = title?;
            for res_flag in [full_res, !full_res] {
                if let Some(SceneLoad::Ready(_, s)) =
                    self.maps
                        .map3d
                        .scenes
                        .get(&(t, map_id.to_owned(), res_flag))
                {
                    return Some(s.clone());
                }
            }
            None
        };

        let (heading, subtitle, map_id, coords, yaw_rad, accent_color, note_label, region_meta) =
            match selection {
                Map3dSelection::Enemy { map_id, index } => {
                    let Some(scene) = lookup_scene(map_id) else {
                        return column()
                            .p_3()
                            .child(muted("Map scene not loaded"))
                            .into_any_element();
                    };
                    let Some(enemy) = scene.enemies.get(*index) else {
                        return column()
                            .p_3()
                            .child(muted("Enemy not found"))
                            .into_any_element();
                    };
                    let kind = if enemy.is_boss { "Boss" } else { "Enemy" };
                    let sub = format!("{kind} · {} · {} · {map_id}", enemy.model_name, enemy.name);
                    let c = [
                        f64::from(enemy.position.x),
                        f64::from(enemy.position.y),
                        f64::from(enemy.position.z),
                    ];
                    let lbl = format!("{} ({})", enemy.display_name, enemy.model_name);
                    (
                        enemy.display_name.clone(),
                        sub,
                        map_id.clone(),
                        c,
                        f64::from(enemy.rotation_deg.y).to_radians(),
                        if enemy.is_boss { 0xf5b83d } else { 0xe5534b },
                        lbl,
                        None,
                    )
                }
                Map3dSelection::Region { map_id, index } => {
                    let Some(scene) = lookup_scene(map_id) else {
                        return column()
                            .p_3()
                            .child(muted("Map scene not loaded"))
                            .into_any_element();
                    };
                    let Some(reg) = scene.regions.get(*index) else {
                        return column()
                            .p_3()
                            .child(muted("Trigger not found"))
                            .into_any_element();
                    };
                    let shape_desc = reg.shape_label();
                    let name = if reg.name.is_empty() {
                        format!("{} #{index}", reg.kind.label())
                    } else {
                        reg.name.clone()
                    };
                    let sub = match reg.msb_type {
                        Some(msb_ty) => format!("{} ({msb_ty}) · {map_id}", reg.kind.label()),
                        None => format!("{} · {map_id}", reg.kind.label()),
                    };
                    let c = [
                        f64::from(reg.position.x),
                        f64::from(reg.position.y),
                        f64::from(reg.position.z),
                    ];
                    let mut rows: Vec<(String, String, Option<String>)> =
                        vec![("Shape".into(), shape_desc, None)];
                    if let Some(eid) = reg.entity_id {
                        let s = eid.to_string();
                        rows.push(("Entity ID".into(), s.clone(), Some(s)));
                    }
                    if !reg.raw_name.is_empty() && reg.raw_name != name {
                        rows.push((
                            "MSB name".into(),
                            reg.raw_name.clone(),
                            Some(reg.raw_name.clone()),
                        ));
                    }
                    if reg.rotation_deg.length_squared() > 0.01 {
                        rows.push((
                            "Rotation".into(),
                            format!(
                                "{:.1}°, {:.1}°, {:.1}°",
                                reg.rotation_deg.x, reg.rotation_deg.y, reg.rotation_deg.z
                            ),
                            None,
                        ));
                    }
                    (
                        name.clone(),
                        sub,
                        map_id.clone(),
                        c,
                        f64::from(reg.rotation_deg.y).to_radians(),
                        reg.kind.rgb_hex(),
                        name,
                        Some((reg.kind.label(), rows)),
                    )
                }
                Map3dSelection::Note {
                    map_id,
                    coordinates,
                    label,
                } => (
                    label.clone(),
                    format!("Location note · {map_id}"),
                    map_id.clone(),
                    *coordinates,
                    0.0,
                    0xf0c27a,
                    label.clone(),
                    None,
                ),
            };

        let coords_f32 = [coords[0] as f32, coords[1] as f32, coords[2] as f32];
        let attached_here = self.snapshot.connection.is_some() && self.snapshot.game == Some(game);
        let warp_target = parse_map_id_bytes(&map_id).and_then(|bytes| {
            veyveytool_core::maps::warp::point_for_map(edition, bytes, coords, yaw_rad)
        });

        let mut body = column().gap_3().p_3();
        body = body.child(
            row()
                .gap_2()
                .items_center()
                .child(div().size(px(12.)).rounded_full().bg(rgb(accent_color)))
                .child(
                    column()
                        .min_w_0()
                        .flex_1()
                        .child(label(heading).font_weight(FontWeight::SEMIBOLD).truncate())
                        .child(muted(subtitle).truncate()),
                )
                .children(region_meta.as_ref().map(|(kind_lbl, _)| {
                    div()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(rgba((accent_color << 8) | 0x26))
                        .text_size(px(11.))
                        .text_color(rgb(accent_color))
                        .whitespace_nowrap()
                        .child(*kind_lbl)
                })),
        );
        let coords_text = format!("{:.1}, {:.1}, {:.1}", coords[0], coords[1], coords[2]);
        body = body.child(
            row()
                .h(px(ROW_HEIGHT))
                .gap_2()
                .items_center()
                .child(label("Coordinates").flex_1())
                .child(muted(coords_text.clone()))
                .child(
                    self.button(
                        "map3d-copy-coords",
                        "",
                        Action::Go(Destination::Copy(coords_text)),
                        true,
                        cx,
                    )
                    .xsmall()
                    .ghost()
                    .icon(icon("copy"))
                    .tooltip("Copy coordinates"),
                ),
        );
        if let Some((_, rows)) = region_meta {
            for (i, (k, v, copy_val)) in rows.into_iter().enumerate() {
                body = body.child(
                    row()
                        .h(px(ROW_HEIGHT))
                        .gap_2()
                        .items_center()
                        .child(label(k).flex_1())
                        .child(muted(v).truncate())
                        .children(copy_val.map(|val| {
                            self.button(
                                format!("map3d-reg-copy-{i}"),
                                "",
                                Action::Go(Destination::Copy(val)),
                                true,
                                cx,
                            )
                            .xsmall()
                            .ghost()
                            .icon(icon("copy"))
                            .tooltip("Copy value")
                        })),
                );
            }
        }

        let mut actions = row().gap_2();
        if let Some(target) = warp_target {
            let ready = attached_here && self.ready();
            actions = actions.child(
                self.button(
                    format!("map3d-warp-{map_id}-{:.1}-{:.1}", coords[0], coords[2]),
                    "Warp here",
                    Action::Map(super::map::MapAction::WarpTarget(game, target)),
                    ready,
                    cx,
                )
                .primary()
                .icon(icon("travel"))
                .flex_1()
                .tooltip(if ready {
                    "Warp directly to these native map coordinates"
                } else {
                    "Attach to the game to warp"
                }),
            );
        } else {
            actions = actions.child(
                Button::new("map3d-warp-unavailable")
                    .label("Warp unavailable")
                    .disabled(true)
                    .flex_1()
                    .tooltip("No coordinate warp anchor is registered for this map"),
            );
        }
        actions = actions.child(
            self.button(
                "map3d-focus-selected",
                "Focus",
                Action::Map3d(Map3dAction::FocusPoint(coords_f32)),
                true,
                cx,
            )
            .ghost(),
        );
        body = body.child(actions);

        // Persistent location-referenced note in the active MapInstance (`data.sqlite`).
        let target = veyveytool_core::maps::AnnotationTarget::Position {
            position: veyveytool_core::maps::Position {
                space_id: map_id.clone(),
                coordinates: coords,
                accuracy: veyveytool_core::maps::Accuracy::FilePlacement,
            },
        };
        let instance_id = self.maps.instances.active_mut(edition).id;
        let key = format!("{instance_id}|{target:?}");
        if !self.maps.notes.contains_key(&key) {
            let text = self
                .maps
                .instances
                .active(edition)
                .and_then(|i| i.note(&target))
                .map(|n| n.note.clone())
                .unwrap_or_default();
            let state = cx.new(|cx| {
                let mut state = gpui::component::input::TextareaState::new(window, cx)
                    .placeholder("Notes for this location. Link places with [[Name]].");
                state.set_value(text, window, cx);
                state
            });
            let note_target = target.clone();
            let save_label = note_label.clone();
            let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    let value = state.read(cx).value().to_string();
                    this.maps
                        .instances
                        .active_mut(edition)
                        .edit(&note_target, |n| {
                            n.note = value;
                            if n.label.is_empty() {
                                n.label = save_label.clone();
                            }
                        });
                    this.schedule_instances_save(cx);
                    this.refresh_note_tokens(state, &[edition], cx);
                }
            });
            self.refresh_note_tokens(&state, &[edition], cx);
            self.maps.notes.insert(
                key.clone(),
                NotesEntry {
                    state,
                    _subscription: subscription,
                },
            );
        }
        let state = self.maps.notes[&key].state.clone();
        body = body.child(
            column()
                .gap_1()
                .child(super::widgets::card_title("Location note"))
                .child(self.note_editor(&state, cx).h(px(140.))),
        );

        body.into_any_element()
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
    use super::{Camera, MapInfo, Vec3, fit_map, frame_player, fuzzy_filter_maps, game_to_view};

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
