//! 3D Map Viewer pane inside the Map tab: unpacks an installed game's MSB
//! environment via `veyveytool_inspector::map3d` and renders it with
//! `veyveytool_gpu::map::MapGpu` (instanced, frustum-culled, toggleable layers,
//! Simplified vs Full-Res modes) on a dedicated background worker thread.
mod actions;
mod camera_path;
mod controls;
mod cuts;
mod gizmo;
mod help;
mod input;
mod navigation;
mod overlays;
mod picker;
mod pins;
mod render;
mod selection;
mod viewport;

use super::*;
use cuts::HeightCuts;
use gpui::component::menu::DropdownMenu as _;
use picker::MapPicker;
use render::MapRenderer;
use selection::region_title;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use veyveytool_core::maps::warp::{format_map_id, parse_map_id};
use veyveytool_gpu::map::{MapRenderStats, MapShading};
use veyveytool_inspector::Title;
use veyveytool_inspector::map3d::{
    MapDetail, MapInfo, MapLayers, MapScene, RegionKind, project_segment,
};
use veyveytool_inspector::model::{Camera, Mat4, Vec3, View};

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
/// Zoom speeds offered in the view menu (Blender's zoom sensitivity).
const ZOOM_SPEEDS: [(&str, f32); 4] = [
    ("Slow", 0.5),
    ("Normal", 1.0),
    ("Fast", 2.0),
    ("Very fast", 3.5),
];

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

/// What the viewport draws and how.
struct MapDisplay {
    detail: MapDetail,
    shading: MapShading,
    layers: MapLayers,
    markers: bool,
    labels: bool,
    gizmo: bool,
}

impl Default for MapDisplay {
    fn default() -> Self {
        Self {
            detail: MapDetail::Simplified,
            shading: MapShading::MatCap,
            layers: MapLayers::DEFAULT,
            markers: true,
            labels: false,
            gizmo: true,
        }
    }
}

impl MapDisplay {
    fn full_res(&self) -> bool {
        matches!(self.detail, MapDetail::FullRes { .. })
    }

    /// Changes the detail level and picks the shading that suits it.
    fn set_detail(&mut self, detail: MapDetail) {
        self.detail = detail;
        self.shading = match detail {
            MapDetail::Simplified => MapShading::MatCap,
            MapDetail::FullRes { .. } => MapShading::Textured,
        };
    }

    /// Textures only exist in full resolution, so textured shading loads it.
    fn set_shading(&mut self, shading: MapShading) {
        self.shading = shading;
        if shading == MapShading::Textured && !self.full_res() {
            self.detail = MapDetail::FullRes { max_texture: 512 };
        }
    }
}

/// Loaded and loading scenes, by game, map and whether they are full resolution.
struct SceneStore {
    loads: HashMap<(Title, String, bool), SceneLoad>,
    next_id: u64,
}

impl Default for SceneStore {
    fn default() -> Self {
        Self {
            loads: HashMap::new(),
            next_id: 1,
        }
    }
}

impl SceneStore {
    /// The loaded scenes of a map, the wanted detail level first.
    fn loaded(
        &self,
        title: Title,
        map_id: &str,
        full_res: bool,
    ) -> impl Iterator<Item = &Arc<MapScene>> {
        [full_res, !full_res].into_iter().filter_map(move |res| {
            match self.loads.get(&(title, map_id.to_owned(), res)) {
                Some(SceneLoad::Ready(_, scene)) => Some(scene),
                _ => None,
            }
        })
    }
}

/// The marker or trigger outline under the cursor.
#[derive(Default)]
struct MapHover {
    pin: Option<String>,
    /// Trigger volume currently hovered by its wireframe edge (`(region_index, viewport_local_pos)`).
    region: Option<(usize, Point<Pixels>)>,
}

/// Mouse buttons held over the viewport and what they drag.
#[derive(Default)]
struct MapPointer {
    drag: Option<(Point<Pixels>, MapDrag)>,
    /// A camera-path key being moved in the map.
    camera_key: Option<camera_path::KeyDrag>,
    /// Active sticky Shift+Middle pan hold: `(last_cursor, last_edge_pan_tick)`.
    /// Stays in pan mode while Middle is held and glides continuously when the
    /// cursor is held near or past a viewport edge.
    pan_hold: Option<(Point<Pixels>, Instant)>,
    /// Where the current left/middle press started and whether it has moved
    /// far enough to count as a drag rather than a click.
    press: Option<(Point<Pixels>, bool)>,
}

/// Where to point the camera once a map's scene loads.
struct PendingFocus {
    title: Title,
    map_id: String,
    target: Vec3,
    /// Frame it as the player instead of just centering on it.
    player: bool,
}

pub(super) struct Map3dState {
    selected_map: HashMap<Title, String>,
    display: MapDisplay,
    cuts: HeightCuts,
    show_help: bool,
    picker: MapPicker,
    /// What is selected in a game's 3D map. The games share this state.
    selected: Option<(Game, Map3dSelection)>,
    hover: MapHover,
    pointer: MapPointer,
    scenes: SceneStore,
    camera: Camera,
    /// The map the camera was placed in.
    camera_for: Option<(Title, String)>,
    /// Frame the whole map again on the next frame.
    refit: bool,
    pending_focus: Option<PendingFocus>,
    /// The surface point last zoomed toward, reused while the cursor stays put.
    zoom_pivot: Option<(Point<Pixels>, Vec3)>,
    nav: MapNavigation,
    nav_state: NavLoad,
    bounds: Rc<RefCell<Bounds<Pixels>>>,
    focus: Option<FocusHandle>,
    renderer: MapRenderer,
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
            display: MapDisplay::default(),
            cuts: HeightCuts::default(),
            show_help: false,
            picker: MapPicker::default(),
            selected: None,
            hover: MapHover::default(),
            pointer: MapPointer::default(),
            scenes: SceneStore::default(),
            camera: Camera::fit((Default::default(), Default::default())),
            camera_for: None,
            refit: false,
            pending_focus: None,
            zoom_pivot: None,
            nav: MapNavigation::default(),
            nav_state: NavLoad::Unloaded,
            bounds: Rc::new(RefCell::new(Bounds::default())),
            focus: None,
            renderer: MapRenderer::default(),
        }
    }
}

impl Map3dState {
    pub(super) fn selected(&self, game: Game) -> Option<&Map3dSelection> {
        let (of, selection) = self.selected.as_ref()?;
        (*of == game).then_some(selection)
    }

    pub(super) fn deselect(&mut self, game: Game) {
        self.selected.take_if(|(of, _)| *of == game);
    }

    /// Drop every scene, as the game folders changed.
    pub(super) fn forget_scenes(&mut self) {
        self.scenes.loads.clear();
        self.camera_for = None;
        self.selected = None;
        self.hover.region = None;
    }

    pub(super) fn cancel_drag(&mut self) {
        self.pointer.drag = None;
        self.pointer.pan_hold = None;
        self.pointer.press = None;
    }

    fn select_map(&mut self, title: Title, map_id: String) {
        self.selected_map.insert(title, map_id);
        self.refit = true;
        self.selected = None;
        self.hover.region = None;
        self.cuts = HeightCuts::default();
        self.picker.open = false;
    }

    /// The help overlay and the map picker replace each other.
    fn toggle_picker(&mut self) {
        if self.picker.open {
            self.picker.open = false;
        } else {
            self.show_help = false;
            self.picker.show();
        }
    }

    fn toggle_help(&mut self) {
        self.show_help = !self.show_help;
        if self.show_help {
            self.picker.open = false;
        }
    }

    fn toggle_layer(&mut self, flag: u32) {
        self.display.layers.toggle(flag);
        if !self.display.layers.has(MapLayers::REGIONS) {
            self.hover.region = None;
        }
    }

    /// Center on a game-space point, near enough to see it.
    fn focus_point(&mut self, point: Vec3) {
        aim_camera(&mut self.camera, point, false);
        self.mark_moved();
    }

    /// Frame the whole map again on the next frame.
    fn fit_camera(&mut self) {
        self.refit = true;
        self.mark_moved();
    }

    /// Show `map_id` with the camera on `target`, once it is loaded.
    fn go_to(&mut self, title: Title, map_id: String, target: Vec3, player: bool) {
        let previous = self.selected_map.insert(title, map_id.clone());
        if previous.as_ref() != Some(&map_id) {
            self.cuts = HeightCuts::default();
        }
        self.refit = false;
        let place = (title, map_id);
        if self.camera_for.as_ref() == Some(&place) {
            aim_camera(&mut self.camera, target, player);
        } else {
            let (title, map_id) = place;
            self.pending_focus = Some(PendingFocus {
                title,
                map_id,
                target,
                player,
            });
        }
    }

    /// Place the camera in a map it isn't in yet: on the pending focus when
    /// that is for this map, else framing everything.
    fn enter_scene(&mut self, title: Title, map_id: &str, scene: &MapScene) {
        let entered = !matches!(&self.camera_for, Some((t, m)) if *t == title && m == map_id);
        if !entered && !self.refit {
            return;
        }
        if entered {
            self.cuts = HeightCuts::default();
        }
        self.refit = false;
        self.camera = fit_scene(scene);
        if let Some(focus) = self
            .pending_focus
            .take_if(|f| f.title == title && f.map_id == map_id)
        {
            aim_camera(&mut self.camera, focus.target, focus.player);
        }
        self.camera_for = Some((title, map_id.to_owned()));
    }

    fn focus_handle(&mut self, cx: &mut Context<Desktop>) -> FocusHandle {
        self.focus.get_or_insert_with(|| cx.focus_handle()).clone()
    }

    fn focus_in(&mut self, window: &mut Window, cx: &mut Context<Desktop>) {
        let handle = self.focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn mark_moved(&self) {
        self.renderer.mark_moved();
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
/// (DS2's valley cliffs) sits between the view and the map. Under a cave
/// ceiling or a tree that would show next to nothing: then from outside.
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
    if best.0 < camera.distance * 0.25 {
        camera.pitch = 0.75;
        return camera;
    }
    camera.pitch = best.1;
    camera.distance = best.0 * 0.9;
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

/// Point the camera at a game-space position, keeping its angle unless it is
/// the player's.
fn aim_camera(camera: &mut Camera, target: Vec3, player: bool) {
    if player {
        frame_player(camera, target);
    } else {
        camera.target = game_to_view(target);
        camera.distance = camera.distance.clamp(8.0, 32.0);
    }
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
        let key = (title, map_id.to_owned(), self.maps.map3d.display.full_res());
        match self.maps.map3d.scenes.loads.get(&key) {
            Some(SceneLoad::Ready(id, scene)) => return Some((*id, scene.clone())),
            Some(SceneLoad::Loading | SceneLoad::Failed(_)) => return None,
            None => {}
        }
        let catalog = self.inspector_catalog_arc(title)?;
        let generation = self.inspector.generation;
        let detail = self.maps.map3d.display.detail;
        let map_id_owned = map_id.to_owned();
        let scenes = &mut self.maps.map3d.scenes;
        let scene_id = scenes.next_id;
        scenes.next_id += 1;
        scenes.loads.insert(key.clone(), SceneLoad::Loading);
        let load_layers =
            MapLayers(MapLayers::MAP_PIECES | MapLayers::OBJECTS | MapLayers::ENEMIES);

        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { catalog.load_map_scene(&map_id_owned, detail, load_layers) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation != generation {
                    return;
                }
                let load = match loaded {
                    Ok(scene) => SceneLoad::Ready(scene_id, Arc::new(scene)),
                    Err(err) => SceneLoad::Failed(format!("{err:#}")),
                };
                this.maps.map3d.scenes.loads.insert(key, load);
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
        None
    }
}

/// Fuzzy-filter and rank 3D maps by readable name and map ID.
fn fuzzy_filter_maps(maps: &[MapInfo], query: &str) -> Vec<usize> {
    let mut finder = veyveytool_fuzzy::Finder::default();
    finder.set_rows(
        maps.iter()
            .map(|info| (info.name.as_deref().unwrap_or(""), info.id.as_str())),
    );
    finder.search(query)
}

#[cfg(test)]
mod tests {
    use super::{
        Camera, Game, Map3dSelection, Map3dState, MapDetail, MapDisplay, MapInfo, MapScene,
        MapShading, Mat4, Title, Vec3, aim_camera, fit_map, fit_scene, frame_player,
        fuzzy_filter_maps, game_to_view,
    };
    use veyveytool_inspector::map3d::{MapInstance, MapLayers, MapMesh};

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

    /// A 200 m cube of a map with a wide roof this far above its middle.
    fn roofed(height: f32) -> MapScene {
        let y = 100.0 + height;
        let corners = [
            [-900.0, y, -900.0],
            [900.0, y, -900.0],
            [900.0, y, 900.0],
            [-900.0, y, 900.0],
        ];
        let aabb = (Vec3::from(corners[0]), Vec3::from(corners[2]));
        MapScene {
            map_id: "m30_00_00_00".into(),
            detail: MapDetail::Simplified,
            meshes: vec![MapMesh {
                positions: corners.to_vec(),
                uvs: Vec::new(),
                triangles: vec![[0, 1, 2], [0, 2, 3]],
                aabb,
                texture: None,
                layer: MapLayers::MAP_PIECES,
            }],
            instances: vec![MapInstance {
                mesh: 0,
                layer: MapLayers::MAP_PIECES,
                transform: Mat4::IDENTITY,
                world_aabb: aabb,
                color: [1.0; 4],
                name: String::new(),
            }],
            enemies: Vec::new(),
            regions: Vec::new(),
            bounds: (Vec3::ZERO, Vec3::splat(200.0)),
            stats: Default::default(),
        }
    }

    #[test]
    fn a_low_roof_is_seen_from_outside_and_a_high_one_from_below() {
        let whole = fit_map((Vec3::ZERO, Vec3::splat(200.0)));
        let low = fit_scene(&roofed(20.0));
        assert_eq!((low.distance, low.pitch), (whole.distance, whole.pitch));
        let high = fit_scene(&roofed(200.0));
        assert!(high.distance < whole.distance);
        assert!(high.eye().y < 300.0);
    }

    #[test]
    fn aiming_keeps_the_angle_and_a_readable_distance() {
        let mut camera = Camera::fit((Vec3::splat(-500.0), Vec3::splat(500.0)));
        let (yaw, pitch) = (camera.yaw, camera.pitch);
        let target = Vec3::new(4.0, 2.0, -9.0);
        aim_camera(&mut camera, target, false);
        assert_eq!((camera.yaw, camera.pitch), (yaw, pitch));
        assert_eq!(camera.distance, 32.0);
        assert!(screen_center_offset(&camera, target) < 1e-3);
    }

    #[test]
    fn a_selection_belongs_to_one_game() {
        let mut state = Map3dState::default();
        let note = Map3dSelection::Note {
            map_id: "m10_00_00_00".into(),
            coordinates: [1.0, 2.0, 3.0],
            label: String::new(),
        };
        state.selected = Some((Game::DarkSouls1, note.clone()));
        assert_eq!(state.selected(Game::DarkSouls1), Some(&note));
        assert_eq!(state.selected(Game::EldenRing), None);
        state.deselect(Game::EldenRing);
        assert_eq!(state.selected(Game::DarkSouls1), Some(&note));
        state.deselect(Game::DarkSouls1);
        assert_eq!(state.selected(Game::DarkSouls1), None);
    }

    #[test]
    fn entering_another_games_map_drops_the_cuts_but_fitting_keeps_them() {
        let mut state = Map3dState::default();
        let scene = MapScene {
            map_id: "m30_00_00_00".into(),
            detail: MapDetail::Simplified,
            meshes: Vec::new(),
            instances: Vec::new(),
            enemies: Vec::new(),
            regions: Vec::new(),
            bounds: (Vec3::ZERO, Vec3::splat(50.0)),
            stats: Default::default(),
        };
        state.enter_scene(Title::DarkSouls3, "m30_00_00_00", &scene);
        state.cuts.set_top(20.0, (0.0, 50.0));
        state.fit_camera();
        state.enter_scene(Title::DarkSouls3, "m30_00_00_00", &scene);
        assert!(state.cuts.any() && !state.refit);
        state.enter_scene(Title::EldenRing, "m30_00_00_00", &scene);
        assert!(!state.cuts.any());
    }

    #[test]
    fn height_cuts_belong_to_one_map() {
        let mut state = Map3dState::default();
        let title = Title::EldenRing;
        state.go_to(title, "m10_00_00_00".into(), Vec3::ZERO, false);
        state.cuts.set_top(20.0, (0.0, 50.0));
        state.go_to(title, "m10_00_00_00".into(), Vec3::ONE, true);
        assert!(state.cuts.any());
        state.go_to(title, "m11_00_00_00".into(), Vec3::ZERO, true);
        assert!(!state.cuts.any());
    }

    #[test]
    fn textured_shading_and_full_detail_go_together() {
        let mut display = MapDisplay::default();
        display.set_shading(MapShading::Depth);
        assert!(!display.full_res());
        display.set_shading(MapShading::Textured);
        assert_eq!(display.detail, MapDetail::FullRes { max_texture: 512 });
        // A chosen texture size survives.
        display.set_detail(MapDetail::FullRes { max_texture: 1024 });
        display.set_shading(MapShading::Textured);
        assert_eq!(display.detail, MapDetail::FullRes { max_texture: 1024 });
        display.set_detail(MapDetail::Simplified);
        assert_eq!(display.shading, MapShading::MatCap);
    }
}
