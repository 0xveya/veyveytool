//! GPUI presentation and visibility gate for the independent thumbnail worker.
use super::*;
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use veyveytool_thumbnails::{HEIGHT, Key, Status, WIDTH, Worker, representative};

type Images = Rc<RefCell<VecDeque<(Key, Arc<RenderImage>, [u32; 4])>>>;

#[derive(Default)]
pub(super) struct Thumbnails {
    worker: Option<Worker>,
    listening: bool,
    images: Images,
}

impl Desktop {
    pub(super) fn ensure_thumbnails(&mut self, cx: &mut Context<Self>) {
        if self.inspector.thumbnails.listening {
            return;
        }
        self.inspector.thumbnails.listening = true;
        let Ok(worker) = Worker::new(128, Worker::user_cache()) else {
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
        div()
            .flex_shrink_0()
            .relative()
            .rounded(px(4.))
            .overflow_hidden()
            .bg(rgb(SURFACE))
            .when(large, |d| d.w_full().aspect_ratio(1.6))
            .when(!large, |d| d.w(px(48.)).h(px(36.)))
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
                        let mut images = images.borrow_mut();
                        let (image, subject) = if let Some(i) =
                            images.iter().position(|(k, _, _)| k == &key)
                        {
                            let Some(entry) = images.remove(i) else {
                                return;
                            };
                            let found = (entry.1.clone(), entry.2);
                            images.push_back(entry);
                            found
                        } else {
                            let Status::Ready(thumbnail) = worker.request(key.clone(), catalog)
                            else {
                                return;
                            };
                            let Some(buffer) =
                                image::RgbaImage::from_raw(WIDTH, HEIGHT, thumbnail.bgra.clone())
                            else {
                                return;
                            };
                            let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
                            images.push_back((key, image.clone(), thumbnail.subject));
                            if images.len() > 128
                                && let Some((_, old, _)) = images.pop_front()
                            {
                                let _ = window.drop_image(old);
                            }
                            (image, thumbnail.subject)
                        };
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        // Large previews show the whole frame; small ones zoom
                        // onto the posed body so it never shrinks to a speck.
                        let [sx, sy, sw, sh] = if large {
                            [0, 0, WIDTH, HEIGHT]
                        } else {
                            subject
                        };
                        let scale = (width / sw.max(1) as f32).min(height / sh.max(1) as f32);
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
