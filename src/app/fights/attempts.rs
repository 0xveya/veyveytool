//! Every fight against the boss, as bars or as a list.
use super::*;
use gpui::component::ElementExt as _;
use serde::{Deserialize, Serialize};
use std::{cell::Cell, rc::Rc};
use veyveytool_core::fights::book::Tally;
use veyveytool_fights::attempt::Outcome;

/// Which fights count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum Period {
    #[default]
    All,
    /// The last ten attempts and the practice since then.
    Last,
    Today,
    /// From one fight until another one, which are both counted.
    Between(Began, Began),
}

/// When a fight began and its number, which is the order of the fights.
pub(super) type Began = (i64, i64);

fn began(entry: &Entry) -> Began {
    (entry.began_at, entry.id)
}

/// What the height of a bar means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::app) enum Measure {
    /// The health taken from the boss.
    #[default]
    Health,
    Time,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::app) enum View {
    #[default]
    Chart,
    List,
}

/// What is remembered between starts.
#[derive(Serialize, Deserialize)]
pub(super) struct Kept {
    pub measure: Measure,
    pub view: View,
    pub folded: bool,
    #[serde(default)]
    pub sort: Sort,
    #[serde(default)]
    pub combos: bool,
    #[serde(default)]
    pub single_sort: singles::Sort,
    #[serde(default)]
    pub orders: HashMap<i64, punishes::Order>,
    #[serde(default)]
    pub smallest_gap: punishes::Gap,
    #[serde(default)]
    pub categories: Vec<i64>,
}

/// How a fight went, in a word.
pub(super) fn result(entry: &Entry) -> &'static str {
    match (entry.mode, entry.summary.outcome) {
        (Mode::Practice, Outcome::Killed) => "Practice kill",
        (Mode::Practice, _) => "Practice",
        (_, Outcome::Killed) => "Kill",
        (_, Outcome::KilledAfterFailing) => "Killed after failing",
        (_, Outcome::Failed) => "Failed",
        (_, Outcome::Abandoned) => "Left",
    }
}

pub(super) fn result_color(entry: &Entry) -> u32 {
    match (entry.mode, entry.summary.outcome) {
        (Mode::Practice, _) => MUTED.get(),
        (_, Outcome::Killed) => GOOD.get(),
        (_, Outcome::KilledAfterFailing | Outcome::Failed) => BAD.get(),
        (_, Outcome::Abandoned) => WARNING.get(),
    }
}

/// Whether each fight counts in a period. `shown` says which are in a category that
/// is shown.
fn counted(
    entries: &[Entry],
    shown: &[bool],
    days: &[jiff::civil::Date],
    period: Period,
) -> Vec<bool> {
    let shown_at = |place: usize| shown[place];
    let all = 0..entries.len();
    match period {
        Period::All => shown.to_vec(),
        Period::Last => {
            let mut attempts = all
                .clone()
                .rev()
                .filter(|place| shown_at(*place) && entries[*place].mode == Mode::Attempt);
            let first = attempts.nth(9).unwrap_or(0);
            all.map(|place| shown_at(place) && place >= first).collect()
        }
        Period::Today => {
            let today = jiff::ZonedDateTime::now().date();
            all.map(|place| shown_at(place) && days[place] == today)
                .collect()
        }
        Period::Between(first, last) => {
            let is_between = |place: usize| (first..=last).contains(&began(&entries[place]));
            all.map(|place| shown_at(place) && is_between(place))
                .collect()
        }
    }
}

impl FightsState {
    /// What the numbers are about.
    pub(super) fn scope(&self, book: &Book) -> Scope {
        self.scope_in(book, self.period)
    }

    fn scope_in(&self, book: &Book, period: Period) -> Scope {
        let shown = self.in_categories(book);
        Scope {
            fights: counted(&book.entries, &shown, &self.days, period),
            filters: self.filters,
            phase: self.phase,
            company: self.company,
            smallest_gap: self.smallest_gap.0,
        }
    }

    /// Whether it counts what the player did in each fight of the book.
    pub(super) fn counted(&self, book: &Book) -> Vec<bool> {
        self.counted_in(book, self.period)
    }

    fn counted_in(&self, book: &Book, period: Period) -> Vec<bool> {
        let scope = self.scope_in(book, period);
        let fights = scope.fights.iter().zip(&book.entries);
        fights
            .map(|(chosen, entry)| *chosen && scope.filters.until(entry).is_some())
            .collect()
    }
}

/// How wide bars are and how far apart, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Widths {
    attempt: f32,
    practice: f32,
    gap: f32,
}

impl Widths {
    /// Between two days.
    const DAY: f32 = 13.;
    /// The widest letter in the name of a day, on average.
    const LETTER: f32 = 6.;

    /// As wide as fits into `room`, but never too thin to click on.
    fn new(room: f32, attempts: usize, practice: usize, days: usize) -> Self {
        const PRACTICE: f32 = 0.32;
        const GAP: f32 = 0.18;
        let (attempts, practice) = (attempts as f32, practice as f32);
        let shares = attempts + PRACTICE * practice + GAP * (attempts + practice);
        let room = room - Self::DAY * days.saturating_sub(1) as f32;
        let attempt = (room / shares.max(1.)).clamp(8., 16.);
        Self {
            attempt,
            practice: attempt * PRACTICE,
            gap: attempt * GAP,
        }
    }
}

/// How high the names of the days are, below the bars.
const DAYS: f32 = 18.;

/// Where something is in the chart from left to right, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    at: f32,
    width: f32,
}

/// Which of `spans`, which are in order, are at least partly between two places.
fn visible(spans: &[Span], from: f32, to: f32) -> std::ops::Range<usize> {
    let first = spans.partition_point(|span| span.at + span.width < from);
    first..spans.partition_point(|span| span.at <= to).max(first)
}

/// Where everything in the chart is.
struct Chart {
    /// One for each fight, with half of the gap to its neighbours on each side.
    bars: Vec<Span>,
    gap: f32,
    days: Vec<Span>,
    /// Of the days.
    names: Vec<String>,
    width: f32,
}

impl Chart {
    fn new(
        entries: &[&Entry],
        dates: &[jiff::civil::Date],
        today: jiff::civil::Date,
        room: f32,
    ) -> Self {
        let mut count = 1;
        count += dates.windows(2).filter(|pair| pair[0] != pair[1]).count();
        let is_practice = |entry: &&&Entry| entry.mode == Mode::Practice;
        let practice = entries.iter().filter(is_practice).count();
        let widths = Widths::new(room, entries.len() - practice, practice, count);
        let mut chart = Self {
            bars: Vec::with_capacity(entries.len()),
            gap: widths.gap,
            days: Vec::with_capacity(count),
            names: Vec::with_capacity(count),
            width: 0.,
        };
        for (place, (entry, date)) in entries.iter().zip(dates).enumerate() {
            if place == 0 || dates[place - 1] != *date {
                let name = if *date == today {
                    "Today".to_owned()
                } else if date.year() == today.year() {
                    date.strftime("%b %-d").to_string()
                } else {
                    date.strftime("%b %-d, %Y").to_string()
                };
                if place > 0 {
                    chart.width += Widths::DAY;
                }
                chart.days.push(Span {
                    at: chart.width,
                    // Room for the name, however few fights there were.
                    width: name.len() as f32 * Widths::LETTER,
                });
                chart.names.push(name);
            }
            let bar = Span {
                at: chart.bars.last().map_or(0., |last| last.at + last.width),
                width: widths.gap
                    + match entry.mode {
                        Mode::Attempt => widths.attempt,
                        Mode::Practice => widths.practice,
                    },
            };
            let day = chart.days.last_mut().expect("a day was just added");
            let bar = Span {
                at: bar.at.max(day.at),
                ..bar
            };
            day.width = day.width.max(bar.at + bar.width - day.at);
            chart.width = day.at + day.width;
            chart.bars.push(bar);
        }
        chart
    }
}

impl Chart {
    /// The names of the days below the bars that can be seen.
    fn days_view(&self, from: f32, room: f32) -> Vec<Div> {
        let days = visible(&self.days, from, from + room).map(|place| {
            let day = &self.days[place];
            div()
                .absolute()
                .left(dp(day.at))
                .w(dp(day.width))
                .bottom_0()
                .h(dp(DAYS))
                .flex()
                .items_center()
                .justify_center()
                .whitespace_nowrap()
                .text_size(dp(11.))
                .text_color(FAINT.rgb())
                .child(self.names[place].clone())
        });
        days.collect()
    }
}

/// Ticks on the time axis are at whole parts of a minute.
fn top_of(longest: Ticks) -> Ticks {
    const STEP: Ticks = 30 * 10_000_000;
    longest.div_ceil(STEP).max(1) * STEP
}

/// The parts of one bar, as shares of the whole height.
#[derive(Clone, Debug, Default, PartialEq)]
struct Bar {
    /// Solid pieces from the bottom up.
    solid: Vec<f32>,
    /// What came after failing.
    after: f32,
}

fn bar(entry: &Entry, measure: Measure, top: Ticks) -> Bar {
    let summary = &entry.summary;
    let share = |ticks: Ticks| (ticks as f32 / top as f32).min(1.);
    let (before, whole) = match measure {
        Measure::Health => {
            let taken = |left: Option<f32>| left.map_or(0., |left| 1. - left);
            let whole = taken(summary.boss_left);
            let failed = summary.verdict.failed.map(|_| summary.boss_left_failed);
            (failed.map_or(whole, taken), whole)
        }
        Measure::Time => {
            if summary.outcome == Outcome::Killed {
                return Bar {
                    solid: (entry.phases.iter())
                        .map(|phase| share(phase.length))
                        .collect(),
                    after: 0.,
                };
            }
            let whole = share(entry.time());
            (summary.failed_after.map_or(whole, share), whole)
        }
    };
    Bar {
        solid: vec![before.min(whole)],
        after: (whole - before).max(0.),
    }
}

impl Desktop {
    pub(super) fn attempts_controls(&self, cx: &Context<Self>) -> AnyElement {
        let state = &self.fights;
        let folded = state.is_folded() && state.foldable;
        let fold = div().child(
            self.button("fights-fold", "", Action::Fights(Edit::Fold), true, cx)
                .ghost()
                .xsmall()
                .icon(icon(if folded { "expand" } else { "arrow-up" }).size(dp(16.)))
                .accessibility_label(if folded { "Unfold" } else { "Fold" })
                .tooltip(if folded { "Unfold" } else { "Fold" }),
        );
        let some = state
            .book
            .as_ref()
            .is_some_and(|book| state.in_categories(book).contains(&true));
        let mut controls = row().gap_2().flex_shrink_0();
        if some && folded {
            controls = controls.child(self.tally_view(&self.counts()));
        } else if some {
            let is = |view| state.view == view;
            let period = |period| (state.period == period, Edit::Period(period));
            let measure = |measure| (state.measure == measure, Edit::Measure(measure));
            let named = |name, (on, edit)| (name, on, edit);
            controls = controls.child(match state.period {
                Period::Between(..) => self.range_button(cx).into_any_element(),
                _ => self
                    .segments(
                        "fights-period",
                        [
                            named("All", period(Period::All)),
                            named("Last 10", period(Period::Last)),
                            named("Today", period(Period::Today)),
                        ],
                        cx,
                    )
                    .into_any_element(),
            });
            if is(View::Chart) {
                controls = controls.child(self.segments(
                    "fights-measure",
                    [
                        named("Health", measure(Measure::Health)),
                        named("Time", measure(Measure::Time)),
                    ],
                    cx,
                ));
            }
            controls = controls.child(self.segments(
                "fights-view",
                [
                    ("Chart", is(View::Chart), Edit::View(View::Chart)),
                    ("List", is(View::List), Edit::View(View::List)),
                ],
                cx,
            ));
        }
        controls
            .children(state.foldable.then_some(fold))
            .into_any_element()
    }

    /// How many fights were chosen by dragging along the chart, and a way back to all
    /// of them.
    fn range_button(&self, cx: &Context<Self>) -> Button {
        let state = &self.fights;
        let fights = state.book.as_ref().map(|book| state.counted(book));
        let count = fights.map_or(0, |fights| fights.into_iter().filter(|one| *one).count());
        let name = match count {
            1 => "1 fight".to_owned(),
            count => format!("{count} fights"),
        };
        let all = Action::Fights(Edit::Period(Period::All));
        self.button("fights-range", "", all, true, cx)
            .ghost()
            .xsmall()
            .bg(POPUP_HOVER.rgb())
            .accessibility_label(format!("{name}, count all again"))
            .tooltip("Count all again")
            .child(row().gap_1().child(name).child(icon("close").size(dp(12.))))
    }

    fn counts(&self) -> Tally {
        let Some(book) = &self.fights.book else {
            return Tally::default();
        };
        let entries = book.entries.iter().zip(self.fights.counted(book));
        book::tally(entries.filter_map(|(entry, counts)| counts.then_some(entry)))
    }

    fn tally_view(&self, tally: &Tally) -> Div {
        let count = |mark: AnyElement, number: String, text: &'static str| {
            row()
                .flex_shrink_0()
                .gap(dp(6.))
                .child(mark)
                .child(
                    label(number)
                        .text_size(dp(12.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .children((!text.is_empty()).then(|| muted(text).text_size(dp(12.))))
        };
        let swatch = || div().size(dp(9.)).rounded(dp(2.));
        let attempts = tally.attempts();
        row()
            .flex_shrink_0()
            .gap_4()
            .when(attempts > 0, |line| {
                line.child(count(
                    swatch().bg(GOOD.rgb()).into_any_element(),
                    format!("{} of {attempts}", tally.killed),
                    "killed",
                ))
                .child(count(
                    swatch().bg(BAD.rgb()).into_any_element(),
                    tally.failed.to_string(),
                    "failed",
                ))
            })
            .when(tally.left > 0, |line| {
                line.child(count(
                    swatch()
                        .border_1()
                        .border_color(WARNING.rgb())
                        .into_any_element(),
                    tally.left.to_string(),
                    "left",
                ))
            })
            .when(tally.practice > 0, |line| {
                line.child(count(
                    div()
                        .w(dp(3.))
                        .h(dp(10.))
                        .bg(FAINT.rgb())
                        .into_any_element(),
                    tally.practice.to_string(),
                    "practice",
                ))
            })
            .children(tally.best.map(|(best, _)| {
                count(
                    icon("star")
                        .size(dp(13.))
                        .text_color(GOOD.rgb())
                        .into_any_element(),
                    clock(best),
                    "",
                )
            }))
    }

    pub(super) fn attempts_view(
        &mut self,
        context: FeatureContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.fights.is_folded() && self.fights.foldable {
            return div().into_any_element();
        }
        let Some(book) = self.fights.book.clone() else {
            return div().into_any_element();
        };
        if !self.fights.in_categories(&book).contains(&true) {
            return column()
                .p_3()
                .child(muted("No attempts yet"))
                .into_any_element();
        }
        let body = match self.fights.view {
            View::Chart => self.attempts_chart(context, &book, cx),
            View::List => self.attempts_list(context, &book, cx),
        };
        column()
            .flex_1()
            .child(
                row()
                    .h(dp(28.))
                    .flex_shrink_0()
                    .px_3()
                    .overflow_hidden()
                    .child(self.tally_view(&self.counts())),
            )
            .child(body)
            .into_any_element()
    }

    fn attempts_chart(
        &mut self,
        context: FeatureContext,
        book: &Arc<Book>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const AXIS: f32 = 40.;
        // What is being chosen already looks like it was.
        let counts = match self.fights.dragged {
            Some((from, to)) if from != to => {
                let period = Period::Between(from.min(to), from.max(to));
                self.fights.counted_in(book, period)
            }
            _ => self.fights.counted(book),
        };
        let measure = self.fights.measure;
        // The places in the book of those with a bar.
        let shown = self.fights.in_categories(book).into_iter().enumerate();
        let places: Vec<usize> = shown
            .filter_map(|(place, shown)| shown.then_some(place))
            .collect();
        let entries: Vec<&Entry> = places.iter().map(|place| &book.entries[*place]).collect();
        let dates: Vec<_> = places
            .iter()
            .map(|place| self.fights.days[*place])
            .collect();
        let longest = entries.iter().map(|entry| entry.time()).max().unwrap_or(0);
        let top = top_of(longest);
        let bounds = self
            .ui
            .bounds
            .entry("fights-chart".into())
            .or_default()
            .clone();
        // Unknown before the first draw.
        let room = scale::units(bounds.get().size.width);
        let today = jiff::ZonedDateTime::now().date();
        let chart = Chart::new(&entries, &dates, today, room);
        let scroll = self
            .ui
            .scrolls
            .entry("fights-chart".into())
            .or_default()
            .clone();
        let shown_at = self.fights.shown_at();
        let shown_at = places.iter().position(|place| Some(*place) == shown_at);
        let most = (chart.width - room).max(0.);
        let mut from = scale::units(-scroll.offset().x).clamp(0., most);
        if room <= 0. {
            cx.notify();
        } else {
            if std::mem::take(&mut self.fights.to_newest) {
                from = most;
            }
            if std::mem::take(&mut self.fights.reveal)
                && let Some(bar) = shown_at.map(|place| &chart.bars[place])
            {
                from = from.clamp((bar.at + bar.width - room).max(0.), bar.at);
            }
            scroll.set_offset(point(dp(-from), px(0.)));
        }
        let best = book::tally(
            book.entries
                .iter()
                .zip(&counts)
                .filter_map(|(entry, counts)| counts.then_some(entry)),
        )
        .best;
        let places_of = |place: usize| (chart.bars[place], began(entries[place]));
        let ends = Rc::new((0..entries.len()).map(places_of).collect::<Vec<_>>());
        let press = {
            let (ends, bounds, scroll) = (ends.clone(), bounds.clone(), scroll.clone());
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                let at = chart_place(event.position, bounds.get(), &scroll);
                this.fights.dragged = fight_at(&ends, at).map(|one| (one, one));
                cx.notify();
            })
        };
        let drag = (self.fights.dragged.is_some())
            .then(|| chart_drag(ends, bounds.clone(), scroll.clone(), cx));
        let act_name = self.all_act_names(context);
        let bars: Vec<AnyElement> = visible(&chart.bars, from, from + room)
            .map(|place| {
                let entry = entries[place];
                let about = Drawn {
                    measure,
                    top,
                    gap: chart.gap,
                    faded: !counts[places[place]],
                    shown: shown_at == Some(place),
                    best: best.is_some_and(|(_, id)| id == entry.id),
                };
                attempt_bar(entry, &about, tooltip(book, entry, &act_name), cx)
                    .left(dp(chart.bars[place].at))
                    .w(dp(chart.bars[place].width))
                    .top_0()
                    .bottom(dp(DAYS))
                    .into_any_element()
            })
            .collect();
        let days = chart.days_view(from, room);
        let line = |share: f32, text: String| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(relative(1. - share))
                .child(
                    div()
                        .absolute()
                        .left(dp(AXIS))
                        .right_0()
                        .h(px(1.))
                        .bg(DIVIDER.rgb()),
                )
                .child(
                    div()
                        .absolute()
                        .top(dp(-7.))
                        .left_0()
                        .w(dp(AXIS - 6.))
                        .text_right()
                        .text_size(dp(11.))
                        .line_height(dp(14.))
                        .text_color(FAINT.rgb())
                        .child(text),
                )
        };
        let labels = match measure {
            Measure::Health => ["100%".into(), "50%".into(), "0%".into()],
            Measure::Time => [clock(top), clock(top / 2), clock(0)],
        };
        let [full, half, none] = labels;
        let height = scale::units(bounds.get().size.height);
        let short = height > 0. && height < 10. + DAYS + 34.;
        div()
            .flex_1()
            .min_h_0()
            .mx_3()
            .mt(dp(10.))
            .relative()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom(dp(DAYS))
                    .child(line(1., full))
                    .children((!short).then(|| line(0.5, half)))
                    .child(line(0., none))
                    .children(best.filter(|_| measure == Measure::Time).map(|(best, _)| {
                        div()
                            .absolute()
                            .left(dp(AXIS))
                            .right_0()
                            .top(relative(1. - best as f32 / top as f32))
                            .border_t_1()
                            .border_dashed()
                            .border_color(GOOD.rgb())
                    })),
            )
            .child(
                div()
                    .absolute()
                    .left(dp(AXIS))
                    .right_0()
                    // Room for the star above the best kill.
                    .top(dp(-10.))
                    .bottom_0()
                    .on_prepaint(move |now, _, _| bounds.set(now))
                    .child(
                        div()
                            .id("fights-chart")
                            .role(Role::ListBox)
                            .aria_label("Attempts")
                            .size_full()
                            .pt(dp(10.))
                            .flex()
                            .on_mouse_down(MouseButton::Left, press)
                            .overflow_x_scroll()
                            .track_scroll(&scroll)
                            .child(
                                div()
                                    .relative()
                                    .flex_shrink_0()
                                    .w(dp(chart.width))
                                    .h_full()
                                    .children(days)
                                    .children(bars),
                            ),
                    )
                    .children(drag),
            )
            .into_any_element()
    }

    fn attempts_list(
        &mut self,
        context: FeatureContext,
        book: &Arc<Book>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // One phase is the whole fight, which has a column of its own.
        let phases = match &book.phases[..] {
            [] | [_] => &[],
            phases => phases,
        };
        let rules = self.fights.shown_categories();
        let rules = rules.iter().any(|id| !book.rules(&[*id]).is_empty());
        let mut names = vec!["".to_owned(), "Result".into(), "Failed to".into()];
        names.extend(rules.then(|| "Broke".into()));
        names.extend(["Failed at".into()]);
        names.extend(phases.iter().cloned());
        let phases = phases.len();
        names.extend(["Total".into(), "Boss left".into(), "Hits".into()]);
        let header = list_row(names.into_iter().map(|name| muted(name).text_size(dp(12.))))
            .h(dp(24.))
            .border_b_1()
            .border_color(BORDER.rgb());
        let counts = self.fights.counted(book);
        // Newest first.
        let places: Vec<usize> = (0..book.entries.len())
            .rev()
            .filter(|place| counts[*place])
            .collect();
        let act_name = self.all_act_names(context);
        let shown_at = self.fights.shown_at();
        let accent = ACCENT.get();
        let scroll = self
            .ui
            .lists
            .entry("fights-list".into())
            .or_default()
            .clone();
        if std::mem::take(&mut self.fights.reveal)
            && let Some(row) = places.iter().position(|place| Some(*place) == shown_at)
        {
            scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        let book = book.clone();
        let list = uniform_list(
            "fights-list",
            places.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| {
                        let entry = &book.entries[places[row]];
                        let summary = &entry.summary;
                        let time =
                            |ticks: Option<Ticks>| label(ticks.map(clock).unwrap_or_default());
                        let mut cells = vec![
                            muted(format!("#{}", entry.number)),
                            label(result(entry)).text_color(rgb(result_color(entry))),
                            label(
                                entry
                                    .fatal
                                    .map(|fatal| fatal_name(fatal, &act_name))
                                    .unwrap_or_default(),
                            )
                            .truncate(),
                        ];
                        cells.extend(rules.then(|| {
                            let broken = entry.broken(&book.rules(&[entry.category]));
                            label(match broken.len() {
                                0 => String::new(),
                                all => format!("{all}×"),
                            })
                            .text_color(BAD.rgb())
                        }));
                        cells.push(time(summary.failed_after));
                        cells.extend((0..phases).map(|phase| {
                            let mut reached = entry.phases.iter();
                            let phase = reached.find(|one| one.place == phase);
                            time(phase.map(|phase| phase.length))
                        }));
                        cells.push(time(Some(entry.time())));
                        cells.push(label(match summary.boss_left {
                            Some(left) if left > 0. => percent(left),
                            _ => String::new(),
                        }));
                        cells.push(label(entry.hits.to_string()));
                        let id = entry.id;
                        let shown = shown_at == Some(places[row]);
                        list_row(cells)
                            .id(("fight", id as usize))
                            .role(Role::ListBoxOption)
                            .aria_label(tooltip(&book, entry, &act_name))
                            .aria_selected(shown)
                            .h(dp(28.))
                            .cursor_pointer()
                            .hover(|s| s.bg(HOVER.rgb()))
                            .when(shown, |s| s.bg(rgba((accent << 8) | 0x1c)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.action(Action::Fights(Edit::Open(id)), window, cx);
                            }))
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(&scroll)
        .flex_1();
        column()
            .flex_1()
            .child(header)
            .child(list)
            .into_any_element()
    }
}

/// Where the pointer is in the chart from left to right, however far it is scrolled.
fn chart_place(pointer: gpui::Point<Pixels>, bounds: Bounds<Pixels>, scroll: &ScrollHandle) -> f32 {
    scale::units(pointer.x - bounds.origin.x - scroll.offset().x)
}

/// The fight whose bar is at a place in the chart, or the nearest one.
fn fight_at(bars: &[(Span, Began)], at: f32) -> Option<Began> {
    let next = bars.partition_point(|(bar, _)| bar.at + bar.width < at);
    let nearby = bars[next.saturating_sub(1)..].iter().take(2);
    let distance = |bar: &Span| (bar.at - at).max(at - bar.at - bar.width).max(0.);
    let nearest = nearby.min_by(|(a, _), (b, _)| distance(a).total_cmp(&distance(b)));
    nearest.map(|(_, began)| *began)
}

/// Follows the pointer from bar to bar wherever it goes, until the button is let go.
fn chart_drag(
    bars: Rc<Vec<(Span, Began)>>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    scroll: ScrollHandle,
    cx: &Context<Desktop>,
) -> impl IntoElement + use<> {
    let desktop = cx.entity();
    let paint = move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
        let released = desktop.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let at = chart_place(event.position, bounds.get(), &scroll);
            desktop.update(cx, |this, cx| {
                let dragged = &mut this.fights.dragged;
                // It can be let go outside of the window.
                let is_held = event.pressed_button == Some(MouseButton::Left);
                let next = dragged.zip(fight_at(&bars, at)).filter(|_| is_held);
                let next = next.map(|((from, _), to)| (from, to));
                if *dragged != next {
                    *dragged = next;
                    cx.notify();
                }
            });
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                return;
            }
            released.update(cx, |this, cx| {
                // On the bar where it began it is a click.
                let dragged = this.fights.dragged.take();
                if let Some((from, to)) = dragged.filter(|(from, to)| from != to) {
                    let period = Period::Between(from.min(to), from.max(to));
                    this.action(Action::Fights(Edit::Period(period)), window, cx);
                }
                cx.notify();
            });
        });
    };
    canvas(|_, _, _| (), paint).absolute().size_full()
}

/// A share as a whole percentage, and never 0% for something.
pub(super) fn percent(share: f32) -> String {
    let percent = share * 100.;
    if percent > 0. && percent < 1. {
        "<1%".into()
    } else {
        format!("{percent:.0}%")
    }
}

/// The columns of the list: number, result, what ended it, then times.
fn list_row(cells: impl IntoIterator<Item = Div>) -> Div {
    row()
        .w_full()
        .px_3()
        .gap_2()
        .flex_shrink_0()
        .text_size(dp(13.))
        .children(
            cells
                .into_iter()
                .enumerate()
                .map(|(place, cell)| match place {
                    0 => cell.w(dp(40.)).flex_shrink_0(),
                    1 => cell.w(dp(130.)).flex_shrink_0(),
                    2 => cell.flex_1().min_w(dp(80.)),
                    _ => cell.w(dp(68.)).flex_shrink_0().text_right(),
                }),
        )
}

/// How one bar is drawn.
struct Drawn {
    measure: Measure,
    top: Ticks,
    /// Between two bars.
    gap: f32,
    faded: bool,
    shown: bool,
    /// The fastest kill.
    best: bool,
}

fn attempt_bar(
    entry: &Entry,
    drawn: &Drawn,
    about: String,
    cx: &Context<Desktop>,
) -> Stateful<Div> {
    let Bar { solid, after } = bar(entry, drawn.measure, drawn.top);
    let practice = entry.mode == Mode::Practice;
    let left = !practice && entry.summary.outcome == Outcome::Abandoned;
    let color = match (practice, entry.summary.outcome) {
        (true, _) => FAINT.get(),
        (_, Outcome::Killed) => GOOD.get(),
        _ => BAD.get(),
    };
    let gap = drawn.gap;
    let total: f32 = solid.iter().sum::<f32>() + after;
    let piece = |from: f32, height: f32| {
        div()
            .absolute()
            .left(dp(gap / 2.))
            .right(dp(gap / 2.))
            .bottom(relative(from))
            .h(relative(height))
            .min_h(px(2.))
    };
    let mut pieces: Vec<Div> = Vec::new();
    let mut from = 0.;
    for (place, height) in solid.iter().enumerate() {
        let part = piece(from, *height);
        pieces.push(if left {
            part.min_h(px(4.)).border_1().border_color(WARNING.rgb())
        } else {
            part.bg(rgb(color)).when(place > 0, |s| {
                // Where a phase begins.
                s.border_b_1().border_color(BG.rgb())
            })
        });
        from += height;
    }
    if after > 0. {
        pieces.push(piece(from, after).bg(pattern_slash(BAD.alpha(0xa0), 1.5, 3.)));
        pieces.push(piece(from, 0.).h(px(2.)).bg(TEXT.rgb()));
    }
    let id = entry.id;
    div()
        .id(("attempt", id as usize))
        .role(Role::ListBoxOption)
        .aria_label(about.clone())
        .aria_selected(drawn.shown)
        .absolute()
        .cursor_pointer()
        .when(drawn.faded, |s| s.opacity(0.3))
        .when(drawn.shown, |s| s.bg(POPUP_HOVER.rgb()))
        .hover(|s| s.bg(POPUP_HOVER.rgb()))
        .children(pieces)
        .when(drawn.best, |s| {
            s.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(relative(total))
                    .flex()
                    .justify_center()
                    .child(icon("star").size(dp(11.)).text_color(GOOD.rgb())),
            )
        })
        .tooltip(move |window, cx| {
            gpui::component::tooltip::Tooltip::new(about.clone()).build(window, cx)
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            this.action(Action::Fights(Edit::Open(id)), window, cx);
        }))
}

fn tooltip(book: &Book, entry: &Entry, act_name: &impl Fn(BossAct) -> String) -> String {
    let mut parts = vec![format!("#{} · {}", entry.number, result(entry))];
    let time = clock(entry.time());
    let mut failed = None;
    if let (Some(fatal), Some(after)) = (entry.fatal, entry.summary.failed_after) {
        parts.push(format!(
            "{} at {}",
            fatal_name(fatal, act_name),
            clock(after)
        ));
        failed = Some(clock(after));
    }
    // Most fail at the very end.
    if failed.as_ref() != Some(&time) {
        parts.push(time);
    }
    if let Some(left) = entry.summary.boss_left.filter(|left| *left > 0.) {
        parts.push(format!("boss at {}", percent(left)));
    }
    parts.extend(categories::broken_names(book, entry));
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::{Bar, Chart, Entry, Measure, Mode, Period, Span, Ticks, Widths};
    use super::{bar, counted, fight_at, visible};
    use std::sync::Arc;
    use veyveytool_core::fights::book::{Blame, Story};
    use veyveytool_core::fights::summary::Summary;
    use veyveytool_fights::attempt::{Cause, Phase, Verdict};

    const SECOND: Ticks = 10_000_000;

    fn entry(mode: Mode, killed: bool, failed: Option<Ticks>) -> Entry {
        let phase = |place, began, length| Phase {
            place,
            began: began * SECOND,
            length: length * SECOND,
        };
        let verdict = Verdict {
            killed,
            failed: failed.map(|at| (at * SECOND, Cause::Death)),
            kill_time: killed.then_some(90 * SECOND),
            over: 110 * SECOND,
        };
        Entry {
            id: 1,
            number: 1,
            mode,
            category: 1,
            began_at: 0,
            phases: vec![phase(0, 10, 60), phase(1, 75, 30)],
            summary: Summary {
                outcome: verdict.outcome(),
                verdict,
                start: 10 * SECOND,
                length: 95 * SECOND,
                failed_after: failed.map(|at| (at - 10) * SECOND),
                boss_left: Some(if killed { 0. } else { 0.25 }),
                boss_left_failed: failed.map(|_| 0.75),
                hits: 0,
            },
            fatal: None,
            blame: Blame::default(),
            hits: 0,
            story: Arc::new(Story::default()),
            strokes: Arc::default(),
            is_unmeasured: false,
            movement: None,
        }
    }

    #[test]
    fn a_bar_tells_what_came_before_failing_from_what_came_after() {
        let top = 120 * SECOND;
        let failed = entry(Mode::Attempt, false, Some(40));
        let of = |entry: &Entry, measure| {
            let Bar { solid, after } = bar(entry, measure, top);
            (solid, after)
        };
        assert_eq!(of(&failed, Measure::Health), (vec![0.25], 0.5));
        // 30 of 95 seconds, since the first ten had no health bar.
        let (solid, after) = of(&failed, Measure::Time);
        assert_eq!(solid, [0.25]);
        assert!((after - 65. / 120.).abs() < 1e-6);
        let killed = entry(Mode::Attempt, true, None);
        assert_eq!(of(&killed, Measure::Health), (vec![1.], 0.));
        // Without the five seconds of the cutscene.
        assert_eq!(of(&killed, Measure::Time), (vec![0.5, 0.25], 0.));
    }

    #[test]
    fn the_last_ten_are_attempts_with_the_practice_between_them() {
        let mut entries = vec![entry(Mode::Attempt, false, None); 12];
        entries.insert(5, entry(Mode::Practice, false, None));
        let days = vec![jiff::civil::Date::default(); 13];
        let shown = [true; 13];
        let counts = counted(&entries, &shown, &days, Period::Last);
        assert_eq!(counts.iter().position(|counts| *counts), Some(2));
        assert_eq!(counts.iter().filter(|counts| **counts).count(), 11);
        let few = counted(&entries[..3], &shown[..3], &days[..3], Period::Last);
        assert_eq!(few, [true; 3]);
        // An attempt in another category is none of the ten.
        let mut shown = shown;
        shown[12] = false;
        let counts = counted(&entries, &shown, &days, Period::Last);
        assert_eq!(counts.iter().position(|counts| *counts), Some(1));
        assert!(!counts[12]);
    }

    #[test]
    fn a_range_has_both_of_its_ends_and_no_other_category() {
        let mut entries = vec![entry(Mode::Attempt, false, None); 5];
        for (place, entry) in entries.iter_mut().enumerate() {
            // The clock was set back once, and two fights began at the same time.
            entry.id = [7, 1, 2, 3, 4][place];
            entry.began_at = [10, 20, 20, 30, 40][place];
        }
        let days = [jiff::civil::Date::default(); 5];
        let between = |shown: &[bool; 5], first, last| {
            counted(&entries, shown, &days, Period::Between(first, last))
        };
        let all = [true; 5];
        assert_eq!(
            between(&all, (20, 2), (30, 3)),
            [false, false, true, true, false]
        );
        let shown = [true, true, false, true, true];
        assert_eq!(
            between(&shown, (10, 7), (20, 2)),
            [true, true, false, false, false]
        );
    }

    #[test]
    fn dragging_past_a_gap_or_an_end_finds_the_nearest_bar() {
        let bars = [0., 10., 40.].map(|at| Span { at, width: 10. });
        let bars: Vec<_> = bars.into_iter().zip([(1, 1), (2, 2), (3, 3)]).collect();
        let at = |at| fight_at(&bars, at).unwrap().0;
        assert_eq!([at(-50.), at(5.), at(12.)], [1, 1, 2]);
        assert_eq!([at(25.), at(35.), at(45.), at(900.)], [2, 3, 3, 3]);
        assert_eq!(fight_at(&[], 5.), None);
    }

    #[test]
    fn bars_shrink_to_fit_but_stay_clickable() {
        let few = Widths::new(800., 3, 0, 1);
        assert_eq!(few.attempt, 16.);
        let some = Widths::new(800., 40, 60, 5);
        let used = 40. * some.attempt + 60. * some.practice + 100. * some.gap;
        assert!(some.attempt < 16. && used <= 800. - 4. * Widths::DAY + 0.01);
        assert_eq!(Widths::new(800., 900, 900, 30).attempt, 8.);
    }

    #[test]
    fn days_with_few_fights_have_room_for_their_names() {
        let day = |day| jiff::civil::date(2026, 12, day);
        let entries =
            [Mode::Practice, Mode::Practice, Mode::Attempt].map(|mode| entry(mode, false, None));
        let entries = entries.each_ref();
        let chart = Chart::new(&entries, &[day(3), day(4), day(4)], day(4), 800.);
        assert_eq!(chart.names, ["Dec 3", "Today"]);
        let [first, second] = chart.days[..] else {
            panic!("{:?}", chart.days);
        };
        assert!(first.width >= 5. * Widths::LETTER);
        assert_eq!(second.at, first.at + first.width + Widths::DAY);
        assert_eq!(chart.bars[1].at, second.at);
        assert_eq!(chart.bars[2].at, second.at + chart.bars[1].width);
    }

    #[test]
    fn only_bars_that_can_be_seen_are_drawn() {
        let spans: Vec<Span> = (0..10)
            .map(|at| Span {
                at: at as f32 * 10.,
                width: 10.,
            })
            .collect();
        assert_eq!(visible(&spans, 25., 44.), 2..5);
        assert_eq!(visible(&spans, 0., 500.), 0..10);
        assert_eq!(visible(&[], 0., 500.), 0..0);
    }
}
