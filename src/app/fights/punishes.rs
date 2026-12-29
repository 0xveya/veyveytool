//! How long the openings after an attack are, and what the player did with them.
use super::*;
use attacks::seconds;
use gpui::component::{ElementExt as _, menu::DropdownMenu as _};
use serde::{Deserialize, Serialize};
use std::rc::Rc;
use strats::{Moment, Spot};
use veyveytool_core::fights::{
    attacks::{Attack, Attacks, Openings, Part, PartId, Which},
    choices::{Decided, What},
    punishes::{Key, Row},
    weapons,
};
use veyveytool_fights::{
    lengths::{Lengths, Usual},
    openings::Kind,
    punishes::Place,
    share::{FEWEST, Share},
};

/// The names of the lanes in the timeline, and how high a lane is.
const LANES: f32 = 58.;
const LANE: f32 = 21.;
const BAR: f32 = 17.;
/// Missed openings in the menu.
const MISSED: usize = 20;

/// What a table of punishes can be sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::app) enum Column {
    Name,
    Where,
    Landed,
    #[default]
    Damage,
    Stance,
    Rate,
    Hit,
    Chose,
}

/// The columns with their names, widths and what a tooltip says about them.
const COLUMNS: [(Column, &str, f32, &str); 8] = [
    (Column::Name, "Punish", 0., ""),
    (Column::Where, "Where", 76., ""),
    (Column::Landed, "Landed", 62., ""),
    (Column::Damage, "Damage", 70., "Average, misses count as 0"),
    (Column::Stance, "Stance", 62., "Average stance damage"),
    (
        Column::Rate,
        "Per second",
        84.,
        "Damage per second, from the start of the attack until you are free",
    ),
    (Column::Hit, "Hit you", 64., ""),
    (
        Column::Chose,
        "Boss chose",
        84.,
        "How often the boss chose what to do during it, so that it could have gone differently",
    ),
];

/// The order of a table of punishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::app) struct Order {
    pub column: Column,
    pub down: bool,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            column: Column::Damage,
            down: true,
        }
    }
}

impl Order {
    /// After a click on the name of a column.
    fn clicked(self, column: Column) -> Self {
        Self {
            column,
            down: match self.column == column {
                true => !self.down,
                // Words begin with A, numbers with the largest.
                false => !matches!(column, Column::Name | Column::Where),
            },
        }
    }

    fn sort(self, rows: &mut [Row], parts: &[Part]) {
        rows.sort_by(|a, b| {
            let order = match self.column {
                Column::Name => a.key.moves.name().cmp(&b.key.moves.name()),
                Column::Where => {
                    let place = |row: &Row| (numbers(row.key.place, parts), row.key.parts);
                    place(a).cmp(&place(b))
                }
                Column::Landed => a.landed.some.cmp(&b.landed.some),
                Column::Damage => a.damage.total_cmp(&b.damage),
                Column::Stance => a.stance.total_cmp(&b.stance),
                Column::Rate => {
                    let rate = |row: &Row| row.rate().unwrap_or(-1.);
                    rate(a).total_cmp(&rate(b))
                }
                Column::Hit => {
                    let share = |row: &Row| row.hit.some as f32 / row.hit.all.max(1) as f32;
                    share(a).total_cmp(&share(b))
                }
                Column::Chose => {
                    let share = |row: &Row| match row.chosen.times {
                        Share { all: 0, .. } => -1.,
                        times => times.some as f32 / times.all as f32,
                    };
                    share(a).total_cmp(&share(b))
                }
            };
            let order = if self.down { order.reverse() } else { order };
            order.then_with(|| a.key.cmp(&b.key))
        });
    }
}

/// The same with the numbers of the parts, as they are shown.
fn numbers(place: Place<PartId>, parts: &[Part]) -> Place {
    let number = |id| parts.iter().position(|part| part.id == id).unwrap_or(0) + 1;
    match place.map(number) {
        // They can usually come in another order than they did this time.
        Place::During(first, last) => Place::During(first.min(last), first.max(last)),
        place => place,
    }
}

/// When a punish is, next to the parts of the attack.
fn place_name(key: &Key, parts: &[Part], all: bool) -> String {
    match numbers(key.place, parts) {
        Place::Before(part) => format!("before part {part}"),
        Place::During(first, last) if first == last => format!("part {first}"),
        Place::During(first, last) => format!("parts {first}–{last}"),
        // There is nothing that it could be after.
        Place::After if key.parts == 0 => "–".into(),
        Place::After if all => format!("after {}", attacks::parts_name(key.parts, key.parts)),
        Place::After => "after".into(),
    }
}

/// What a kind of opening is called. `None` when one of its parts isn't shown.
fn kind_name(kind: Kind<PartId>, parts: &[Part]) -> Option<String> {
    let number = |id| Some(parts.iter().position(|part| part.id == id)? + 1);
    Some(match kind {
        Kind::After => "After".into(),
        Kind::Between(before, after) => {
            format!("Between {} and {}", number(before)?, number(after)?)
        }
        Kind::Through(first, last) => {
            // They can usually come in another order than they did this time.
            let (first, last) = (number(first)?, number(last)?);
            match (first.min(last), first.max(last)) {
                (first, last) if first == last => format!("Through {first}"),
                (first, last) => format!("Through {first}–{last}"),
            }
        }
        Kind::BlindSpot(side) => {
            format!("Blind spot {}", behavior::side_name(side).to_lowercase())
        }
        Kind::StanceBreak => "Stance break".into(),
    })
}

/// How a punish fits into the attack: well, barely or not at all.
fn fit(
    row: &Row,
    parts: &[Part],
    lengths: &Lengths,
    possible: Option<Ticks>,
) -> Option<(u32, String)> {
    let end = row.end()?;
    let apart = |one: Ticks, other: Ticks| seconds(one.abs_diff(other));
    Some(match numbers(row.key.place, parts) {
        Place::During(first, _) => (WARNING.get(), format!("overlaps part {first}")),
        Place::Before(next) => {
            let from = parts.get(next - 1)?.at;
            let text = match end <= from {
                true => format!("ends {} before part {next}", apart(from, end)),
                false => format!("ends {} after part {next} comes", apart(from, end)),
            };
            (if end <= from { GOOD.get() } else { BAD.get() }, text)
        }
        Place::After => {
            let from = parts.iter().map(|part| part.until).max()?;
            let takes = end.saturating_sub(from);
            let inside = |length: Ticks| takes <= length;
            match (lengths.shortest(), lengths.usual()) {
                (Some(shortest), _) if inside(shortest) => (
                    GOOD.get(),
                    format!(
                        "ends {} inside the shortest opening",
                        apart(shortest, takes)
                    ),
                ),
                (Some(shortest), Some(usual)) if inside(usual.ticks()) => (
                    WARNING.get(),
                    format!(
                        "ends {} past the shortest opening, {} inside the usual",
                        apart(shortest, takes),
                        apart(usual.ticks(), takes)
                    ),
                ),
                (None, Some(usual)) if inside(usual.ticks()) => (
                    GOOD.get(),
                    format!(
                        "ends {} inside the usual opening",
                        apart(usual.ticks(), takes)
                    ),
                ),
                (_, Some(Usual::Is(usual))) => (
                    BAD.get(),
                    format!("ends {} past the usual opening", apart(usual, takes)),
                ),
                // They would have been longer, but nobody knows how much.
                (_, Some(Usual::AtLeast(usual))) => (
                    MUTED.get(),
                    format!(
                        "ends {} after the openings were cut short",
                        apart(usual, takes)
                    ),
                ),
                (_, None) => {
                    let possible = possible?;
                    let apart = apart(possible, takes);
                    match inside(possible) {
                        true => (
                            GOOD.get(),
                            format!("ends {apart} inside the shortest possible opening"),
                        ),
                        false => (
                            WARNING.get(),
                            format!("ends {apart} past the shortest possible opening"),
                        ),
                    }
                }
            }
        }
    })
}

/// A punish as it usually goes.
fn did(row: &Row) -> Did {
    Did {
        name: row.key.moves.name(),
        from: row.start,
        until: row.end().unwrap_or(row.start),
        busy: row.measured.until_free().map(|free| row.start + free),
        is_attack: true,
    }
}

/// The rows as they are listed: those that say something, and those that were only
/// tried a few times.
struct Listed {
    often: Vec<Row>,
    few: Vec<Row>,
    /// Whether those are listed too.
    open: bool,
    /// Whether they are done with different weapons, or with one that is held
    /// differently. Otherwise only the tooltips name it.
    several: bool,
}

impl Listed {
    fn shown(&self) -> impl Iterator<Item = &Row> {
        self.often
            .iter()
            .chain(self.few.iter().filter(|_| self.open))
    }
}

/// The openings of one kind as they are shown.
struct Shown<'a> {
    openings: &'a Openings,
    /// The lengths of those of them in question.
    lengths: &'a Lengths,
    /// How short they can get at least, going by the game's files.
    possible: Option<Ticks>,
    /// Whether those are in question in which the player waited.
    is_waited: bool,
}

/// What there is on a timeline, all counted from when the attack began.
#[derive(Default)]
pub(super) struct Clock {
    /// From when until when each part can hit.
    pub parts: Vec<(Ticks, Ticks)>,
    /// When the opening begins, if that isn't right after the last part.
    pub opens: Option<Ticks>,
    /// How long the opening is at least, and usually. For a single attack it is as
    /// long as it was.
    pub shortest: Option<Ticks>,
    pub usual: Option<Usual>,
    pub is_one: bool,
    /// When the openings between two parts begin, and how long they usually are.
    pub gaps: Vec<(Ticks, Usual)>,
    pub you: Vec<Did>,
}

/// Something the player does on a timeline.
pub(super) struct Did {
    pub name: String,
    pub from: Ticks,
    pub until: Ticks,
    /// Until when they aren't free to do anything, if that is longer.
    pub busy: Option<Ticks>,
    pub is_attack: bool,
}

impl FightsState {
    /// What the bosses decided in each fight, as far as that was worked out.
    pub(super) fn decided(&self) -> &HashMap<i64, Decided> {
        #[cfg(feature = "inspector")]
        {
            &self.choices.decided
        }
        #[cfg(not(feature = "inspector"))]
        {
            static NOTHING: std::sync::LazyLock<HashMap<i64, Decided>> =
                std::sync::LazyLock::new(HashMap::new);
            &NOTHING
        }
    }

    fn listed_punishes(&self, list: &Attacks, attack: &Attack, parts: &[Part]) -> Listed {
        let which = self.shown_uses(attack);
        let mut rows = attack.punishes(which, &list.measured, self.decided());
        let mut held = rows.iter().map(|row| row.key.moves.wielded);
        let first = held.next();
        let several = held.any(|wielded| Some(wielded) != first);
        self.order().sort(&mut rows, parts);
        let (often, few): (Vec<_>, Vec<_>) =
            rows.into_iter().partition(|row| row.landed.all >= FEWEST);
        Listed {
            open: self.few || often.is_empty(),
            often,
            few,
            several,
        }
    }

    /// Goes to the next punish in the list. Says whether the key does that.
    pub(super) fn step_punish(&mut self, key: &str) -> bool {
        let by = match key {
            "up" => -1,
            "down" => 1,
            _ => return false,
        };
        let Some((list, attack)) = self.form().zip(self.attack()) else {
            return false;
        };
        let (parts, _) = attack.shown_threats(self.shown_uses(attack), &list.form);
        let listed = self.listed_punishes(list, attack, &parts);
        let keys: Vec<&Key> = listed.shown().map(|row| &row.key).collect();
        let now = keys
            .iter()
            .position(|key| Some(*key) == self.punish.as_ref());
        let next = now.unwrap_or(0).saturating_add_signed(by);
        if let Some(key) = keys.get(next.min(keys.len().saturating_sub(1))) {
            self.punish = Some((*key).clone());
        }
        true
    }
}

/// How many centimetres an attack has to miss by to count as harmless.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::app) struct Gap(pub u8);

impl Default for Gap {
    fn default() -> Self {
        Self(20)
    }
}

impl Gap {
    const STEP: u8 = 5;
    const MOST: u8 = 100;

    fn less(self) -> Option<Self> {
        self.0.checked_sub(Self::STEP).map(Self)
    }

    fn more(self) -> Option<Self> {
        let more = self.0 + Self::STEP;
        (more <= Self::MOST).then_some(Self(more))
    }
}

impl Desktop {
    pub(super) fn punishes_view(
        &mut self,
        context: FeatureContext,
        list: &Attacks,
        attack: &Attack,
        parts: &[Part],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let which = self.fights.shown_uses(attack);
        let listed = self.fights.listed_punishes(list, attack, parts);
        let kinds: Vec<(Openings, String)> = (attack.kinds(which, parts, list.fastest))
            .into_iter()
            .filter_map(|openings| {
                let name = kind_name(openings.kind, parts)?;
                Some((openings, name))
            })
            .collect();
        let after = attack.openings(which, Kind::After);
        let shown = kinds
            .iter()
            .find(|(openings, _)| Some(openings.kind) == self.fights.opening)
            .or(kinds.first())
            .map_or(&after, |(openings, _)| openings);
        let is_after = shown.kind == Kind::After;
        // Whoever only ever did one of both wants to see that.
        let is_waited = |openings: &Openings| match self.fights.waited {
            _ if openings.waited.is_empty() => false,
            _ if openings.attacked.is_empty() => true,
            is_waited => is_waited,
        };
        let some = |openings: &Openings| match is_waited(openings) {
            true => openings.waited.clone(),
            false => openings.attacked.clone(),
        };
        let afterwards = some(&after);
        let lengths = match is_after {
            true => afterwards.clone(),
            false => some(shown),
        };
        let is_waited = is_waited(shown);
        let possible = attack.shortest_possible(which, &list.form);
        let strip = Shown {
            openings: shown,
            lengths: &lengths,
            possible: possible.filter(|_| is_after),
            is_waited,
        };
        let strip = self.openings_strip(attack, which, &strip, cx);
        let kind = shown.kind;
        let choices = kinds.iter().map(|(openings, name)| {
            let kind_ = openings.kind;
            (name.clone(), kind_ == kind, Edit::Opening(kind_))
        });
        let choices: Vec<_> = choices.collect();
        let kind_choice = (kinds.len() > 1 || !is_after).then(|| self.kind_choice(choices, cx));
        let chosen = listed
            .shown()
            .find(|row| Some(&row.key) == self.fights.punish.as_ref())
            .or_else(|| listed.shown().next())
            .cloned();
        let timeline = (attack.has_one_clock(which) && !parts.is_empty()).then(|| {
            let fits = chosen.as_ref().and_then(|row| {
                let (color, text) = fit(row, parts, &afterwards, possible)?;
                Some(
                    row_of_text(row.key.moves.name(), text, color)
                        .flex_wrap()
                        .gap_x(dp(6.)),
                )
            });
            let star = chosen.as_ref().and_then(|row| {
                let (used, at) = attack.best(which, &row.key)?;
                let used = &attack.uses[used];
                let book = self.fights.book.as_ref()?;
                let moment = Moment {
                    fight: book.entries.get(used.entry)?.id,
                    place: used.place,
                    punish: Some(at),
                };
                let moves = row.key.moves.name();
                let name = match place_name(&row.key, parts, false).as_str() {
                    "after" => format!("{moves} after {{act}}"),
                    "–" => format!("{moves}, {{act}}"),
                    place => format!("{moves}, {{act}} {place}"),
                };
                self.star(&self.saved(), (Spot::Punish, moment), name, cx)
            });
            let head = (fits.is_some() || star.is_some()).then(|| {
                row()
                    .items_start()
                    .gap_2()
                    .child(div().flex_1().min_w_0().children(fits))
                    .children(star)
            });
            let gaps = kinds.iter().filter_map(|(openings, _)| {
                let Kind::Between(before, _) = openings.kind else {
                    return None;
                };
                let before = parts.iter().find(|part| part.id == before)?;
                Some((before.until, openings.all.usual()?))
            });
            column()
                .flex_shrink_0()
                .px(dp(10.))
                .py(dp(6.))
                .gap(dp(4.))
                .rounded_md()
                .bg(SURFACE.rgb())
                .children(head)
                .child(self.timeline(
                    "fights-timeline",
                    &Clock {
                        parts: parts.iter().map(|part| (part.at, part.until)).collect(),
                        opens: None,
                        shortest: afterwards.shortest(),
                        usual: afterwards.usual().or(possible.map(Usual::Is)),
                        is_one: false,
                        gaps: gaps.collect(),
                        you: chosen.iter().map(did).collect(),
                    },
                ))
        });
        let gap = (attack.has_distances()).then(|| self.gap_setting(cx).justify_end());
        let names = (
            &self.act_names(context, list.param) as &dyn Fn(u8) -> String,
            &self.attack_names(context, list.param),
        );
        let table = match listed.often.is_empty() && listed.few.is_empty() {
            true => muted("Nothing tried yet").into_any_element(),
            false => self
                .punish_table(&listed, chosen.as_ref(), parts, which, names, cx)
                .into_any_element(),
        };
        div()
            .id("fights-punishes")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                column()
                    .px_3()
                    .pb_3()
                    .gap_2()
                    .children(kind_choice)
                    .children(strip)
                    .children(timeline)
                    .children(gap)
                    .child(table),
            )
            .into_any_element()
    }

    /// How much room an attack has to leave.
    fn gap_setting(&self, cx: &Context<Self>) -> Div {
        let now = self.fights.smallest_gap;
        let step = |id: &'static str, name: &'static str, tip: &'static str, to: Option<Gap>| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon(name).size(dp(14.)))
                .accessibility_label(tip)
                .disabled(to.is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(to) = to {
                        this.action(Action::Fights(Edit::SmallestGap(to)), window, cx);
                    }
                }))
        };
        row()
            .flex_shrink_0()
            .gap(dp(4.))
            .child(muted("Smallest gap").text_size(dp(12.)))
            .child(step("gap-less", "remove", "Smaller gap", now.less()))
            .child(
                label(format!("{} cm", now.0))
                    .text_size(dp(13.))
                    .w(dp(48.))
                    .text_center(),
            )
            .child(step("gap-more", "add", "Larger gap", now.more()))
    }

    /// How long openings of one kind are, and what came of them.
    fn openings_strip(
        &self,
        attack: &Attack,
        which: Which,
        shown: &Shown,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let (openings, is_waited) = (shown.openings, shown.is_waited);
        let fact = |name: String, value: AnyElement| {
            column()
                .flex_shrink_0()
                .gap(dp(1.))
                .child(muted(name).text_size(dp(11.)).line_height(dp(14.)))
                .child(
                    div()
                        .text_size(dp(13.))
                        .line_height(dp(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(value),
                )
        };
        let text = |text: String| label(text).into_any_element();
        let mut facts = Vec::new();
        if let Some(usual) = shown.lengths.usual() {
            let name = match usual {
                Usual::Is(_) => "Usual",
                Usual::AtLeast(_) => "Usual, at least",
            };
            facts.push(fact(name.into(), text(seconds(usual.ticks()))));
        }
        if let Some(shortest) = shown.lengths.shortest() {
            let name = format!("Shortest of {}", shown.lengths.whole());
            facts.push(fact(name, text(seconds(shortest))));
        }
        if let Some(possible) = shown.possible {
            facts.push(fact("Shortest possible".into(), text(seconds(possible))));
        }
        if openings.damage > 0. && !is_waited {
            let value = text(format!("{:.0}", openings.damage));
            facts.push(fact("Average damage".into(), value));
        }
        if let Kind::BlindSpot(side) = openings.kind {
            let side = behavior::side_name(side);
            let place = format!("{side}, {}", behavior::ring_name(0));
            facts.push(fact("Where".into(), text(place)));
        }
        if openings.kind == Kind::After && !openings.all.is_empty() {
            let missed = attack.missed(which);
            let value = format!("{} of {}", missed.len(), openings.all.len());
            let value = match missed.is_empty() {
                true => text(value),
                false => self
                    .missed_menu(attack, &missed, value, cx)
                    .into_any_element(),
            };
            facts.push(fact("Missed".into(), value));
        }
        let both = !openings.attacked.is_empty() && !openings.waited.is_empty();
        let choice = both.then(|| {
            self.segments(
                "fights-attacked",
                [
                    ("You attacked", !is_waited, Edit::Waited(false)),
                    ("You waited", is_waited, Edit::Waited(true)),
                ],
                cx,
            )
        });
        (!facts.is_empty()).then(|| {
            row()
                .flex_shrink_0()
                .flex_wrap()
                .px(dp(10.))
                .py(dp(6.))
                .gap_x_4()
                .gap_y_1()
                .items_start()
                .rounded_md()
                .bg(SURFACE.rgb())
                .children(facts)
                .child(div().flex_1())
                .children(choice)
        })
    }

    /// Switches between the kinds of openings.
    fn kind_choice(&mut self, choices: Vec<(String, bool, Edit)>, cx: &Context<Self>) -> Div {
        const ID: &str = "fights-opening";
        let bounds = self.ui.bounds.entry(ID.into()).or_default().clone();
        let fits = forms::width(&choices) <= scale::units(bounds.get().size.width);
        row()
            .flex_shrink_0()
            .on_prepaint(move |now, window, _| {
                if bounds.replace(now).size.width != now.size.width {
                    window.request_animation_frame();
                }
            })
            .child(match fits {
                true => self.segments(ID, choices, cx).into_any_element(),
                false => self.choice_menu(ID, "Opening", choices, cx),
            })
    }

    /// The openings in which the player could have attacked, newest first.
    fn missed_menu(
        &self,
        attack: &Attack,
        missed: &[usize],
        value: String,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let book = self.fights.book.clone();
        let fights: Vec<(String, Edit)> = missed
            .iter()
            .rev()
            .take(MISSED)
            .filter_map(|place| {
                let used = attack.uses.get(*place)?;
                let entry = book.as_ref()?.entries.get(used.entry)?;
                let opening = used.after()?.opening;
                let until = used.until.unwrap_or(opening.until).min(opening.until);
                let name = format!(
                    "{}, {} · {}",
                    dodges::fight_name(entry),
                    clock(entry.played(opening.from)),
                    seconds(until.saturating_sub(opening.from))
                );
                Some((name, Edit::OpenAt(entry.id, used.place)))
            })
            .collect();
        let desktop = cx.entity();
        Button::new("fights-missed")
            .link()
            .xsmall()
            .h(dp(18.))
            .label(value)
            .accessibility_label("Missed openings")
            .dropdown_menu(move |mut menu, _, _| {
                for (name, edit) in &fights {
                    let action = Action::Fights(edit.clone());
                    menu = menu.item(Desktop::menu_action(&desktop, name.clone(), action));
                }
                menu.scrollable(true).max_h(dp(320.))
            })
    }

    /// The parts of the attack, the opening after them, and what the player does.
    pub(super) fn timeline(&mut self, id: &'static str, clock: &Clock) -> Div {
        /// Beside the bar of the opening, for how long it usually is.
        const ROOM: f32 = 94.;
        /// How wide a second needs to be for its number, and a letter of a name.
        const SECOND: f32 = 30.;
        const LETTER: f32 = 6.2;
        const AXIS: f32 = 14.;
        let bounds = self.ui.bounds.entry(id.into()).or_default().clone();
        let &Clock {
            ref parts,
            opens,
            shortest,
            usual,
            is_one,
            ref gaps,
            ref you,
        } = clock;
        let width = scale::units(bounds.get().size.width) - LANES;
        let time = |ticks: Ticks| ticks as f32 / 1e7;
        let end = parts.iter().map(|part| part.1).max().unwrap_or(0);
        let end = opens.unwrap_or(end);
        let mut last = time(end + usual.map(Usual::ticks).or(shortest).unwrap_or(0));
        let room = if is_one { 8. } else { ROOM };
        let mut scale = (width - room) / last;
        if let Some(until) = you.iter().map(|did| did.busy.unwrap_or(did.until)).max() {
            last = last.max(time(until));
            scale = scale.min((width - 8.) / last);
        }
        let scale = scale.clamp(1., 150.);
        let x = |ticks: Ticks| LANES + time(ticks) * scale;
        let bar = |lane: usize, from: Ticks, until: Ticks, color: u32| {
            div()
                .absolute()
                .top(dp(lane as f32 * LANE + 2.))
                .h(dp(BAR))
                .left(dp(x(from)))
                .w(dp((x(until) - x(from)).max(3.)))
                .rounded(dp(3.))
                .bg(rgba((color << 8) | 0x55))
                .border_1()
                .border_color(rgba((color << 8) | 0xb0))
                .text_size(dp(11.))
                .line_height(dp(BAR - 2.))
                .whitespace_nowrap()
        };
        let line = |at: Ticks, from: f32| {
            div()
                .absolute()
                .left(dp(x(at)))
                .top(dp(from * LANE))
                .h(dp((3. - from) * LANE))
                .w(px(1.))
        };
        let lanes = [
            ("Boss", BOSS.get()),
            ("Opening", GOOD.get()),
            ("You", YOU.get()),
        ];
        let names = lanes.into_iter().enumerate().map(|(lane, (name, color))| {
            label(name)
                .absolute()
                .left_0()
                .top(dp(lane as f32 * LANE))
                .text_size(dp(11.5))
                .line_height(dp(LANE))
                .text_color(rgb(color))
        });
        let every = (SECOND / scale).ceil() as usize;
        let ticks = (0..=((width / scale).max(0.) as usize)).map(|second| {
            let left = LANES + second as f32 * scale;
            div()
                .absolute()
                .left(dp(left))
                .top_0()
                .bottom_0()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .h(dp(3. * LANE))
                        .w(px(1.))
                        .bg(DIVIDER.rgb()),
                )
                .children(
                    (second % every == 0 && left < LANES + width - 14.).then(|| {
                        div()
                            .absolute()
                            .bottom_0()
                            .left(dp(3.))
                            .text_size(dp(11.))
                            .line_height(dp(AXIS))
                            .text_color(FAINT.rgb())
                            .whitespace_nowrap()
                            .child(format!("{second} s"))
                    }),
                )
        });
        let boss = parts.iter().enumerate().map(|(place, &(at, until))| {
            let wide = |from: Ticks, until: Ticks| time(until.saturating_sub(from)) * scale;
            let number = div().child((place + 1).to_string());
            // Beside a bar too narrow for it, as long as no other part is there.
            let before = place.checked_sub(1).map_or(0, |place| parts[place].1);
            let number = if wide(at, until) >= 11. {
                Some(number)
            } else if wide(before, at) >= 20. {
                Some(number.absolute().right_full().pr(dp(2.)))
            } else if parts
                .get(place + 1)
                .is_none_or(|next| wide(until, next.0) >= 20.)
            {
                Some(number.absolute().left_full().pl(dp(2.)))
            } else {
                None
            };
            bar(0, at, until, BOSS.get()).text_center().children(number)
        });
        let gaps = gaps.iter().map(|&(from, usual)| {
            let name = attacks::usual_name(usual);
            let fits = name.chars().count() as f32 * LETTER + 8. <= time(usual.ticks()) * scale;
            bar(1, from, from + usual.ticks(), GOOD.get())
                .text_center()
                .children(fits.then_some(name))
        });
        let mut openings: Vec<Div> = gaps.collect();
        let longer = |usual: &Usual| shortest.is_none_or(|least| usual.ticks() > least);
        if let Some(known) = usual.filter(longer) {
            let usual = known.ticks();
            openings.push(bar(1, end, end + usual, GOOD.get()).bg(GOOD.alpha(0x1c)));
            openings.push(
                div()
                    .absolute()
                    .top(dp(LANE + 2.))
                    .left(dp(x(end + usual) + 6.))
                    .text_size(dp(11.))
                    .line_height(dp(BAR))
                    .whitespace_nowrap()
                    .text_color(GOOD.rgb())
                    .child(match shortest {
                        Some(_) => format!("{} usual", attacks::usual_name(known)),
                        None => attacks::usual_name(known),
                    }),
            );
        }
        if let Some(shortest) = shortest {
            let wide = time(shortest) * scale;
            openings.push(
                bar(1, end, end + shortest, GOOD.get())
                    .pl(dp(5.))
                    .overflow_hidden()
                    .children((wide > 44.).then(|| match wide > 94. && !is_one {
                        true => format!("{} shortest", seconds(shortest)),
                        false => seconds(shortest),
                    })),
            );
            openings.push(line(end + shortest, 1.).bg(GOOD.alpha(0x90)));
        }
        let you = you.iter().enumerate().flat_map(|(place, did)| {
            let busy = did.busy.filter(|busy| *busy > did.until);
            let rest = busy.map(|busy| bar(2, did.from, busy, YOU.get()).bg(YOU.alpha(0x1c)));
            let color = if did.is_attack {
                YOU.get()
            } else {
                MUTED.get()
            };
            let name = SharedString::from(did.name.clone());
            let about = name.clone();
            // Its beginning alone could be any of them.
            let wide = time(did.until.saturating_sub(did.from)) * scale;
            let fits = did.is_attack || name.chars().count() as f32 * LETTER + 8. <= wide;
            let main = bar(2, did.from, did.until, color)
                .pl(dp(5.))
                .overflow_hidden()
                .children(fits.then_some(name))
                .id((id, place))
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(about.clone()).build(window, cx)
                });
            let rest = rest.map(IntoElement::into_any_element);
            rest.into_iter().chain([main.into_any_element()])
        });
        div()
            .w_full()
            .h(dp(3. * LANE + AXIS))
            .relative()
            .overflow_hidden()
            .on_prepaint(move |now, window, _| {
                if bounds.replace(now).size.width != now.size.width {
                    window.request_animation_frame();
                }
            })
            .children(names)
            .when(width > 0., |s| {
                s.children(ticks)
                    .child(line(end, 0.).bg(POPUP_HOVER.rgb()))
                    .children(boss)
                    .children(openings)
                    .children(you)
            })
    }

    fn punish_table(
        &self,
        listed: &Listed,
        chosen: Option<&Row>,
        parts: &[Part],
        which: Which,
        (act_name, attack_names): (&dyn Fn(u8) -> String, &HashMap<i32, String>),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        /// The narrowest name.
        const NAME: f32 = 78.;
        let order = self.fights.order();
        let accent = ACCENT.get();
        let cell = |place: usize| {
            let (_, _, width, _) = COLUMNS[place];
            let cell = div().flex_shrink_0().whitespace_nowrap().overflow_hidden();
            match place {
                0 => cell.flex_1().min_w(dp(NAME)).truncate(),
                1 => cell.w(dp(width)),
                _ => cell.w(dp(width)).text_right(),
            }
        };
        let line = || {
            row()
                .w_full()
                .flex_shrink_0()
                .px(dp(6.))
                .h(dp(24.))
                .text_size(dp(12.5))
        };
        // What the boss chose is only known with its script.
        let is_known = (listed.often.iter().chain(&listed.few)).any(|row| row.chosen.times.all > 0);
        let has = move |place: usize| is_known || COLUMNS[place].0 != Column::Chose;
        let columns = COLUMNS.iter().enumerate().filter(|(place, _)| has(*place));
        let head = columns.map(|(place, column)| {
            let (column, name, _, about) = *column;
            let on = order.column == column;
            let arrow = match (on, order.down) {
                (false, _) => "",
                (true, true) => " ↓",
                (true, false) => " ↑",
            };
            let next = order.clicked(column);
            cell(place)
                .id(name)
                .role(Role::ColumnHeader)
                .cursor_pointer()
                .text_size(dp(12.))
                .text_color(rgb(if on { TEXT.get() } else { MUTED.get() }))
                .hover(|s| s.text_color(TEXT.rgb()))
                .child(format!("{name}{arrow}"))
                .when(!about.is_empty(), |s| {
                    s.tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(about).build(window, cx)
                    })
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::Fights(Edit::Order(next)), window, cx);
                }))
        });
        let head = line()
            .border_b_1()
            .border_color(BORDER.rgb())
            .children(head.collect::<Vec<_>>());
        let several = listed.several;
        let body = |row_: &Row| {
            let on = chosen.is_some_and(|chosen| chosen.key == row_.key);
            let key = row_.key.clone();
            let name = key.moves.name();
            let weapons = weapons::wielded_name(key.moves.wielded);
            let about = SharedString::from(format!("{name} · {weapons}"));
            let whole = |value: f32| format!("{value:.0}");
            let hits = row_.hit.some > 0 && row_.hit.all >= FEWEST;
            let share = |share: Share| format!("{} of {}", share.some, share.all);
            let values = [
                share(row_.landed),
                whole(row_.damage),
                whole(row_.stance),
                row_.rate().map_or("–".into(), whole),
                share(row_.hit),
                match row_.chosen.times {
                    Share { all: 0, .. } => "–".into(),
                    times => share(times),
                },
            ];
            // Only how long it takes was seen elsewhere.
            let elsewhere =
                |place: usize| row_.measured.elsewhere && COLUMNS[place + 2].0 == Column::Rate;
            let taken = row_.hit;
            let options: Rc<[(String, String, bool)]> = (row_.chosen.options.iter())
                .map(|one| {
                    let name = match one.what {
                        What::Act(act) => act_name(act),
                        What::Attack(attack) => attacks::attack_name(attack_names, attack),
                        What::NoAttack => "No attack".into(),
                    };
                    (name, attempts::percent(one.chance as f32), one.walks)
                })
                .collect();
            let values = values.into_iter().enumerate();
            let values = values.filter(|(place, _)| has(place + 2));
            let values = values.map(|(place, value)| {
                let options = Rc::clone(&options);
                cell(place + 2)
                    .id(("value", place))
                    .when(place == 4 && hits, |s| s.text_color(BAD.rgb()))
                    .when(place == 4 && taken.all > 0, |s| {
                        s.tooltip(move |window, cx| {
                            gpui::component::tooltip::Tooltip::new(attacks::likely_name(taken))
                                .build(window, cx)
                        })
                    })
                    .when(place == 5 && !options.is_empty(), |s| {
                        s.tooltip(move |window, cx| options_tooltip(&options, window, cx))
                    })
                    .when(elsewhere(place), |s| {
                        s.text_color(MUTED.rgb()).tooltip(|window, cx| {
                            gpui::component::tooltip::Tooltip::new("Against other bosses")
                                .build(window, cx)
                        })
                    })
                    .child(value)
            });
            line()
                .id(SharedString::from(format!("punish-{key:?}")))
                .role(Role::Row)
                .aria_label(about.clone())
                .aria_selected(on)
                .border_b_1()
                .border_color(DIVIDER.rgb())
                .cursor_pointer()
                .when(on, |s| s.bg(rgba((accent << 8) | 0x1c)))
                .when(!on, |s| s.hover(|s| s.bg(HOVER.rgb())))
                .child(
                    cell(0)
                        .id("name")
                        .tooltip(move |window, cx| {
                            gpui::component::tooltip::Tooltip::new(about.clone()).build(window, cx)
                        })
                        .child(name)
                        .children(several.then(|| {
                            gpui::div()
                                .text_color(MUTED.rgb())
                                .text_size(dp(11.5))
                                .child(weapons)
                        })),
                )
                .child(cell(1).text_color(MUTED.rgb()).child(place_name(
                    &key,
                    parts,
                    !matches!(which, Which::Version(_)),
                )))
                .children(values)
                .when(several, |s| s.h(dp(38.)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::Fights(Edit::Punish(key.clone())), window, cx);
                }))
                .into_any_element()
        };
        let few = (!listed.few.is_empty()).then(|| {
            row()
                .id("fights-few")
                .role(Role::Button)
                .aria_expanded(listed.open)
                .px(dp(6.))
                .pt_2()
                .pb_1()
                .gap_1()
                .cursor_pointer()
                .text_size(dp(12.))
                .text_color(MUTED.rgb())
                .hover(|s| s.text_color(TEXT.rgb()))
                .child(icon(if listed.open { "expand" } else { "chevron" }).size(dp(14.)))
                .child(format!("Tried a few times · {}", listed.few.len()))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.action(Action::Fights(Edit::Few), window, cx);
                }))
        });
        let often: Vec<AnyElement> = listed.often.iter().map(body).collect();
        let rare: Vec<AnyElement> = match listed.open {
            true => listed.few.iter().map(body).collect(),
            false => Vec::new(),
        };
        let columns = COLUMNS.iter().enumerate().filter(|(place, _)| has(*place));
        let width = columns.map(|(_, column)| column.2).sum::<f32>() + NAME + 12.;
        div()
            .id("fights-punish-table")
            .role(Role::Table)
            .aria_label("Punishes")
            .w_full()
            .overflow_x_scroll()
            .child(
                column()
                    .min_w(dp(width))
                    .child(head)
                    .children(often)
                    .children(few)
                    .children(rare),
            )
    }
}

/// What a boss could have chosen, with how likely each was and whether it walks up first.
fn options_tooltip(
    options: &Rc<[(String, String, bool)]>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyView {
    /// Less likely ones are added up.
    const LISTED: usize = 8;
    let options = Rc::clone(options);
    gpui::component::tooltip::Tooltip::element(move |_, _| {
        let line = |(name, chance, walks): &(String, String, bool)| {
            row()
                .justify_between()
                .gap_3()
                .text_size(dp(12.5))
                .whitespace_nowrap()
                .child(
                    row()
                        .flex_shrink_0()
                        .gap(dp(6.))
                        .child(label(name.clone()))
                        .children(walks.then(|| muted("walks up first"))),
                )
                .child(label(chance.clone()).flex_shrink_0())
        };
        let others = options.len().saturating_sub(LISTED);
        column()
            .gap(dp(2.))
            .py(dp(2.))
            .children(options.iter().take(LISTED).map(line))
            .children((others > 0).then(|| muted(format!("{others} more")).text_size(dp(12.))))
    })
    .build(window, cx)
}

fn row_of_text(name: String, text: String, color: u32) -> Div {
    row()
        .text_size(dp(12.5))
        .child(label(name).font_weight(FontWeight::SEMIBOLD))
        .child(label(text).text_color(rgb(color)))
}

#[cfg(test)]
mod tests {
    use super::{BAD, GOOD, MUTED, WARNING, fit};
    use veyveytool_core::fights::{
        attacks::{Part, PartId},
        punishes::{Key, Measured, Move, Row},
    };
    use veyveytool_fights::{Ticks, lengths::Lengths, punishes::Place, weapons::Wielded};

    const TENTH: Ticks = 1_000_000;

    /// How a punish that is over 1 s after the last part fits into openings that
    /// lasted this long, in tenths of a second.
    fn after(openings: &[(Ticks, bool)], possible: Option<Ticks>) -> u32 {
        let part = |attack, from: Ticks| Part {
            id: PartId {
                attack,
                nth: 0,
                part: 0,
            },
            animation: attack,
            at: from * TENTH,
            until: (from + 2) * TENTH,
            known: true,
            hit: Default::default(),
            far: 0,
            tries: Vec::new(),
        };
        let row = Row {
            key: Key {
                moves: Move {
                    names: vec!["R1"],
                    wielded: Wielded::Both([0; 2]),
                },
                place: Place::After,
                parts: 2,
            },
            landed: Default::default(),
            hit: Default::default(),
            damage: 0.,
            stance: 0.,
            start: 25 * TENTH,
            measured: Measured {
                dodge: Some(7 * TENTH),
                ..Measured::default()
            },
            chosen: Default::default(),
        };
        let mut lengths = Lengths::default();
        for (length, cut) in openings {
            lengths.add(length * TENTH, *cut);
        }
        let parts = [part(3000, 5), part(3001, 20)];
        let possible = possible.map(|possible| possible * TENTH);
        fit(&row, &parts, &lengths, possible).unwrap().0
    }

    #[test]
    fn a_punish_only_fails_openings_that_are_known_to_be_shorter() {
        assert_eq!(after(&[(12, false), (15, false)], None), GOOD.get());
        assert_eq!(
            after(&[(8, false), (15, false), (16, false)], None),
            WARNING.get()
        );
        assert_eq!(after(&[(5, false), (6, false)], None), BAD.get());
        // They were longer than this, but nobody knows how much.
        assert_eq!(after(&[(5, true), (6, true)], None), MUTED.get());
        assert_eq!(after(&[(12, true)], None), GOOD.get());
        assert_eq!(after(&[], Some(9)), WARNING.get());
    }
}
