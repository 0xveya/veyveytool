//! What the boss can do, and how often each of it hit the player.
use super::*;
use gpui::component::{
    ElementExt as _,
    menu::{DropdownMenu as _, PopupMenuItem},
};
use veyveytool_core::fights::attacks::{self, Attack, Attacks, Sort};
use veyveytool_fights::{Ticks, lengths::Usual, share::Share};

/// Every order with its name.
const SORTS: [(Sort, &str); 6] = [
    (Sort::TimesHit, "Times hit"),
    (Sort::ShareHit, "Share hit"),
    (Sort::Opening, "Opening"),
    (Sort::Landed, "Most damage landed"),
    (Sort::Uses, "Uses"),
    (Sort::Ended, "Failed attempts"),
];

const PHASES: [&str; 5] = ["Phase 1", "Phase 2", "Phase 3", "Phase 4", "Phase 5"];

/// Something about an attack that is listed beside how often it hit.
#[derive(Clone, Copy)]
enum Value {
    Opening,
    Landed,
    Uses,
    Ended,
}

/// What is listed: how long the opening usually is, or what the list is sorted by.
/// Everything where there is room for it.
fn columns(sort: Sort, room: f32) -> Vec<Value> {
    if room >= 620. {
        return vec![Value::Opening, Value::Landed, Value::Uses, Value::Ended];
    }
    vec![match sort {
        Sort::TimesHit | Sort::ShareHit | Sort::Opening => Value::Opening,
        Sort::Landed => Value::Landed,
        Sort::Uses => Value::Uses,
        Sort::Ended => Value::Ended,
    }]
}

impl Value {
    fn name(self) -> &'static str {
        match self {
            Self::Opening => "Opening",
            Self::Landed => "Landed",
            Self::Uses => "Uses",
            Self::Ended => "Failed",
        }
    }

    fn width(self) -> f32 {
        match self {
            Self::Opening => 60.,
            _ => 44.,
        }
    }

    fn value(self, attack: &Attack) -> String {
        let count = |count: String| if count == "0" { "–".into() } else { count };
        match self {
            Self::Opening => {
                let usual = attack.openings(Which::All, None).usual();
                usual.map_or("–".into(), usual_name)
            }
            Self::Landed => count(attack.most.to_string()),
            Self::Uses => count(attack.uses.len().to_string()),
            Self::Ended => count(attack.ended.to_string()),
        }
    }
}

/// What the attacks were worked out for.
#[derive(Clone, PartialEq)]
pub(super) struct ListedFor {
    version: Version,
    period: Period,
    categories: Vec<i64>,
    filters: Filters,
    phase: Option<usize>,
    /// The NPC parameters that the game's files were found for.
    forms: Vec<u32>,
}

/// Seconds with two digits after the point.
pub(super) fn seconds(ticks: Ticks) -> String {
    format!("{:.2} s", ticks as f64 / 1e7)
}

/// How long something usually is, "≥ 1.20 s" when it is only known that it is
/// longer than that.
pub(super) fn usual_name(usual: Usual) -> String {
    match usual {
        Usual::Is(ticks) => seconds(ticks),
        Usual::AtLeast(ticks) => format!("≥ {}", seconds(ticks)),
    }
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
        .children(share.share().map(|part| {
            div()
                .h(dp(3.))
                .w_full()
                .rounded_full()
                .bg(rgb(CHOSEN))
                .child(
                    div()
                        .h_full()
                        .w(relative(part))
                        .rounded_full()
                        .bg(rgb(FAILED)),
                )
        }))
}

/// How many parts there are, such as "2–3 parts".
pub(super) fn parts_name(fewest: usize, most: usize) -> String {
    match (fewest, most) {
        (0, 0) => "Can't hit".into(),
        (1, 1) => "1 part".into(),
        (fewest, most) if fewest == most => format!("{most} parts"),
        (fewest, most) => format!("{fewest}–{most} parts"),
    }
}

impl FightsState {
    /// The form of the boss whose attacks are shown.
    pub(super) fn form(&self) -> Option<&Attacks> {
        let lists = self.lists.as_deref()?;
        lists
            .iter()
            .find(|list| Some(list.param) == self.form)
            .or(lists.first())
    }

    /// The attacks in the order in which they are listed: those that can be
    /// compared, those that can't, and those that were never met.
    fn listed(&self) -> [Vec<&Attack>; 3] {
        let Some(list) = self.form() else {
            return Default::default();
        };
        let (sorted, few) = attacks::sorted(&list.met, self.sort);
        let met = |places: Vec<usize>| places.into_iter().map(|place| &list.met[place]).collect();
        let unseen = if self.unseen || list.met.is_empty() {
            list.unseen.iter().collect()
        } else {
            Vec::new()
        };
        [met(sorted), met(few), unseen]
    }

    /// The attack that the details are about.
    pub(super) fn attack(&self) -> Option<&Attack> {
        let list = self.form()?;
        let chosen = self.attack.and_then(|act| {
            let mut all = list.met.iter().chain(&list.unseen);
            all.find(|attack| attack.act == act)
        });
        chosen.or_else(|| self.listed().into_iter().flatten().next())
    }

    /// Shows new numbers, for the same version of the attack as before, which can now
    /// be more or less common than others.
    pub(super) fn take_lists(&mut self, lists: Vec<Attacks>) {
        let chosen = match (self.attack(), self.which) {
            (Some(attack), Some(Which::Version(place))) => attack.versions.get(place),
            _ => None,
        };
        let chosen = chosen.map(|version| version.attacks.clone());
        self.lists = Some(Arc::new(lists));
        if let Some(chosen) = chosen {
            let versions = self.attack().map_or(&[][..], |attack| &attack.versions);
            let place = versions.iter().position(|one| one.is(&chosen));
            self.which = place.map(Which::Version);
        }
    }

    /// Chooses the attack that is `by` places further down the list.
    pub(super) fn step_attack(&mut self, by: isize) {
        let acts: Vec<u8> = self
            .listed()
            .into_iter()
            .flatten()
            .map(|one| one.act)
            .collect();
        let now = self.attack().map(|attack| attack.act);
        let now = acts.iter().position(|act| Some(*act) == now);
        let next = now.map_or(0, |now| now.saturating_add_signed(by).min(acts.len() - 1));
        if let Some(act) = acts.get(next) {
            self.attack = Some(*act);
            self.forget_choices();
        }
    }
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

    /// The boss some seconds into an animation, or when it first hits.
    pub(super) fn attack_picture(
        &self,
        context: FeatureContext,
        param: u32,
        animation: Option<i32>,
        seconds: Option<f32>,
    ) -> Option<Stateful<Div>> {
        #[cfg(feature = "inspector")]
        {
            let book = self.fights.book.as_deref()?;
            let wanted = self.wanted_boss(context, book)?;
            self.boss_picture(wanted, param, animation, seconds)
        }
        #[cfg(not(feature = "inspector"))]
        {
            let _ = (context, param, animation, seconds);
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
            forms: found,
        };
        if self.fights.listed_for.as_ref() == Some(&wanted) {
            return;
        }
        let scope = self.fights.scope(&book);
        let rules = book.rules(&wanted.categories);
        self.fights.listed_for = Some(wanted.clone());
        cx.spawn(async move |this, cx| {
            let lists = cx
                .background_executor()
                .spawn(async move { attacks::list(&book, &scope, &forms, &rules) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.fights.listed_for == Some(wanted) {
                    this.fights.take_lists(lists);
                    cx.notify();
                    cx.refresh_windows();
                }
            });
        })
        .detach();
    }

    /// Switches between the phases of the boss. Where it has another form in each, it
    /// shows the attacks of that one.
    pub(super) fn phase_buttons(&self, cx: &Context<Self>) -> Option<Div> {
        let state = &self.fights;
        let book = state.book.as_ref().filter(|book| book.phases > 1)?;
        let names = PHASES.into_iter().enumerate().take(book.phases);
        if let Some(forms) = &book.phase_forms {
            let shown = state.form()?.param;
            let names = names.zip(forms);
            let choices = names.map(|((_, name), form)| (name, *form == shown, Edit::Form(*form)));
            return Some(self.segments("fights-phase", choices, cx));
        }
        let choice = |name, phase| (name, state.phase == phase, Edit::Phase(phase));
        let each = names.map(|(phase, name)| choice(name, Some(phase)));
        let choices = [choice("All", None)].into_iter().chain(each);
        Some(self.segments("fights-phase", choices, cx))
    }

    /// Switches between the bosses of one fight, or between forms that phases don't
    /// tell apart.
    pub(super) fn form_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if (self.fights.book.as_ref()).is_some_and(|book| book.phase_forms.is_some()) {
            return None;
        }
        let lists = self.fights.lists.clone().filter(|lists| lists.len() > 1)?;
        let shown = self.fights.form()?.param;
        let name = |list: &Attacks| {
            let name = list.form.name.clone();
            name.unwrap_or_else(|| format!("Form {}", list.param))
        };
        let current = name(self.fights.form()?);
        let desktop = cx.entity();
        Some(
            Button::new("fights-form")
                .ghost()
                .xsmall()
                .label(current.clone())
                .accessibility_label(format!("Attacks of {current}"))
                .dropdown_caret(true)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    for list in lists.iter() {
                        menu = menu.item(
                            Desktop::menu_action(
                                &desktop,
                                name(list),
                                Action::Fights(Edit::Form(list.param)),
                            )
                            .checked(list.param == shown),
                        );
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    fn sort_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let sort = self.fights.sort;
        let desktop = cx.entity();
        let name = SORTS.iter().find(|(other, _)| *other == sort);
        let name = name.map_or("", |(_, name)| *name);
        Button::new("fights-sort")
            .ghost()
            .xsmall()
            .label(name)
            .accessibility_label(format!("Sorted by {}", name.to_lowercase()))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (other, name) in SORTS {
                    let action = Action::Fights(Edit::Sort(other));
                    let item: PopupMenuItem = Desktop::menu_action(&desktop, name, action);
                    menu = menu.item(item.checked(other == sort));
                }
                menu
            })
    }

    pub(super) fn attacks_view(
        &mut self,
        context: FeatureContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.fights.opened.is_some() {
            return self.recorded_fight_view(context, cx);
        }
        let Some(list) = self.fights.form() else {
            let nothing = match (&self.fights.book, &self.fights.lists) {
                (Some(book), _) if book.boss.is_none() => "No attempts yet",
                (_, Some(_)) => "No attacks yet",
                _ => "Loading…",
            };
            return column().p_3().child(muted(nothing)).into_any_element();
        };
        let param = list.param;
        let (met, unseen) = (!list.met.is_empty(), list.unseen.len());
        let act_name = self.act_names(context, Some(param));
        let chosen = match self.fights.one_pane {
            // The details aren't there to show the first one.
            true => self.fights.attack,
            false => self.fights.attack().map(|attack| attack.act),
        };
        let bounds = self
            .ui
            .bounds
            .get("fights-attacks")
            .cloned()
            .unwrap_or_default();
        let columns = match met {
            true => columns(self.fights.sort, scale::units(bounds.get().size.width)),
            false => Vec::new(),
        };
        let [sorted, few, hidden] = self.fights.listed();
        let line = |attack: &Attack| {
            let name = act_name(attack.act);
            let chosen = chosen == Some(attack.act);
            self.attack_line((context, param), attack, name, chosen, &columns, cx)
                .into_any_element()
        };
        let mut lines: Vec<AnyElement> = sorted.into_iter().map(line).collect();
        if !few.is_empty() {
            let caption = muted("Too few to tell")
                .text_size(dp(12.))
                .px_3()
                .pt_3()
                .pb_1();
            lines.push(caption.into_any_element());
            lines.extend(few.into_iter().map(line));
        }
        if met && unseen > 0 {
            let open = self.fights.unseen;
            lines.push(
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
                    .text_color(rgb(MUTED))
                    .hover(|s| s.text_color(rgb(TEXT)))
                    .child(icon(if open { "expand" } else { "chevron" }).size(dp(14.)))
                    .child(format!("Not seen here · {unseen}"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action(Action::Fights(Edit::Unseen), window, cx);
                    }))
                    .into_any_element(),
            );
        }
        lines.extend(hidden.into_iter().map(line));
        let header = row()
            .h(dp(28.))
            .flex_shrink_0()
            .pl_2()
            .pr_3()
            .gap_3()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(self.sort_menu(cx))
            .child(div().flex_1())
            .child(muted("Hit you").text_size(dp(12.)))
            .children(columns.iter().map(|column| {
                muted(column.name())
                    .w(dp(column.width()))
                    .flex_shrink_0()
                    .text_right()
                    .text_size(dp(12.))
            }));
        let scroll = self
            .ui
            .scrolls
            .entry("fights-attacks".into())
            .or_default()
            .clone();
        self.ui
            .bounds
            .insert("fights-attacks".into(), bounds.clone());
        column()
            .flex_1()
            .on_prepaint(move |now, window, _| {
                if bounds.replace(now).size.width != now.size.width {
                    window.request_animation_frame();
                }
            })
            .children(met.then_some(header))
            .child(
                div()
                    .id("fights-attacks")
                    .role(Role::ListBox)
                    .aria_label("Attacks")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .children(lines),
            )
            .into_any_element()
    }

    fn attack_line(
        &self,
        (context, param): (FeatureContext, u32),
        attack: &Attack,
        name: String,
        chosen: bool,
        columns: &[Value],
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let act = attack.act;
        let mut about: Vec<String> = Vec::new();
        about.extend(
            attack
                .parts()
                .map(|(fewest, most)| parts_name(fewest, most)),
        );
        let phase = attack.phase.filter(|_| self.fights.phase.is_none());
        about.extend(phase.map(|phase| format!("phase {}", phase + 1)));
        // The last part of a combo tells it from others that begin the same.
        let last = match attack.versions.first() {
            Some(version) => version.attacks.last(),
            None => attack.known.last(),
        };
        let accent = self.ui.appearance.accent();
        let values = columns.iter().map(|column| {
            muted(column.value(attack))
                .w(dp(column.width()))
                .flex_shrink_0()
                .text_right()
                .text_size(dp(13.))
        });
        let numbers = match (attack.uses.len(), attack.hit.all) {
            (0, _) => None,
            // It can't hit, or was always out of reach.
            (1, 0) => Some(muted("1 use")),
            (uses, 0) => Some(muted(format!("{uses} uses"))),
            _ if !attack.can_hit() => Some(muted(format!("{} uses", attack.uses.len()))),
            _ => Some(share_view(attack.hit, 104.)),
        };
        row()
            .id(("attack", usize::from(act)))
            .role(Role::ListBoxOption)
            .aria_label(format!(
                "{name}, hit you {} of {}",
                attack.hit.some, attack.hit.all
            ))
            .aria_selected(chosen)
            .w_full()
            .h(dp(48.))
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .when(chosen, |s| s.bg(rgba((accent << 8) | 0x1c)))
            .children(self.attack_picture(context, param, last.copied(), None))
            .child(
                column()
                    .flex_1()
                    .child(label(name).text_size(dp(14.)).truncate())
                    .children(
                        (!about.is_empty())
                            .then(|| muted(about.join(" · ")).text_size(dp(12.)).truncate()),
                    ),
            )
            .children(numbers)
            .children(values)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::Fights(Edit::Attack(act)), window, cx);
            }))
    }
}
