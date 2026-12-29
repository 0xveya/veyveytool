//! The Boss stats page: every recorded fight against a boss, what each of its
//! attacks did in them, and what happened in one of them.
//!
//! Fights are read on a background thread, again whenever the service has
//! stored one. The panes draw what was read last.
mod attacks;
mod attempts;
mod behavior;
mod categories;
#[cfg(feature = "inspector")]
mod choices;
mod details;
mod dodges;
mod fight;
#[cfg(feature = "viewer3d")]
mod film;
#[cfg(not(feature = "viewer3d"))]
#[path = "fights/no_film.rs"]
mod film;
mod filters;
mod forms;
#[cfg(feature = "viewer3d")]
mod gaps;
#[cfg(feature = "viewer3d")]
mod map;
mod punishes;
mod record;
#[cfg(feature = "viewer3d")]
mod replay;
mod replies;
mod single;
#[cfg(feature = "inspector")]
mod strats;
#[cfg(not(feature = "inspector"))]
#[path = "fights/no_strats.rs"]
mod strats;

use super::*;
use anyhow::Context as _;
use attacks::ListedFor;
pub(super) use attacks::Shows;
use attempts::{Began, Measure, Period, View};
pub(super) use categories::Change;
use record::Deletion;
pub(super) use record::keep_time;
use std::sync::{Arc, OnceLock};
#[cfg(feature = "inspector")]
pub(super) use strats::Change as StratChange;
use veyveytool_core::{
    fights::{
        Action as Command, State,
        attacks::{
            Attacks, PartId, Rest, Sort, Which,
            single::{self as singles, What},
        },
        book::{self, Book, BossAct, Entry, Fatal, Fight},
        choose_category,
        punishes::Move,
        scope::{Company, Filters, Scope},
    },
    route::game_id,
    workspace::FightsPane,
};
use veyveytool_fights::{Ticks, openings::Kind, player::Doing, record::Mode};
use veyveytool_storage::Fights;

#[derive(Clone, Debug)]
pub(super) enum Edit {
    /// Switches recording on or off.
    Record,
    /// Switches between attempts and practice.
    SwitchMode,
    Retry,
    Boss(String),
    Period(Period),
    FilterMenu(bool),
    Filters(Filters),
    Measure(Measure),
    View(View),
    Fold,
    /// Shows a fight from start to end.
    Open(i64),
    /// Shows a fight at one of the uses of its bosses.
    OpenAt(i64, usize),
    /// Goes to a line of the shown fight.
    Line(usize),
    /// Goes from a fight or, where only one pane fits, from the details back to
    /// the attacks.
    Back,
    /// Shows the attacks of the boss with these NPC parameters.
    Form(u32),
    /// Shows only what happened in this phase, or in all of them.
    Phase(Option<usize>),
    /// Shows only what bosses did together or alone.
    Company(Company),
    /// Lists whole combos, or single attacks.
    Combos(bool),
    /// Shows what the player did about the attack with this number.
    Single(i32),
    /// Shows the tries in which the player did this at its first hits.
    Way(Vec<What>),
    /// Chooses a punish of the attack.
    Reply(Move),
    About(replies::About),
    #[cfg(feature = "viewer3d")]
    Film(film::Change),
    SingleSort(singles::Sort),
    /// Shows the details of an act.
    Attack(u8),
    /// Shows those of an act of any boss of the fight.
    AttackOf(BossAct),
    /// Shows only some uses of that act.
    Which(Which),
    /// Shows the tries of something the player did about a part.
    Cell(Doing, PartId),
    /// Shows more about one use of the attack, by its fight and its place in there.
    Try(i64, usize),
    Tab(details::Tab),
    /// Shows how long openings are in which the player attacked, or waited.
    Waited(bool),
    /// Shows how long the openings of one kind are.
    Opening(Kind<PartId>),
    Punish(veyveytool_core::fights::punishes::Key),
    Order(punishes::Order),
    SmallestGap(punishes::Gap),
    /// Lists the punishes that were only tried a few times, or hides them.
    Few,
    Sort(Sort),
    /// Lists the attacks that were never met, or hides them.
    Unseen,
    /// Makes a fight an attempt or practice after all.
    SetMode(i64, Mode),
    /// Puts a fight in another category.
    Move(i64, i64),
    Category(Change),
    #[cfg(feature = "inspector")]
    Strat(StratChange),
    /// Asks before deleting.
    Ask(Deletion),
    Delete,
    KeepAll,
    /// Reads again what couldn't be read.
    Reload,
    /// Goes to the page from anywhere.
    ShowPage,
    /// Shows a boss there, by its key, and one of its attacks.
    #[cfg(feature = "inspector")]
    ShowBoss(String, Option<BossAct>),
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
    /// Whether what is remembered between starts was read, so it can be replaced.
    recalled: bool,
    /// What the book was read for, and what is being read.
    read: Option<Version>,
    reading: bool,
    /// Counts what was changed here, so the book is read again.
    edits: u64,
    /// Whose fights are shown, see [`Self::shown_categories`].
    categories: Vec<i64>,
    category_menu: bool,
    /// Whether several can be chosen in it.
    combining: bool,
    draft: Option<categories::Draft>,
    /// Whether it is being saved.
    saving_draft: bool,
    /// A category that was just made, to be shown once it was read.
    made: Option<i64>,
    period: Period,
    /// The fights under the pointer where dragging along the chart began, and now.
    dragged: Option<(Began, Began)>,
    /// What is left out besides, always nothing at first.
    filters: Filters,
    filter_menu: bool,
    /// The phase that the attacks are from, the first one is 0.
    phase: Option<usize>,
    company: Company,
    measure: Measure,
    view: View,
    folded: bool,
    /// Whether the pane being drawn is above or below another one, so folding it
    /// gives that one more room.
    foldable: bool,
    /// The fight that is shown instead of the attacks.
    opened: Option<i64>,
    /// The use in it that was asked for.
    opened_at: Option<usize>,
    /// The line of the fight that was chosen in its strip.
    opened_line: Option<usize>,
    /// Whether to scroll to either of those.
    reveal_line: bool,
    fight: Option<Arc<Fight>>,
    /// Why it can't be shown.
    fight_problem: Option<String>,
    /// The fight being read, with the version of the book it is from and how much was
    /// learned by then.
    reading_fight: Option<(i64, Version, u64)>,
    /// Counts how often the attacks told more about the fights that were read.
    learned: u64,
    asked: Option<Deletion>,
    /// Scroll the chart to the newest fights once it is laid out.
    to_newest: bool,
    /// Scroll to the shown fight, which was chosen with a key.
    reveal: bool,
    /// What each form of the boss did, the last time it was worked out.
    lists: Option<Arc<Vec<Attacks>>>,
    listed_for: Option<ListedFor>,
    /// What followed each use of a fight, by the ID of the fight.
    rest: Arc<HashMap<i64, Vec<Rest>>>,
    /// The NPC parameters of the form to show, or the one that hit most.
    form: Option<u32>,
    /// Whether combos are listed instead of single attacks.
    combos: bool,
    single_sort: singles::Sort,
    /// The number of the single attack in the details, or the first of the list.
    single: Option<i32>,
    /// What was chosen at its first hits.
    way: Vec<What>,
    /// The chosen punish, or the first of the list.
    reply: Option<Move>,
    about: replies::About,
    /// The attack in 3D.
    pub(super) film: film::Film,
    /// Whether the list has to scroll to it, as the keyboard chose it.
    reveal_single: bool,
    /// Whether that attack was opened, so that the attempts make room for it.
    is_reading: bool,
    /// Whether they are shown all the same.
    unfolded: bool,
    /// The act in the details, or the first of the list.
    attack: Option<u8>,
    /// Which of its uses count, or those of the most common version.
    which: Option<Which>,
    /// The attacks of the version to show once the boss was read.
    wanted_version: Option<Vec<i32>>,
    /// What the player did about which part, or what hit them most.
    cell: Option<(Doing, PartId)>,
    /// The use of the attack that was chosen among the tries, by its fight and its
    /// place in there.
    tried: Option<(i64, usize)>,
    tab: details::Tab,
    /// Whether to show how long the openings are in which the player waited, not
    /// those in which they attacked.
    waited: bool,
    /// The chosen kind of opening, or the first that there is.
    opening: Option<Kind<PartId>>,
    /// The chosen punish, or the first of the list.
    punish: Option<veyveytool_core::fights::punishes::Key>,
    /// Where distances are being worked out.
    #[cfg(feature = "viewer3d")]
    measured: gaps::Measured,
    /// What the bosses decided.
    #[cfg(feature = "inspector")]
    choices: choices::Choices,
    /// How the punishes are sorted in each category.
    orders: HashMap<i64, punishes::Order>,
    smallest_gap: punishes::Gap,
    few: bool,
    sort: Sort,
    pub(super) strats: strats::State,
    /// Whether attacks that were never met are listed.
    unseen: bool,
    /// Whether the attacks and the details take turns in one pane.
    one_pane: bool,
    /// Everyone to choose from, those who were fought first. The keys are in the
    /// same order.
    bosses: Vec<String>,
    boss_keys: Vec<String>,
}

/// Minutes and seconds.
fn clock(ticks: Ticks) -> String {
    let seconds = ticks / 10_000_000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Where recorded fights are. Previews of the page have invented ones.
pub(super) fn store(invented: bool) -> anyhow::Result<Option<&'static Fights>> {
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

    /// Tells whether the attacks and the details take turns in one pane.
    pub(super) fn set_one_pane(&mut self, one_pane: bool) {
        self.one_pane = one_pane;
    }

    /// Whether the reader chose an attack, so its details are what to show where
    /// only one pane fits.
    pub(super) fn has_chosen_attack(&self) -> bool {
        match self.combos {
            true => self.attack.is_some(),
            false => self.single.is_some(),
        }
    }

    /// Goes from the details back to the list.
    fn close_attack(&mut self) {
        self.attack = None;
        self.single = None;
        self.is_reading = false;
    }

    /// Whether a single attack was opened, which needs the room of the attempts.
    fn needs_room(&self) -> bool {
        let is_listed = self.opened.is_none() && !self.strats.is_shown();
        self.is_reading && !self.combos && is_listed
    }

    /// Whether only the header of the attempts shows, where that is possible.
    pub(super) fn is_folded(&self) -> bool {
        self.folded || self.needs_room() && !self.unfolded
    }

    /// Folds the attempts or unfolds them.
    fn fold(&mut self) {
        if self.needs_room() {
            self.unfolded = self.is_folded();
            self.folded &= !self.unfolded;
        } else {
            self.folded = !self.folded;
        }
    }

    /// The place of the fight that is shown from start to end.
    fn shown_at(&self) -> Option<usize> {
        let entries = &self.book.as_ref()?.entries;
        entries
            .iter()
            .position(|entry| Some(entry.id) == self.opened)
    }

    /// How the punishes are sorted in the category that is shown.
    fn order(&self) -> punishes::Order {
        let order = self.orders.get(&self.shown_categories()[0]);
        order.copied().unwrap_or_default()
    }

    /// Stops naming a strat, asking whether to delete something, or changing a
    /// category. Says whether any of that was going on.
    pub(super) fn cancel(&mut self) -> bool {
        self.strats.cancel() || self.asked.take().is_some() || self.drop_draft()
    }

    /// Goes back to what is shown first about an attack.
    fn forget_choices(&mut self) {
        self.way.clear();
        self.reply = None;
        self.which = None;
        self.wanted_version = None;
        self.cell = None;
        self.tried = None;
        self.punish = None;
        self.opening = None;
    }

    /// Goes back to what is shown first about a boss.
    fn forget_boss(&mut self) {
        self.opened = None;
        self.strats.close();
        self.asked = None;
        self.form = None;
        self.close_attack();
        self.unfolded = false;
        self.forget_choices();
        self.unseen = false;
        // Another one was maybe never fought with it.
        self.filters.weapon = None;
        self.phase = None;
        self.company = Company::Any;
        self.dragged = None;
        // Those are of the other one.
        if matches!(self.period, Period::Between(..)) {
            self.period = Period::All;
        }
    }

    /// Whether the fights that were read last are those of the boss that was chosen
    /// last.
    fn is_read(&self) -> bool {
        let read = self.read.as_ref();
        read.is_some_and(|read| read.boss == self.boss)
    }

    /// Shows what was read, without what is no longer there.
    fn take_book(&mut self, book: Book, days: Vec<jiff::civil::Date>) {
        let newest = |book: &Book| {
            let boss = book.boss.as_ref().map(|boss| boss.key.clone());
            (boss, book.entries.last().map(|entry| entry.id))
        };
        let (boss, last) = newest(&book);
        let before = self.book.as_deref().map(newest);
        self.to_newest |= match &before {
            Some((other, before)) => *other != boss || last > *before,
            None => true,
        };
        if before.is_some_and(|(other, _)| other != boss) {
            // The names of the acts are already those of the new one.
            self.lists = None;
            self.listed_for = None;
            if self.boss != boss {
                self.forget_boss();
            }
        }
        self.phase = self.phase.filter(|phase| *phase < book.phases.len());
        if book.together < 2 {
            self.company = Company::Any;
        }
        let is_there = |id: &i64| book.entries.iter().any(|entry| entry.id == *id);
        self.opened = self.opened.filter(is_there);
        (self.boss_keys, self.bosses) = book::choices(&book).into_iter().unzip();
        self.book = Some(Arc::new(book));
        self.days = days;
        self.problem = None;
    }

    /// Whether a form of the boss attacked in one of its phases.
    fn attacked_in(&self, phase: usize, param: u32) -> bool {
        let book = self.book.as_ref();
        let forms = book.and_then(|book| book.forms_in.get(phase));
        forms.is_some_and(|forms| forms.contains(&param))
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
            #[cfg(feature = "inspector")]
            Edit::ShowBoss(boss, act) => {
                self.action(Action::Fights(Edit::ShowPage), window, cx);
                let shown = self
                    .fights
                    .book
                    .as_ref()
                    .and_then(|book| book.boss.as_ref());
                if shown.is_none_or(|shown| shown.key != boss) {
                    self.action(Action::Fights(Edit::Boss(boss)), window, cx);
                }
                self.fights.strats.close();
                self.fights.opened = None;
                if let Some(act) = act {
                    self.action(Action::Fights(Edit::AttackOf(act)), window, cx);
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
                let state = &mut self.fights;
                state.boss = Some(boss);
                state.forget_boss();
                self.ui.scrolls.remove("fights-attacks");
                self.ui.scrolls.remove("fights-singles");
            }
            Edit::Period(period) => self.fights.period = period,
            Edit::FilterMenu(open) => self.fights.filter_menu = open,
            Edit::Filters(filters) => {
                self.fights.filters = filters;
                self.fights.tried = None;
            }
            Edit::Measure(measure) => {
                self.fights.measure = measure;
                self.keep_fights_view(cx);
            }
            Edit::View(view) => {
                self.fights.view = view;
                self.keep_fights_view(cx);
            }
            Edit::Fold => {
                self.fights.fold();
                self.keep_fights_view(cx);
            }
            Edit::Open(id) => {
                // It takes the place of the details too.
                if self.fights.one_pane {
                    self.fights.close_attack();
                }
                self.fights.opened = Some(id);
                self.fights.opened_at = None;
                self.fights.opened_line = None;
            }
            Edit::Line(line) => {
                self.fights.opened_at = None;
                self.fights.opened_line = Some(line);
                self.fights.reveal_line = true;
            }
            Edit::OpenAt(id, place) => {
                self.action(Action::Fights(Edit::Open(id)), window, cx);
                self.fights.opened_at = Some(place);
                self.fights.reveal_line = true;
                self.fights.reveal = true;
            }
            Edit::Back => {
                let state = &mut self.fights;
                if state.one_pane && state.has_chosen_attack() {
                    state.close_attack();
                } else {
                    state.opened = None;
                }
            }
            Edit::Form(param) => {
                self.fights.form = Some(param);
                self.fights.phase =
                    (self.fights.phase).filter(|phase| self.fights.attacked_in(*phase, param));
                self.fights.close_attack();
                self.fights.forget_choices();
            }
            Edit::Phase(phase) => {
                let state = &mut self.fights;
                state.phase = phase;
                state.tried = None;
                // Someone who isn't there in that phase has nothing to show.
                let shown = state.form().map(|list| list.param);
                if let (Some(phase), Some(shown)) = (phase, shown)
                    && !state.attacked_in(phase, shown)
                {
                    state.form = None;
                    state.close_attack();
                    state.forget_choices();
                }
            }
            Edit::Company(company) => {
                self.fights.company = company;
                self.fights.tried = None;
            }
            Edit::Combos(combos) => {
                self.fights.combos = combos;
                self.keep_fights_view(cx);
            }
            Edit::Single(number) => self.fights.open_single(number),
            Edit::Way(way) => self.fights.choose_way(way),
            Edit::Reply(moves) => self.fights.choose_reply(moves),
            Edit::About(about) => self.fights.about = about,
            #[cfg(feature = "viewer3d")]
            Edit::Film(change) => self.change_film(change),
            Edit::SingleSort(sort) => {
                self.fights.single_sort = sort;
                self.keep_fights_view(cx);
            }
            Edit::Attack(act) => {
                if self.fights.attack().map(|attack| attack.act) != Some(act) {
                    self.fights.forget_choices();
                }
                self.fights.attack = Some(act);
            }
            Edit::AttackOf(BossAct { param, act }) => {
                self.fights.combos = true;
                let shown = self.fights.form().map(|list| list.param);
                let list = self.fights.list_of(param);
                let list = list.map_or(param, |list| list.param);
                if shown != Some(list) {
                    self.fights.form = Some(list);
                    self.fights.phase =
                        (self.fights.phase).filter(|phase| self.fights.attacked_in(*phase, param));
                    self.fights.forget_choices();
                }
                self.action(Action::Fights(Edit::Attack(act)), window, cx);
            }
            Edit::Which(which) => {
                self.fights.forget_choices();
                self.fights.which = Some(which);
            }
            Edit::Cell(doing, part) => {
                self.fights.cell = Some((doing, part));
                self.fights.tried = None;
            }
            Edit::Try(fight, place) => self.fights.tried = Some((fight, place)),
            Edit::Tab(tab) => self.fights.tab = tab,
            Edit::Waited(waited) => self.fights.waited = waited,
            Edit::Opening(kind) => self.fights.opening = Some(kind),
            Edit::Punish(key) => self.fights.punish = Some(key),
            Edit::Order(order) => {
                let category = self.fights.shown_categories()[0];
                self.fights.orders.insert(category, order);
                self.keep_fights_view(cx);
            }
            Edit::SmallestGap(gap) => {
                self.fights.smallest_gap = gap;
                self.keep_fights_view(cx);
            }
            Edit::Few => self.fights.few = !self.fights.few,
            Edit::Sort(sort) => {
                self.fights.sort = sort;
                self.keep_fights_view(cx);
            }
            Edit::Unseen => self.fights.unseen = !self.fights.unseen,
            Edit::SetMode(id, mode) => {
                self.change_fights(move |fights| fights.set_mode(id, mode), cx);
            }
            Edit::Move(id, category) => {
                if self.fights.opened == Some(id)
                    && !self.fights.shown_categories().contains(&category)
                {
                    self.fights.opened = None;
                }
                self.change_fights(move |fights| fights.set_category(id, category), cx);
            }
            Edit::Category(change) => self.change_category(change, window, cx),
            #[cfg(feature = "inspector")]
            Edit::Strat(change) => self.change_strats(change, window, cx),
            Edit::Ask(deletion) => self.fights.asked = Some(deletion),
            Edit::KeepAll => self.fights.asked = None,
            Edit::Reload => self.fights.edits += 1,
            Edit::Delete => {
                if let Some(deletion) = self.fights.asked.take() {
                    if matches!(deletion, Deletion::Category { .. }) {
                        self.fights.draft = None;
                        window.focus(&self.ui.focus, cx);
                    }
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

    /// Remembers what is shown and how.
    fn keep_fights_view(&mut self, cx: &mut Context<Self>) {
        if !self.fights.recalled {
            return;
        }
        let categories = self.fights.shown_categories();
        let record_in = categories[0];
        let view = attempts::Kept {
            categories,
            measure: self.fights.measure,
            view: self.fights.view,
            folded: self.fights.folded,
            sort: self.fights.sort,
            combos: self.fights.combos,
            single_sort: self.fights.single_sort,
            orders: self.fights.orders.clone(),
            smallest_gap: self.fights.smallest_gap,
        };
        let invented = self.mock.is_some();
        cx.background_executor()
            .spawn(async move {
                let kept = || -> anyhow::Result<()> {
                    let Some(fights) = store(invented)? else {
                        return Ok(());
                    };
                    choose_category(fights, record_in)?;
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
        let first = !self.fights.recalled;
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
                    // They would take away what was chosen about the other boss, whose
                    // fights are read next.
                    Ok(_) if !state.is_read() => {}
                    Ok((book, days, kept)) => {
                        state.take_book(book, days);
                        state.recalled = true;
                        if let Some(kept) = kept {
                            state.measure = kept.measure;
                            state.view = kept.view;
                            state.folded = kept.folded;
                            state.sort = kept.sort;
                            state.combos = kept.combos;
                            state.single_sort = kept.single_sort;
                            state.orders = kept.orders;
                            state.smallest_gap = kept.smallest_gap;
                            state.categories = kept.categories;
                        }
                        this.show_made_category(cx);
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
            self.fights.reading_fight = None;
            return;
        };
        let wanted = (entry.id, version, self.fights.learned);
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

    /// Counts what changed in recorded fights, while recording and on the page.
    #[cfg(feature = "inspector")]
    pub(super) fn fights_changes(&self) -> (u64, u64) {
        (self.snapshot.fights.changes, self.fights.edits)
    }

    /// Counts how often the acts of the enemy with these NPC parameters and names
    /// were met, in the background.
    #[cfg(feature = "inspector")]
    pub(super) fn count_acts(
        &self,
        game: Game,
        param: u32,
        names: Vec<String>,
        cx: &Context<Self>,
    ) -> gpui::Task<anyhow::Result<Option<book::Met>>> {
        let invented = self.mock.is_some();
        let book = self.fights.book.clone();
        cx.background_executor().spawn(async move {
            match store(invented)? {
                Some(fights) => book::met(fights, game_id(game), (param, &names), book.as_deref()),
                None => Ok(None),
            }
        })
    }

    pub(super) fn fights_pane(
        &mut self,
        context: FeatureContext,
        pane: FightsPane,
        on_page: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.load_strats(cx);
        self.refresh_fights(context, cx);
        self.refresh_attacks(context, cx);
        #[cfg(feature = "viewer3d")]
        self.measure_gaps(context, cx);
        #[cfg(feature = "inspector")]
        {
            self.find_choices(context, cx);
            self.ensure_labels(cx);
        }
        let problem = match pane {
            FightsPane::Attacks if self.fights.opened.is_some() => {
                self.fights.fight_problem.as_ref()
            }
            _ => None,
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
            FightsPane::Attacks if !on_page => self.fights_question(cx),
            _ => None,
        };
        let content = match pane {
            FightsPane::Attempts => self.attempts_view(context, cx),
            FightsPane::Attacks => self.attacks_view(context, window, cx),
            FightsPane::Details => self.attack_details(context, window, cx),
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

    /// Chooses another fight or attack with the arrow keys, or goes back to the
    /// attacks. Says whether the key did anything.
    pub(super) fn fights_key(&mut self, pane: FightsPane, key: &str) -> bool {
        let is_playing = self.is_film_playing();
        let state = &mut self.fights;
        if pane != FightsPane::Attempts && state.film.key(key, is_playing) {
            return true;
        }
        #[cfg(feature = "viewer3d")]
        if pane != FightsPane::Attempts && key == "enter" {
            let replays = state.replay_chosen();
            if replays {
                state.film.set_playing(true);
            }
            return replays;
        }
        if key == "escape" {
            if state.asked.take().is_some() {
                return true;
            }
            #[cfg(feature = "viewer3d")]
            if state.film.is_shown() && state.film.leave_replay() {
                return true;
            }
            if state.one_pane && state.has_chosen_attack() {
                state.close_attack();
                return true;
            }
            if state.needs_room() {
                state.is_reading = false;
                state.reveal_single = true;
                return true;
            }
            return state.opened.take().is_some() || state.strats.go_back();
        }
        if pane == FightsPane::Details {
            return match state.tab {
                _ if !state.combos => match state.about {
                    replies::About::Hits => state.step_way(key),
                    replies::About::Punishes => state.step_reply(key),
                },
                details::Tab::Dodges => state.step_cell(key),
                details::Tab::Punishes => state.step_punish(key),
                details::Tab::Behavior => false,
            };
        }
        if pane != FightsPane::Attempts {
            let by = match key {
                "up" => -1,
                "down" => 1,
                _ => return false,
            };
            let free = state.opened.is_none() && !state.strats.is_shown() && !state.one_pane;
            match state.combos {
                _ if !free => {}
                true => state.step_attack(by),
                false => state.step_single(by),
            }
            return free;
        }
        let by = match (state.view, key) {
            (View::Chart, "left") | (View::List, "down") => -1,
            (View::Chart, "right") | (View::List, "up") => 1,
            (View::List, "pagedown") => -6,
            (View::List, "pageup") => 6,
            _ => return false,
        };
        if let Some(book) = &state.book {
            let counts = state.counted(book);
            let places: Vec<usize> = (0..counts.len()).filter(|place| counts[*place]).collect();
            let next = match state.shown_at() {
                Some(shown) => keyboard::listed_from(&places, Some(shown), by),
                // The newest one.
                None => places.len().checked_sub(1),
            };
            if let Some(next) = next {
                state.opened = Some(book.entries[places[next]].id);
                state.opened_at = None;
                state.opened_line = None;
                state.reveal = true;
                // It takes the place of the details too.
                if state.one_pane {
                    state.close_attack();
                }
            }
        }
        true
    }

    /// What the header of a pane says, when that isn't just its name.
    pub(super) fn fights_title(&self, pane: FightsPane) -> Option<String> {
        match pane {
            FightsPane::Attempts | FightsPane::Details => None,
            FightsPane::Attacks => match self.fights.shown() {
                Some(entry) => Some(format!("#{} · {}", entry.number, attempts::result(entry))),
                None => self.shows_strats().then(|| "Strats".into()),
            },
        }
    }

    /// What takes the place of the name of a pane in its header.
    pub(super) fn fights_lead(&self, pane: FightsPane, cx: &Context<Self>) -> Option<AnyElement> {
        (pane == FightsPane::Attacks).then(|| self.kind_switch(cx))?
    }

    /// Buttons in the header of a pane.
    pub(super) fn fights_controls(
        &self,
        pane: FightsPane,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        match pane {
            FightsPane::Attempts => Some(self.attempts_controls(cx)),
            FightsPane::Attacks if self.fights.opened.is_some() => self.fight_menu(cx),
            FightsPane::Attacks => {
                let switches = match self.shows_strats() {
                    // Those are from all fights.
                    true => [None, None, None],
                    false => [
                        self.form_switch(cx),
                        self.phase_switch(cx),
                        self.company_menu(cx),
                    ],
                };
                let switches = switches.into_iter().chain([self.strats_button(cx)]);
                let switches: Vec<AnyElement> = switches.flatten().collect();
                (!switches.is_empty()).then(|| {
                    let all = row().flex_shrink_0().gap_2();
                    all.children(switches).into_any_element()
                })
            }
            #[cfg(feature = "viewer3d")]
            FightsPane::Details => Some(self.measuring()?.into_any_element()),
            #[cfg(not(feature = "viewer3d"))]
            FightsPane::Details => None,
        }
    }

    /// Buttons of which one is on, in one track.
    fn segments<Text: Into<SharedString>>(
        &self,
        id: &'static str,
        choices: impl IntoIterator<Item = (Text, bool, Edit)>,
        cx: &Context<Self>,
    ) -> Div {
        let choices = choices.into_iter();
        self.counted_segments(
            id,
            choices.map(|(text, on, edit)| (text, None, on, edit)),
            cx,
        )
    }

    /// Choices with how much there is of each.
    fn counted_segments<Text: Into<SharedString>>(
        &self,
        id: &'static str,
        choices: impl IntoIterator<Item = (Text, Option<usize>, bool, Edit)>,
        cx: &Context<Self>,
    ) -> Div {
        row()
            .flex_shrink_0()
            .p(dp(2.))
            .gap(dp(2.))
            .rounded_md()
            .bg(HOVER.rgb())
            .children(choices.into_iter().map(|(text, count, on, edit)| {
                let desktop = cx.entity();
                let text: SharedString = text.into();
                div()
                    .id(SharedString::from(format!("{id}-{text}")))
                    .role(Role::RadioButton)
                    .aria_label(text.clone())
                    .aria_selected(on)
                    .px_2()
                    .rounded(dp(4.))
                    .text_size(dp(12.))
                    .text_color(rgb(if on { TEXT.get() } else { MUTED.get() }))
                    .when(on, |s| s.bg(POPUP_HOVER.rgb()))
                    .when(!on, |s| {
                        s.cursor_pointer().hover(|s| s.text_color(TEXT.rgb()))
                    })
                    .flex()
                    .gap_1()
                    .child(text)
                    .children(count.map(|count| label(count.to_string()).text_color(MUTED.rgb())))
                    .on_click(move |_, window, cx| {
                        desktop.update(cx, |this, cx| {
                            this.action(Action::Fights(edit.clone()), window, cx);
                        });
                    })
            }))
    }

    /// What the acts of every form of the shown boss are called.
    fn all_act_names(&self, context: FeatureContext) -> impl Fn(BossAct) -> String + use<> {
        let book = self.fights.book.as_ref();
        let params = book.map_or(&[][..], |book| &book.params);
        let names: HashMap<u32, _> = params
            .iter()
            .map(|param| (*param, self.act_names(context, *param)))
            .collect();
        move |BossAct { param, act }| {
            let names = names.get(&param);
            names.map_or_else(|| format!("Act {act}"), |name| name(act))
        }
    }

    /// The names given to single attacks of a form of the shown boss, by their numbers.
    fn attack_names(&self, context: FeatureContext, param: u32) -> HashMap<i32, String> {
        #[cfg(feature = "inspector")]
        {
            let book = self.fights.book.as_deref();
            let wanted = book.and_then(|book| self.wanted_boss(context, book));
            wanted.map_or(HashMap::new(), |wanted| {
                self.boss_attack_names(wanted, param)
            })
        }
        #[cfg(not(feature = "inspector"))]
        {
            let _ = (context, param);
            HashMap::new()
        }
    }

    /// What the acts of a form of the shown boss are called.
    fn act_names(&self, context: FeatureContext, param: u32) -> impl Fn(u8) -> String + use<> {
        let boss = self
            .fights
            .book
            .as_ref()
            .and_then(|book| Some(book.boss.as_ref()?.name.clone()))
            .unwrap_or_default();
        #[cfg(feature = "inspector")]
        let mut keys = {
            let book = self.fights.book.as_deref();
            let wanted = book.and_then(|book| self.wanted_boss(context, book));
            wanted.map_or(Vec::new(), |wanted| self.boss_act_keys(wanted, param))
        };
        #[cfg(not(feature = "inspector"))]
        let mut keys = {
            let _ = param;
            Vec::new()
        };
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
fn fatal_name(fatal: Fatal, act_name: &impl Fn(BossAct) -> String) -> String {
    match fatal {
        Fatal::Act(act) => act_name(act),
        Fatal::Attack(attack) => format!("Attack {attack}"),
        Fatal::Hazard => "A hazard".into(),
        Fatal::Death => "A death without a hit".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Book, Fights, FightsState, Period, book};
    use veyveytool_core::fights::attacks;
    use veyveytool_storage::FoughtBoss;

    fn invented() -> Book {
        let folder = tempfile::tempdir().unwrap();
        let fights = Fights::open(folder.path()).unwrap();
        veyveytool_core::fights::sample::invent(&fights, 1_800_000_000_000).unwrap();
        book::load(&fights, "elden-ring", None, None, None).unwrap()
    }

    /// The page was left at choices that only fit the boss of [`invented`].
    fn chosen() -> FightsState {
        let mut state = FightsState::default();
        let book = invented();
        let last = book.entries.last().unwrap().id;
        state.take_book(book, Vec::new());
        state.attack = Some(3);
        state.phase = Some(1);
        state.opened = Some(last);
        state.period = Period::Between((0, 0), (1, 1));
        state
    }

    fn other() -> Book {
        Book {
            boss: Some(FoughtBoss {
                key: "other".into(),
                name: "Someone else".into(),
                attempts: 0,
                last: 0,
            }),
            ..Book::default()
        }
    }

    #[test]
    fn choices_about_one_boss_do_not_stay_when_the_page_follows_another() {
        let mut state = chosen();
        state.take_book(other(), Vec::new());
        assert_eq!(
            (state.attack, state.phase, state.opened),
            (None, None, None)
        );
        assert_eq!(state.period, Period::All);
    }

    #[test]
    fn an_attack_that_was_asked_for_with_its_boss_stays() {
        let mut state = chosen();
        // What a link does before the fights are read.
        state.boss = Some("other".into());
        state.forget_boss();
        state.attack = Some(5);
        state.take_book(other(), Vec::new());
        assert_eq!(state.attack, Some(5));
    }

    #[test]
    fn a_version_that_was_asked_for_with_its_boss_waits_for_its_fights() {
        let read = |boss: Option<&str>| super::Version {
            boss: boss.map(Into::into),
            changes: 0,
            edits: 0,
            current: None,
        };
        let combos = |attacks: &[i32]| {
            let versions = attacks.iter().map(|attack| attacks::Version {
                attacks: vec![*attack],
                parts: 1,
                uses: 1,
                elsewhere: Vec::new(),
                hit: Default::default(),
            });
            let attack = attacks::Attack {
                act: 5,
                versions: versions.collect(),
                ..Default::default()
            };
            vec![attacks::Attacks {
                param: 1,
                met: vec![attack],
                ..Default::default()
            }]
        };
        let mut state = FightsState {
            read: Some(read(None)),
            ..FightsState::default()
        };
        state.take_lists(combos(&[3000, 3001]));
        // The attack that is shown is the same one of another boss.
        state.boss = Some("other".into());
        state.attack = Some(5);
        let act = book::BossAct { param: 1, act: 5 };
        state.show_version(act, vec![3001]);
        state.take_lists(combos(&[3000, 3001]));
        // Its fights are there, and then their attacks.
        state.read = Some(read(Some("other")));
        state.lists = None;
        state.take_lists(combos(&[3001, 3000]));
        assert_eq!(state.which, Some(attacks::Which::Version(0)));
    }

    #[test]
    fn a_fight_that_is_gone_is_closed_and_nothing_else() {
        let mut state = chosen();
        let mut book = invented();
        book.entries.pop();
        state.take_book(book, Vec::new());
        assert_eq!(state.opened, None);
        assert_eq!((state.attack, state.phase), (Some(3), Some(1)));
    }
}
