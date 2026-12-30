//! What the player did to the boss after one of its attacks, and how much time that left them.
use super::*;
use gpui::component::{ElementExt as _, tooltip::Tooltip};
use std::collections::{BTreeMap, BTreeSet};
use veyveytool_core::fights::{
    attacks::{
        replies::{After, During, Following, Likely, Missed, Reply, Row, Shots, Spare},
        single::Single,
    },
    choices::{Decided, What},
    weapons,
};
use veyveytool_fights::uses::attack;

/// What the tables of an attack are about. Only one of them is there without the room for
/// both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum About {
    #[default]
    Hits,
    Punishes,
}

/// Some of the tries of an attack, each with until when what followed is of interest.
pub(in crate::app) type Tries = Vec<(During, Ticks)>;

/// The tries that these replies were in.
pub(super) fn tries_of<'a>(replies: impl IntoIterator<Item = &'a Reply>) -> Tries {
    const SECOND: f32 = 10_000_000.;
    /// After what came next could hit.
    const LONGER: Ticks = 5_000_000;
    let tries = replies.into_iter().map(|reply| {
        let next = reply.threat.map_or(0., |threat| threat.spare.max(0.));
        (reply.during, reply.free + (next * SECOND) as Ticks + LONGER)
    });
    tries.collect()
}

/// From this width on, both tables are side by side, and the punishes have this share of it.
const BOTH: f32 = 960.;
const SHARE: f32 = 0.56;

const TRIED: f32 = 42.;
const LANDED: f32 = 50.;
const CAUGHT: f32 = 50.;
const SPARE: f32 = 58.;
const LEAST: f32 = 50.;
const DAMAGE: f32 = 58.;
const STANCE: f32 = 50.;
const RATE: f32 = 74.;
/// The seconds that the bars show before and after the player is free.
const TRACK: (f32, f32) = (1., 4.);

/// What a boss is less likely to do than this isn't listed by itself.
const RARE: f64 = 0.01;

/// Which columns there is room for.
#[derive(Clone, Copy)]
struct Columns {
    /// How wide the bars are.
    bars: Option<f32>,
    damage: bool,
    stance: bool,
}

/// What a line of the table has in the columns, from the left.
#[derive(Default)]
struct Line {
    bar: Option<Div>,
    counts: [Option<Div>; 3],
    /// How much time was left usually and at least.
    spare: Option<Div>,
    did: [Option<Div>; 3],
}

impl Columns {
    fn new(width: f32) -> Self {
        Self {
            damage: width >= 400.,
            bars: (width >= 600.).then_some(width * 0.18),
            stance: width >= 720.,
        }
    }

    fn line(self, name: impl IntoElement, line: Line) -> Div {
        let cell = |width: f32, value: Option<Div>| {
            let value = value.unwrap_or_else(div);
            value
                .w(dp(width))
                .flex_shrink_0()
                .text_right()
                .whitespace_nowrap()
        };
        let [tried, landed, caught] = line.counts;
        let [damage, stance, rate] = line.did;
        let bar = line.bar.unwrap_or_else(div);
        row()
            .w_full()
            .h(dp(30.))
            .px_3()
            .gap_2()
            .flex_shrink_0()
            .text_size(dp(13.))
            .child(div().flex_1().min_w_0().child(name))
            .children(
                self.bars
                    .map(|width| bar.w(dp(width)).flex_shrink_0().h_full().relative()),
            )
            .child(cell(TRIED, tried))
            .child(cell(LANDED, landed))
            .child(cell(CAUGHT, caught))
            .child(cell(SPARE + LEAST, line.spare))
            .children(self.damage.then(|| cell(DAMAGE, damage)))
            .children(self.stance.then(|| cell(STANCE, stance)))
            .children(self.stance.then(|| cell(RATE, rate)))
    }
}

/// "1.9 s", or "−0.6 s" when that much was missing.
fn time(seconds: f32) -> String {
    let text = format!("{:.1} s", seconds.abs());
    match seconds <= -0.05 {
        true => format!("−{text}"),
        false => text,
    }
}

fn count(count: usize) -> Div {
    match count {
        0 => muted("–"),
        count => label(count.to_string()),
    }
}

/// What a boss could have done, as it is listed. Attacks go by what they are told by, see
/// [`Single::number`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Could {
    Attack(i32),
    /// One of several attacks. Nobody knows how likely each of them is.
    AnyOf(BTreeSet<i32>),
    /// An act whose attacks aren't known.
    Act(u8),
    Nothing,
}

impl Could {
    /// `acts` are those of the boss with the attacks that they can begin with, and `version`
    /// tells which version of an attack it would be.
    fn new(what: What, acts: &BTreeMap<u8, Vec<i32>>, version: impl Fn(i32) -> i32) -> Self {
        match what {
            What::Attack(number) => Self::Attack(version(number)),
            What::Act(act) => match acts.get(&act) {
                Some(all) => {
                    let numbers = all.iter().filter_map(|one| attack(*one));
                    let versions = numbers.map(version).collect();
                    Self::any_of(versions).unwrap_or(Self::Act(act))
                }
                // It walks around.
                None if !acts.is_empty() => Self::Nothing,
                None => Self::Act(act),
            },
            What::NoAttack => Self::Nothing,
        }
    }

    /// `None` without any.
    fn any_of(numbers: BTreeSet<i32>) -> Option<Self> {
        match numbers.len() {
            0 => None,
            1 => numbers.first().copied().map(Self::Attack),
            _ => Some(Self::AnyOf(numbers)),
        }
    }
}

/// How likely something was that isn't the chance of a single attack that came.
#[derive(Clone, Debug, Default, PartialEq)]
struct Share {
    chance: f64,
    /// The decisions that it is the chance of.
    what: BTreeSet<What>,
}

/// How likely each of the attacks in `next` was, and everything else that the boss could have
/// done. A chance that several attacks share isn't the one of any of them, so that each counts
/// once. `in_phase` tells which version of an attack a phase has.
fn shares(
    chances: &[Likely],
    next: &[Following],
    acts: &BTreeMap<u8, Vec<i32>>,
    in_phase: impl Fn(i32, usize) -> i32,
) -> (Vec<f64>, BTreeMap<Could, Share>) {
    let mut own = vec![0.; next.len()];
    let mut left: BTreeMap<Could, Share> = BTreeMap::new();
    let row = |number: i32| {
        let mut next = next.iter();
        next.position(|one| one.next == After::Attack(number))
    };
    for chance in chances {
        let version = |number| in_phase(number, chance.phase);
        let mut could = Could::new(chance.what, acts, version);
        let is_listed = match &could {
            Could::Attack(number) => row(*number).is_some(),
            Could::AnyOf(_) | Could::Nothing => true,
            Could::Act(_) => false,
        };
        // It can begin with something that never gets to a hit, so it is known by what came
        // after that.
        if !is_listed {
            let led = next.iter().filter(|one| one.what.contains(&chance.what));
            let led = led.filter_map(|one| match one.next {
                After::Attack(number) => Some(number),
                _ => None,
            });
            // The other version is from another phase.
            let led = led.filter(|led| attack(*led).is_none_or(|one| version(one) == *led));
            could = Could::any_of(led.collect()).unwrap_or(could);
        }
        match &could {
            Could::Attack(number) if let Some(place) = row(*number) => own[place] += chance.chance,
            _ => {
                let share = left.entry(could).or_default();
                share.chance += chance.chance;
                share.what.insert(chance.what);
            }
        }
    }
    (own, left)
}

/// "3015, 3029 or 3033".
fn either(mut names: Vec<String>) -> String {
    let last = names.pop().unwrap_or_default();
    match names.is_empty() {
        true => last,
        false => format!("{} or {last}", names.join(", ")),
    }
}

/// How often the player was caught. Red once that is about as likely as not.
fn caught_view(caught: usize, all: usize) -> Div {
    count(caught).when(caught > 0 && caught * 2 >= all, |s| s.text_color(BAD.rgb()))
}

fn pair(usual: Div, least: Div) -> Div {
    row()
        .child(usual.w(dp(SPARE)).text_right())
        .child(least.w(dp(LEAST)).text_right())
}

/// How much time is left usually and at least. Too little isn't bad when what came in it
/// missed.
fn spare_view(spare: Option<Spare>, missed: Option<Missed>) -> Div {
    let Some(Spare { usual, least }) = spare else {
        return pair(muted("–"), muted("–"));
    };
    if missed.is_some() && usual < 0. {
        return muted("Didn't reach you");
    }
    let view = |seconds: f32| {
        let text = label(time(seconds));
        match (seconds < 0., missed) {
            (true, None) => text.text_color(BAD.rgb()),
            (true, Some(_)) => text.text_color(MUTED.rgb()),
            (false, _) => text,
        }
    };
    pair(view(usual), view(least))
}

/// The same as bars, from the moment that the player is free.
fn spare_bar(spare: Option<Spare>, missed: Option<Missed>) -> Div {
    let (before, after) = TRACK;
    let at = |seconds: f32| (seconds.clamp(-before, after) + before) / (before + after);
    let bar = |until: f32| {
        let (from, until) = (at(until.min(0.)), at(until.max(0.)));
        div()
            .absolute()
            .top(dp(11.))
            .h(dp(8.))
            .rounded(dp(2.))
            .left(relative(from))
            .w(relative((until - from).max(0.008)))
    };
    let color = |seconds: f32| match (seconds < 0., missed) {
        (true, None) => BAD.get(),
        (true, Some(_)) => MUTED.get(),
        (false, _) => GOOD.get(),
    };
    let bars = spare.map(|Spare { usual, least }| {
        [
            bar(usual).bg(rgba((color(usual) << 8) | 0x50)),
            bar(least).bg(rgb(color(least))),
        ]
    });
    div()
        .child(
            div()
                .absolute()
                .left(relative(at(0.)))
                .top(dp(6.))
                .h(dp(18.))
                .w(px(1.))
                .bg(MUTED.rgb()),
        )
        .children(bars.into_iter().flatten())
}

/// The line of what was shot earlier. How often that came during the punishes is told when
/// it did.
fn shots_view(shots: Shots) -> Stateful<Div> {
    let Shots { came, hits } = shots;
    let known = (came > 0).then(|| muted(format!("hit {hits} of {came}")).text_size(dp(12.)));
    let view = row().id("shots").min_w_0().gap_2();
    let view = view.child(label("Projectile")).children(known);
    view.when(came > 0, |s| {
        s.tooltip(|window, cx| {
            Tooltip::new("Projectiles that came before you were free").build(window, cx)
        })
    })
}

/// What tells more about the time that is left.
fn spare_name(spare: Option<Spare>, missed: Option<Missed>) -> Option<String> {
    let spare = spare?;
    let Missed(side) = missed?;
    let side = side.map(positions::side_name).map(str::to_lowercase);
    let side = side.map_or(String::new(), |side| format!(". You were {side}"));
    let early = time(-spare.least);
    Some(format!(
        "Missed you up to {early} before you were free{side}"
    ))
}

impl FightsState {
    /// What the bosses decided in each fight, as far as that was worked out.
    fn decided(&self) -> &HashMap<i64, Decided> {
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

    /// The place of the chosen punish.
    fn chosen_reply(&self, rows: &[Row]) -> usize {
        let chosen = self.reply.as_ref();
        let chosen = chosen.and_then(|moves| rows.iter().position(|row| row.moves == *moves));
        chosen.unwrap_or(0)
    }

    pub(super) fn choose_reply(&mut self, moves: Move) {
        self.reply = Some(moves);
        self.about = About::Punishes;
        self.replay_on();
    }

    #[cfg(feature = "viewer3d")]
    pub(super) fn chosen_punish(&self, attack: &Single) -> Option<Row> {
        let mut rows = attack.punishes();
        let chosen = self.chosen_reply(&rows);
        (chosen < rows.len()).then(|| rows.swap_remove(chosen))
    }

    /// Chooses the next punish with the arrow keys. Says whether the key does that.
    pub(super) fn step_reply(&mut self, key: &str) -> bool {
        let by = match key {
            "up" => -1,
            "down" => 1,
            _ => return false,
        };
        let Some(rows) = self.single().map(Single::punishes) else {
            return false;
        };
        let next = self.chosen_reply(&rows).saturating_add_signed(by);
        if let Some(row) = rows.into_iter().nth(next) {
            self.reply = Some(row.moves);
            self.replay_on();
        }
        true
    }
}

impl Desktop {
    /// What the player did about an attack and what they did to the boss after it.
    pub(super) fn about_single(
        &mut self,
        context: FeatureContext,
        list: &Attacks,
        attack: &Single,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const ID: &str = "fights-single";
        let bounds = self.ui.bounds.entry(ID.into()).or_default().clone();
        let width = scale::units(bounds.get().size.width);
        let both = width >= BOTH;
        let about = self.fights.about;
        let choices = [
            (
                "What you did",
                about == About::Hits,
                Edit::About(About::Hits),
            ),
            (
                "Punishes",
                about == About::Punishes,
                Edit::About(About::Punishes),
            ),
        ];
        let tabs = (!both).then(|| {
            row()
                .flex_shrink_0()
                .px_3()
                .pb_2()
                .child(self.segments(ID, choices, cx))
        });
        let hits = (both || about == About::Hits).then(|| self.ways_view(attack, both, cx));
        let share = if both { SHARE } else { 1. };
        let punishes = (both || about == About::Punishes)
            .then(|| self.replies_view((context, list), attack, width * share, cx));
        let tables = row()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_stretch()
            .children(hits.map(|hits| column().flex_1().min_w_0().child(hits)))
            .children(punishes.map(|punishes| {
                let table = column().h_full().min_w_0().w(relative(share));
                table
                    .when(both, |s| s.border_l_1().border_color(DIVIDER.rgb()))
                    .child(punishes)
            }));
        column()
            .flex_1()
            .min_h_0()
            .on_prepaint(move |now, window, _| {
                if bounds.replace(now).size.width != now.size.width {
                    window.request_animation_frame();
                }
            })
            .children(tabs)
            .child(tables)
            .into_any_element()
    }

    /// Every punish of an attack, and what came after the chosen one.
    fn replies_view(
        &self,
        (context, list): (FeatureContext, &Attacks),
        attack: &Single,
        width: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let columns = Columns::new(width);
        let rows = attack.punishes();
        let chosen = self.fights.chosen_reply(&rows);
        let mut held = rows.iter().map(|row| row.moves.wielded);
        let first = held.next();
        let several = held.any(|wielded| Some(wielded) != first);
        let caption = |name: &'static str| muted(name).text_size(dp(12.));
        let explained = |name: &'static str, about: &'static str| {
            let caption = caption(name).id(name);
            let caption = caption.tooltip(move |window, cx| Tooltip::new(about).build(window, cx));
            div().child(caption)
        };
        let spare = || {
            pair(
                explained(
                    "To spare",
                    "From when you are free until the boss's next attack can hit",
                ),
                explained("At least", "The least time that was left"),
            )
        };
        let caught = || explained("Caught", "Hit before you were free to do anything else");
        let heading = label("Punish")
            .text_size(dp(12.))
            .font_weight(FontWeight::SEMIBOLD);
        let header = columns.line(
            heading,
            Line {
                bar: None,
                counts: [
                    Some(caption("Tried")),
                    Some(caption("Landed")),
                    Some(caught()),
                ],
                spare: Some(spare()),
                did: [
                    Some(caption("Damage")),
                    Some(caption("Stance")),
                    Some(explained(
                        "Per second",
                        "Damage per second, from the start of the attack until you are free",
                    )),
                ],
            },
        );
        let mut lines: Vec<AnyElement> = Vec::new();
        for (place, one) in rows.iter().enumerate() {
            let on = place == chosen;
            lines.push(
                self.reply_line(columns, attack, one, (place, on, several), cx)
                    .into_any_element(),
            );
            if on {
                lines.push(
                    self.next_view(columns, (context, list), attack, one)
                        .into_any_element(),
                );
            }
        }
        let apart = |name: &'static str, counts: [Option<Tries>; 3]| {
            let mut column = 0_usize;
            let number = |tries: Option<Tries>| {
                column += 1;
                let view = muted(match tries.as_ref()?.len() {
                    0 => "–".to_owned(),
                    count => count.to_string(),
                });
                Some(self.replayed((name, column), view, tries?, None, cx))
            };
            let line = Line {
                counts: counts.map(number),
                ..Line::default()
            };
            let columns = Columns {
                bars: None,
                ..columns
            };
            columns.line(muted(name).truncate(), line)
        };
        let unanswered = attack.unanswered().into_iter();
        let unanswered: Tries = unanswered.map(|place| (During::Try(place), 0)).collect();
        let none =
            (!unanswered.is_empty()).then(|| apart("No punish", [Some(unanswered), None, None]));
        let others = || attack.replies.iter().filter(|one| !attack.counts(one));
        let of = |is: fn(&&Reply) -> bool| Some(tries_of(others().filter(is)));
        let after = (others().next().is_some()).then(|| {
            let counts = [of(|_| true), of(|one| one.hits > 0), of(|one| one.caught)];
            apart(self.after_mistakes(), counts)
        });
        let is_empty = lines.is_empty() && none.is_none() && after.is_none();
        let section = || {
            column()
                .flex_shrink_0()
                .py_1()
                .border_t_1()
                .border_color(DIVIDER.rgb())
        };
        let rest =
            (none.is_some() || after.is_some()).then(|| section().children(none).children(after));
        div()
            .id("fights-replies")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .map(|s| match is_empty {
                true => s.child(muted("Not seen here").px_3().py_2()),
                false => s
                    .child(section().child(header).children(lines))
                    .children(rest),
            })
            .into_any_element()
    }

    fn reply_line(
        &self,
        columns: Columns,
        attack: &Single,
        one: &Row,
        (place, on, several): (usize, bool, bool),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let tried = one.replies.len();
        let name = one.moves.name();
        let weapon = weapons::wielded_name(one.moves.wielded);
        let about = spare_name(one.spare, one.missed);
        let tip = [Some(weapon.clone()), about].into_iter().flatten();
        let tip = tip.collect::<Vec<_>>().join("\n");
        let whole = |value: f32| Some(label(format!("{value:.0}")));
        let did = match one.did {
            Some(did) => {
                let rate = did.per_second.map_or(Some(muted("–")), whole);
                [whole(did.damage), whole(did.stance), rate]
            }
            None => [Some(muted("–")), Some(muted("–")), Some(muted("–"))],
        };
        let replies = || one.replies.iter().map(|place| &attack.replies[*place]);
        let number = |id: &'static str, view: Div, is: fn(&&Reply) -> bool| {
            let choice = Edit::Reply(one.moves.clone());
            let tries = tries_of(replies().filter(is));
            Some(self.replayed(id, view, tries, Some(choice), cx))
        };
        let line = Line {
            bar: Some(spare_bar(one.spare, one.missed)),
            counts: [
                number("tried", label(tried.to_string()), |_| true),
                number("landed", count(one.landed), |one| one.hits > 0),
                number("caught", caught_view(one.caught, tried), |one| one.caught),
            ],
            spare: Some(spare_view(one.spare, one.missed)),
            did,
        };
        let title = row()
            .min_w_0()
            .gap_2()
            .child(label(name.clone()).flex_shrink_0().max_w_full().truncate())
            .children(several.then(|| muted(weapon).truncate().text_size(dp(12.))));
        let moves = one.moves.clone();
        let accent = ACCENT.get();
        columns
            .line(title, line)
            .id(("reply", place))
            .role(Role::RadioButton)
            .aria_label(format!("{name}, landed {} of {tried}", one.landed))
            .aria_selected(on)
            .cursor_pointer()
            .map(|s| match on {
                true => s.bg(rgba((accent << 8) | 0x1c)),
                false => s.hover(|s| s.bg(HOVER.rgb())),
            })
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                let reply = Edit::Reply(moves.clone());
                this.action(Action::Fights(reply), window, cx);
            }))
    }

    /// What the boss did after a punish, and what else it could have done.
    fn next_view(
        &self,
        columns: Columns,
        (context, list): (FeatureContext, &Attacks),
        attack: &Single,
        one: &Row,
    ) -> Div {
        let names = self.attack_names(context, list.param);
        let act_name = self.act_names(context, list.param);
        let chances = attack.chances(one, self.fights.decided());
        let likely = |chance: f64| muted(attempts::percent(chance as f32));
        let caption = |name: &'static str| muted(name).text_size(dp(12.));
        let header = Line {
            counts: [None, (!chances.is_empty()).then(|| caption("Chance")), None],
            ..Line::default()
        };
        let in_phase = |number, phase| list.singles.in_phase(number, phase);
        let (own, left) = shares(&chances, &one.next, &list.form.acts, in_phase);
        let line = |(next, chance): (&Following, f64)| {
            let line = Line {
                bar: next.spare.map(|_| spare_bar(next.spare, next.missed)),
                counts: [
                    Some(label(next.times.to_string())),
                    (chance > 0.).then(|| likely(chance)),
                    Some(caught_view(next.caught, next.times)),
                ],
                spare: (next.spare.is_some()).then(|| spare_view(next.spare, next.missed)),
                did: [None, None, None],
            };
            let text = |name: Div| name.truncate().into_any_element();
            let name = match next.next {
                After::Attack(number) => row()
                    .gap(dp(6.))
                    .child(label(names.name(number)).min_w_0().truncate())
                    .children(names.phase_view(number))
                    .into_any_element(),
                After::Shot => shots_view(one.shots).into_any_element(),
                After::OtherBoss => text(label("Other boss")),
                After::Stagger => text(muted("Staggered")),
                After::Nothing => text(muted("Nothing within 5 s")),
            };
            columns.line(div().pl_3().child(name), line)
        };
        let mut lines: Vec<Div> = one.next.iter().zip(own).map(line).collect();
        let is_shot = |next: &Following| next.next == After::Shot;
        // They all missed, so they are never what came next.
        if one.shots.came > 0 && !one.next.iter().any(is_shot) {
            let line = Line {
                counts: [Some(muted("–")), None, None],
                ..Line::default()
            };
            lines.push(columns.line(div().pl_3().child(shots_view(one.shots)), line));
        }
        let decided = one.replies.iter();
        let decided: BTreeSet<What> = decided
            .filter_map(|place| attack.replies[*place].what)
            .collect();
        let mut others: Vec<(String, f64, bool)> = Vec::new();
        let mut rare = 0.;
        for (could, share) in left {
            if share.chance < RARE {
                rare += share.chance;
                continue;
            }
            let name = match could {
                Could::Attack(number) => names.called(number),
                Could::AnyOf(numbers) => {
                    either(numbers.into_iter().map(|one| names.called(one)).collect())
                }
                Could::Act(act) => act_name(act),
                Could::Nothing => "No attack".into(),
            };
            others.push((name, share.chance, !share.what.is_disjoint(&decided)));
        }
        others.sort_by(|a, b| b.1.total_cmp(&a.1));
        others.extend((rare > 0.).then(|| ("Other".into(), rare, false)));
        let others = others.into_iter().map(|(name, chance, has_come)| {
            let line = Line {
                // Other lines have the counts of what came.
                counts: [(!has_come).then(|| muted("–")), Some(likely(chance)), None],
                ..Line::default()
            };
            columns.line(muted(name).pl_3().truncate(), line)
        });
        column()
            .flex_shrink_0()
            .pb_1()
            .child(columns.line(caption("Then").pl_3(), header))
            .children(lines)
            .children(others.collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::{After, Could, Following, Likely, What, shares, time};
    use std::collections::BTreeMap;

    #[test]
    fn an_act_is_called_like_the_attacks_it_can_begin_with() {
        let acts = BTreeMap::from([
            (1, vec![1_003_000]),
            (2, vec![3001, 3002]),
            // The same one in two phases.
            (4, vec![3001, 1_003_001]),
        ]);
        let same = |number| number;
        let could = |act| Could::new(What::Act(act), &acts, same);
        assert_eq!(could(1), Could::Attack(3000));
        assert_eq!(could(2), Could::AnyOf([3001, 3002].into()));
        assert_eq!(could(4), Could::Attack(3001));
        // It has no attack.
        assert_eq!(could(3), Could::Nothing);
        // Nothing is known without the game's files.
        let unknown = Could::new(What::Act(3), &BTreeMap::new(), same);
        assert_eq!(unknown, Could::Act(3));
    }

    #[test]
    fn a_chance_that_attacks_share_is_not_the_one_of_any_of_them() {
        let acts = BTreeMap::from([
            (1, vec![3000]),
            (2, vec![3001, 3002]),
            // These two never get to a hit.
            (3, vec![3010]),
            (4, vec![3011]),
            (5, vec![3020]),
        ]);
        let came = |number, acts: &[u8]| Following {
            next: After::Attack(number),
            what: acts.iter().map(|act| What::Act(*act)).collect(),
            times: 1,
            caught: 0,
            spare: None,
            missed: None,
        };
        let next = [
            came(3000, &[1]),
            came(3001, &[2]),
            came(3012, &[3]),
            came(3013, &[4]),
            came(3014, &[4]),
        ];
        let chance = |act, chance| Likely {
            what: What::Act(act),
            phase: 0,
            chance,
        };
        let chances = [(1, 0.3), (2, 0.25), (3, 0.2), (4, 0.15), (5, 0.1)];
        let chances = chances.map(|(act, one)| chance(act, one));
        let (own, left) = shares(&chances, &next, &acts, |number, _| number);
        assert_eq!(own, [0.3, 0., 0.2, 0., 0.]);
        let left = left.into_iter().map(|(could, one)| (could, one.chance));
        let left: Vec<_> = left.collect();
        assert_eq!(
            left,
            [
                (Could::Attack(3020), 0.1),
                (Could::AnyOf([3001, 3002].into()), 0.25),
                (Could::AnyOf([3013, 3014].into()), 0.15),
            ]
        );
    }

    #[test]
    fn each_phase_has_the_chance_of_its_own_version() {
        const SECOND: i32 = 1_000_000;
        // Act 3 begins with something that never gets to a hit.
        let acts = BTreeMap::from([(1, vec![3000]), (3, vec![3010])]);
        let came = |number, act| Following {
            next: After::Attack(number),
            what: [What::Act(act)].into(),
            times: 1,
            caught: 0,
            spare: None,
            missed: None,
        };
        let next = [
            came(3000, 1),
            came(SECOND + 3000, 1),
            came(3012, 3),
            came(SECOND + 3012, 3),
        ];
        let chance = |act, phase, chance| Likely {
            what: What::Act(act),
            phase,
            chance,
        };
        let chances = [
            chance(1, 0, 0.1),
            chance(1, 1, 0.2),
            chance(3, 0, 0.3),
            chance(3, 1, 0.4),
        ];
        let version = |number, phase| number + phase as i32 * SECOND;
        let (own, left) = shares(&chances, &next, &acts, version);
        assert_eq!(own, [0.1, 0.2, 0.3, 0.4]);
        assert!(left.is_empty());
    }

    #[test]
    fn a_missing_second_has_a_sign_unless_it_rounds_to_nothing() {
        let said = [1.94, 0.04, -0.04, -0.59].map(time);
        assert_eq!(said, ["1.9 s", "0.0 s", "0.0 s", "−0.6 s"]);
    }
}
