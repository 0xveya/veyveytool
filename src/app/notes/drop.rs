//! A drop uses the same text and undo history as a typed link.
use super::*;
use gpui::base::input::RopeExt as _;
use std::path::{Path, PathBuf};

pub(in crate::app) struct DragLink(pub(in crate::app) String);

struct DragLabel(String, Point<Pixels>);

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // GPUI places the label at the source's origin, which can be a whole map.
        lifted()
            .ml(self.1.x)
            .mt(self.1.y + dp(18.))
            .px_2()
            .py_1()
            .child(self.0.clone())
    }
}

impl DragLink {
    pub(in crate::app) fn place(game: Game, name: &str) -> Self {
        Self(format!("{}: {name}", veyveytool_core::route::game_id(game)))
    }

    pub(in crate::app) fn attach(self, element: Stateful<Div>) -> Stateful<Div> {
        element.on_drag(self, |link, offset, _, cx| {
            cx.new(|_| DragLabel(link.0.clone(), offset))
        })
    }
}

fn insertion(text: &str, at: usize, link: &str) -> String {
    let before = text[..at].ends_with(|c: char| c.is_alphanumeric() || c == ']');
    let after = text[at..].starts_with(|c: char| c.is_alphanumeric() || c == '[');
    format!(
        "{}{}{}",
        if before { " " } else { "" },
        link,
        if after { " " } else { "" }
    )
}

/// Nearest caret, including a wrapped line's empty tail. Keep tokens whole.
fn nearest(state: &TextareaState, at: Point<Pixels>) -> usize {
    let text = state.text();
    let Some(rows) = state.visible_row_range() else {
        return text.len();
    };
    let mut lo = text.line_start_offset(rows.start).min(text.len());
    let mut hi = text.line_end_offset(
        rows.end
            .saturating_sub(1)
            .min(text.lines_len().saturating_sub(1)),
    );
    let value = state.value();
    hi = hi.min(value.len());
    while lo < hi {
        let mid = value.floor_char_boundary(lo + (hi - lo) / 2);
        let Some(bounds) = state.range_to_bounds(&(mid..mid)) else {
            break;
        };
        if bounds.bottom() <= at.y || (bounds.top() <= at.y && bounds.left() < at.x) {
            lo = value.ceil_char_boundary(mid + 1);
        } else {
            hi = mid;
        }
    }
    let prev = value.floor_char_boundary(lo.saturating_sub(1));
    if let Some(b) = state.range_to_bounds(&(prev..prev))
        && let Some(a) = state.range_to_bounds(&(lo..lo))
        && at.y < b.bottom()
        && (a.top() > at.y || at.x < (b.left() + a.left()) / 2.)
    {
        return prev;
    }
    lo
}

fn landing(state: &TextareaState, at: Point<Pixels>) -> usize {
    let pos = nearest(state, at);
    let value = state.value();
    let line = line_of(&value, pos);
    for (range, _) in veyveytool_core::maps::links::parse(&value[line.clone()]) {
        let (start, end) = (line.start + range.start, line.start + range.end);
        if start < pos && pos < end {
            let Some(bounds) = state.range_to_bounds(&(start..end)) else {
                return start;
            };
            return if at.x < bounds.center().x { start } else { end };
        }
    }
    pos
}

impl Desktop {
    /// During a drag, expose the source so the pointer has an exact insertion position.
    pub(in crate::app) fn note_display_mode(&self, cx: &App) -> saver::NoteMode {
        if cx.has_active_drag() {
            saver::NoteMode::Source
        } else {
            self.persistence.note_mode
        }
    }

    pub(super) fn change_note(
        &mut self,
        state: &Entity<TextareaState>,
        range: Range<usize>,
        edit: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = state.read(cx).value();
        if text.get(range.clone()).is_none() {
            return;
        }
        if self.notes.settings.vim
            && let Some(editor) = self.notes.editors.get_mut(&state.entity_id())
        {
            let view = View {
                text: &text,
                cursor: editor.cursor(state.read(cx)),
                shown: state.read(cx).visible_row_range().unwrap_or(0..1),
            };
            let mut changed = text.to_string();
            changed.replace_range(range.clone(), &edit);
            let outcome = editor
                .vim
                .at_once(&view, |v| v.set_text(&changed, range.start + edit.len()));
            self.show_outcome(state, outcome, window, cx);
        } else {
            state.update(cx, |state, cx| {
                let _ = state.set_tokens(InputContent::new(text), cx);
                state.set_selected_range(range, cx);
                state.replace(edit, window, cx);
            });
        }
        cx.notify();
    }

    fn insert_drop(
        &mut self,
        state: &Entity<TextareaState>,
        at: usize,
        link: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = state.read(cx).value();
        let link = insertion(&text, at, link);
        self.change_note(state, at..at, link, window, cx);
        state.update(cx, |state, cx| state.focus(window, cx));
    }

    pub(super) fn note_target(
        &self,
        element: Stateful<Div>,
        state: &Entity<TextareaState>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let target = state.clone();
        let save = state.clone();
        let files = state.clone();
        let mark = state.clone();
        element
            .relative()
            .on_drop(cx.listener(move |this, link: &DragLink, window, cx| {
                cx.stop_propagation();
                let at = landing(target.read(cx), window.mouse_position());
                this.insert_drop(&target, at, &format!("[[{}]]", link.0), window, cx);
            }))
            .on_drop(
                cx.listener(move |this, dragged: &saves::Dragged, window, cx| {
                    cx.stop_propagation();
                    let at = landing(save.read(cx), window.mouse_position());
                    let names = this
                        .saves
                        .every_save()
                        .filter(|(id, _, _)| dragged.includes(*id))
                        .map(|(_, path, _)| format!("[[save:{path}]]"))
                        .collect::<Vec<_>>();
                    if !names.is_empty() {
                        this.insert_drop(&save, at, &names.join(" "), window, cx);
                    }
                }),
            )
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                cx.stop_propagation();
                let at = landing(files.read(cx), window.mouse_position());
                this.drop_files(&files, at, paths.paths(), window, cx);
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        let at = window.mouse_position();
                        if !cx.has_active_drag() || !bounds.contains(&at) {
                            return;
                        }
                        let state = mark.read(cx);
                        let pos = landing(state, at);
                        if let Some(mut caret) = state.range_to_bounds(&(pos..pos)) {
                            caret.size.width = dp(3.);
                            window.paint_quad(fill(caret, ACCENT.rgb()));
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}

fn video(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mp4" | "webm" | "mkv" | "mov" | "avi" | "m4v"
            )
        })
}

enum Drop {
    Image(String),
    Video(String, usize),
    Import,
}

fn prepare(paths: Vec<PathBuf>, attached: bool) -> anyhow::Result<Vec<Drop>> {
    let dir = veyveytool_storage::data_dir()?.join("notes-media");
    let mut drops = Vec::new();
    for path in paths {
        if path.is_file() && veyveytool_notes::image_extension(&path).is_some() {
            drops.push(Drop::Image(veyveytool_notes::import_image(&dir, &path)?));
        } else if video(&path) && path.is_file() {
            let source = path
                .into_os_string()
                .into_string()
                .map_err(|_| anyhow::anyhow!("Video path is not UTF-8"))?;
            let index = if attached {
                0
            } else {
                super::video::remember(&source)?
            };
            drops.push(Drop::Video(source, index));
        } else {
            return Ok(vec![Drop::Import]);
        }
    }
    Ok(drops)
}

impl Desktop {
    fn drop_files(
        &mut self,
        state: &Entity<TextareaState>,
        at: usize,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = paths.to_vec();
        let read = paths.clone();
        #[cfg(feature = "inspector")]
        let attached = matches!(
            self.notes.about(state.entity_id()).map(|a| a.key),
            Some(NoteKey::Strategy(..))
        );
        #[cfg(not(feature = "inspector"))]
        let attached = false;
        let initial = state.read(cx).value();
        let state = state.downgrade();
        let task = cx.background_spawn(async move { prepare(read, attached) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let drops = match result {
                    Ok(drops) => drops,
                    Err(error) => {
                        this.set_status(format!("{error:#}"), true);
                        return;
                    }
                };
                let Some(state) = state.upgrade().filter(|s| s.read(cx).value() == initial) else {
                    this.set_status("The note changed. Drop the files again.".into(), true);
                    return;
                };
                let mut links = Vec::new();
                for drop in drops {
                    match drop {
                        Drop::Import => return this.read_note_drop(&paths, false, cx),
                        Drop::Image(name) => links.push(format!("![](images/{name})")),
                        Drop::Video(source, index) => {
                            #[cfg(not(feature = "inspector"))]
                            let _ = source;
                            #[cfg(feature = "inspector")]
                            if let Some(NoteKey::Strategy(_, id)) =
                                this.notes.about(state.entity_id()).map(|a| a.key)
                            {
                                let Some(note) = this.inspector.notes.book.get(id) else {
                                    return;
                                };
                                let at = note.media.len() + 1;
                                this.inspector.notes.book.edit(id, |n| {
                                    n.media.push(veyveytool_notes::Media::Video {
                                        source,
                                        start: 0,
                                        caption: String::new(),
                                    })
                                });
                                links.push(format!("[[video:{at}]]"));
                                continue;
                            }
                            links.push(format!("[[video:{index}]]"));
                        }
                    }
                }
                this.insert_drop(&state, at, &links.join(" "), window, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::insertion;

    #[test]
    fn spacing_at_a_drop_preserves_punctuation_and_lines() {
        assert_eq!(insertion("é!", 2, "[[x]]"), " [[x]]");
        assert_eq!(insertion("a\nb", 2, "[[x]]"), "[[x]] ");
        assert_eq!(insertion("[[a]][[b]]", 5, "[[x]]"), " [[x]] ");
        assert_eq!(insertion("", 0, "[[x]]"), "[[x]]");
    }
}
