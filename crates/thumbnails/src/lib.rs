//! Posed attack stills, rendered off-thread and shared by every act using them.
pub mod export;
mod swing;

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
pub use veyveytool_gpu::Frames;
use veyveytool_inspector::model::{
    Animation, Camera, Model, Overlay, Renderer, Vec2, Vec3, root_motion,
};
use veyveytool_inspector::{Catalog, Category, Enemy, EnemyData};

use swing::{Attacks, Canvas};
pub use swing::{Blade, Sweep, blades, recolor, steps, sweeps};

/// Bump when rendering, framing, resolution, the background or the way that projectiles fly
/// changes.
pub const RENDERER_VERSION: u32 = 5;
/// What is drawn. A still is drawn finer and keeps only the part with the body.
pub const WIDTH: u32 = 480;
pub const HEIGHT: u32 = 300;
/// The widest a still is kept.
const STILL_WIDTH: u32 = 320;
/// How much finer stills are drawn, so that thin parts don't turn into dots.
const FINER: u32 = 2;
/// How bright the body of a still is on average, at least.
const BRIGHT: f32 = 80.;
/// How long the worker keeps models nobody asks a picture of.
const IDLE: Duration = Duration::from_secs(10);
/// Flat backdrop behind every still (RGB). Pixels that differ belong to the subject.
pub const BACKGROUND: [u8; 3] = [17, 17, 20];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Moment {
    Milliseconds(u32),
    Permille(u16),
    /// Standing there, seen from the front.
    Portrait,
    /// Before an attack hits, when it looks the least like the other attacks.
    WindUp,
    /// While an attack hits for the first time, with the path of what hits.
    Swing,
}

/// Poses looked at to find the part of the picture a whole clip needs.
const CLIP_SAMPLES: usize = 8;

impl Moment {
    fn seconds(self, duration: f32) -> f32 {
        match self {
            Self::Milliseconds(ms) => ms as f32 / 1000.,
            Self::Permille(p) => duration * f32::from(p) / 1000.,
            Self::Portrait | Self::WindUp | Self::Swing => 0.,
        }
        .clamp(0., duration.max(0.))
    }
}

/// Midpoint of the first active hit window, otherwise 40% of the clip.
pub fn representative(data: &EnemyData, animation: u64) -> Moment {
    data.tae
        .as_ref()
        .and_then(|tae| {
            tae.animations
                .iter()
                .find(|a| a.id == animation)
                .and_then(|a| {
                    a.events
                        .iter()
                        .filter(|e| {
                            veyveytool_inspector::tae::category(e, tae.flavor) == Category::Hitbox
                        })
                        .filter(|e| {
                            e.start.is_finite()
                                && e.end.is_finite()
                                && e.end >= e.start
                                && e.end < 1000.
                        })
                        .min_by(|a, b| a.start.total_cmp(&b.start))
                        .map(|e| {
                            Moment::Milliseconds(((e.start + e.end) * 500.).max(0.).round() as u32)
                        })
                })
        })
        .unwrap_or(Moment::Permille(400))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub root: PathBuf,
    pub model: u32,
    pub animation: u64,
    pub moment: Moment,
    /// The parts of the model that show, if not its usual ones.
    pub parts: Option<Vec<u8>>,
    /// The number of the enemy and of the attack whose hit is drawn. Two attacks can
    /// play the same motion and hit differently.
    pub attack: Option<(u32, u64)>,
}

impl Key {
    /// A moment of an enemy's animation, in the motion it really plays.
    pub fn new(catalog: &Catalog, data: &EnemyData, animation: u64, moment: Moment) -> Self {
        Self {
            root: catalog.dir.clone(),
            model: data.enemy.chr,
            animation: data.motion(animation),
            moment,
            parts: data.parts.clone(),
            attack: matches!(moment, Moment::WindUp | Moment::Swing)
                .then_some((data.enemy.id, animation)),
        }
    }

    /// An enemy as it stands there.
    pub fn portrait(catalog: &Catalog, enemy: &Enemy) -> Self {
        Self {
            root: catalog.dir.clone(),
            model: enemy.chr,
            animation: 0,
            moment: Moment::Portrait,
            parts: catalog.own_parts(enemy),
            attack: None,
        }
    }

    fn filename(&self) -> String {
        self.filename_version(RENDERER_VERSION)
    }

    fn filename_version(&self, version: u32) -> String {
        let mut hash = Sha256::new();
        hash.update(version.to_le_bytes());
        hash.update(self.model.to_le_bytes());
        hash.update(self.animation.to_le_bytes());
        match self.moment {
            Moment::Milliseconds(t) => {
                hash.update([0]);
                hash.update(t.to_le_bytes());
            }
            Moment::Permille(t) => {
                hash.update([1]);
                hash.update(t.to_le_bytes());
            }
            Moment::Portrait => hash.update([3]),
            Moment::WindUp => hash.update([4]),
            Moment::Swing => hash.update([5]),
        }
        if let Some((enemy, attack)) = self.attack {
            hash.update(enemy.to_le_bytes());
            hash.update(attack.to_le_bytes());
        }
        hash.update(self.root.as_os_str().as_encoded_bytes());
        if let Some(parts) = &self.parts {
            hash.update([2]);
            hash.update(parts);
        }
        format!("{:x}.png", hash.finalize())
    }
}

/// Draw one posed frame into the renderer's BGRA buffer (on the GPU when
/// `frames` has one), preserving the rest-pose camera's scale as the body
/// moves. Shared with contact sheets.
pub fn draw_frame(
    frames: &mut Frames,
    renderer: &mut Renderer,
    model: &Model,
    animation: Option<&Animation>,
    time: f32,
    camera: &Camera,
    overlay: &Overlay,
) {
    let bones = model.rig.bones_at(animation, time);
    let root = root_motion(animation, time);
    let rest = model.rig.rest_focus(animation);
    let focus = model.rig.focus(&bones, root);
    frames.draw(
        renderer,
        &model.rig,
        &bones,
        root,
        &camera.following(focus - rest),
        overlay,
    );
}

/// Where a picture is drawn from.
#[derive(Clone)]
pub struct Source {
    pub catalog: Arc<Catalog>,
    /// The enemy of a [`Key`] with an attack, which can't be drawn without.
    pub enemy: Option<Arc<EnemyData>>,
}

/// Pixels use the viewport renderer's BGRA order.
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    /// Tight `[x, y, w, h]` box around the posed body, padded and widened to
    /// 4:3, so small thumbnails can zoom in instead of showing a speck.
    pub subject: [u32; 4],
}

impl Thumbnail {
    /// Only the body of a drawn picture, no bigger than a tile needs it.
    fn still(bgra: &[u8]) -> Option<Self> {
        let mut body = Self::cut_out(bgra)?;
        brighten(&mut body);
        Some(Self::whole(body))
    }

    fn cut_out(bgra: &[u8]) -> Option<image::RgbaImage> {
        let [all, high] = [WIDTH, HEIGHT].map(|side| side * FINER);
        let [x, y, width, height] = subject_bounds(bgra, all, high);
        let rows = bgra.chunks_exact(all as usize * 4);
        let row = x as usize * 4..(x + width) as usize * 4;
        let body: Vec<u8> = (rows.skip(y as usize).take(height as usize))
            .flat_map(|line| &line[row.clone()])
            .copied()
            .collect();
        let mut body = image::RgbaImage::from_raw(width, height, body)?;
        if width > STILL_WIDTH {
            let height = (height * STILL_WIDTH / width).max(1);
            body = image::imageops::thumbnail(&body, STILL_WIDTH, height);
        }
        Some(body)
    }

    fn whole(image: image::RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        Self {
            width,
            height,
            bgra: image.into_raw(),
            subject: [0, 0, width, height],
        }
    }
}

/// How much a pixel is part of the body: an edge is some of both.
fn share_of_body(pixel: &[u8; 4]) -> f32 {
    let [r, g, b] = BACKGROUND;
    let far = pixel[0].abs_diff(b);
    let far = far.max(pixel[1].abs_diff(g)).max(pixel[2].abs_diff(r));
    (f32::from(far) / 24.).min(1.)
}

fn is_empty(bgra: &[u8]) -> bool {
    let pixels = bgra.as_chunks::<4>().0;
    pixels.iter().all(|pixel| share_of_body(pixel) == 0.)
}

/// Makes a dark body easier to see, and leaves the backdrop as it is.
fn brighten(bgra: &mut [u8]) {
    let pixels = bgra.as_chunks_mut::<4>().0;
    let (mut light, mut body) = (0., 0.);
    for pixel in pixels.iter() {
        let share = share_of_body(pixel);
        let [b, g, r, _] = pixel.map(f32::from);
        light += (r * 0.3 + g * 0.6 + b * 0.1) * share;
        body += share;
    }
    let gain = (BRIGHT * body / f32::max(light, 1.)).clamp(1., 2.5);
    for pixel in pixels {
        let share = share_of_body(pixel);
        for value in &mut pixel[..3] {
            // Nearly `gain` times as bright, but never brighter than white.
            let old = f32::from(*value);
            let new = 255. * (1. - (1. - old / 255.).powf(gain));
            *value = (old + (new - old) * share).round() as u8;
        }
    }
}

/// This camera, moved so that `subject` of its picture fills the picture.
fn closer(camera: &Camera, [x, y, w, h]: [u32; 4]) -> Camera {
    if w >= WIDTH || h >= HEIGHT {
        // It may go on outside of the picture.
        let mut camera = *camera;
        camera.distance *= 1.6;
        return camera;
    }
    let place = |x: u32, y: u32| {
        let share = Vec2::new(x as f32 / WIDTH as f32, y as f32 / HEIGHT as f32);
        Vec2::new(share.x * 2. - 1., 1. - share.y * 2.)
    };
    filled(camera, place(x, y + h), place(x + w, y))
}

/// This camera, moved so that what is between two corners of its picture fills it. They go
/// from -1 to 1 in the picture, to the right and up.
fn filled(camera: &Camera, low: Vec2, high: Vec2) -> Camera {
    let mut camera = *camera;
    let forward = (camera.target - camera.eye()).normalize_or_zero();
    let right = forward.cross(Vec3::Y).normalize_or_zero();
    let up = right.cross(forward);
    // Half of the picture's height, where the target is.
    let half = (camera.fov * 0.5).tan() * camera.distance;
    let middle = (low + high) / 2. * half;
    camera.target += right * middle.x * (WIDTH as f32 / HEIGHT as f32) + up * middle.y;
    camera.distance *= ((high - low) / 2.).max_element();
    camera
}

/// This camera, moved so that a body in a box of its picture fills it together with the
/// places in `shown`, which can be outside of the picture.
fn wide_enough(
    camera: &Camera,
    [x, y, w, h]: [u32; 4],
    shown: impl Iterator<Item = Vec2>,
) -> Camera {
    /// What goes farther than this out of the picture is cut off.
    const FARTHEST: f32 = 2.5;
    let size = Vec2::new(WIDTH as f32, HEIGHT as f32);
    let corner = |x: u32, y: u32| {
        let share = Vec2::new(x as f32, y as f32) / size * 2. - 1.;
        Vec2::new(share.x, -share.y)
    };
    let body = (corner(x, y + h), corner(x + w, y));
    let limit = Vec2::splat(FARTHEST);
    let (low, high) = shown.fold(body, |(low, high), at| {
        let at = at.clamp(-limit, limit);
        (low.min(at), high.max(at))
    });
    filled(camera, low, high)
}

/// The smallest box around both `[x, y, w, h]` boxes.
fn around(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    let right = (a[0] + a[2]).max(b[0] + b[2]);
    let bottom = (a[1] + a[3]).max(b[1] + b[3]);
    [x, y, right - x, bottom - y]
}

/// Bounding box of non-background pixels, padded by 8% and grown to 4:3
/// (clamped to the image). Falls back to the whole frame when empty.
pub fn subject_bounds(bgra: &[u8], width: u32, height: u32) -> [u32; 4] {
    let [r, g, b] = BACKGROUND;
    let (mut x0, mut y0, mut x1, mut y1) = (width, height, 0u32, 0u32);
    for (i, px) in bgra.as_chunks::<4>().0.iter().enumerate() {
        let differs = px[0].abs_diff(b) > 6 || px[1].abs_diff(g) > 6 || px[2].abs_diff(r) > 6;
        if differs {
            let (x, y) = (i as u32 % width, i as u32 / width);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    if x1 < x0 || y1 < y0 {
        return [0, 0, width, height];
    }
    let (w, h) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
    let pad = w.max(h) * 0.08;
    let (mut w, mut h) = (w + 2. * pad, h + 2. * pad);
    if w < h * 4. / 3. {
        w = h * 4. / 3.;
    } else {
        h = w * 3. / 4.;
    }
    let w = w.min(width as f32);
    let h = h.min(height as f32);
    let cx = (x0 + x1) as f32 / 2.;
    let cy = (y0 + y1) as f32 / 2.;
    let x = (cx - w / 2.).clamp(0., width as f32 - w);
    let y = (cy - h / 2.).clamp(0., height as f32 - h);
    [x as u32, y as u32, w as u32, h as u32]
}

#[derive(Clone)]
pub enum Status {
    Pending,
    Ready(Arc<Thumbnail>),
    Failed,
}

/// Small, bounded LRU. Failures occupy entries too, preventing retry loops.
struct Cache<K, V> {
    capacity: usize,
    entries: VecDeque<(K, V)>,
}

impl<K: PartialEq, V: Clone> Cache<K, V> {
    fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::new(),
        }
    }
    fn get(&mut self, key: &K) -> Option<V> {
        let index = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(index)?;
        let value = entry.1.clone();
        self.entries.push_back(entry);
        Some(value)
    }
    fn insert(&mut self, key: K, value: V) {
        if let Some(i) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(i);
        }
        self.entries.push_back((key, value));
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }
}

struct State {
    cache: Cache<Key, Status>,
    pending: HashSet<Key>,
}

impl State {
    /// What became of a request. A picture is only given once, as whoever
    /// asks for it keeps it.
    fn take(&mut self, key: &Key) -> Option<Status> {
        let value = self.cache.get(key)?;
        if matches!(value, Status::Ready(_)) {
            self.cache.entries.retain(|(known, _)| known != key);
        }
        Some(value)
    }

    fn begin(&mut self, key: &Key) -> bool {
        self.cache.get(key).is_none() && self.pending.insert(key.clone())
    }
    fn finish(&mut self, key: Key, value: Status) {
        self.pending.remove(&key);
        self.cache.insert(key, value);
    }
}

/// A clip somebody watches: the frame asked for last, and the last one drawn.
#[derive(Default)]
struct Live {
    wanted: Option<(Key, Arc<Catalog>, f32)>,
    drawn: Option<(Key, Arc<Thumbnail>)>,
}

/// An enemy with the camera that has all of it in view.
type Posed = Arc<(Model, Camera)>;

/// The parts that draw, on the worker's thread.
struct Studio {
    models: Cache<(PathBuf, u32), Option<Posed>>,
    renderer: Renderer,
    frames: Frames,
    /// The clip played last, with the box all of it fits in.
    clip: Option<(Key, Posed, Animation, [u32; 4])>,
    /// The attacks of the enemy that was drawn last, with its number.
    attacks: Option<((PathBuf, u32), Attacks)>,
}

impl Studio {
    fn model(&mut self, key: &Key, catalog: &Catalog) -> Option<Posed> {
        let model_key = (key.root.clone(), key.model);
        self.models.get(&model_key).unwrap_or_else(|| {
            let start = Instant::now();
            let loaded = catalog.model(key.model).ok().map(|m| {
                let camera = Camera::fit(m.rig.bounds(&m.default_masks));
                Arc::new((m, camera))
            });
            if timing() {
                eprintln!(
                    "thumbnail model {}: {:.1} ms",
                    key.model,
                    start.elapsed().as_secs_f64() * 1e3
                );
            }
            self.models.insert(model_key, loaded.clone());
            loaded
        })
    }

    fn draw(
        &mut self,
        (model, camera): (&Model, &Camera),
        parts: Option<&Vec<u8>>,
        animation: Option<&Animation>,
        time: f32,
    ) {
        let parts = parts.filter(|parts| model.rig.shows(parts));
        let overlay = Overlay {
            masks: parts.unwrap_or(&model.default_masks).clone(),
            rings: Vec::new(),
            front_cone: false,
            grid: false,
            background: BACKGROUND,
            ..Overlay::default()
        };
        draw_frame(
            &mut self.frames,
            &mut self.renderer,
            model,
            animation,
            time,
            camera,
            &overlay,
        );
    }

    fn still(&mut self, key: &Key, source: &Source) -> Option<Thumbnail> {
        match key.attack {
            Some(attack) => self.attack(key, attack, source),
            None => self.pose(key, &source.catalog),
        }
    }

    /// An attack before or while it hits, with what hits.
    fn attack(
        &mut self,
        key: &Key,
        (enemy, animation): (u32, u64),
        source: &Source,
    ) -> Option<Thumbnail> {
        let data = source.enemy.as_deref()?;
        let posed = self.model(key, &source.catalog)?;
        let (model, fit) = &*posed;
        let known = (key.root.clone(), enemy);
        if self.attacks.as_ref().is_none_or(|(of, _)| *of != known) {
            self.attacks = Some((known, Attacks::new(&source.catalog, data)));
        }
        let (_, attacks) = self.attacks.as_mut()?;
        attacks.hit(animation)?;
        let motion = model.animation(key.animation).ok().flatten()?;
        let (time, path) = match key.moment {
            Moment::WindUp => (attacks.wind_up(model, data, animation)?, None),
            _ => {
                let path = attacks.path(model, &motion, animation)?;
                (path.time, Some(path))
            }
        };
        let weapon = attacks.weapon(model, &motion, animation, time);
        let parts = key.parts.as_ref();
        let moved = {
            let bones = model.rig.bones_at(Some(&motion), time);
            let focus = model.rig.focus(&bones, root_motion(Some(&motion), time));
            focus - model.rig.rest_focus(Some(&motion))
        };
        // Nearly level, so that the path isn't seen from above.
        let mut camera = Camera {
            pitch: 0.22,
            ..*fit
        };
        let shown: Vec<Vec3> = weapon
            .iter()
            .flatten()
            .copied()
            .chain(path.iter().flat_map(|path| path.points()))
            .collect();
        for _ in 0..4 {
            self.draw((model, &camera), parts, Some(&motion), time);
            let body = subject_bounds(&self.renderer.color, WIDTH, HEIGHT);
            let view = camera
                .following(moved)
                .view_proj(WIDTH as f32 / HEIGHT as f32);
            let shown = shown.iter().filter_map(|at| swing::seen(&view, *at));
            camera = wide_enough(&camera, body, shown);
            let (nearest, farthest) = (fit.distance * 0.3, fit.distance * 1.7);
            camera.distance = camera.distance.clamp(nearest, farthest);
        }
        self.size(FINER);
        self.draw((model, &camera), parts, Some(&motion), time);
        let [width, height] = [WIDTH, HEIGHT].map(|side| (side * FINER) as usize);
        let mut canvas = Canvas::new(&camera.following(moved), width, height);
        if let Some(path) = &path {
            canvas.draw_path(path);
        }
        canvas.draw_weapon(&weapon);
        canvas.finish(&mut self.renderer.color);
        let still = Thumbnail::cut_out(&self.renderer.color).map(Thumbnail::whole);
        self.size(1);
        still.filter(|still| !is_empty(&still.bgra))
    }

    /// The body at a moment of an animation.
    fn pose(&mut self, key: &Key, catalog: &Catalog) -> Option<Thumbnail> {
        let posed = self.model(key, catalog)?;
        let (model, camera) = &*posed;
        let animation = model.animation(key.animation).ok().flatten();
        let mut camera = *camera;
        let time = if key.moment == Moment::Portrait {
            (camera.yaw, camera.pitch) = (0.6, 0.1);
            0.
        } else {
            key.moment.seconds(animation.as_ref()?.duration)
        };
        let mut parts = key.parts.as_ref();
        // As near as all of it is in view.
        for _ in 0..3 {
            self.draw((model, &camera), parts, animation.as_ref(), time);
            if parts.is_some() && is_empty(&self.renderer.color) {
                // It only shows itself later in the fight.
                parts = None;
                self.draw((model, &camera), parts, animation.as_ref(), time);
            }
            let subject = subject_bounds(&self.renderer.color, WIDTH, HEIGHT);
            camera = closer(&camera, subject);
        }
        self.size(FINER);
        self.draw((model, &camera), parts, animation.as_ref(), time);
        let still = Thumbnail::still(&self.renderer.color);
        self.size(1);
        still.filter(|still| !is_empty(&still.bgra))
    }

    fn size(&mut self, finer: u32) {
        let [width, height] = [WIDTH, HEIGHT].map(|side| (side * finer) as usize);
        self.renderer.resize(width, height);
    }

    /// The clip `elapsed` seconds in, over and over at the speed it has in
    /// the game.
    fn live(&mut self, key: &Key, catalog: &Catalog, elapsed: f32) -> Option<Thumbnail> {
        if self
            .clip
            .as_ref()
            .is_none_or(|(playing, ..)| playing != key)
        {
            let model = self.model(key, catalog)?;
            let animation = model.0.animation(key.animation).ok().flatten()?;
            let mut subject = None;
            for sample in 0..CLIP_SAMPLES {
                let time = animation.duration * sample as f32 / CLIP_SAMPLES as f32;
                self.draw(
                    (&model.0, &model.1),
                    key.parts.as_ref(),
                    Some(&animation),
                    time,
                );
                let bounds = subject_bounds(&self.renderer.color, WIDTH, HEIGHT);
                subject = Some(subject.map_or(bounds, |all| around(all, bounds)));
            }
            self.clip = Some((key.clone(), model, animation, subject?));
        }
        let (key, model, animation, subject) = self.clip.take()?;
        self.draw(
            (&model.0, &model.1),
            key.parts.as_ref(),
            Some(&animation),
            looped(elapsed, animation.duration),
        );
        let image = Thumbnail {
            width: WIDTH,
            height: HEIGHT,
            bgra: self.renderer.color.clone(),
            subject,
        };
        self.clip = Some((key, model, animation, subject));
        Some(image)
    }
}

/// Where a clip that starts over at its end is after `elapsed` seconds.
fn looped(elapsed: f32, duration: f32) -> f32 {
    if duration > 0. {
        elapsed.max(0.) % duration
    } else {
        0.
    }
}

/// A single worker owns its model cache and renderer. Requests never wait
/// for I/O or rendering. A full queue is retried on a later visible paint.
#[derive(Clone)]
pub struct Worker {
    state: Arc<Mutex<State>>,
    live: Arc<Mutex<Live>>,
    /// Stills to draw. `None` only wakes the worker for a live frame.
    sender: mpsc::SyncSender<Option<(Key, Source)>>,
    completed: async_channel::Receiver<()>,
}

impl Worker {
    pub fn user_cache() -> Option<PathBuf> {
        let name = format!("veyveytool/thumbnails/{RENDERER_VERSION}");
        veyveytool_folders::cache_dir().map(|cache| cache.join(name))
    }

    pub fn new(capacity: usize, directory: Option<PathBuf>) -> std::io::Result<Self> {
        let state = Arc::new(Mutex::new(State {
            cache: Cache::new(capacity),
            pending: HashSet::new(),
        }));
        let (sender, receiver) = mpsc::sync_channel::<Option<(Key, Source)>>(64);
        let (notify, completed) = async_channel::bounded(1);
        let shared = state.clone();
        let live = Arc::new(Mutex::new(Live::default()));
        let watched = live.clone();
        std::thread::Builder::new()
            .name("attack-thumbnails".into())
            .spawn(move || {
                if let Some(directory) = &directory {
                    clear_older(directory);
                }
                let mut studio = Studio {
                    models: Cache::new(2),
                    renderer: Renderer::new(WIDTH as usize, HEIGHT as usize),
                    frames: Frames::new("Attack thumbnails"),
                    clip: None,
                    attacks: None,
                };
                loop {
                    let still = match receiver.recv_timeout(IDLE) {
                        Ok(still) => still,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            studio.models.entries.clear();
                            studio.clip = None;
                            studio.attacks = None;
                            // Nothing more to give back until somebody asks.
                            match receiver.recv() {
                                Ok(still) => still,
                                Err(_) => break,
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    // What somebody watches goes before the stills that wait.
                    let wanted = watched.lock().ok().and_then(|mut live| live.wanted.take());
                    if let Some((key, catalog, elapsed)) = wanted {
                        if let Some(image) = studio.live(&key, &catalog, elapsed)
                            && let Ok(mut live) = watched.lock()
                        {
                            live.drawn = Some((key, Arc::new(image)));
                        }
                        let _ = notify.try_send(());
                    }
                    let Some((key, source)) = still else {
                        continue;
                    };
                    let started = Instant::now();
                    let disk = directory.as_ref().map(|d| d.join(key.filename()));
                    let cached = disk.as_ref().and_then(|p| read_png(p));
                    let disk_hit = cached.is_some();
                    let value = cached.or_else(|| {
                        let image = studio.still(&key, &source)?;
                        if let Some(path) = &disk {
                            write_png(path, &image);
                        }
                        Some(image)
                    });
                    if timing() {
                        eprintln!(
                            "thumbnail {} {}: {:.1} ms",
                            key.animation,
                            if disk_hit { "disk" } else { "cold" },
                            started.elapsed().as_secs_f64() * 1e3
                        );
                    }
                    let result = value.map_or(Status::Failed, |t| Status::Ready(Arc::new(t)));
                    if let Ok(mut state) = shared.lock() {
                        state.finish(key, result);
                    }
                    let _ = notify.try_send(());
                }
            })?;
        Ok(Self {
            state,
            live,
            sender,
            completed,
        })
    }

    pub fn completions(&self) -> async_channel::Receiver<()> {
        self.completed.clone()
    }

    pub fn status(&self, key: &Key) -> Status {
        self.state
            .lock()
            .ok()
            .and_then(|mut s| s.cache.get(key))
            .unwrap_or(Status::Pending)
    }

    /// A still, which is only given once.
    pub fn request(&self, key: Key, source: Source) -> Status {
        let Ok(mut state) = self.state.lock() else {
            return Status::Failed;
        };
        if let Some(value) = state.take(&key) {
            return value;
        }
        if state.begin(&key) && self.sender.try_send(Some((key.clone(), source))).is_err() {
            state.pending.remove(&key);
        }
        Status::Pending
    }

    /// The newest frame of a clip that plays, and a request for the one
    /// `elapsed` seconds in. `None` until the first is drawn.
    pub fn play(&self, key: Key, catalog: Arc<Catalog>, elapsed: f32) -> Option<Arc<Thumbnail>> {
        let mut live = self.live.lock().ok()?;
        let drawn = (live.drawn.as_ref())
            .filter(|(drawn, _)| *drawn == key)
            .map(|(_, image)| image.clone());
        live.wanted = Some((key, catalog, elapsed));
        drop(live);
        // A full queue looks at the request after the still it is at.
        let _ = self.sender.try_send(None);
        drawn
    }
}

fn timing() -> bool {
    std::env::var_os("VEYVEYTOOL_THUMBNAIL_TIMING").is_some()
}

/// Removes the stills of earlier versions, which were beside this one's folder.
fn clear_older(directory: &Path) {
    let files = directory.parent().and_then(|all| all.read_dir().ok());
    for file in files.into_iter().flatten().flatten() {
        let path = file.path();
        let name = path.file_stem().unwrap_or_default().as_encoded_bytes();
        let ours = name.len() == 64 && name.iter().all(u8::is_ascii_hexdigit);
        if ours && path.extension().is_some_and(|end| end == "png") {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn read_png(path: &Path) -> Option<Thumbnail> {
    let mut image = image::open(path).ok()?.into_rgba8();
    swap_red_and_blue(&mut image);
    Some(Thumbnail::whole(image))
}

fn swap_red_and_blue(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

fn write_png(path: &Path, image: &Thumbnail) {
    let Some(parent) = path.parent() else { return };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let mut rgba = image.bgra.clone();
    swap_red_and_blue(&mut rgba);
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    if image::save_buffer_with_format(
        &temporary,
        &rgba,
        image.width,
        image.height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .is_ok()
    {
        let _ = std::fs::rename(&temporary, path);
    }
    let _ = std::fs::remove_file(temporary);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Key {
        Key {
            root: "/games/dsr".into(),
            model: 2230,
            animation: 3020,
            moment: Moment::Permille(400),
            parts: None,
            attack: None,
        }
    }

    #[test]
    fn disk_identity_includes_every_input() {
        let base = key();
        assert_eq!(base.filename(), key().filename());
        let mut other = base.clone();
        other.root = "/games/other".into();
        assert_ne!(base.filename(), other.filename());
        other = base.clone();
        other.model += 1;
        assert_ne!(base.filename(), other.filename());
        other = base.clone();
        other.animation += 1;
        assert_ne!(base.filename(), other.filename());
        other = base.clone();
        other.moment = Moment::Milliseconds(400);
        assert_ne!(base.filename(), other.filename());
        other = base.clone();
        other.parts = Some(vec![1]);
        assert_ne!(base.filename(), other.filename());
        let attack = |enemy, attack| Key {
            attack: Some((enemy, attack)),
            ..key()
        };
        assert_ne!(attack(1, 3000).filename(), attack(2, 3000).filename());
        assert_ne!(attack(1, 3000).filename(), attack(1, 3001).filename());
        assert_ne!(base.filename_version(1), base.filename_version(2));
    }

    #[test]
    fn cache_is_bounded_and_reads_refresh_recency() {
        let mut cache = Cache::new(2);
        cache.insert(1, "one");
        cache.insert(2, "two");
        assert_eq!(cache.get(&1), Some("one"));
        cache.insert(3, "three");
        assert_eq!(cache.get(&2), None);
        cache.insert(1, "updated");
        assert_eq!(cache.get(&1), Some("updated"));
        assert_eq!(cache.entries.len(), 2);
    }

    #[test]
    fn pending_requests_and_failures_are_deduplicated() {
        let mut state = State {
            cache: Cache::new(2),
            pending: HashSet::new(),
        };
        assert!(state.begin(&key()));
        assert!(!state.begin(&key()));
        state.finish(key(), Status::Failed);
        assert!(!state.begin(&key()));
        assert!(state.pending.is_empty());
        assert!(matches!(state.cache.get(&key()), Some(Status::Failed)));
    }

    #[test]
    fn subject_box_is_padded_four_by_three_and_inside_the_frame() {
        let [r, g, b] = BACKGROUND;
        let mut bgra = [b, g, r, 255].repeat((WIDTH * HEIGHT) as usize);
        assert_eq!(subject_bounds(&bgra, WIDTH, HEIGHT), [0, 0, WIDTH, HEIGHT]);
        // A 20x40 body at (200, 100).
        for y in 100..140 {
            for x in 200..220 {
                let i = ((y * WIDTH + x) * 4) as usize;
                bgra[i..i + 4].copy_from_slice(&[200, 200, 200, 255]);
            }
        }
        let [x, y, w, h] = subject_bounds(&bgra, WIDTH, HEIGHT);
        assert!(x <= 200 && y <= 100 && x + w >= 220 && y + h >= 140);
        assert!(x + w <= WIDTH && y + h <= HEIGHT);
        assert!((w as f32 / h as f32 - 4. / 3.).abs() < 0.05);
        assert!(w < WIDTH / 4, "zooms in on a small subject");
    }

    /// A finely drawn picture with a body in this box.
    fn picture([x, y, w, h]: [u32; 4]) -> Vec<u8> {
        let [r, g, b] = BACKGROUND;
        let mut bgra = [b, g, r, 255].repeat((WIDTH * HEIGHT * FINER * FINER) as usize);
        for y in y..y + h {
            let from = ((y * WIDTH * FINER + x) * 4) as usize;
            bgra[from..from + w as usize * 4].fill(200);
        }
        bgra
    }

    #[test]
    fn only_dark_bodies_get_brighter() {
        let [r, g, b] = BACKGROUND;
        let brightened = |value: u8| {
            let mut pixels = [[b, g, r, 255], [value, value, value, 255]].concat();
            brighten(&mut pixels);
            assert_eq!(pixels[..4], [b, g, r, 255]);
            pixels[4]
        };
        assert_eq!(brightened(120), 120);
        assert!((75..=85).contains(&brightened(50)));
        assert!(brightened(2) < 10, "not all that is dark becomes gray");
        assert_eq!(brightened(255), 255);
    }

    #[test]
    fn a_still_is_only_the_body_and_not_big() {
        let small = Thumbnail::still(&picture([200, 100, 60, 60])).unwrap();
        assert!(small.width < 120 && small.height < 90);
        assert_eq!(small.subject, [0, 0, small.width, small.height]);
        assert_eq!(small.bgra.len() as u32, small.width * small.height * 4);
        let middle = (small.height / 2 * small.width + small.width / 2) as usize * 4;
        assert_eq!(small.bgra[middle], 200);
        let wide = Thumbnail::still(&picture([20, 40, 900, 500])).unwrap();
        assert_eq!(wide.width, STILL_WIDTH);
        assert!((wide.width as f32 / wide.height as f32 - 4. / 3.).abs() < 0.3);
    }

    #[test]
    fn a_picture_is_given_once() {
        let mut state = State {
            cache: Cache::new(2),
            pending: HashSet::new(),
        };
        let still = Thumbnail::still(&picture([200, 100, 60, 60])).unwrap();
        state.finish(key(), Status::Ready(Arc::new(still)));
        assert!(matches!(state.take(&key()), Some(Status::Ready(_))));
        assert!(state.take(&key()).is_none());
        // One that can't be drawn isn't tried again.
        state.finish(key(), Status::Failed);
        assert!(matches!(state.take(&key()), Some(Status::Failed)));
        assert!(matches!(state.take(&key()), Some(Status::Failed)));
    }

    #[test]
    fn the_camera_moves_to_the_body() {
        let camera = Camera::fit((Vec3::splat(-1.), Vec3::splat(1.)));
        // Where a point is in the picture.
        let place = |camera: &Camera, at: Vec3| {
            let at = camera
                .view_proj(WIDTH as f32 / HEIGHT as f32)
                .project_point3(at * Vec3::new(1., 1., -1.));
            (
                (at.x + 1.) / 2. * WIDTH as f32,
                (1. - at.y) / 2. * HEIGHT as f32,
            )
        };
        let body = camera.target + Vec3::new(0.5, 0.7, 0.);
        let (x, y) = place(&camera, body);
        let subject = [x as u32 - 40, y as u32 - 30, 80, 60];
        let near = closer(&camera, subject);
        assert!(near.distance < camera.distance / 4.);
        let (x, y) = place(&near, body);
        assert!((x - WIDTH as f32 / 2.).abs() < 40., "{x}");
        assert!((y - HEIGHT as f32 / 2.).abs() < 40., "{y}");
        // What hits is far to the side of the body, outside of the picture.
        let sword = camera.target + Vec3::new(0., 0.7, 12.);
        let (x, y) = place(&camera, sword);
        assert!(!(0. ..=WIDTH as f32).contains(&x));
        let shown = Vec2::new(x / WIDTH as f32 * 2. - 1., 1. - y / HEIGHT as f32 * 2.);
        let wide = wide_enough(&camera, subject, [shown].into_iter());
        for at in [body, sword] {
            let (x, _) = place(&wide, at);
            // What is nearer to the camera looks larger, so it is only about right.
            let edge = WIDTH as f32 / 10.;
            assert!((-edge..=WIDTH as f32 + edge).contains(&x), "{x}");
        }
        let whole = closer(&camera, [0, 0, WIDTH, 100]);
        assert!(whole.distance > camera.distance);
    }

    #[test]
    fn only_stills_of_earlier_versions_are_cleared() {
        let all = tempfile::tempdir().unwrap();
        let ours = all.path().join("4");
        std::fs::create_dir(&ours).unwrap();
        let old = all.path().join(key().filename());
        let new = ours.join(key().filename());
        let other = all.path().join("notes.png");
        for file in [&old, &new, &other] {
            std::fs::write(file, b"").unwrap();
        }
        clear_older(&ours);
        assert!(!old.exists() && new.exists() && other.exists());
    }

    #[test]
    fn moments_are_clamped_to_the_clip() {
        assert_eq!(Moment::Permille(400).seconds(2.), 0.8);
        assert_eq!(Moment::Milliseconds(3000).seconds(2.), 2.);
    }

    #[test]
    fn a_clip_plays_at_its_own_speed_and_starts_over() {
        assert_eq!(looped(1.5, 4.), 1.5);
        assert_eq!(looped(4.5, 4.), 0.5);
        assert_eq!(looped(1., 0.), 0.);
    }

    #[test]
    fn a_box_around_two_holds_both() {
        assert_eq!(around([10, 20, 30, 40], [5, 30, 10, 50]), [5, 20, 35, 60]);
    }

    #[test]
    fn png_cache_preserves_bgra_and_ignores_corruption() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(key().filename());
        let thumbnail = Thumbnail::whole(image::RgbaImage::from_pixel(
            40,
            30,
            image::Rgba([12, 34, 56, 255]),
        ));
        write_png(&path, &thumbnail);
        let read = read_png(&path).unwrap();
        assert_eq!((read.width, read.height), (40, 30));
        assert_eq!(read.bgra, thumbnail.bgra);
        std::fs::write(&path, b"incomplete png").unwrap();
        assert!(read_png(&path).is_none());
    }

    #[test]
    fn representative_prefers_the_earliest_valid_hit_window() {
        use veyveytool_inspector::{Animation, Enemy, Event, Flavor, Tae};
        let event = |start, end| Event {
            kind: 1,
            start,
            end,
            params: Default::default(),
            place: 0,
        };
        let mut data = EnemyData {
            goal_scripts: Default::default(),
            enemy: Enemy {
                id: 1,
                npc_param: None,
                think_param: None,
                behavior_variation: None,
                chr: 2230,
                names: Vec::new(),
                alias: None,
                boss: true,
                battle_ids: Vec::new(),
            },
            scripts: Vec::new(),
            tae: None,
            animations_from: None,
            parts: None,
            effects: vec![],
            radius: None,
            blows: Default::default(),
            notes: Vec::new(),
        };
        assert_eq!(representative(&data, 3020), Moment::Permille(400));
        data.tae = Some(Tae {
            id: 0,
            flavor: Flavor::Ds1,
            animations: vec![Animation {
                id: 3020,
                motion: 3020,
                events: vec![event(0., f32::INFINITY), event(2., 3.), event(1., 1.5)],
            }],
        });
        assert_eq!(representative(&data, 3020), Moment::Milliseconds(1250));
        assert_eq!(representative(&data, 9999), Moment::Permille(400));
    }
}
