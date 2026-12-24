//! Renders map scenes on a worker thread and shows the latest picture.
use super::*;
use std::cell::Cell;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use veyveytool_gpu::map::{
    LineVertex, MapGpu, MapInstanceInput, MapMeshInput, MapView, build_grid_lines,
};

const MAX_MAP_FRAME: [f32; 2] = [2560.0, 1600.0];
/// Render at reduced resolution until the camera has been still this long.
const SETTLE: Duration = Duration::from_millis(180);

#[derive(Clone, PartialEq)]
struct RenderKey {
    scene_id: u64,
    camera: Camera,
    layers: u32,
    shading: MapShading,
    show_grid: bool,
    show_regions: bool,
    cuts: HeightCuts,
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

#[derive(Default)]
struct Shared {
    state: Mutex<WorkerState>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, WorkerState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks until there is a frame to render; `None` once the map is closed.
    fn next_request(&self) -> Option<RenderReq> {
        let mut st = self.lock();
        loop {
            if st.closed {
                return None;
            }
            if let Some(req) = st.pending.take() {
                st.busy = true;
                return Some(req);
            }
            st = self.wake.wait(st).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The GPU device, opened on the first frame, and the scene uploaded to it.
#[derive(Default)]
struct SceneGpu {
    device: Option<MapGpu>,
    uploaded: Option<u64>,
}

impl SceneGpu {
    /// A device that failed may still be busy with the frame, so the next one
    /// starts on a new device.
    fn draw(&mut self, req: &RenderReq) -> anyhow::Result<(Vec<u8>, MapRenderStats)> {
        let drawn = self.try_draw(req);
        if drawn.is_err() {
            *self = Self::default();
        }
        drawn
    }

    fn try_draw(&mut self, req: &RenderReq) -> anyhow::Result<(Vec<u8>, MapRenderStats)> {
        let device = match &mut self.device {
            Some(device) => device,
            None => self.device.insert(MapGpu::new()?),
        };
        let key = &req.key;
        if self.uploaded != Some(key.scene_id) {
            upload_scene(device, &req.scene)?;
            self.uploaded = Some(key.scene_id);
        }
        device.set_clip_range(key.cuts.bottom, key.cuts.top);
        device.render(&MapView {
            camera: &key.camera,
            width: key.size[0],
            height: key.size[1],
            layers: key.layers,
            shading: key.shading,
            show_grid: key.show_grid,
            show_regions: key.show_regions,
        })
    }
}

fn upload_scene(device: &mut MapGpu, scene: &MapScene) -> anyhow::Result<()> {
    let meshes: Vec<MapMeshInput<'_>> = scene
        .meshes
        .iter()
        .map(|m| MapMeshInput {
            positions: &m.positions,
            uvs: &m.uvs,
            triangles: &m.triangles,
            texture: m.texture.as_ref(),
        })
        .collect();
    let instances: Vec<MapInstanceInput> = scene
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
    let grid_lines = build_grid_lines(scene.bounds);
    let mut region_lines: Vec<LineVertex> = Vec::new();
    for reg in &scene.regions {
        let color = reg.kind.color();
        for (a, b) in reg.wire_segments() {
            for end in [a, b] {
                region_lines.push(LineVertex {
                    pos: end.to_array(),
                    color,
                });
            }
        }
    }
    device.upload_scene(&meshes, instances, &grid_lines, &region_lines)
}

fn run_worker(shared: &Shared) {
    let mut gpu = SceneGpu::default();
    while let Some(req) = shared.next_request() {
        let result = gpu.draw(&req);
        if result.is_err() {
            // The scene may be half uploaded. This also frees its memory.
            gpu = SceneGpu::default();
        }
        let mut st = shared.lock();
        st.busy = false;
        match result {
            Ok((pixels, stats)) => {
                st.error = None;
                st.ready = Some(RenderFrame {
                    key: req.key,
                    pixels,
                    stats,
                });
            }
            Err(err) => st.error = Some(format!("{err:#}")),
        }
    }
}

/// The render thread; it draws only the newest request and ends with this.
#[derive(Default)]
struct MapPipeline {
    shared: Arc<Shared>,
    worker: RefCell<Option<std::thread::JoinHandle<()>>>,
}

impl MapPipeline {
    /// Starts the thread for the first request, and again if it ended.
    fn submit(&self, req: RenderReq) {
        let mut worker = self.worker.borrow_mut();
        if worker.as_ref().is_none_or(|worker| worker.is_finished()) {
            let shared = self.shared.clone();
            let started = std::thread::Builder::new()
                .name("map3d-gpu".into())
                .spawn(move || run_worker(&shared));
            match started {
                Ok(started) => *worker = Some(started),
                Err(error) => {
                    let text = format!("The map's render thread couldn't start: {error}");
                    self.shared.lock().error = Some(text);
                    return;
                }
            }
        }
        let mut st = self.shared.lock();
        st.pending = Some(req);
        self.shared.wake.notify_one();
    }

    fn take(&self) -> (Option<RenderFrame>, bool, Option<String>) {
        let ended = (self.worker.borrow().as_ref()).is_some_and(|worker| worker.is_finished());
        let mut st = self.shared.lock();
        if ended && (st.busy || st.pending.is_some()) {
            st.busy = false;
            st.pending = None;
            st.error = Some("The map's render thread stopped".into());
        }
        let frame = st.ready.take();
        let active = st.busy || st.pending.is_some();
        (frame, active, st.error.clone())
    }

    fn error(&self) -> Option<String> {
        self.shared.lock().error.clone()
    }

    fn clear_error(&self) {
        self.shared.lock().error = None;
    }
}

impl Drop for MapPipeline {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_one();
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

    /// Drops the previous scene's picture and error. Returns whether an error
    /// was shown.
    fn switch_scene(&mut self, scene_id: u64, pipeline: &MapPipeline, window: &mut Window) -> bool {
        if self.scene_id == Some(scene_id) {
            return false;
        }
        if let Some(old) = self.image.take() {
            let _ = window.drop_image(old);
        }
        self.scene_id = Some(scene_id);
        pipeline.clear_error();
        self.error.take().is_some()
    }

    fn request(&mut self, key: RenderKey, scene: &Arc<MapScene>, pipeline: &MapPipeline) {
        if self.submitted.as_ref() != Some(&key) {
            pipeline.submit(RenderReq {
                key: key.clone(),
                scene: scene.clone(),
            });
            self.submitted = Some(key);
        }
    }

    fn show_frame(&mut self, frame: RenderFrame, window: &mut Window) -> Result<(), String> {
        let [w, h] = frame.key.size;
        let buf = image::RgbaImage::from_raw(w, h, frame.pixels)
            .ok_or_else(|| format!("Invalid render frame buffer for {w}x{h}"))?;
        let img = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
        if let Some(old) = self.image.replace(img) {
            let _ = window.drop_image(old);
        }
        self.stats = frame.stats;
        Ok(())
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) -> anyhow::Result<()> {
        if let Some(img) = &self.image {
            window.paint_image(bounds, bounds, Corners::default(), img.clone(), 0, false)?;
        }
        Ok(())
    }
}

/// Everything about a frame except its size, which layout decides.
struct FrameSetup {
    scene_id: u64,
    camera: Camera,
    layers: MapLayers,
    shading: MapShading,
    cuts: HeightCuts,
}

impl FrameSetup {
    fn key(&self, size: [u32; 2]) -> RenderKey {
        RenderKey {
            scene_id: self.scene_id,
            camera: self.camera,
            layers: self.layers.0
                & (MapLayers::MAP_PIECES
                    | MapLayers::OBJECTS
                    | MapLayers::ENEMIES
                    | MapLayers::COLLISIONS),
            shading: self.shading,
            show_grid: self.layers.has(MapLayers::GRID),
            show_regions: self.layers.has(MapLayers::REGIONS),
            cuts: self.cuts,
            size,
        }
    }
}

/// What the viewport reports about the picture it shows.
pub(super) struct RenderStatus {
    pub(super) stats: MapRenderStats,
    pub(super) error: Option<String>,
    pub(super) has_image: bool,
}

#[derive(Default)]
pub(super) struct MapRenderer {
    pipeline: Rc<MapPipeline>,
    presentation: Rc<RefCell<MapPresentation>>,
    /// When the camera last moved; frames render at half resolution until it settles.
    moved_at: Rc<Cell<Option<Instant>>>,
}

impl MapRenderer {
    pub(super) fn mark_moved(&self) {
        self.moved_at.set(Some(Instant::now()));
    }

    pub(super) fn retry(&self) {
        self.presentation.borrow_mut().clear_for_retry();
        self.pipeline.clear_error();
    }

    pub(super) fn status(&self) -> RenderStatus {
        let shown = self.presentation.borrow();
        RenderStatus {
            stats: shown.stats,
            error: shown.error.clone().or_else(|| self.pipeline.error()),
            has_image: shown.image.is_some(),
        }
    }
}

impl Map3dState {
    /// The rendered map, filling the viewport and tracking its bounds.
    pub(super) fn render_canvas(&self, scene_id: u64, scene: Arc<MapScene>) -> AnyElement {
        let setup = FrameSetup {
            scene_id,
            camera: self.camera,
            layers: self.display.layers,
            shading: self.display.shading,
            cuts: self.cuts,
        };
        let pipeline = self.renderer.pipeline.clone();
        let presentation = self.renderer.presentation.clone();
        let moved_at = self.renderer.moved_at.clone();
        let painted_bounds = self.bounds.clone();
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
                let mut shown = presentation.borrow_mut();
                let mut error_changed = shown.switch_scene(scene_id, &pipeline, window);
                shown.request(setup.key([w, h]), &scene, &pipeline);
                let (ready, active, err) = pipeline.take();
                let applied = ready
                    .filter(|frame| frame.key.scene_id == scene_id)
                    .map(|frame| shown.show_frame(frame, window));
                let frame_applied = matches!(applied, Some(Ok(())));
                let decode_err = applied.and_then(Result::err);
                error_changed |= shown.apply_error_state(frame_applied, decode_err.or(err));
                if let Err(error) = shown.paint(bounds, window) {
                    error_changed |= shown.apply_error_state(false, Some(format!("{error:#}")));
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
}

#[cfg(test)]
mod tests {
    use super::{
        Camera, FrameSetup, HeightCuts, MapLayers, MapPipeline, MapPresentation, MapShading, Shared,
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
    fn grid_and_triggers_are_drawn_as_lines_not_mesh_layers() {
        let setup = |layers| FrameSetup {
            scene_id: 1,
            camera: Camera::fit((Default::default(), Default::default())),
            layers: MapLayers(layers),
            shading: MapShading::MatCap,
            cuts: HeightCuts::default(),
        };
        let key = setup(MapLayers::MAP_PIECES | MapLayers::REGIONS).key([64, 32]);
        assert_eq!(key.layers, MapLayers::MAP_PIECES);
        assert!(key.show_regions && !key.show_grid);
        let key = setup(MapLayers::GRID).key([64, 32]);
        assert_eq!(key.layers, 0);
        assert!(key.show_grid && !key.show_regions);
    }

    #[test]
    fn a_worker_that_stopped_is_an_error_and_not_an_endless_wait() {
        let pipeline = MapPipeline::default();
        let ended = std::thread::spawn(|| {});
        while !ended.is_finished() {
            std::thread::yield_now();
        }
        *pipeline.worker.borrow_mut() = Some(ended);
        pipeline.shared.lock().busy = true;
        let (_, active, error) = pipeline.take();
        assert!(!active);
        assert!(error.is_some_and(|error| error.contains("stopped")));
    }

    #[test]
    fn a_closed_worker_stops_instead_of_waiting() {
        let shared = Shared::default();
        shared.lock().closed = true;
        assert!(shared.next_request().is_none());
    }
}
