//! GPUI presentation and visibility gate for the independent thumbnail worker.
use super::*;
use std::{cell::RefCell, collections::VecDeque, rc::Rc, time::Instant};
use veyveytool_inspector::Enemy;
use veyveytool_thumbnails::{Key, Moment, Status, Thumbnail, Worker, representative};

type Images = Rc<RefCell<VecDeque<(Key, Arc<RenderImage>, [u32; 4])>>>;
const CAPACITY: usize = 256;

/// The preview under the mouse, which plays.
struct Playing {
    key: Key,
    bounds: Bounds<Pixels>,
    /// When its first frame was there.
    started: Option<Instant>,
    /// The frame on the screen, dropped for the next.
    shown: Option<(Arc<Thumbnail>, Arc<RenderImage>)>,
}

type Hover = Rc<RefCell<Option<Playing>>>;

/// Whether the mouse is on this preview, which starts it over when it just
/// got there.
fn is_hovered(hover: &Hover, key: &Key, bounds: Bounds<Pixels>, window: &mut Window) -> bool {
    let mut hover = hover.borrow_mut();
    let at = window.mouse_position();
    let inside = window.is_window_hovered()
        && bounds.contains(&at)
        && window.content_mask().bounds.contains(&at);
    let same = (hover.as_ref()).is_some_and(|p| p.key == *key && p.bounds == bounds);
    if inside == same {
        return inside;
    }
    if let Some((_, old)) = hover.take().and_then(|old| old.shown) {
        let _ = window.drop_image(old);
    }
    if inside {
        *hover = Some(Playing {
            key: key.clone(),
            bounds,
            started: None,
            shown: None,
        });
    }
    inside
}

/// The frame of the preview under the mouse for this moment.
fn live_image(
    hover: &Hover,
    worker: &Worker,
    catalog: &Arc<Catalog>,
    window: &mut Window,
) -> Option<(Arc<RenderImage>, [u32; 4])> {
    let mut hover = hover.borrow_mut();
    let playing = hover.as_mut()?;
    let elapsed = playing.started.map_or(0., |at| at.elapsed().as_secs_f32());
    let frame = worker.play(playing.key.clone(), catalog.clone(), elapsed)?;
    playing.started.get_or_insert_with(Instant::now);
    let new = (playing.shown.as_ref()).is_none_or(|(shown, _)| !Arc::ptr_eq(shown, &frame));
    if new && let Some(image) = render_image(&frame) {
        let old = playing.shown.replace((frame, image));
        if let Some((_, old)) = old {
            let _ = window.drop_image(old);
        }
    }
    (playing.shown.as_ref()).map(|(frame, image)| (image.clone(), frame.subject))
}

fn render_image(thumbnail: &Thumbnail) -> Option<Arc<RenderImage>> {
    let Thumbnail { width, height, .. } = *thumbnail;
    let buffer = image::RgbaImage::from_raw(width, height, thumbnail.bgra.clone())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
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
    let image = render_image(&thumbnail)?;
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
    hover: Hover,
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
    ) -> Stateful<Div> {
        self.thumbnail(title, data, &animation.into_iter().collect::<Vec<_>>(), "◇")
    }

    pub(super) fn act_preview(
        &self,
        title: Title,
        data: &EnemyData,
        animations: &[u64],
        fallback: &str,
    ) -> Stateful<Div> {
        self.thumbnail(title, data, animations, fallback)
    }

    /// The first of `animations` that the game has, some seconds into it or when
    /// it first hits.
    pub(super) fn moment_preview(
        &self,
        title: Title,
        data: &EnemyData,
        animations: &[u64],
        seconds: Option<f32>,
    ) -> Stateful<Div> {
        let moment = seconds.map(|at| Moment::Milliseconds((at * 1000.).max(0.).round() as u32));
        let moments = animations
            .iter()
            .map(|id| (*id, moment.unwrap_or_else(|| representative(data, *id))));
        self.posed(title, data, moments, "◇")
    }

    fn thumbnail(
        &self,
        title: Title,
        data: &EnemyData,
        animations: &[u64],
        fallback: &str,
    ) -> Stateful<Div> {
        let moments = animations.iter().map(|id| (*id, representative(data, *id)));
        self.posed(title, data, moments, fallback)
    }

    fn posed(
        &self,
        title: Title,
        data: &EnemyData,
        moments: impl Iterator<Item = (u64, Moment)>,
        fallback: &str,
    ) -> Stateful<Div> {
        let worker = self.inspector.thumbnails.worker.clone();
        let catalog = match self.inspector.enemies.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => Some(catalog.clone()),
            _ => None,
        };
        let key = catalog.as_ref().and_then(|catalog| {
            moments
                .map(|(animation, moment)| Key::new(catalog, data, animation, moment))
                .find(|key| {
                    worker
                        .as_ref()
                        .is_none_or(|worker| !matches!(worker.status(key), Status::Failed))
                })
        });
        self.picture(catalog, key, true, fallback)
    }

    /// An enemy as it stands there.
    pub(super) fn portrait(&self, catalog: &Arc<Catalog>, enemy: &Enemy) -> Stateful<Div> {
        let key = Key::portrait(catalog, enemy);
        self.picture(Some(catalog.clone()), Some(key), false, "No picture")
    }

    /// A picture that is drawn once it is in view, and `plays` under the mouse.
    fn picture(
        &self,
        catalog: Option<Arc<Catalog>>,
        key: Option<Key>,
        plays: bool,
        fallback: &str,
    ) -> Stateful<Div> {
        let worker = self.inspector.thumbnails.worker.clone();
        let failed = key.as_ref().is_none_or(|key| {
            worker
                .as_ref()
                .is_none_or(|w| matches!(w.status(key), Status::Failed))
        });
        let images = self.inspector.thumbnails.images.clone();
        let hover = self.inspector.thumbnails.hover.clone();

        div()
            .id("hover-thumbnail")
            .flex_shrink_0()
            .relative()
            .rounded(px(4.))
            .overflow_hidden()
            .bg(rgb(SURFACE))
            .w(px(48.))
            .h(px(36.))
            .on_hover(|_, window, _| window.refresh())
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        // Render trees contain offscreen acts too. Only painted,
                        // unclipped thumbnails may enqueue work.
                        if !bounds.intersects(&window.content_mask().bounds) {
                            return;
                        }
                        let (Some(worker), Some(catalog), Some(key)) = (worker, catalog, key)
                        else {
                            return;
                        };
                        let playing = plays && is_hovered(&hover, &key, bounds, window);
                        let still =
                            cached_image(&mut images.borrow_mut(), &key, &worker, &catalog, window);
                        let mut shown = still;
                        if playing {
                            window.request_animation_frame();
                            shown = live_image(&hover, &worker, &catalog, window).or(shown);
                        }
                        let Some((image, subject)) = shown else {
                            return;
                        };
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        // Zoom onto the posed body so it never shrinks to a speck.
                        let [sx, sy, sw, sh] = subject;
                        let scale = (width / sw.max(1) as f32).min(height / sh.max(1) as f32);
                        let offset = point(
                            px((width - sw as f32 * scale) / 2. - sx as f32 * scale),
                            px((height - sh as f32 * scale) / 2. - sy as f32 * scale),
                        );
                        let whole = image.size(0);
                        let frame = Bounds::new(
                            bounds.origin + offset,
                            size(
                                px(whole.width.0 as f32 * scale),
                                px(whole.height.0 as f32 * scale),
                            ),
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
            )
            .when(failed, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px_2()
                        .text_center()
                        .text_size(px(12.))
                        .text_color(rgb(MUTED))
                        .child(fallback.to_owned()),
                )
            })
    }
}
