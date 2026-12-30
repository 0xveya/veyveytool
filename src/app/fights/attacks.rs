//! What the boss can do, and how often each of it hit the player.
use super::*;
use veyveytool_core::fights::attacks::{self, Attacks};
use veyveytool_fights::{Ticks, share::Share};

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

/// What an attack is called among others that aren't attacks: its name, or "Attack 3000".
pub(super) fn attack_name(names: &HashMap<i32, String>, animation: i32) -> String {
    let number = veyveytool_fights::uses::attack(animation).unwrap_or(animation);
    let name = names.get(&number).cloned();
    name.unwrap_or_else(|| format!("Attack {number}"))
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
        lists.find(|list| list.param == param || list.also.contains(&param))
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
