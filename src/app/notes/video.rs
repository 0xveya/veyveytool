//! Notes without an attachment list use a local video number. Only the
//! number travels with exported text, as paths belong to this machine.
use super::*;
use std::path::{Path, PathBuf};
use veyveytool_notes::{Media, ReferenceKind, content_hash};

pub(super) fn reference(inner: &str) -> Option<(usize, Option<u32>)> {
    inner.strip_prefix("video:")?;
    let ReferenceKind::Video { index, at } = veyveytool_notes::references(&format!("[[{inner}]]"))
        .pop()?
        .kind
    else {
        return None;
    };
    Some((index, at))
}

fn file(number: usize) -> anyhow::Result<PathBuf> {
    Ok(veyveytool_storage::data_dir()?
        .join("notes-media")
        .join(format!("video-{number}")))
}

pub(super) fn remember(path: &str) -> anyhow::Result<usize> {
    let number = content_hash(path.as_bytes()) as usize;
    let target = file(number)?;
    let parent = target.parent().expect("media directory");
    std::fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    std::io::Write::write_all(&mut temp, path.as_bytes())?;
    if let Err(error) = temp.persist_noclobber(&target)
        && std::fs::read_to_string(&target)? != path
    {
        return Err(error.error.into());
    }
    Ok(number)
}

fn source(number: usize) -> Option<String> {
    let file = file(number).ok()?;
    let meta = file.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 32768 {
        return None;
    }
    let path = std::fs::read_to_string(file).ok()?;
    (content_hash(path.as_bytes()) as usize == number && Path::new(&path).is_file()).then_some(path)
}

impl Desktop {
    pub(super) fn read_videos(&mut self, state: &Entity<TextareaState>, cx: &mut Context<Self>) {
        let editor = state.entity_id();
        let Some(open) = self.notes.editors.get_mut(&editor) else {
            return;
        };
        if !open.text.contains("[[video:") {
            open.videos.clear();
            return;
        }
        let numbers = veyveytool_notes::references(&open.text)
            .into_iter()
            .filter_map(|r| match r.kind {
                ReferenceKind::Video { index, .. } => Some(index),
                _ => None,
            })
            .take(256)
            .collect::<std::collections::BTreeSet<_>>();
        open.videos.retain(|number, _| numbers.contains(number));
        let unknown: Vec<_> = numbers
            .into_iter()
            .filter(|n| !open.videos.contains_key(n))
            .collect();
        if unknown.is_empty() {
            return;
        }
        #[cfg(feature = "inspector")]
        let attached = match open.about.key {
            NoteKey::Strategy(_, id) => self
                .inspector
                .notes
                .book
                .get(id)
                .map(|note| note.media.clone()),
            _ => None,
        };
        #[cfg(not(feature = "inspector"))]
        let attached: Option<Vec<Media>> = None;
        let task = cx.background_spawn(async move {
            unknown
                .into_iter()
                .map(|n| {
                    let path = match &attached {
                        Some(media) => {
                            n.checked_sub(1)
                                .and_then(|i| media.get(i))
                                .and_then(|m| match m {
                                    Media::Video { source, .. }
                                        if m.is_online()
                                            || (!source.starts_with("missing:")
                                                && Path::new(source).is_file()) =>
                                    {
                                        Some(source.clone())
                                    }
                                    _ => None,
                                })
                        }
                        None => source(n),
                    };
                    (n, path)
                })
                .collect::<Vec<_>>()
        });
        let text = open.text.clone();
        cx.spawn(async move |this, cx| {
            let videos = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(editor) = this
                    .notes
                    .editors
                    .get_mut(&editor)
                    .filter(|e| e.text == text)
                {
                    editor.videos.extend(videos);
                    let about = editor.about.clone();
                    if let Some(state) = editor.state.upgrade() {
                        this.refresh_note(&state, about, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn video_at(&self, about: &About, index: usize) -> Option<Media> {
        let editor = self.notes.editors.values().find(|e| e.about == *about)?;
        #[cfg(feature = "inspector")]
        if let NoteKey::Strategy(_, id) = about.key {
            if matches!(editor.videos.get(&index), Some(None)) {
                return None;
            }
            return self
                .inspector
                .notes
                .book
                .get(id)?
                .media
                .get(index.checked_sub(1)?)
                .cloned();
        }
        let source = editor.videos.get(&index)?.clone()?;
        Some(Media::Video {
            source,
            start: 0,
            caption: String::new(),
        })
    }

    pub(in crate::app) fn play_video(
        &mut self,
        media: Media,
        at: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        if media.is_online() {
            if let Some(url) = media.video_url(at) {
                cx.open_url(&url);
            }
        } else if let Media::Video { source, start, .. } = media {
            let task = cx.background_spawn(async move {
                if !Path::new(&source).is_file() {
                    return Err(source);
                }
                let seconds = at.unwrap_or(start);
                let mpv = std::process::Command::new("mpv")
                    .arg(format!("--start={seconds}"))
                    .args(["--", &source])
                    .spawn();
                Ok(mpv.is_err().then_some(source))
            });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |this, cx| match result {
                    Ok(Some(source)) => cx.open_url(&format!("file://{source}")),
                    Err(source) => this.set_status(format!("Video missing: {source}"), true),
                    _ => {}
                });
            })
            .detach();
        }
    }
}
