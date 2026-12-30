//! GPUI presentation and visibility gate for the independent thumbnail worker.
use super::*;
use std::{cell::RefCell, collections::VecDeque, rc::Rc, time::Instant};
use veyveytool_inspector::Enemy;
use veyveytool_theme::Color;
use veyveytool_thumbnails::{
    Key, Moment, Source, Status, Thumbnail, Worker, recolor, representative,
};

/// A picture in every size, the largest first, each half as wide and high as the one
/// before. Shrinking the large one while painting would skip most of its pixels.
type Sizes = Vec<Arc<RenderImage>>;
type Images = Rc<RefCell<VecDeque<Picture>>>;

struct Picture {
    key: Key,
    /// The color of what hits, if there is such a thing in it.
    color: Option<[u8; 3]>,
    sizes: Sizes,
    subject: [u32; 4],
}

/// The smallest is still larger than a picture in a list.
const SIZES: usize = 3;
const CAPACITY: usize = 256;

/// The preview under the mouse, which plays.
struct Playing {
    key: Key,
    bounds: Bounds<Pixels>,
    /// When its first frame was there.
    started: Option<Instant>,
    /// The frame on the screen, dropped for the next.
    shown: Option<(Arc<Thumbnail>, Sizes)>,
}

type Hover = Rc<RefCell<Option<Playing>>>;

/// When a picture moves.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Plays {
    Never,
    UnderMouse,
    Always,
}

/// Whether this preview plays, which starts it over when it just began to.
fn is_playing(
    hover: &Hover,
    key: &Key,
    (plays, bounds): (Plays, Bounds<Pixels>),
    window: &mut Window,
) -> bool {
    let mut hover = hover.borrow_mut();
    let at = window.mouse_position();
    let inside = match plays {
        Plays::Never => return false,
        Plays::Always => true,
        Plays::UnderMouse => {
            window.is_window_hovered()
                && bounds.contains(&at)
                && window.content_mask().bounds.contains(&at)
        }
    };
    let same = (hover.as_ref()).is_some_and(|p| p.key == *key && p.bounds == bounds);
    if inside == same {
        return inside;
    }
    if let Some((_, old)) = hover.take().and_then(|old| old.shown) {
        forget(old, window);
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
) -> Option<(Sizes, [u32; 4])> {
    let mut hover = hover.borrow_mut();
    let playing = hover.as_mut()?;
    let elapsed = playing.started.map_or(0., |at| at.elapsed().as_secs_f32());
    let frame = worker.play(playing.key.clone(), catalog.clone(), elapsed)?;
    playing.started.get_or_insert_with(Instant::now);
    let new = (playing.shown.as_ref()).is_none_or(|(shown, _)| !Arc::ptr_eq(shown, &frame));
    if new && let Some(sizes) = sizes_of(&frame, color_in(&playing.key)) {
        let old = playing.shown.replace((frame, sizes));
        if let Some((_, old)) = old {
            forget(old, window);
        }
    }
    (playing.shown.as_ref()).map(|(frame, sizes)| (sizes.clone(), frame.subject))
}

fn forget(sizes: Sizes, window: &mut Window) {
    for image in sizes {
        let _ = window.drop_image(image);
    }
}

/// Half as wide and high. Every pixel is the mean of the four that it replaces.
fn halved(image: &image::RgbaImage) -> image::RgbaImage {
    image::RgbaImage::from_fn(image.width() / 2, image.height() / 2, |x, y| {
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)]
            .map(|(right, down)| image.get_pixel(2 * x + right, 2 * y + down).0);
        image::Rgba(std::array::from_fn(|channel| {
            let sum: u16 = four.iter().map(|pixel| u16::from(pixel[channel])).sum();
            ((sum + 2) / 4) as u8
        }))
    })
}

fn sizes(largest: image::RgbaImage) -> Sizes {
    let smaller =
        |image: &image::RgbaImage| (image.width() > 1 && image.height() > 1).then(|| halved(image));
    std::iter::successors(Some(largest), smaller)
        .take(SIZES)
        .map(|image| Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
        .collect()
}

/// The color of what hits, for a picture that shows it. The pictures are dark in
/// every theme, where the one for a light panel would be hard to see.
fn color_in(key: &Key) -> Option<[u8; 3]> {
    key.attack?;
    let [r, g, b] = veyveytool_thumbnails::BACKGROUND;
    let back = Color(u32::from_be_bytes([0, r, g, b]));
    let [_, r, g, b] = (Color(ATTACK.get()).readable_on(back, 4.5).0).to_be_bytes();
    Some([r, g, b])
}

fn sizes_of(thumbnail: &Thumbnail, color: Option<[u8; 3]>) -> Option<Sizes> {
    let Thumbnail { width, height, .. } = *thumbnail;
    let mut bgra = thumbnail.bgra.clone();
    if let Some(color) = color {
        recolor(&mut bgra, color);
    }
    image::RgbaImage::from_raw(width, height, bgra).map(sizes)
}

/// The smallest size that still has a pixel for each of `width` on the screen, or
/// the largest.
fn fitting(sizes: &Sizes, width: f32) -> Option<Arc<RenderImage>> {
    let enough = |image: &&Arc<RenderImage>| image.size(0).width.0 as f32 >= width;
    let smallest = sizes.iter().rev().find(enough);
    smallest.or(sizes.first()).cloned()
}

fn cached_image(
    images: &mut VecDeque<Picture>,
    key: &Key,
    worker: &Worker,
    source: &Source,
    window: &mut Window,
) -> Option<(Sizes, [u32; 4])> {
    let color = color_in(key);
    if let Some(i) = images.iter().position(|picture| picture.key == *key) {
        let picture = images.remove(i)?;
        if picture.color == color {
            let found = (picture.sizes.clone(), picture.subject);
            images.push_back(picture);
            return Some(found);
        }
        forget(picture.sizes, window);
    }
    let Status::Ready(thumbnail) = worker.request(key.clone(), source.clone()) else {
        return None;
    };
    let sizes = sizes_of(&thumbnail, color)?;
    let subject = thumbnail.subject;
    images.push_back(Picture {
        key: key.clone(),
        color,
        sizes: sizes.clone(),
        subject,
    });
    if images.len() > CAPACITY
        && let Some(old) = images.pop_front()
    {
        forget(old.sizes, window);
    }
    Some((sizes, subject))
}

#[derive(Default)]
pub(super) struct Thumbnails {
    worker: Option<Worker>,
    listening: bool,
    images: Images,
    hover: Hover,
}

impl Desktop {
    pub(in crate::app) fn ensure_thumbnails(&mut self, cx: &mut Context<Self>) {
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

    fn thumbnail(
        &self,
        title: Title,
        data: &EnemyData,
        animations: &[u64],
        fallback: &str,
    ) -> Stateful<Div> {
        let moments = animations.iter().map(|id| (*id, representative(data, *id)));
        self.posed(title, data, moments, Plays::UnderMouse, fallback)
    }

    /// The first of `animations` that the game has, playing all the time.
    pub(super) fn playing(
        &self,
        title: Title,
        data: &EnemyData,
        animations: &[u64],
    ) -> Stateful<Div> {
        let moments = animations.iter().map(|id| (*id, representative(data, *id)));
        self.posed(title, data, moments, Plays::Always, "◇")
    }

    fn posed(
        &self,
        title: Title,
        data: &EnemyData,
        moments: impl Iterator<Item = (u64, Moment)>,
        plays: Plays,
        fallback: &str,
    ) -> Stateful<Div> {
        let source = self.ready_catalog(title).map(|catalog| Source {
            catalog,
            enemy: None,
        });
        let key = self.first_drawn(source.as_ref(), data, moments);
        self.picture(source, key, plays, fallback)
    }

    fn ready_catalog(&self, title: Title) -> Option<Arc<Catalog>> {
        match self.inspector.enemies.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => Some(catalog.clone()),
            _ => None,
        }
    }

    /// The first of these pictures that can be drawn, as far as that is known.
    fn first_drawn(
        &self,
        source: Option<&Source>,
        data: &EnemyData,
        moments: impl Iterator<Item = (u64, Moment)>,
    ) -> Option<Key> {
        let worker = self.inspector.thumbnails.worker.as_ref();
        let catalog = &source?.catalog;
        moments
            .map(|(animation, moment)| Key::new(catalog, data, animation, moment))
            .find(|key| worker.is_none_or(|worker| !matches!(worker.status(key), Status::Failed)))
    }

    /// The first of `animations` that the game has, before it hits when it looks the least
    /// like the other attacks, or with the path of its first hit. One that can't hit is
    /// shown on its way.
    pub(super) fn attack_preview(
        &self,
        title: Title,
        data: &Arc<EnemyData>,
        animations: &[u64],
        moment: Moment,
    ) -> Stateful<Div> {
        let source = self.ready_catalog(title).map(|catalog| Source {
            catalog,
            enemy: Some(data.clone()),
        });
        let hits = animations.iter().map(|id| (*id, moment));
        let others = animations.iter().map(|id| (*id, representative(data, *id)));
        let key = self.first_drawn(source.as_ref(), data, hits.chain(others));
        self.picture(source, key, Plays::UnderMouse, "◇")
    }

    /// An enemy as it stands there.
    pub(super) fn portrait(&self, catalog: &Arc<Catalog>, enemy: &Enemy) -> Stateful<Div> {
        self.portrait_of(catalog, Key::portrait(catalog, enemy))
    }

    pub(super) fn portrait_of(&self, catalog: &Arc<Catalog>, key: Key) -> Stateful<Div> {
        let source = Source {
            catalog: catalog.clone(),
            enemy: None,
        };
        self.picture(Some(source), Some(key), Plays::Never, "No picture")
    }

    /// A picture that is drawn once it is in view, and `plays` under the mouse.
    fn picture(
        &self,
        source: Option<Source>,
        key: Option<Key>,
        plays: Plays,
        fallback: &str,
    ) -> Stateful<Div> {
        let plays = if self.inspector.pictures.play {
            plays
        } else {
            Plays::Never
        };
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
            .bg(SURFACE.rgb())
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
                        let (Some(worker), Some(source), Some(key)) = (worker, source, key) else {
                            return;
                        };
                        let playing = is_playing(&hover, &key, (plays, bounds), window);
                        let still =
                            cached_image(&mut images.borrow_mut(), &key, &worker, &source, window);
                        let mut shown = still;
                        if playing {
                            window.request_animation_frame();
                            shown = live_image(&hover, &worker, &source.catalog, window).or(shown);
                        }
                        let Some((sizes, subject)) = shown else {
                            return;
                        };
                        let Some(whole) = sizes.first().map(|image| image.size(0)) else {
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
                        let frame = Bounds::new(
                            bounds.origin + offset,
                            size(
                                px(whole.width.0 as f32 * scale),
                                px(whole.height.0 as f32 * scale),
                            ),
                        );
                        let width = f32::from(frame.size.width) * window.scale_factor();
                        let Some(image) = fitting(&sizes, width) else {
                            return;
                        };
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
                        .text_color(MUTED.rgb())
                        .child(fallback.to_owned()),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{fitting, sizes};

    #[test]
    fn a_picture_is_shrunk_by_less_than_half_when_it_is_painted() {
        // Every other column is white, which has to become grey.
        let largest = image::RgbaImage::from_fn(320, 200, |x, _| {
            image::Rgba([if x % 2 == 0 { 255 } else { 0 }; 4])
        });
        let sizes = sizes(largest);
        let used = |width| {
            let image = fitting(&sizes, width).unwrap();
            let size = image.size(0);
            (size.width.0, size.height.0, image.as_bytes(0).unwrap()[0])
        };
        assert_eq!(used(640.), (320, 200, 255));
        assert_eq!(used(161.), (320, 200, 255));
        assert_eq!(used(160.), (160, 100, 128));
        assert_eq!(used(50.), (80, 50, 128));
    }
}
