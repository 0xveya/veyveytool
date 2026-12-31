//! Shared, bounded previews. A clipped canvas never starts a read or a map job.
use super::*;
use std::{cell::RefCell, collections::VecDeque, rc::Rc, sync::Arc};
use veyveytool_core::maps::GameEdition;

#[derive(Clone, PartialEq)]
pub(super) enum Source {
    Image(String),
    Map(GameEdition, String),
}

#[derive(Default, Clone)]
pub(super) struct Pictures(Rc<RefCell<VecDeque<Entry>>>);

struct Entry {
    source: Source,
    picture: Option<Arc<RenderImage>>,
    loading: bool,
}

fn load(source: &Source) -> Option<Arc<RenderImage>> {
    let mut image = match source {
        Source::Image(name) => {
            let dir = veyveytool_storage::data_dir().ok()?.join("notes-media");
            let data = veyveytool_note_files::preview::image_bytes(&dir, name).ok()?;
            let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
                .with_guessed_format()
                .ok()?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(8192);
            limits.max_image_height = Some(8192);
            limits.max_alloc = Some(64 * 1024 * 1024);
            reader.limits(limits);
            let image = reader.decode().ok()?;
            if image.width() > 960 || image.height() > 540 {
                image.thumbnail(960, 540).into_rgba8()
            } else {
                image.into_rgba8()
            }
        }
        Source::Map(game, place) => map::preview(*game, place)?,
    };
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
}

impl Pictures {
    pub(super) fn view(&self, source: Source) -> AnyElement {
        let cache = self.clone();
        let missing = self
            .0
            .borrow()
            .iter()
            .any(|e| e.source == source && !e.loading && e.picture.is_none());
        let message = match &source {
            Source::Image(name) => format!("Missing image: {name}"),
            Source::Map(_, _) => "Map unavailable".into(),
        };
        column()
            .size_full()
            .justify_center()
            .items_center()
            .relative()
            .overflow_hidden()
            .when(missing, |d| {
                d.child(label(message).text_color(BAD.rgb()).truncate())
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        if !bounds.intersects(&window.content_mask().bounds) {
                            return;
                        }
                        let mut entries = cache.0.borrow_mut();
                        if let Some(i) = entries.iter().position(|e| e.source == source) {
                            let Some(entry) = entries.remove(i) else {
                                return;
                            };
                            if let Some(image) = &entry.picture {
                                let size = image.size(0);
                                let scale = (f32::from(bounds.size.width) / size.width.0 as f32)
                                    .min(f32::from(bounds.size.height) / size.height.0 as f32);
                                let frame = Bounds::centered_at(
                                    bounds.center(),
                                    gpui::size(
                                        px(size.width.0 as f32 * scale),
                                        px(size.height.0 as f32 * scale),
                                    ),
                                );
                                let _ = window.paint_image(
                                    bounds,
                                    frame,
                                    Corners::default(),
                                    image.clone(),
                                    0,
                                    false,
                                );
                            }
                            entries.push_back(entry);
                            return;
                        }
                        if entries.iter().filter(|e| e.loading).count() >= 3 {
                            return;
                        }
                        if entries.len() >= 32
                            && let Some(i) = entries.iter().position(|e| !e.loading)
                            && let Some(old) = entries.remove(i).and_then(|e| e.picture)
                        {
                            cx.drop_image(old, Some(window));
                        }
                        entries.push_back(Entry {
                            source: source.clone(),
                            loading: true,
                            picture: None,
                        });
                        drop(entries);
                        let read = source.clone();
                        let job = cx.background_spawn(async move { load(&read) });
                        cx.spawn(async move |cx| {
                            let picture = job.await;
                            if let Some(entry) =
                                cache.0.borrow_mut().iter_mut().find(|e| e.source == source)
                            {
                                entry.picture = picture;
                                entry.loading = false;
                            }
                            cx.update(|cx| cx.refresh_windows());
                        })
                        .detach();
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
}

#[cfg(feature = "inspector")]
impl Desktop {
    pub(in crate::app) fn note_picture(&self, name: &str) -> AnyElement {
        self.notes.pictures.view(Source::Image(name.to_owned()))
    }
}
