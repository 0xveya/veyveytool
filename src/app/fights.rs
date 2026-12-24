//! The Boss stats page: every recorded fight against a boss, and what happened
//! in one of them.
//!
//! Fights are read on a background thread, again whenever the service has
//! stored one. The panes draw what was read last.
mod attempts;
mod fight;
mod record;

use super::*;
use anyhow::Context as _;
use attempts::{Measure, Period, View};
use record::Deletion;
pub(super) use record::keep_time;
use std::sync::{Arc, OnceLock};
use veyveytool_core::{
    fights::{
        Action as Command, State,
        book::{self, Book, Entry, Fatal, Fight},
    },
    route::game_id,
    workspace::FightsPane,
};
use veyveytool_fights::{Ticks, record::Mode};
use veyveytool_storage::Fights;

const KILLED: u32 = 0x5cc98a;
const FAILED: u32 = 0xe8636f;
const LEFT: u32 = 0xe0b25c;
const PRACTICE: u32 = 0x5a5f72;
/// The track that a group of buttons sits in, and the button that is on.
const TRACK: u32 = 0x1a191e;
const CHOSEN: u32 = 0x33313b;
/// Captions of charts and tables.
const DIM: u32 = 0x8b8796;

#[derive(Clone, Debug)]
pub(super) enum Edit {
    /// Switches recording on or off.
    Record,
    /// Switches between attempts and practice.
    SwitchMode,
    Retry,
    Boss(String),
    Period(Period),
    Measure(Measure),
    View(View),
    Fold,
    /// Shows a fight from start to end.
    Open(i64),
    /// Makes a fight an attempt or practice after all.
    SetMode(i64, Mode),
    /// Asks before deleting.
    Ask(Deletion),
    Delete,
    KeepAll,
    /// Reads again what couldn't be read.
    Reload,
    /// Goes to the page from anywhere.
    ShowPage,
}

/// What was read.
#[derive(Clone, Debug, PartialEq)]
struct Version {
    /// The boss that was asked for.
    boss: Option<String>,
    /// How often anything had changed.
    changes: u64,
    edits: u64,
    /// The fight that is left out, because it is still going on.
    current: Option<i64>,
}

#[derive(Default)]
pub(super) struct FightsState {
    /// The boss to show, or the last one fought.
    boss: Option<String>,
    book: Option<Arc<Book>>,
    /// The day each fight of the book began on, where the player is.
    days: Vec<jiff::civil::Date>,
    problem: Option<String>,
    /// What the book was read for, and what is being read.
    read: Option<Version>,
    reading: bool,
    /// Counts what was changed here, so the book is read again.
    edits: u64,
    period: Period,
    measure: Measure,
    view: View,
    folded: bool,
    /// Whether the pane being drawn is above or below another one, so folding it
    /// gives that one more room.
    foldable: bool,
    /// The fight to show, or the last one.
    opened: Option<i64>,
    fight: Option<Arc<Fight>>,
    /// Why it can't be shown.
    fight_problem: Option<String>,
    /// The fight being read, with the version of the book it is from.
    reading_fight: Option<(i64, Version)>,
    asked: Option<Deletion>,
    /// Scroll the chart to the newest fights once it is laid out.
    to_newest: bool,
    /// Scroll to the shown fight, which was chosen with a key.
    reveal: bool,
}

/// Minutes and seconds.
fn clock(ticks: Ticks) -> String {
    let seconds = ticks / 10_000_000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Where recorded fights are. Previews of the page have invented ones.
fn store(invented: bool) -> anyhow::Result<Option<&'static Fights>> {
    if !invented {
        return veyveytool_storage::fights_if_any();
    }
    static INVENTED: OnceLock<Result<(tempfile::TempDir, Fights), String>> = OnceLock::new();
    let invent = || {
        let folder = tempfile::tempdir()?;
        let fights = Fights::open(folder.path())?;
        let now = jiff::Timestamp::now().as_millisecond();
        veyveytool_core::fights::sample::invent(&fights, now)?;
        anyhow::Ok((folder, fights))
    };
    match INVENTED.get_or_init(|| invent().map_err(|error| format!("{error:#}"))) {
        Ok((_, fights)) => Ok(Some(fights)),
        Err(error) => anyhow::bail!("{error}"),
    }
}

fn days(book: &Book) -> Vec<jiff::civil::Date> {
    let zone = jiff::tz::TimeZone::system();
    book.entries
        .iter()
        .map(|entry| {
            jiff::Timestamp::from_millisecond(entry.began_at)
                .unwrap_or_default()
                .to_zoned_datetime(zone.clone())
                .date()
        })
        .collect()
}

impl FightsState {
    /// Tells the attempts whether they can be folded where they are drawn next.
    pub(super) fn set_foldable(&mut self, foldable: bool) {
        self.foldable = foldable;
    }

    /// Whether only the header of the attempts shows, where that is possible.
    pub(super) fn is_folded(&self) -> bool {
        self.folded
    }

    /// The place of the fight that is shown from start to end.
    fn shown_at(&self) -> Option<usize> {
        let entries = &self.book.as_ref()?.entries;
        entries
            .iter()
            .position(|entry| Some(entry.id) == self.opened)
            .or(entries.len().checked_sub(1))
    }

    fn shown(&self) -> Option<&Entry> {
        self.book.as_ref()?.entries.get(self.shown_at()?)
    }
}

impl Desktop {
    pub(super) fn edit_fights(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let status = &self.snapshot.fights;
        match edit {
            Edit::ShowPage => {
                let page = Destination::Feature(Section::Fights);
                for destination in [Destination::Game(Game::EldenRing), page] {
                    self.action(Action::Go(destination), window, cx);
                }
            }
            Edit::Record => self.request(Request::Fights(Command::Record(!status.is_on()))),
            Edit::SwitchMode => {
                let other = match status.mode {
                    Mode::Attempt => Mode::Practice,
                    Mode::Practice => Mode::Attempt,
                };
                self.request(Request::Fights(Command::Mode(other)));
            }
            Edit::Retry => self.request(Request::Fights(Command::Retry)),
            Edit::Boss(boss) => {
                self.fights.boss = Some(boss);
                self.fights.opened = None;
                self.fights.asked = None;
            }
            Edit::Period(period) => self.fights.period = period,
            Edit::Measure(measure) => {
                self.fights.measure = measure;
                self.keep_fights_view(cx);
            }
            Edit::View(view) => {
                self.fights.view = view;
                self.keep_fights_view(cx);
            }
            Edit::Fold => {
                self.fights.folded = !self.fights.folded;
                self.keep_fights_view(cx);
            }
            Edit::Open(id) => self.fights.opened = Some(id),
            Edit::SetMode(id, mode) => {
                self.change_fights(move |fights| fights.set_mode(id, mode), cx);
            }
            Edit::Ask(deletion) => self.fights.asked = Some(deletion),
            Edit::KeepAll => self.fights.asked = None,
            Edit::Reload => self.fights.edits += 1,
            Edit::Delete => {
                if let Some(deletion) = self.fights.asked.take() {
                    self.change_fights(move |fights| deletion.run(fights), cx);
                }
            }
        }
    }

    /// Changes stored fights in the background, then reads them again.
    fn change_fights(
        &mut self,
        change: impl FnOnce(&Fights) -> anyhow::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let invented = self.mock.is_some();
        cx.spawn(async move |this, cx| {
            let changed = cx
                .background_executor()
                .spawn(async move { store(invented)?.map_or(Ok(()), change) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.fights.edits += 1;
                if let Err(error) = changed {
                    this.set_status(format!("Change recorded fights: {error:#}"), true);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Remembers how the list of attempts is shown.
    fn keep_fights_view(&mut self, cx: &mut Context<Self>) {
        let view = attempts::Kept {
            measure: self.fights.measure,
            view: self.fights.view,
            folded: self.fights.folded,
        };
        let invented = self.mock.is_some();
        cx.background_executor()
            .spawn(async move {
                let kept = || -> anyhow::Result<()> {
                    let Some(fights) = store(invented)? else {
                        return Ok(());
                    };
                    fights.save_setting("attempts-view", &serde_json::to_string(&view)?)
                };
                if let Err(error) = kept() {
                    eprintln!("Remember how attempts are shown: {error:#}");
                }
            })
            .detach();
    }

    /// Reads the fights again if anything changed since the last time. Called
    /// while the page is drawn.
    fn refresh_fights(&mut self, context: FeatureContext, cx: &mut Context<Self>) {
        let version = Version {
            boss: self.fights.boss.clone(),
            changes: self.snapshot.fights.changes,
            edits: self.fights.edits,
            current: self.snapshot.fights.current,
        };
        if self.fights.read.as_ref() != Some(&version) && !self.fights.reading {
            self.read_fights(context, version, cx);
        } else {
            self.read_shown_fight(cx);
        }
    }

    fn read_fights(&mut self, context: FeatureContext, version: Version, cx: &mut Context<Self>) {
        self.fights.reading = true;
        let first = self.fights.read.is_none();
        let invented = self.mock.is_some();
        let game = game_id(context.game);
        let (boss, current) = (version.boss.clone(), version.current);
        let before = self.fights.book.clone();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let Some(fights) = store(invented)? else {
                        return anyhow::Ok((Book::default(), Vec::new(), None));
                    };
                    let book =
                        book::load(fights, game, boss.as_deref(), current, before.as_deref())?;
                    let days = days(&book);
                    // An unreadable choice is no reason to show nothing.
                    let kept = fights
                        .setting("attempts-view")?
                        .filter(|_| first)
                        .and_then(|kept| serde_json::from_str::<attempts::Kept>(&kept).ok());
                    Ok((book, days, kept))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.fights;
                state.reading = false;
                state.read = Some(version);
                match read {
                    Ok((book, days, kept)) => {
                        let newest = |book: &Book| {
                            let boss = book.boss.as_ref().map(|boss| boss.key.clone());
                            (boss, book.entries.last().map(|entry| entry.id))
                        };
                        let (boss, last) = newest(&book);
                        let before = state.book.as_deref().map(newest);
                        state.to_newest |=
                            before.is_none_or(|(other, before)| other != boss || last > before);
                        state.book = Some(Arc::new(book));
                        state.days = days;
                        state.problem = None;
                        if let Some(kept) = kept {
                            state.measure = kept.measure;
                            state.view = kept.view;
                            state.folded = kept.folded;
                        }
                    }
                    Err(error) => state.problem = Some(format!("{error:#}")),
                }
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
    }

    /// Reads the fight to show, unless it was read since the last change.
    fn read_shown_fight(&mut self, cx: &mut Context<Self>) {
        let Some(version) = self.fights.read.clone() else {
            return;
        };
        let Some(entry) = self.fights.shown().cloned() else {
            self.fights.fight = None;
            return;
        };
        let wanted = (entry.id, version);
        if self.fights.reading_fight.as_ref() == Some(&wanted) {
            return;
        }
        self.fights.reading_fight = Some(wanted.clone());
        let invented = self.mock.is_some();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let fights = store(invented)?.context("There are no recorded fights")?;
                    book::open(fights, &entry)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.fights.reading_fight != Some(wanted) {
                    return;
                }
                let state = &mut this.fights;
                (state.fight, state.fight_problem) = match read {
                    Ok(fight) => (Some(Arc::new(fight)), None),
                    Err(error) => (None, Some(format!("Read a recorded fight: {error:#}"))),
                };
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
    }

    pub(super) fn fights_pane(
        &mut self,
        context: FeatureContext,
        pane: FightsPane,
        on_page: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.refresh_fights(context, cx);
        let problem = match pane {
            FightsPane::Attempts => None,
            FightsPane::Fight => self.fights.fight_problem.as_ref(),
        };
        if let Some(problem) = self.fights.problem.as_ref().or(problem) {
            return column()
                .p_3()
                .gap_2()
                .items_start()
                .child(muted(problem.clone()))
                .child(
                    self.button(
                        "fights-reload",
                        "Retry",
                        Action::Fights(Edit::Reload),
                        true,
                        cx,
                    )
                    .small(),
                )
                .into_any_element();
        }
        // The page asks above its panes.
        let question = match pane {
            FightsPane::Fight if !on_page => self.fights_question(cx),
            _ => None,
        };
        let content = match pane {
            FightsPane::Attempts => self.attempts_view(context, cx),
            FightsPane::Fight => self.recorded_fight_view(context),
        };
        match question {
            Some(question) => column()
                .flex_1()
                .child(div().p_2().flex_shrink_0().child(question))
                .child(content)
                .into_any_element(),
            None => content,
        }
    }

    /// Chooses another fight with the arrow keys. Says whether the key did that.
    pub(super) fn fights_key(&mut self, key: &str) -> bool {
        let state = &self.fights;
        let by = match (state.view, key) {
            (View::Chart, "left") | (View::List, "down") => -1,
            (View::Chart, "right") | (View::List, "up") => 1,
            (View::List, "pagedown") => -6,
            (View::List, "pageup") => 6,
            _ => return false,
        };
        if let Some(book) = &state.book {
            let counts = attempts::counted(&book.entries, &state.days, state.period);
            let places: Vec<usize> = (0..counts.len()).filter(|place| counts[*place]).collect();
            if let Some(next) = keyboard::listed_from(&places, state.shown_at(), by) {
                self.fights.opened = Some(book.entries[places[next]].id);
                self.fights.reveal = true;
            }
        }
        true
    }

    /// What the header of a pane says, when that isn't just its name.
    pub(super) fn fights_title(&self, pane: FightsPane) -> Option<String> {
        match pane {
            FightsPane::Attempts => None,
            FightsPane::Fight => {
                let entry = self.fights.shown()?;
                Some(format!("#{} · {}", entry.number, attempts::result(entry)))
            }
        }
    }

    /// Buttons in the header of a pane.
    pub(super) fn fights_controls(
        &self,
        pane: FightsPane,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        match pane {
            FightsPane::Attempts => Some(self.attempts_controls(cx)),
            FightsPane::Fight => self.fight_menu(cx),
        }
    }

    /// Buttons of which one is on, in one track.
    fn segments(
        &self,
        id: &'static str,
        choices: impl IntoIterator<Item = (&'static str, bool, Edit)>,
        cx: &Context<Self>,
    ) -> Div {
        row()
            .flex_shrink_0()
            .p(dp(2.))
            .gap(dp(2.))
            .rounded_md()
            .bg(rgb(TRACK))
            .children(choices.into_iter().map(|(text, on, edit)| {
                let desktop = cx.entity();
                div()
                    .id(SharedString::from(format!("{id}-{text}")))
                    .role(Role::RadioButton)
                    .aria_label(text)
                    .aria_selected(on)
                    .px_2()
                    .rounded(dp(4.))
                    .text_size(dp(12.))
                    .text_color(rgb(if on { TEXT } else { MUTED }))
                    .when(on, |s| s.bg(rgb(CHOSEN)))
                    .when(!on, |s| {
                        s.cursor_pointer().hover(|s| s.text_color(rgb(TEXT)))
                    })
                    .child(text)
                    .on_click(move |_, window, cx| {
                        desktop.update(cx, |this, cx| {
                            this.action(Action::Fights(edit.clone()), window, cx);
                        });
                    })
            }))
    }

    /// What acts of the shown boss are called.
    fn act_names(&self, context: FeatureContext) -> impl Fn(u8) -> String + use<> {
        let boss = self
            .fights
            .book
            .as_ref()
            .and_then(|book| Some(book.boss.as_ref()?.name.clone()))
            .unwrap_or_default();
        #[cfg(feature = "inspector")]
        let mut keys = self.inspector_act_keys(context.game, &boss);
        #[cfg(not(feature = "inspector"))]
        let mut keys = Vec::new();
        keys.push(boss);
        let names: HashMap<u32, String> = keys
            .iter()
            .rev()
            .flat_map(|key| self.acts.book.named(context.game, key))
            .collect();
        move |act| {
            names
                .get(&u32::from(act))
                .cloned()
                .unwrap_or_else(|| format!("Act {act}"))
        }
    }
}

/// What made an attempt fail, in a few words.
fn fatal_name(fatal: Fatal, act_name: &impl Fn(u8) -> String) -> String {
    match fatal {
        Fatal::Act(act) => act_name(act),
        Fatal::Attack(attack) => format!("Attack {attack}"),
        Fatal::Hazard => "A hazard".into(),
        Fatal::Death => "A death without a hit".into(),
    }
}
