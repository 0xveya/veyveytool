//! The pictures in the picker: emotes from 7TV, and files of one's own.
use super::*;
use crate::app::icons::pictures::Key;
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use veyveytool_avif::Avif;
use veyveytool_emotes::{Emote, Query};

/// How long typing has to pause before 7TV is asked.
const PAUSE: Duration = Duration::from_millis(400);
/// How long a result has to be selected before it's downloaded to be played.
const SETTLE: Duration = Duration::from_millis(250);
/// How many pictures of results are downloaded at once.
const AT_ONCE: usize = 4;

#[derive(Clone, Debug, Default, PartialEq)]
enum State {
    /// Nothing to search for.
    #[default]
    Quiet,
    Running,
    Done,
    Failed(String),
}

#[derive(Default)]
pub(in crate::app::icons) struct Search {
    state: State,
    /// Counts searches, so only the last one's answer is shown.
    count: u64,
    pub(super) found: Vec<Rc<Emote>>,
    /// Results whose picture was asked for.
    asked: HashSet<PictureId>,
    /// The ones that still wait for it.
    waiting: VecDeque<Rc<Emote>>,
    downloading: usize,
    /// The selected result, and its file once that's there.
    selected: Option<(PictureId, Option<Arc<[u8]>>)>,
}

impl Search {
    pub(super) fn notice(&self) -> Option<(String, bool)> {
        match &self.state {
            State::Quiet => None,
            State::Running => Some(("Searching…".into(), false)),
            State::Done => (self.found.is_empty()).then(|| ("Nothing on 7TV".into(), false)),
            State::Failed(error) => Some((error.clone(), true)),
        }
    }

    fn is_selected(&self, id: &PictureId) -> bool {
        (self.selected.as_ref()).is_some_and(|(selected, _)| selected == id)
    }
}

/// The file that was typed, if it's a path.
pub(super) fn path(typed: &str) -> Option<PathBuf> {
    let path = actions::expand_user_path(typed, std::env::home_dir()?.as_os_str().into())?;
    path.is_absolute().then_some(path)
}

/// The name of a file as the name of its icon.
fn name_of(path: &std::path::Path) -> String {
    (path.file_stem()).map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

impl Desktop {
    /// Do `work` in the background and hand over what comes of it.
    fn fetch<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        cx: &Context<Self>,
        then: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
    ) {
        let work = cx.background_executor().spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                then(this, done, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn close_7tv(&mut self, cx: &mut App) {
        let search = &mut self.icons.picking.seventv;
        *search = Search {
            count: search.count + 1,
            downloading: search.downloading,
            ..Search::default()
        };
        let pictures = &self.icons.pictures;
        pictures.retain(|key| matches!(key, Key::Kept(_)), cx);
    }

    /// Asks 7TV once typing pauses.
    pub(super) fn search_7tv(&mut self, text: &str, cx: &Context<Self>) {
        let query = match path(text) {
            Some(_) => Query::Empty,
            None => Query::parse(text),
        };
        let search = &mut self.icons.picking.seventv;
        search.count += 1;
        search.waiting.clear();
        search.selected = None;
        let count = search.count;
        let wait = match &query {
            Query::Text(_) => PAUSE,
            Query::Emote(_) => {
                search.found.clear();
                Duration::ZERO
            }
            Query::Empty => {
                search.found.clear();
                search.state = State::Quiet;
                return;
            }
            Query::OtherLink => {
                search.found.clear();
                search.state = State::Failed("Only links to emotes on 7TV work".into());
                return;
            }
        };
        // What was found before stays until there's an answer, as far as it's
        // still close.
        (search.found).retain(|emote| distance(text, &emote.name).is_some());
        search.state = State::Running;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this.icons.picking.seventv.count == count {
                    this.ask_7tv(query, count, cx);
                }
            });
        })
        .detach();
    }

    fn ask_7tv(&mut self, query: Query, count: u64, cx: &Context<Self>) {
        let ask = move || match &query {
            Query::Text(text) => veyveytool_emotes::search(text),
            Query::Emote(id) => Ok(veyveytool_emotes::lookup(id)?.into_iter().collect()),
            Query::Empty | Query::OtherLink => Ok(Vec::new()),
        };
        self.fetch(ask, cx, move |this, found, _| {
            let search = &mut this.icons.picking.seventv;
            if search.count != count {
                return;
            }
            match found {
                Ok(emotes) => {
                    search.state = State::Done;
                    search.found = emotes.into_iter().map(Rc::new).collect();
                }
                Err(error) => search.state = State::Failed(format!("{error}")),
            }
            this.show_found();
        });
    }

    /// Shows the rows anew. What someone went to stays selected.
    fn show_found(&mut self) {
        let Some(typed) = (self.ui.palette.as_ref())
            .filter(|palette| palette.icons)
            .map(|palette| palette.query.clone())
        else {
            return;
        };
        let rows = self.icon_rows(&typed);
        let Some(palette) = &mut self.ui.palette else {
            return;
        };
        let choice = |item: &PickItem| match &item.action {
            Action::SetIcon(_, choice) => Some(choice.clone()),
            _ => None,
        };
        let selected = (palette.items.get(palette.selected))
            .filter(|_| palette.selected > 0)
            .and_then(choice);
        palette.show_items(rows);
        let place = (palette.items.iter()).position(|item| choice(item) == selected);
        palette.selected = place.filter(|_| selected.is_some()).unwrap_or(0);
        self.show_picked(ScrollStrategy::Nearest);
    }

    /// The picture of a row, asking for it if it's new.
    pub(super) fn picture_of(
        &mut self,
        choice: &Choice,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let key = match choice {
            Choice::Used(id, _) => Key::Kept(id.clone()),
            Choice::Found(emote) => {
                let search = &mut self.icons.picking.seventv;
                if search.asked.insert(emote.id.clone()) {
                    search.waiting.push_back(emote.clone());
                    self.download_results(cx);
                }
                if selected {
                    self.play_result(emote, cx);
                }
                Key::Found(emote.id.clone())
            }
            _ => return Some(icon("image").size(dp(18.)).into_any_element()),
        };
        let pictures = &self.icons.pictures;
        if pictures.has_failed(&key) {
            return Some(icon("image").size(dp(18.)).into_any_element());
        }
        Some(pictures.draw(key, dp(32.)).into_any_element())
    }

    fn download_results(&mut self, cx: &Context<Self>) {
        while self.icons.picking.seventv.downloading < AT_ONCE
            && let Some(emote) = self.icons.picking.seventv.waiting.pop_front()
        {
            self.icons.picking.seventv.downloading += 1;
            let id = emote.id.clone();
            let emote = Emote::clone(&emote);
            let load = move || Avif::read(emote.preview()?);
            self.fetch(load, cx, move |this, picture, cx| {
                let search = &mut this.icons.picking.seventv;
                search.downloading -= 1;
                // The picker may be closed by now.
                if search.asked.contains(&id) {
                    let key = Key::Found(id);
                    match picture {
                        Ok(picture) => this.icons.pictures.put(key, picture, cx),
                        Err(_) => this.icons.pictures.fail(key),
                    }
                }
                this.download_results(cx);
            });
        }
    }

    /// Download the selected result, so that it moves and is there if it's
    /// chosen.
    fn play_result(&mut self, emote: &Rc<Emote>, cx: &Context<Self>) {
        let search = &mut self.icons.picking.seventv;
        if search.is_selected(&emote.id) {
            return;
        }
        search.selected = Some((emote.id.clone(), None));
        let emote = Emote::clone(emote);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                let id = emote.id.clone();
                if !this.icons.picking.seventv.is_selected(&id) {
                    return;
                }
                let load = move || {
                    let file: Arc<[u8]> = emote.download()?.into();
                    Ok((file.clone(), Avif::read(file)?))
                };
                this.fetch(load, cx, move |this, loaded, cx| {
                    let search = &mut this.icons.picking.seventv;
                    // Choosing it tries again, and says what's wrong.
                    if let (true, Ok((file, picture))) = (search.is_selected(&id), loaded) {
                        search.selected = Some((id.clone(), Some(file)));
                        this.icons.pictures.put(Key::Found(id), picture, cx);
                    }
                });
            });
        })
        .detach();
    }

    /// Give these things a picture, once it's on the disk.
    pub(super) fn choose_picture(
        &mut self,
        things: &Rc<[Thing]>,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let downloaded = self.icons.picking.seventv.selected.take();
        let shelf = match self.icons.pictures.shelf() {
            Ok(shelf) => shelf,
            Err(error) => return self.set_status(format!("Icon: {error:#}"), true),
        };
        match choice {
            Choice::Used(id, name) => {
                let keep = move || {
                    if !shelf.has(&id) {
                        anyhow::ensure!(id.is_emote(), "Its file is gone");
                        let emote = veyveytool_emotes::lookup(&id)?;
                        let emote =
                            emote.ok_or_else(|| anyhow::anyhow!("7TV doesn't have it anymore"))?;
                        shelf.keep(&id, &emote.download()?)?;
                    }
                    Ok((id, name))
                };
                self.keep_picture(things, keep, cx);
            }
            Choice::Found(emote) => {
                let (id, emote) = (emote.id.clone(), Emote::clone(&emote));
                let file = downloaded
                    .filter(|(selected, _)| *selected == id)
                    .and_then(|(_, file)| file);
                let keep = move || {
                    if !shelf.has(&id) {
                        let file = match file {
                            Some(file) => file,
                            None => emote.download()?.into(),
                        };
                        shelf.keep(&id, &file)?;
                    }
                    Ok((id, emote.name))
                };
                self.keep_picture(things, keep, cx);
            }
            Choice::File(Some(path)) => {
                let keep = move || Ok((shelf.keep_own(&path)?, name_of(&path)));
                self.keep_picture(things, keep, cx);
            }
            Choice::File(None) => self.choose_own_picture(things.clone(), window, cx),
            Choice::BuiltIn(_) | Choice::Nothing => {}
        }
    }

    fn keep_picture(
        &self,
        things: &Rc<[Thing]>,
        keep: impl FnOnce() -> anyhow::Result<(PictureId, String)> + Send + 'static,
        cx: &Context<Self>,
    ) {
        let things = things.clone();
        self.fetch(keep, cx, move |this, kept, cx| match kept {
            Ok((id, name)) => {
                let key = Key::Kept(id.clone());
                // Its file may just have come back.
                if this.icons.pictures.has_failed(&key) {
                    this.icons.pictures.retain(|other| *other != key, cx);
                }
                this.icon_set(&things, Some(Icon::Picture { id, name }), cx);
            }
            Err(error) => this.set_status(format!("Icon: {error:#}"), true),
        });
    }

    /// Asks for a file with the system's dialog, or for its path if there's
    /// none.
    fn choose_own_picture(
        &mut self,
        things: Rc<[Thing]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose an AVIF file".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = dialog.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.choose_picture(&things, Choice::File(Some(path)), window, cx);
                    }
                }
                Ok(Ok(None)) => {}
                _ => {
                    this.set_status("No file dialog here. Paste the file's path".into(), true);
                    this.pick_icon(things, window, cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{name_of, path};
    use std::path::Path;

    #[test]
    fn only_a_whole_path_is_a_file() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(path("~/cat.avif"), Some(home.join("cat.avif")));
        let whole = home.join("my cat.avif");
        assert_eq!(path(&format!(" \"{}\" ", whole.display())), Some(whole));
        for text in ["", "cat jam", "cat.avif", "https://7tv.app/emotes/x"] {
            assert_eq!(path(text), None, "{text}");
        }
        assert_eq!(name_of(Path::new("/a/my cat.avif")), "my cat");
    }
}
