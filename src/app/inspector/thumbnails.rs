//! GPUI presentation and visibility gate for the independent thumbnail worker.
use super::*;
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};
use veyveytool_thumbnails::{HEIGHT, Key, Status, WIDTH, Worker, frame_moments, representative};

type Images = Rc<RefCell<VecDeque<(Key, Arc<RenderImage>, [u32; 4])>>>;
const CAPACITY: usize = 256;
const FRAME_INTERVAL: Duration = Duration::from_millis(100);

struct Playback {
    key: Key,
    bounds: Bounds<Pixels>,
    started: Option<Instant>,
    painted: bool,
}

#[derive(Default)]
struct Hover {
    active: Option<Playback>,
    timer: Option<Task<()>>,
}

impl Hover {
    fn matches(&self, key: &Key, bounds: Bounds<Pixels>) -> bool {
        self.active
            .as_ref()
            .is_some_and(|p| p.key == *key && p.bounds == bounds)
    }
}

fn cached_image(
    images: &mut VecDeque<(Key, Arc<RenderImage>, [u32; 4])>,
    key: &Key,
    worker: &Worker,
    catalog: &Arc<Catalog>,
    window: &mut Window,
) -> Option<(Arc<RenderImage>, [u32; 4])> {
    if let Some(i) = images.iter().position(|(k, _, _)| k == key) {
        let entry = images.remove(i)?;
        let found = (entry.1.clone(), entry.2);
        images.push_back(entry);
        return Some(found);
    }
    let Status::Ready(thumbnail) = worker.request(key.clone(), catalog.clone()) else {
        return None;
    };
    let buffer = image::RgbaImage::from_raw(WIDTH, HEIGHT, thumbnail.bgra.clone())?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
    images.push_back((key.clone(), image.clone(), thumbnail.subject));
    if images.len() > CAPACITY
        && let Some((_, old, _)) = images.pop_front()
    {
        let _ = window.drop_image(old);
    }
    Some((image, thumbnail.subject))
}

#[derive(Default)]
pub(super) struct Thumbnails {
    worker: Option<Worker>,
    listening: bool,
    images: Images,
    hover: Rc<RefCell<Hover>>,
}

impl Desktop {
    pub(super) fn ensure_thumbnails(&mut self, cx: &mut Context<Self>) {
        if self.inspector.thumbnails.listening {
            return;
        }
        self.inspector.thumbnails.listening = true;
        let Ok(worker) = Worker::new(CAPACITY, Worker::user_cache()) else {
            return;
        };
        let completed = worker.completions();
        self.inspector.thumbnails.worker = Some(worker);
        cx.spawn(async move |this, cx| {
            while completed.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn act_thumbnail(
        &self,
        title: Title,
        data: &EnemyData,
        animation: Option<u64>,
        large: bool,
    ) -> Div {
        let worker = self.inspector.thumbnails.worker.clone();
        let catalog = match self.inspector.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => Some(catalog.clone()),
            _ => None,
        };
        let key = catalog.as_ref().zip(animation).map(|(catalog, animation)| {
            Key::new(
                catalog,
                data.enemy.chr,
                animation,
                representative(data, animation),
            )
        });
        let failed = key.as_ref().is_none_or(|key| {
            worker
                .as_ref()
                .is_none_or(|w| matches!(w.status(key), Status::Failed))
        });
        let images = self.inspector.thumbnails.images.clone();
        let hover = self.inspector.thumbnails.hover.clone();
        let hover_listener = hover.clone();
        let hover_key = key.clone();
        let painted_bounds = Rc::new(RefCell::new(Bounds::default()));
        let hover_bounds = painted_bounds.clone();
        div()
            .flex_shrink_0()
            .relative()
            .rounded(px(4.))
            .overflow_hidden()
            .bg(rgb(SURFACE))
            .when(large, |d| d.w_full().aspect_ratio(1.6))
            .when(!large, |d| d.w(px(48.)).h(px(36.)))
            .child(
                div()
                    .id("hover-thumbnail")
                    .size_full()
                    .on_hover(move |hovered, window, cx| {
                        let Some(key) = &hover_key else { return };
                        let mut hover = hover_listener.borrow_mut();
                        let bounds = *hover_bounds.borrow();
                        if !hovered {
                            if hover.matches(key, bounds) {
                                hover.active = None;
                                hover.timer = None;
                                window.refresh();
                            }
                            return;
                        }
                        hover.active = Some(Playback {
                            key: key.clone(),
                            bounds,
                            started: None,
                            painted: true,
                        });
                        let weak = Rc::downgrade(&hover_listener);
                        hover.timer = Some(window.spawn(cx, async move |cx| {
                            loop {
                                cx.background_executor().timer(FRAME_INTERVAL).await;
                                let Some(hover) = weak.upgrade() else { break };
                                let keep_playing = cx.update(|window, _| {
                                    let mut hover = hover.borrow_mut();
                                    let Some(active) = &mut hover.active else {
                                        return false;
                                    };
                                    // An unmounted or clipped thumbnail stops its timer too.
                                    if !active.painted
                                        || !window.is_window_hovered()
                                        || !active.bounds.contains(&window.mouse_position())
                                    {
                                        hover.active = None;
                                        return false;
                                    }
                                    active.painted = false;
                                    window.refresh();
                                    true
                                });
                                if !keep_playing.unwrap_or(false) {
                                    break;
                                }
                            }
                        }));
                        window.refresh();
                    })
                    .child(
                        canvas(
                            |bounds, _, _| bounds,
                            move |bounds, _, window, _| {
                                *painted_bounds.borrow_mut() = bounds;
                                // Render trees contain offscreen acts too. Only painted,
                                // unclipped thumbnails may enqueue work.
                                if !bounds.intersects(&window.content_mask().bounds) {
                                    return;
                                }
                                let (Some(worker), Some(catalog), Some(key)) =
                                    (worker, catalog, key)
                                else {
                                    return;
                                };
                                let mut images = images.borrow_mut();
                                let mut hover = hover.borrow_mut();
                                let playing = hover.matches(&key, bounds);
                                if playing && let Some(active) = &mut hover.active {
                                    active.painted = true;
                                }
                                let Some((mut image, mut subject)) =
                                    cached_image(&mut images, &key, &worker, &catalog, window)
                                else {
                                    return;
                                };
                                if playing && let Some(active) = &mut hover.active {
                                    let frames = frame_moments().map(|moment| Key {
                                        moment,
                                        ..key.clone()
                                    });
                                    let mut ready = true;
                                    let [mut x0, mut y0, mut x1, mut y1] = [WIDTH, HEIGHT, 0, 0];
                                    for frame in &frames {
                                        match worker.request(frame.clone(), catalog.clone()) {
                                            Status::Ready(frame) => {
                                                let [x, y, w, h] = frame.subject;
                                                x0 = x0.min(x);
                                                y0 = y0.min(y);
                                                x1 = x1.max(x + w);
                                                y1 = y1.max(y + h);
                                            }
                                            _ => ready = false,
                                        }
                                    }
                                    if ready {
                                        let elapsed = active
                                            .started
                                            .get_or_insert_with(Instant::now)
                                            .elapsed();
                                        let index = (elapsed.as_millis()
                                            / FRAME_INTERVAL.as_millis())
                                            % frames.len() as u128;
                                        if let Some((frame, _)) = cached_image(
                                            &mut images,
                                            &frames[index as usize],
                                            &worker,
                                            &catalog,
                                            window,
                                        ) {
                                            image = frame;
                                            subject = [x0, y0, x1 - x0, y1 - y0];
                                        }
                                    }
                                }
                                let width = f32::from(bounds.size.width);
                                let height = f32::from(bounds.size.height);
                                // Large previews show the whole frame; small ones zoom
                                // onto the posed body so it never shrinks to a speck.
                                let [sx, sy, sw, sh] = if large {
                                    [0, 0, WIDTH, HEIGHT]
                                } else {
                                    subject
                                };
                                let scale =
                                    (width / sw.max(1) as f32).min(height / sh.max(1) as f32);
                                let offset = point(
                                    px((width - sw as f32 * scale) / 2. - sx as f32 * scale),
                                    px((height - sh as f32 * scale) / 2. - sy as f32 * scale),
                                );
                                let frame = Bounds::new(
                                    bounds.origin + offset,
                                    size(px(WIDTH as f32 * scale), px(HEIGHT as f32 * scale)),
                                );
                                let _ = window.paint_image(
                                    bounds,
                                    frame,
                                    Corners::all(px(4.)),
                                    image,
                                    0,
                                    false,
                                );
                            },
                        )
                        .size_full(),
                    ),
            )
            .when(failed, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(14.))
                        .text_color(rgb(MUTED))
                        .child("◇"),
                )
            })
    }
}
