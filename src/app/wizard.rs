//! Setup's window inside the app: the mascot brings along what other tools
//! have. It opens from Settings and the search, as often as someone likes.
// Setup and the app show the same character.
#[path = "../../crates/installer/src/window/confetti.rs"]
mod confetti;
#[path = "../../crates/installer/src/window/mascot.rs"]
#[allow(dead_code, reason = "setup has more moods")]
mod mascot;
#[path = "../../crates/installer/src/window/motion.rs"]
mod motion;
#[path = "../../crates/installer/src/window/offers.rs"]
mod offers;
mod view;
#[path = "../../crates/installer/src/window/widgets.rs"]
mod widgets;

use super::*;
use crate::import::{Found, Imported, find_settings, hits, tools};
use mascot::{Mascot, Mood};
use motion::Spring;
use offers::Row;
use saves::{ImportAction, SavesAction};
use std::{path::PathBuf, sync::Arc, time::Duration};

// What the shared files take from the window they are in.
const ACCENT: u32 = 0xf69ac0;
const BG: u32 = super::SURFACE;
const SURFACE: u32 = 0x26252c;
const HOVER: u32 = 0x1d1c22;
const BORDER_STRONG: u32 = 0x45434d;
const SIZE: (f32, f32) = (440., 540.);

fn mix(from: f32, to: f32, at: f32) -> f32 {
    from + (to - from) * at
}

/// Work that is over sooner is shown this long, so that one sees what it was.
const SHOWN: Duration = Duration::from_millis(900);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Searching,
    Offers,
    Nothing,
    Working,
    Done,
    Failed,
}

impl Page {
    fn mood(self) -> Mood {
        match self {
            Self::Searching | Self::Working => Mood::Hopping,
            Self::Offers => Mood::Idle,
            Self::Nothing => Mood::Asleep,
            Self::Done => Mood::Cheering,
            Self::Failed => Mood::Dizzy,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Searching => "Looking around",
            Self::Offers => "Bring these along?",
            Self::Nothing => "Nothing to import",
            Self::Working => "Importing",
            Self::Done => "All set",
            Self::Failed => "Couldn't import everything",
        }
    }

    /// How large the mascot's stage is. It makes room for what may be long.
    fn stage(self) -> f32 {
        match self {
            Self::Offers | Self::Failed => 0.62,
            Self::Done => 0.8,
            Self::Searching | Self::Nothing | Self::Working => 1.,
        }
    }

    fn is_working(self) -> bool {
        matches!(self, Self::Searching | Self::Working)
    }
}

struct Offer {
    id: String,
    from: Found,
    row: Row,
}

impl Offer {
    /// `here` is what they add to, as it is in the open app.
    fn new(from: Found, is_ticked: bool, here: Option<&(hits::Here, tools::Here)>) -> Self {
        let offer = match (&from, here) {
            (Found::Hits(found), Some((here, _))) => crate::import::Offer {
                replaces: hits::replaces(found, here),
                ..hits::offer(found)
            },
            (Found::Tool(found), Some((_, here))) => tools::offer(found, here.clone()),
            _ => from.offer(),
        };
        let lines = |lines: Vec<String>| lines.into_iter().map(Into::into).collect();
        let row = Row {
            title: offer.title.into(),
            detail: offer.detail.into(),
            brings: lines(offer.brings),
            replaces: lines(offer.replaces),
            left: lines(offer.left),
            is_ticked,
            ..Row::default()
        };
        let id = offer.id;
        Self { id, from, row }
    }
}

/// What came of a file or folder that was chosen.
enum Chosen {
    Found(Vec<Found>),
    /// Saves that need a question answered, which the Saves tab asks.
    Unclear(PathBuf),
    /// A file of splits.
    Splits(PathBuf),
    Nothing(String),
}

impl Chosen {
    fn read(path: PathBuf) -> Self {
        match crate::import::find(Some(&path)) {
            Err(error) => Self::Nothing(format!("{error:#}")),
            Ok(found) if !found.is_empty() => Self::Found(found),
            Ok(_) if veyveytool_saves::import::folder(&path, &[]).is_ok() => Self::Unclear(path),
            Ok(_) if veyveytool_runs::import(&path).is_ok() => Self::Splits(path),
            Ok(_) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                Self::Nothing(format!("Nothing to import in {}", name.to_string_lossy()))
            }
        }
    }
}

/// What the saves, which are looked after elsewhere, have to say.
pub(super) enum News {
    /// What other organizers have, and whether it's new here.
    Found(Vec<(Found, bool)>),
    Said(String),
    Failed(String),
    /// It's over.
    Ended,
}

pub(super) struct Wizard {
    desktop: WeakEntity<Desktop>,
    icon: Arc<Image>,
    offers: Vec<Offer>,
    /// What the search found, once it's over.
    saves: Option<Vec<(Found, bool)>>,
    settings: Option<Vec<Found>>,
    /// Why nothing came of the last file or folder that was chosen.
    problem: Option<SharedString>,
    page: Page,
    /// The page before, drawn while it fades.
    leaving: Option<Page>,
    page_since: Instant,
    /// Whether the work of this page was shown long enough.
    is_shown: bool,
    /// Whether the saves are still being imported.
    is_waiting: bool,
    imported: Imported,
    /// Where what came along can be seen.
    opens: Tab,
    opened: Instant,
    last_frame: Instant,
    mascot: Mascot,
    /// Size of the mascot's stage.
    stage: Spring,
    /// Filled share of the progress bar.
    filled: Spring,
    /// From the button at 0 to the progress bar at 1.
    thin: Spring,
    /// How visible the drifting confetti is.
    drift: Spring,
    scroll: ScrollHandle,
    main_button: FocusHandle,
    /// The main button gets the focus in the next frame.
    refocus: bool,
}

impl Wizard {
    /// `saves` is what other organizers have, if that's known already.
    fn new(
        desktop: WeakEntity<Desktop>,
        icon: Arc<Image>,
        saves: Option<Vec<(Found, bool)>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.background_spawn(async { find_settings() });
        let shown = cx.background_executor().timer(SHOWN);
        cx.spawn(async move |this, cx| {
            let found = search.await;
            shown.await;
            this.update(cx, |this, cx| {
                this.settings = Some(found);
                this.offer(cx);
            })
        })
        .detach();
        let now = Instant::now();
        Self {
            desktop,
            icon,
            offers: Vec::new(),
            saves,
            settings: None,
            problem: None,
            page: Page::Searching,
            leaving: None,
            page_since: now,
            is_shown: false,
            is_waiting: false,
            imported: Imported::default(),
            opens: Tab::Hits,
            opened: now,
            last_frame: now,
            mascot: Mascot::new(Mood::Hopping),
            stage: Spring::new(1., 11., 0.8),
            filled: Spring::new(0., 13., 1.),
            thin: Spring::new(1., 17., 0.75),
            drift: Spring::new(0., 3., 1.),
            scroll: ScrollHandle::new(),
            main_button: cx.focus_handle(),
            refocus: true,
        }
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        if page.is_working() {
            // The bar begins as the button it was and drains.
            self.filled.rest(1.);
        }
        self.leaving = Some(std::mem::replace(&mut self.page, page));
        self.page_since = Instant::now();
        self.refocus = true;
        cx.notify();
    }

    /// Offers what was found once all of it is known.
    fn offer(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Searching {
            return;
        }
        let (Some(saves), Some(settings)) = (&mut self.saves, &mut self.settings) else {
            return;
        };
        let settings = settings.drain(..).map(|found| (found, true));
        let found: Vec<_> = saves.drain(..).chain(settings).collect();
        self.offers.clear();
        self.add(found, cx);
        let page = match self.offers.is_empty() {
            true => Page::Nothing,
            false => Page::Offers,
        };
        self.show(page, cx);
    }

    /// Lists what isn't yet.
    fn add(&mut self, found: Vec<(Found, bool)>, cx: &mut Context<Self>) {
        let here = (self.desktop.upgrade()).and_then(|desktop| {
            // Without it, what is set already just isn't listed.
            let desktop = desktop.read(cx);
            Some((desktop.what_counts_here().ok()?, desktop.what_is_set_here()))
        });
        for (found, is_new) in found {
            let new = Offer::new(found, is_new, here.as_ref());
            match self.offers.iter_mut().find(|offer| offer.id == new.id) {
                Some(known) => known.row.is_ticked |= is_new,
                None => self.offers.push(new),
            }
        }
    }

    /// Asks for a file or folder and lists what's in it too.
    fn choose(&mut self, is_folder: bool, window: &Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(offers::dialog(is_folder));
        cx.spawn_in(window, async move |this, cx| {
            let path = match answer.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                // Without a dialog the path is typed, in the tab of each.
                _ => {
                    let action = if is_folder {
                        Action::Saves(SavesAction::Import(ImportAction::Folder))
                    } else {
                        Action::Hits(crate::app::hits::HitsAction::ImportSplits)
                    };
                    return this.update_in(cx, |this, window, cx| {
                        this.leave(Some(action), window, cx);
                    });
                }
            };
            let Some(path) = path else { return Ok(()) };
            let read = cx.background_spawn(async move { Chosen::read(path) });
            let chosen = read.await;
            this.update_in(cx, |this, window, cx| this.chosen(chosen, window, cx))
        })
        .detach();
    }

    fn chosen(&mut self, chosen: Chosen, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.page, Page::Offers | Page::Nothing) {
            return;
        }
        self.problem = None;
        match chosen {
            Chosen::Found(found) => {
                self.add(found.into_iter().map(|found| (found, true)).collect(), cx);
                self.scroll.scroll_to_bottom();
                if self.page == Page::Nothing {
                    self.show(Page::Offers, cx);
                }
            }
            Chosen::Nothing(problem) => self.problem = Some(problem.into()),
            Chosen::Unclear(path) => {
                self.leave(Some(Action::Go(Destination::Tab(Tab::Saves))), window, cx);
                let _ = self.desktop.update(cx, |desktop, _| {
                    let request = veyveytool_saves::Request::ImportFolder(path);
                    desktop.saves.send(request);
                });
            }
            Chosen::Splits(path) => {
                self.leave(Some(Action::Go(Destination::Tab(Tab::Hits))), window, cx);
                let _ = self.desktop.update(cx, |desktop, cx| {
                    desktop.saves.for_hits = true;
                    desktop.splits_chosen(&path, cx);
                });
            }
        }
        cx.notify();
    }

    fn is_any_ticked(&self) -> bool {
        self.offers.iter().any(|offer| offer.row.is_ticked)
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let (mut saves, mut counters, mut tools) = (Vec::new(), Vec::new(), Vec::new());
        for offer in self.offers.iter().filter(|offer| offer.row.is_ticked) {
            match &offer.from {
                Found::Saves(source) => saves.push(source.clone()),
                Found::Hits(found) => counters.push((found.clone(), offer.row.may_replace)),
                Found::Tool(found) => tools.push((found.clone(), offer.row.may_replace)),
            }
        }
        self.is_waiting = !saves.is_empty();
        self.is_shown = false;
        self.opens = match (counters.is_empty(), saves.is_empty()) {
            (false, _) => Tab::Hits,
            (true, false) => Tab::Saves,
            (true, true) => Tab::Settings,
        };
        // All of it starts here, so closing the window stops nothing.
        let imported = self.desktop.update(cx, |desktop, cx| {
            let mut all = Imported::default();
            for (found, may_replace) in counters {
                let imported = desktop.take_counter(&found, None, may_replace, cx);
                all.messages.extend(imported.messages);
                all.errors.extend(imported.errors);
            }
            if !tools.is_empty() {
                desktop.take_tools(&tools, &mut all, cx);
            }
            if !saves.is_empty() {
                let ids = saves.iter().map(|source| source.id.clone()).collect();
                desktop
                    .saves
                    .add_sources(saves.into_iter().map(|source| *source));
                desktop.import_action(ImportAction::Start(ids), cx);
            }
            cx.notify();
            all
        });
        self.imported = imported.unwrap_or_default();
        self.show(Page::Working, cx);
        let shown = cx.background_executor().timer(SHOWN);
        cx.spawn(async move |this, cx| {
            shown.await;
            this.update(cx, |this, cx| {
                this.is_shown = true;
                this.check(cx);
            })
        })
        .detach();
    }

    fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        if self.page == Page::Searching {
            self.saves = match news {
                News::Found(saves) => Some(saves),
                // The library can't be opened, which the status says.
                News::Failed(_) => Some(Vec::new()),
                News::Said(_) | News::Ended => return,
            };
            return self.offer(cx);
        }
        if !matches!(self.page, Page::Working | Page::Done) {
            return;
        }
        match news {
            News::Found(_) => return,
            News::Said(text) if self.is_waiting => self.imported.messages.push(text),
            News::Said(_) => {}
            News::Failed(error) => {
                self.imported.errors.push(error);
                self.is_waiting = false;
            }
            News::Ended => self.is_waiting = false,
        }
        self.check(cx);
    }

    /// Goes on when everything is done.
    fn check(&mut self, cx: &mut Context<Self>) {
        let page = match self.imported.errors.is_empty() {
            true => Page::Done,
            false => Page::Failed,
        };
        if self.is_shown && !self.is_waiting && self.page != page {
            self.show(page, cx);
        }
    }

    /// Runs `action` in the app, which closes this first.
    fn leave(&self, action: Option<Action>, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.desktop.update(cx, |desktop, cx| {
            desktop.close_wizard(window, cx);
            if let Some(action) = action {
                desktop.action(action, window, cx);
            }
            cx.notify();
        });
    }

    /// Moves everything on to this frame.
    fn advance(&mut self, window: &Window, cx: &App) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        let is_working = self.page.is_working();
        // The bar stays as it is while it turns back into a button.
        let done = match is_working {
            true => self.done(cx),
            false => self.filled.at,
        };
        let is_calm = matches!(self.page, Page::Nothing | Page::Failed);
        let springs = [
            (&mut self.stage, self.page.stage()),
            (&mut self.filled, done),
            (&mut self.thin, if is_working { 1. } else { 0. }),
            (&mut self.drift, if is_calm { 0. } else { 1. }),
        ];
        let mood = self.page.mood();
        if cx.reduce_motion() {
            springs.into_iter().for_each(|(spring, to)| spring.rest(to));
            self.mascot.rest(mood);
            self.leaving = None;
            return;
        }
        for (spring, to) in springs {
            spring.follow(to, elapsed);
        }
        let width = f32::from(window.viewport_size().width).max(1.);
        let mouse = f32::from(window.mouse_position().x) / width * 2. - 1.;
        self.mascot.advance(mood, elapsed, mouse);
        if self.page_since.elapsed().as_secs_f32() > view::LEAVE {
            self.leaving = None;
        }
        window.request_animation_frame();
    }

    /// How much of the work is done, from 0 to 1.
    fn done(&self, cx: &App) -> f32 {
        if self.is_waiting {
            let desktop = self.desktop.upgrade();
            let progress = desktop.and_then(|desktop| desktop.read(cx).saves.progress());
            return progress.map_or(0., |(done, total)| done as f32 / total.max(1) as f32);
        }
        (self.page_since.elapsed().as_secs_f32() / SHOWN.as_secs_f32()).min(1.)
    }
}

impl Desktop {
    pub(super) fn open_wizard(&mut self, cx: &mut Context<Self>) {
        self.ui.palette = None;
        // Looks for them, unless that was done before.
        self.start_saves(cx);
        let saves = self.saves.ready_sources();
        let icon = self.ui.app_icon.clone();
        let desktop = cx.weak_entity();
        self.ui.wizard = Some(cx.new(|cx| Wizard::new(desktop, icon, saves, cx)));
        cx.notify();
    }

    pub(super) fn close_wizard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui.wizard = None;
        window.focus(&self.ui.focus, cx);
        cx.notify();
    }

    pub(super) fn tell_wizard(&self, news: News, cx: &mut Context<Self>) {
        if let Some(wizard) = &self.ui.wizard {
            wizard.update(cx, |wizard, cx| wizard.hear(news, cx));
        }
    }
}
