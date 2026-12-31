mod panel;
mod worker;

use super::*;
use gpui::component::switch::Switch;
use std::sync::{atomic::AtomicBool, mpsc};
use std::time::Duration;
use veyveytool_core::{
    launch::LaunchGame,
    mods,
    textures::{Change, Library, Modded, OfMods, Target},
};
use worker::{Event, Job};

#[derive(Default)]
pub(super) struct Swaps {
    game: Option<LaunchGame>,
    jobs: Option<mpsc::Sender<Job>>,
    closed: Arc<AtomicBool>,
    library: Library,
    mods: OfMods,
    /// The mods whose textures are shown.
    unfolded: BTreeSet<usize>,
    /// The mods are looked through.
    looking: bool,
    images: HashMap<String, Arc<RenderImage>>,
    view: Option<View>,
    /// The dropped picture until its texture is found.
    waiting: Option<String>,
    progress: Option<(usize, usize)>,
    busy: bool,
    message: String,
    error: bool,
    undo: bool,
    search: Option<Entity<InputState>>,
    choices: Option<Choices>,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    /// What was replaced last.
    Result,
    List,
}

/// Up to this many textures of a mod are shown without a click.
const UNFOLDED: usize = 12;

fn of_mod(mods: &OfMods, of: usize) -> impl Iterator<Item = &Modded> {
    mods.textures.iter().filter(move |texture| texture.of == of)
}

/// How many textures a search shows at once.
const PAGE: usize = 12;

struct Choices {
    picture: PathBuf,
    groups: Vec<Vec<Target>>,
    selected: Vec<usize>,
    offset: usize,
    more: bool,
}

impl Choices {
    fn select(&mut self, i: usize, add: bool) {
        if !add {
            self.selected = vec![i];
        } else if self.selected.contains(&i) {
            self.selected.retain(|s| *s != i);
        } else {
            self.selected.push(i);
        }
    }

    fn targets(&self) -> Vec<Target> {
        let groups = self.selected.iter().filter_map(|i| self.groups.get(*i));
        groups.flatten().cloned().collect()
    }
}

impl Drop for Swaps {
    fn drop(&mut self) {
        self.closed.store(true, Relaxed);
    }
}

impl Swaps {
    fn event(&mut self, event: Event, cx: &mut Context<Desktop>) {
        match event {
            Event::Library(library) => {
                self.library = library;
            }
            Event::Mods(mods) => {
                self.looking = false;
                if mods.names != self.mods.names {
                    let few = |of: &usize| of_mod(&mods, *of).count() <= UNFOLDED;
                    self.unfolded = (0..mods.names.len()).filter(few).collect();
                }
                self.mods = mods;
            }
            Event::Image(id, image) => {
                self.images.insert(
                    id,
                    Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
                );
            }
            Event::Progress(done, total) => {
                self.progress = (total > 0).then_some((done, total));
            }
            Event::Choices {
                picture,
                groups,
                offset,
                more,
                named,
            } => {
                self.busy = false;
                self.waiting = None;
                let before = self.choices.take().filter(|c| c.picture == picture);
                let kept = before.map(|c| c.targets()).unwrap_or_default();
                let kept = kept.first().and_then(|t| {
                    let mut groups = groups.iter();
                    groups.position(|g| g[0].content == t.content && g[0].name == t.name)
                });
                // Of several with the name, the one in most files is likely meant.
                let likely = || (0..groups.len()).rev().max_by_key(|i| groups[*i].len());
                let selected = kept.or_else(|| named.then(likely).flatten());
                self.choices = Some(Choices {
                    picture,
                    selected: selected.into_iter().collect(),
                    groups,
                    offset,
                    more,
                });
            }
            Event::Done {
                message,
                undo,
                open,
                placed,
                undone,
            } => {
                self.busy = false;
                self.waiting = None;
                if !open {
                    self.choices = None;
                }
                self.undo = undo;
                self.message = message;
                self.error = false;
                if undone && self.view == Some(View::Result) {
                    self.view = None;
                }
                match placed {
                    0 => (),
                    1 if self.view != Some(View::List) => self.view = Some(View::Result),
                    _ => self.view = Some(View::List),
                }
            }
            Event::Error(message) => {
                self.busy = false;
                self.looking = false;
                self.message = message;
                self.error = true;
            }
            Event::Open(path) => {
                self.busy = false;
                cx.open_with_system(&path);
            }
        }
        cx.notify();
    }

    fn send(&mut self, job: Job, cx: &mut Context<Desktop>) {
        let busy = !matches!(job, Job::Search(..) | Job::Cancel | Job::Mods);
        if self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(job).is_ok())
        {
            if busy {
                self.busy = true;
                self.choices = None;
                self.message.clear();
                self.error = false;
            }
        } else {
            self.event(
                Event::Error("Reopen the game folder to try again".into()),
                cx,
            );
        }
        cx.notify();
    }

    fn replace(
        &mut self,
        pictures: Vec<PathBuf>,
        key: Option<ContainerKey>,
        cx: &mut Context<Desktop>,
    ) {
        self.waiting = pictures.first().map(|p| file_name(p));
        self.view = None;
        self.send(Job::Drop(pictures, key), cx);
    }

    /// Skip the open choice, or put the panel away.
    /// Whether it's shown in place of the files.
    pub(super) fn is_shown(&self) -> bool {
        self.view.is_some() || self.choices.is_some() || self.waiting.is_some()
    }

    pub(super) fn close(&mut self, cx: &mut Context<Desktop>) {
        if self.choices.is_some() {
            self.send(Job::Choose(None), cx);
        } else if self.waiting.is_some() && !self.error {
            self.send(Job::Cancel, cx);
        }
        self.view = None;
        self.waiting = None;
        self.message.clear();
        self.error = false;
        cx.notify();
    }
}

impl Desktop {
    fn texture_game(&self, cx: &App) -> LaunchGame {
        let source = self
            .unpack
            .pending_source
            .clone()
            .or_else(|| self.unpack.selection(cx).map(|s| s.source));
        if let Some(selected) = source
            && let Some(game) = self
                .snapshot
                .launch
                .discovery
                .steam
                .games
                .values()
                .find(|g| g.exe_path.parent().is_some_and(|p| selected.starts_with(p)))
        {
            return game.game;
        }
        LaunchGame::from_practice_game(self.context().game).unwrap_or(self.game_launch.selected)
    }

    pub(super) fn init_swaps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let game = self.texture_game(cx);
        if self.unpack.swaps.game == Some(game) {
            return;
        }
        let (jobs, requests) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        let mut state = Swaps::default();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find a texture…"));
        cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.unpack.swaps.choices.is_some() {
                this.unpack
                    .swaps
                    .send(Job::Search(input.read(cx).value().to_string(), 0), cx);
            }
        })
        .detach();
        state.search = Some(input);
        state.game = Some(game);
        state.jobs = Some(jobs);
        let closed = state.closed.clone();
        self.unpack.swaps = state;
        std::thread::spawn(move || worker::run(game, requests, events, closed));
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let event = match rx.try_recv() {
                    Ok(e) => e,
                    Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => continue,
                };
                if this
                    .update(cx, |this, cx| {
                        let state = &mut this.unpack.swaps;
                        if state.game == Some(game) {
                            state.event(event, cx);
                            for event in rx.try_iter() {
                                state.event(event, cx);
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// The replaced textures of the game Unpack shows.
    pub(super) fn open_textures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.init_swaps(window, cx);
        let state = &mut self.unpack.swaps;
        state.view = Some(View::List);
        state.looking = true;
        state.send(Job::Mods, cx);
    }

    /// Show Unpack with the folder of `game`.
    fn unpack_game(&mut self, game: LaunchGame, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Location {
            tab: Tab::Unpack,
            context: self.context(),
        });
        let games = &self.snapshot.launch.discovery.steam.games;
        let Some(dir) = games.get(&game).and_then(|d| d.exe_path.parent()) else {
            return;
        };
        let dir = dir.to_owned();
        if self.unpack.inputs.is_some() {
            self.set_unpack_field(0, dir.display().to_string(), window, cx);
        } else {
            self.unpack.pending_source = Some(dir);
        }
    }

    pub(in crate::app) fn open_game_textures(
        &mut self,
        game: LaunchGame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.game_launch.close_popover();
        self.unpack_game(game, window, cx);
        self.open_textures(window, cx);
    }

    pub(in crate::app) fn drop_launch_pictures(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.drop_pictures(paths, None, window, cx)
    }

    pub(super) fn drop_pictures(
        &mut self,
        paths: &ExternalPaths,
        key: Option<ContainerKey>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pictures: Vec<_> = paths
            .paths()
            .iter()
            .filter(|p| is_picture(p))
            .cloned()
            .collect();
        if pictures.is_empty() {
            return false;
        }
        if self.workspace.location.tab != Tab::Unpack || self.game_launch.popover.is_some() {
            let game = self.game_launch.popover.map(|(_, g)| g).unwrap_or_else(|| {
                LaunchGame::from_practice_game(self.context().game)
                    .unwrap_or(self.game_launch.selected)
            });
            self.game_launch.close_popover();
            self.unpack_game(game, window, cx);
        }
        self.init_swaps(window, cx);
        self.unpack.swaps.replace(pictures, key, cx);
        cx.stop_propagation();
        true
    }

    pub(super) fn pick_picture(
        &mut self,
        key: Option<ContainerKey>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.init_swaps(window, cx);
        let game = self.unpack.swaps.game;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: key.is_none(),
            prompt: Some("Replace texture".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = picker.await;
            let _ = this.update_in(cx, |this, _, cx| {
                let state = &mut this.unpack.swaps;
                if state.game != game {
                    return;
                }
                match result {
                    Ok(Ok(Some(paths))) if paths.iter().all(|p| is_picture(p)) => {
                        state.replace(paths, key, cx)
                    }
                    Ok(Ok(Some(_))) => state.event(
                        Event::Error("Choose PNG, JPG, TGA or DDS pictures".into()),
                        cx,
                    ),
                    Ok(Ok(None)) => (),
                    err => state.event(Event::Error(format!("Picker unavailable: {err:?}")), cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn export_textures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let game = self.unpack.swaps.game;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export as mod folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = picker.await;
            let _ = this.update_in(cx, |this, _, cx| {
                let state = &mut this.unpack.swaps;
                if state.game != game {
                    return;
                }
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            state.send(Job::Export(path), cx);
                        }
                    }
                    Ok(Ok(None)) => (),
                    err => state.event(Event::Error(format!("Picker unavailable: {err:?}")), cx),
                }
            });
        })
        .detach();
    }
}

/// Under which the panel finds the small version of a dropped picture.
fn picture_key(path: &Path) -> String {
    path.display().to_string()
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn file_count(targets: &[Target]) -> usize {
    let files: std::collections::HashSet<_> = targets.iter().map(|t| &t.file).collect();
    files.len()
}

fn files(count: usize) -> String {
    format!("{count} {}", if count == 1 { "file" } else { "files" })
}

fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "png" | "tga" | "jpg" | "jpeg" | "dds"
        )
    })
}
