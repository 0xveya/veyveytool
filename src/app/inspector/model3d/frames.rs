//! One active render and one replaceable pending request per viewport.
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use veyveytool_inspector::model::{
    Animation, Camera, Mat4, Model, Overlay, Renderer, Vec3, root_motion,
};

#[derive(Clone, PartialEq)]
pub(super) struct Key {
    pub scene: u64,
    pub animation: usize,
    pub time: f32,
    pub root: Mat4,
    pub rest: Vec3,
    pub camera: Camera,
    pub overlay: Overlay,
    pub follow: bool,
    pub size: [usize; 2],
    pub interactive: bool,
}

pub(super) struct Request {
    pub key: Key,
    pub model: Arc<Model>,
    pub animation: Option<Arc<Animation>>,
    pub requested: Instant,
    pub input: Option<Instant>,
}

pub(super) struct Frame {
    pub key: Key,
    pub size: [u32; 2],
    pub pixels: Vec<u8>,
    pub requested: Instant,
    pub input: Option<Instant>,
    pub queued: Duration,
    pub rendered: Duration,
}

#[derive(Default)]
struct State {
    pending: Option<Request>,
    ready: Option<Frame>,
    busy: bool,
    closed: bool,
}

pub(super) struct Pipeline {
    state: Arc<(Mutex<State>, Condvar)>,
    pub error: Option<String>,
}

impl Default for Pipeline {
    fn default() -> Self {
        let state = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let worker = state.clone();
        let error = std::thread::Builder::new()
            .name("viewport".into())
            .spawn(move || {
                let mut renderer = Renderer::new(16, 16);
                // The GPU mesh pass when a device is available (set
                // VEYVEYTOOL_RENDERER=cpu to force the CPU renderer), set up on
                // the first frame so panes that never draw don't touch the GPU.
                let mut gpu: Option<veyveytool_gpu::Gpu> = None;
                let mut gpu_tried = false;
                let mut render_ms = 0.0f32;
                let mut scale = 1.0f32;
                loop {
                    let request = {
                        let (mutex, wake) = &*worker;
                        let mut state = mutex.lock().unwrap_or_else(|e| e.into_inner());
                        while state.pending.is_none() && !state.closed {
                            state = wake.wait(state).unwrap_or_else(|e| e.into_inner());
                        }
                        if state.closed {
                            return;
                        }
                        state.busy = true;
                        state.pending.take().expect("pending render")
                    };
                    let started = Instant::now();
                    let queued = started.duration_since(request.requested);
                    let key = request.key;
                    // Static frames retain native sharpness. During navigation and
                    // playback, respond gradually to measured CPU cost (30 fps target).
                    if key.interactive {
                        if render_ms > 38.0 {
                            scale = (scale * 0.9).max(0.6);
                        } else if render_ms < 24.0 {
                            scale = (scale * 1.05).min(1.0);
                        }
                    } else {
                        scale = 1.0;
                    }
                    renderer.resize(
                        (key.size[0] as f32 * scale) as usize,
                        (key.size[1] as f32 * scale) as usize,
                    );
                    let animation = request.animation.as_deref();
                    let bones = request.model.rig.bones_at(animation, key.time);
                    let root = key.root * root_motion(animation, key.time);
                    let camera = if key.follow {
                        let now = request.model.rig.focus(&bones, root);
                        key.camera.following(now - key.rest)
                    } else {
                        key.camera
                    };
                    let rig = &request.model.rig;
                    if !gpu_tried {
                        gpu_tried = true;
                        if std::env::var("VEYVEYTOOL_RENDERER").as_deref() != Ok("cpu") {
                            gpu = veyveytool_gpu::Gpu::new()
                                .inspect_err(|error| {
                                    eprintln!(
                                        "3D view: GPU unavailable, using the CPU renderer: {error:#}"
                                    )
                                })
                                .ok();
                        }
                    }
                    let gpu_pass = gpu.as_mut().map(|gpu| {
                        gpu.meshes(
                            rig,
                            &bones,
                            root,
                            &camera,
                            &key.overlay,
                            renderer.width as u32,
                            renderer.height as u32,
                        )
                    });
                    GPU_ACTIVE.store(
                        matches!(gpu_pass, Some(Ok(_))),
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    match gpu_pass {
                        Some(Ok((color, depth))) => {
                            renderer.draw_over(
                                rig,
                                &bones,
                                root,
                                &camera,
                                &key.overlay,
                                &color,
                                &depth,
                            );
                        }
                        Some(Err(error)) => {
                            // A lost device or failed frame: stay on the CPU from now on.
                            eprintln!(
                                "3D view: GPU frame failed, using the CPU renderer: {error:#}"
                            );
                            gpu = None;
                            renderer.draw(rig, &bones, root, &camera, &key.overlay);
                        }
                        None => renderer.draw(rig, &bones, root, &camera, &key.overlay),
                    }
                    let rendered = started.elapsed();
                    render_ms = if render_ms == 0.0 {
                        rendered.as_secs_f32() * 1000.0
                    } else {
                        render_ms * 0.8 + rendered.as_secs_f32() * 200.0
                    };
                    let frame = Frame {
                        key,
                        size: [renderer.width as u32, renderer.height as u32],
                        pixels: renderer.color.clone(),
                        requested: request.requested,
                        input: request.input,
                        queued,
                        rendered,
                    };
                    let mut state = worker.0.lock().unwrap_or_else(|e| e.into_inner());
                    if state.closed {
                        return;
                    }
                    state.ready = Some(frame);
                    state.busy = false;
                }
            })
            .err()
            .map(|e| format!("Start viewport renderer: {e}"));
        Self { state, error }
    }
}

impl Pipeline {
    pub fn submit(&self, request: Request) {
        if self.error.is_some() {
            return;
        }
        let mut state = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        state.pending = Some(request);
        self.state.1.notify_one();
    }

    pub fn take(&self) -> Option<Frame> {
        self.state
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ready
            .take()
    }

    pub fn busy(&self) -> bool {
        let state = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        state.busy || state.pending.is_some() || state.ready.is_some()
    }
}

impl Pipeline {
    pub fn close(&self) {
        let mut state = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        state.closed = true;
        state.pending = None;
        state.ready = None;
        self.state.1.notify_one();
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.close();
    }
}

/// Whether the frame worker's last frame used the GPU mesh pass.
pub(super) static GPU_ACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(super) struct Presentation {
    pub submitted: Option<Key>,
    pub image: Option<Arc<super::RenderImage>>,
    pub scene: Option<u64>,
    pub fps: f32,
    count: u32,
    since: Instant,
}

impl Default for Presentation {
    fn default() -> Self {
        Self {
            submitted: None,
            image: None,
            scene: None,
            fps: 0.0,
            count: 0,
            since: Instant::now(),
        }
    }
}

impl Presentation {
    pub fn presented(&mut self) {
        self.count += 1;
        let elapsed = self.since.elapsed().as_secs_f32();
        if elapsed >= 0.5 {
            self.fps = self.count as f32 / elapsed;
            self.since = Instant::now();
            self.count = 0;
        }
    }

    pub fn fps(&self) -> f32 {
        if self.since.elapsed().as_secs_f32() >= 1.0 {
            0.0
        } else {
            self.fps
        }
    }
}
