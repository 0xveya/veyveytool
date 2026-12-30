//! What the boss can do, and how often each of it hit the player.
use super::*;
use gpui::component::tooltip::Tooltip;
use veyveytool_core::fights::attacks::{self, Attacks, single as singles};
use veyveytool_fights::{
    Ticks,
    attacks::{Differs, Swing},
    share::Share,
    uses::attack,
};

/// What the attacks were worked out for.
#[derive(Clone, PartialEq)]
pub(super) struct ListedFor {
    version: Version,
    period: Period,
    categories: Vec<i64>,
    filters: Filters,
    phase: Option<usize>,
    company: Company,
    /// The day it is, when only its fights count.
    today: Option<jiff::civil::Date>,
    /// The NPC parameters that the game's files were found for.
    forms: Vec<u32>,
}

/// Seconds with two digits after the point.
pub(super) fn seconds(ticks: Ticks) -> String {
    format!("{:.2} s", ticks as f64 / 1e7)
}

/// "68 of 360 19%" over a bar, or only the numbers when there are too few to
/// tell.
pub(super) fn share_view(share: Share, width: f32) -> Div {
    let numbers = row()
        .justify_end()
        .gap(dp(6.))
        .text_size(dp(13.))
        .child(label(format!("{} of {}", share.some, share.all)).whitespace_nowrap())
        .children(
            share
                .share()
                .map(|part| label(attempts::percent(part)).font_weight(FontWeight::SEMIBOLD)),
        );
    column()
        .w(dp(width))
        .flex_shrink_0()
        .gap(dp(5.))
        .child(numbers)
        .children(share.share().map(share_bar))
}

/// What the attacks of a form of the boss are called. They go by what they are told by, see
/// [`Single::number`](attacks::single::Single::number).
#[derive(Default)]
pub(super) struct AttackNames {
    /// The names that someone gave them, by the number of the animation.
    given: HashMap<i32, String>,
    versions: HashMap<i32, Told>,
}

/// How a version of an attack is told from the others.
#[derive(Clone, Default)]
struct Told {
    /// The phases that it is from. `None` when its number has to tell it.
    phase: Option<String>,
    /// What is different about it.
    about: Vec<String>,
}

impl AttackNames {
    /// `phases` has the names of the phases, or is empty when they don't need to be told.
    pub(super) fn new(
        given: HashMap<i32, String>,
        list: Option<&Attacks>,
        phases: &[&str],
    ) -> Self {
        let singles = list.map_or(&[][..], |list| &list.singles.attacks);
        let versions = singles.iter().filter_map(|one| {
            let phase = match one.version.as_ref()? {
                singles::Version::Animation => None,
                singles::Version::Phases(places) => {
                    let names = places
                        .iter()
                        .filter_map(|place| phases.get(*place).copied());
                    Some(names.collect::<Vec<_>>().join(", "))
                }
            };
            Some((one, phase))
        });
        let versions: Vec<_> = versions.collect();
        let moves = list.and_then(|list| list.form.moves.as_ref());
        let told = versions.iter().map(|(one, phase)| {
            let others = versions.iter().filter(|(other, _)| {
                other.number != one.number && attack(other.number) == attack(one.number)
            });
            let about = others.flat_map(|(other, phase)| {
                let swings = |animation| moves.map_or(Vec::new(), |moves| moves.swings(animation));
                let there = match phase {
                    Some(phase) => format!("in {phase}"),
                    None => format!("as {}", other.number),
                };
                let (own, other) = (swings(one.fullest()), swings(other.fullest()));
                let differs = Differs::between(&own, &other).into_iter();
                let about = differs.map(|differs| difference(differs, &own, &other, &there));
                about.collect::<Vec<_>>()
            });
            let told = Told {
                phase: phase.clone(),
                about: about.collect(),
            };
            (one.number, told)
        });
        Self {
            given,
            versions: told.collect(),
        }
    }

    /// The number that names are given to, which is the same for the versions from other phases.
    pub(super) fn named(&self, number: i32) -> i32 {
        match self.versions.get(&number) {
            Some(Told { phase: None, .. }) => number,
            _ => attack(number).unwrap_or(number),
        }
    }

    /// The name that someone gave it.
    pub(super) fn given(&self, number: i32) -> Option<&str> {
        self.given.get(&self.named(number)).map(String::as_str)
    }

    /// The name of a version that its number tells from the others, even if it isn't listed.
    #[cfg(feature = "viewer3d")]
    pub(super) fn name_by_number(&self, number: i32) -> String {
        let given = self.given.get(&number).cloned();
        given.unwrap_or_else(|| number.to_string())
    }

    /// Its name, or its number.
    pub(super) fn name(&self, number: i32) -> String {
        let given = self.given(number).map(str::to_owned);
        given.unwrap_or_else(|| self.named(number).to_string())
    }

    /// The phase that tells it from other versions.
    fn phase(&self, number: i32) -> Option<&str> {
        let phase = self.versions.get(&number)?.phase.as_deref();
        phase.filter(|phase| !phase.is_empty())
    }

    /// Its name with the phase if other versions have the same one.
    pub(super) fn called(&self, number: i32) -> String {
        match self.phase(number) {
            Some(phase) => format!("{} · {phase}", self.name(number)),
            None => self.name(number),
        }
    }

    /// Its phase, to be shown after its name. What is different then is in the tooltip.
    pub(super) fn phase_view(&self, number: i32) -> Option<Stateful<Div>> {
        let phase = self.phase(number)?.to_owned();
        let about = self.versions[&number].about.join("\n");
        let view = muted(phase).flex_shrink_0().text_size(dp(12.));
        let view = view.whitespace_nowrap().id(("version", number as usize));
        Some(view.when(!about.is_empty(), |view| {
            view.tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
        }))
    }

    /// What an animation is called among others that aren't attacks: its name, or
    /// "Attack 3000".
    pub(super) fn of_animation(&self, animation: i32) -> String {
        let number = attack(animation).unwrap_or(animation);
        let given = self.given.get(&animation).or(self.given.get(&number));
        given.cloned().unwrap_or_else(|| format!("Attack {number}"))
    }
}

/// What is different about a version of an attack, next to how it is `there`.
fn difference(differs: Differs, own: &[Swing], other: &[Swing], there: &str) -> String {
    let nth = single::nth;
    let metres = |metres: f32| format!("{} m", (metres * 10.).round() / 10.);
    match differs {
        Differs::Count => {
            let swings = match own.len() {
                1 => "1 swing".to_owned(),
                count => format!("{count} swings"),
            };
            format!("{swings}, {} {there}", other.len())
        }
        Differs::Time(place) => {
            let [own, other] = [own, other].map(|all| all[place].at);
            format!(
                "{} swing after {own:.2} s, {other:.2} s {there}",
                nth(place)
            )
        }
        Differs::Turns(place) => {
            let [own, other] = [own, other].map(|all| all[place].turns);
            let swing = nth(place);
            format!("Turns up to {own:.0}° before the {swing} swing, {other:.0}° {there}")
        }
        Differs::Lunges(place) => {
            let [own, other] = [own, other].map(|all| all[place].lunges);
            let own = match own {
                Some(most) => format!("Lunges up to {}", metres(most)),
                None => "Doesn't lunge".to_owned(),
            };
            let other = other.map_or("not".to_owned(), metres);
            format!("{own} before the {} swing, {other} {there}", nth(place))
        }
    }
}

pub(super) fn share_bar(part: f32) -> Div {
    div()
        .h(dp(3.))
        .w_full()
        .rounded_full()
        .bg(POPUP_HOVER.rgb())
        .child(
            div()
                .h_full()
                .w(relative(part))
                .rounded_full()
                .bg(BAD.rgb()),
        )
}

/// Where the real share most likely is, such as "Likely 19–51%".
pub(super) fn likely_name(share: Share) -> String {
    match share.likely() {
        Some((low, high)) => format!("Likely {:.0}–{:.0}%", low * 100., high * 100.),
        None => "Too few to tell".into(),
    }
}

impl FightsState {
    /// The form of the boss whose attacks are shown.
    pub(super) fn form(&self) -> Option<&Attacks> {
        let chosen = self.form.and_then(|param| self.list_of(param));
        chosen.or(self.lists.as_deref()?.first())
    }

    /// The list that has the attacks of the boss with these NPC parameters.
    pub(super) fn list_of(&self, param: u32) -> Option<&Attacks> {
        let mut lists = self.lists.as_deref()?.iter();
        lists.find(|list| list.is_of(param))
    }
}

/// What a picture of an attack shows.
#[derive(Clone, Copy)]
pub(in crate::app) enum Shows {
    /// How the boss winds up for it.
    WindUp,
    /// The path of what hits first.
    Swing,
}

impl Desktop {
    /// The boss of the page, as the game's files know it.
    #[cfg(feature = "inspector")]
    pub(super) fn wanted_boss<'a>(
        &self,
        context: FeatureContext,
        book: &'a Book,
    ) -> Option<super::super::inspector::Wanted<'a>> {
        Some(super::super::inspector::Wanted {
            game: context.game,
            name: &book.boss.as_ref()?.name,
            seen: !book.entries.is_empty(),
        })
    }

    /// The boss during an attack.
    pub(super) fn attack_picture(
        &self,
        context: FeatureContext,
        param: u32,
        animation: Option<i32>,
        shows: Shows,
    ) -> Option<Stateful<Div>> {
        #[cfg(feature = "inspector")]
        {
            let book = self.fights.book.as_deref()?;
            let wanted = self.wanted_boss(context, book)?;
            self.boss_picture(wanted, param, animation, shows)
        }
        #[cfg(not(feature = "inspector"))]
        {
            let _ = (context, param, animation, shows);
            None
        }
    }

    /// Works out what every attack did if anything that changes it is new.
    /// Called while the page is drawn.
    pub(super) fn refresh_attacks(&mut self, context: FeatureContext, cx: &mut Context<Self>) {
        let (Some(version), Some(book)) = (self.fights.read.clone(), self.fights.book.clone())
        else {
            return;
        };
        #[cfg(feature = "inspector")]
        let forms = match self.wanted_boss(context, &book) {
            Some(wanted) => {
                let shown = self.fights.form().map(|list| list.param);
                self.boss_forms(wanted, &book.params, shown, cx)
            }
            None => Some(HashMap::new()),
        };
        #[cfg(not(feature = "inspector"))]
        let forms = {
            let _ = context;
            Some(HashMap::new())
        };
        // The parts of the attacks would change under the reader otherwise.
        let Some(forms) = forms else {
            return;
        };
        let mut found: Vec<u32> = forms.keys().copied().collect();
        found.sort_unstable();
        let wanted = ListedFor {
            version,
            period: self.fights.period,
            categories: self.fights.shown_categories(),
            filters: self.fights.filters,
            phase: self.fights.phase,
            company: self.fights.company,
            today: (self.fights.period == Period::Today).then(|| jiff::ZonedDateTime::now().date()),
            forms: found,
        };
        if self.fights.listed_for.as_ref() == Some(&wanted) {
            return;
        }
        let scope = self.fights.scope(&book);
        let rules = book.rules(&wanted.categories);
        self.fights.listed_for = Some(wanted.clone());
        cx.spawn(async move |this, cx| {
            let (lists, outcomes, learned) = cx
                .background_executor()
                .spawn(async move {
                    let (lists, outcomes) = attacks::list(&book, &scope, &forms, &rules);
                    let mut book = Book::clone(&book);
                    (lists, outcomes, book.learn(&forms).then_some(book))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Another book can have been read meanwhile.
                let is_same = this.fights.read.as_ref() == Some(&wanted.version);
                if is_same && this.fights.listed_for == Some(wanted) {
                    if let Some(book) = learned {
                        this.fights.book = Some(Arc::new(book));
                        this.fights.learned += 1;
                    }
                    this.fights.outcomes = Arc::new(outcomes);
                    this.fights.take_lists(lists);
                    cx.notify();
                    cx.refresh_windows();
                }
            });
        })
        .detach();
    }

    pub(super) fn attacks_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.fights.one_pane || self.fights.is_whole {
            // This takes the place of the details.
            self.fights.film.hide();
        }
        if self.fights.opened.is_some() {
            return self.recorded_fight_view(context, cx);
        }
        if let Some(strats) = self.strats_view(context, window, cx) {
            return strats;
        }
        let Some(list) = self.fights.form() else {
            let nothing = match (&self.fights.book, &self.fights.lists) {
                (Some(book), _) if book.boss.is_none() => "No attempts yet",
                (_, Some(_)) if self.fights.combos => "No combos yet",
                (_, Some(_)) => "No attacks yet",
                _ => "Loading…",
            };
            return column().p_3().child(muted(nothing)).into_any_element();
        };
        let param = list.param;
        if !self.fights.combos {
            return self.singles_view(context, param, cx);
        }
        self.combos_view(context, FightsPane::Attacks, window, cx)
    }

    /// Lists the attacks that never came, or hides them.
    pub(super) fn unseen_caption(&self, count: usize, cx: &Context<Self>) -> Stateful<Div> {
        let open = self.fights.unseen;
        row()
            .id("fights-unseen")
            .role(Role::Button)
            .aria_label("Attacks not seen here")
            .aria_expanded(open)
            .px_3()
            .pt_3()
            .pb_1()
            .gap_1()
            .cursor_pointer()
            .text_size(dp(12.))
            .text_color(MUTED.rgb())
            .hover(|s| s.text_color(TEXT.rgb()))
            .child(icon(if open { "expand" } else { "chevron" }).size(dp(14.)))
            .child(format!("Not seen here · {count}"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.action(Action::Fights(Edit::Unseen), window, cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::AttackNames;
    use std::{collections::HashMap, sync::Arc};
    use veyveytool_core::fights::attacks::{
        Attacks, Form,
        single::{Single, Singles, Version},
    };
    use veyveytool_fights::attacks::{Chase, Moves, Window};

    #[test]
    fn an_attack_has_its_name_in_every_phase() {
        const LATER: i32 = 1_003_035;
        const OPENER: i32 = 2_003_006;
        let swing = |from: f32| Window {
            from,
            until: from + 0.1,
            attacks: vec![1],
            reach: Vec::new(),
            is_melee: true,
        };
        let chase = |speed| Chase {
            turns: vec![(0., 0.), (0.5, speed)],
            lunges: Vec::new(),
        };
        let moves = Moves::new([
            (3035, vec![swing(0.5), swing(1.5)]),
            (LATER, vec![swing(0.5), swing(1.5)]),
            (3006, vec![swing(2.5)]),
            (OPENER, vec![swing(1.5)]),
        ]);
        let single = |number, version| Single {
            number,
            version,
            ..Single::default()
        };
        let phase = |place| Some(Version::Phases(vec![place]));
        let list = Attacks {
            form: Arc::new(Form {
                moves: Some(moves.with_chases([(3035, chase(120.)), (LATER, chase(40.))])),
                ..Form::default()
            }),
            singles: Singles {
                attacks: vec![
                    single(3000, None),
                    single(3006, Some(Version::Animation)),
                    single(3035, phase(0)),
                    single(LATER, phase(1)),
                    single(OPENER, Some(Version::Animation)),
                ],
                ..Singles::default()
            },
            ..Attacks::default()
        };
        let given = [(3035, "Spin"), (3006, "Slam")];
        let given: HashMap<i32, String> = (given
            .into_iter()
            .map(|(number, name)| (number, name.to_owned())))
        .collect();
        let names = AttackNames::new(given.clone(), Some(&list), &["Phase 1", "Phase 2"]);
        let called = [3000, 3006, OPENER, 3035, LATER].map(|number| names.called(number));
        let right = [
            "3000",
            "Slam",
            "2003006",
            "Spin · Phase 1",
            "Spin · Phase 2",
        ];
        assert_eq!(called, right);
        assert_eq!(
            names.versions[&LATER].about,
            ["Turns up to 40° before the 2nd swing, 120° in Phase 1"]
        );
        // One phase was chosen.
        let names = AttackNames::new(given, Some(&list), &[]);
        assert_eq!(names.called(LATER), "Spin");
        assert_eq!(names.of_animation(LATER), "Spin");
        assert_eq!(names.of_animation(1_003_000), "Attack 3000");
    }
}
