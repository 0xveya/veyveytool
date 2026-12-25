//! Posed attack stills, rendered off-thread and shared by every act using them.
pub mod export;

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

use sha2::{Digest, Sha256};
pub use veyveytool_gpu::Frames;
use veyveytool_inspector::model::{Animation, Camera, Model, Overlay, Renderer, root_motion};
use veyveytool_inspector::{Catalog, Category, EnemyData};

/// Bump when rendering, framing, resolution or the background changes.
pub const RENDERER_VERSION: u32 = 3;
pub const WIDTH: u32 = 480;
pub const HEIGHT: u32 = 300;
/// Flat backdrop behind every still (RGB). Pixels that differ belong to the subject.
pub const BACKGROUND: [u8; 3] = [17, 17, 20];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Moment {
    Milliseconds(u32),
    Permille(u16),
}

/// Poses looked at to find the part of the picture a whole clip needs.
const CLIP_SAMPLES: usize = 8;

impl Moment {
    fn seconds(self, duration: f32) -> f32 {
        match self {
            Self::Milliseconds(ms) => ms as f32 / 1000.,
            Self::Permille(p) => duration * f32::from(p) / 1000.,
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
    animation: &Animation,
    time: f32,
    camera: &Camera,
    overlay: &Overlay,
) {
    let bones = model.rig.bones_at(Some(animation), time);
    let root = root_motion(Some(animation), time);
    let rest = model.rig.rest_focus(Some(animation));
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

/// Pixels use the viewport renderer's BGRA order.
pub struct Thumbnail {
    pub bgra: Vec<u8>,
    /// Tight `[x, y, w, h]` box around the posed body, padded and widened to
    /// 4:3, so small thumbnails can zoom in instead of showing a speck.
    pub subject: [u32; 4],
}

impl Thumbnail {
    pub fn new(bgra: Vec<u8>) -> Self {
        let subject = subject_bounds(&bgra, WIDTH, HEIGHT);
        Self { bgra, subject }
    }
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
        model: &(Model, Camera),
        parts: Option<&Vec<u8>>,
        animation: &Animation,
        time: f32,
    ) {
        let parts = parts.filter(|parts| model.0.rig.shows(parts));
        let overlay = Overlay {
            masks: parts.unwrap_or(&model.0.default_masks).clone(),
            rings: Vec::new(),
            front_cone: false,
            grid: false,
            background: BACKGROUND,
            ..Overlay::default()
        };
        draw_frame(
            &mut self.frames,
            &mut self.renderer,
            &model.0,
            animation,
            time,
            &model.1,
            &overlay,
        );
    }

    fn still(&mut self, key: &Key, catalog: &Catalog) -> Option<Thumbnail> {
        let model = self.model(key, catalog)?;
        let animation = model.0.animation(key.animation).ok().flatten()?;
        self.draw(
            &model,
            key.parts.as_ref(),
            &animation,
            key.moment.seconds(animation.duration),
        );
        Some(Thumbnail::new(self.renderer.color.clone()))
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
                self.draw(&model, key.parts.as_ref(), &animation, time);
                let bounds = subject_bounds(&self.renderer.color, WIDTH, HEIGHT);
                subject = Some(subject.map_or(bounds, |all| around(all, bounds)));
            }
            self.clip = Some((key.clone(), model, animation, subject?));
        }
        let (key, model, animation, subject) = self.clip.take()?;
        self.draw(
            &model,
            key.parts.as_ref(),
            &animation,
            looped(elapsed, animation.duration),
        );
        let image = Thumbnail {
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
    sender: mpsc::SyncSender<Option<(Key, Arc<Catalog>)>>,
    completed: async_channel::Receiver<()>,
}

impl Worker {
    pub fn user_cache() -> Option<PathBuf> {
        dirs::cache_dir().map(|p| p.join("veyveytool/thumbnails"))
    }

    pub fn new(capacity: usize, directory: Option<PathBuf>) -> std::io::Result<Self> {
        let state = Arc::new(Mutex::new(State {
            cache: Cache::new(capacity),
            pending: HashSet::new(),
        }));
        let (sender, receiver) = mpsc::sync_channel::<Option<(Key, Arc<Catalog>)>>(64);
        let (notify, completed) = async_channel::bounded(1);
        let shared = state.clone();
        let live = Arc::new(Mutex::new(Live::default()));
        let watched = live.clone();
        std::thread::Builder::new()
            .name("attack-thumbnails".into())
            .spawn(move || {
                let mut studio = Studio {
                    models: Cache::new(2),
                    renderer: Renderer::new(WIDTH as usize, HEIGHT as usize),
                    frames: Frames::new("Attack thumbnails"),
                    clip: None,
                };
                for still in receiver {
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
                    let Some((key, catalog)) = still else {
                        continue;
                    };
                    let started = Instant::now();
                    let disk = directory.as_ref().map(|d| d.join(key.filename()));
                    let cached = disk.as_ref().and_then(|p| read_png(p));
                    let disk_hit = cached.is_some();
                    let value = cached.or_else(|| {
                        let image = studio.still(&key, &catalog)?;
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

    pub fn request(&self, key: Key, catalog: Arc<Catalog>) -> Status {
        let Ok(mut state) = self.state.lock() else {
            return Status::Failed;
        };
        if let Some(value) = state.cache.get(&key) {
            return value;
        }
        if state.begin(&key) && self.sender.try_send(Some((key.clone(), catalog))).is_err() {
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

fn read_png(path: &Path) -> Option<Thumbnail> {
    let image = image::open(path).ok()?.into_rgba8();
    if image.dimensions() != (WIDTH, HEIGHT) {
        return None;
    }
    let mut bgra = image.into_raw();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Thumbnail::new(bgra))
}

fn write_png(path: &Path, image: &Thumbnail) {
    let Some(parent) = path.parent() else { return };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let mut rgba = image.bgra.clone();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    if image::save_buffer_with_format(
        &temporary,
        &rgba,
        WIDTH,
        HEIGHT,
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
        let thumbnail = Thumbnail::new([12, 34, 56, 255].repeat((WIDTH * HEIGHT) as usize));
        write_png(&path, &thumbnail);
        assert_eq!(read_png(&path).unwrap().bgra, thumbnail.bgra);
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
        };
        let mut data = EnemyData {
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
