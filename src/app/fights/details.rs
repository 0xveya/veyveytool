//! One attack of the boss: how it goes, and when it hit the player.
use super::*;
use attacks::{parts_name, seconds, share_view};
use gpui::component::menu::DropdownMenu as _;
use veyveytool_core::fights::attacks::{Attack, Part};

/// How many versions have a tab. The rest are in a menu.
const TABS: usize = 3;

/// What is shown until something is chosen: how the attack usually goes, once
/// that can be told.
fn usual(attack: &Attack) -> Which {
    match attack.versions.first() {
        Some(version) if version.hit.share().is_some() => Which::Version(0),
        _ => Which::All,
    }
}

/// The columns of the table: a part, when it comes, and what it did if the
/// attack was ever met.
fn part_line(part: Div, at: Div, did: Option<[Div; 2]>) -> Div {
    row()
        .w_full()
        .px_3()
        .gap_3()
        .flex_shrink_0()
        .text_size(dp(13.))
        .child(part.flex_1())
        .child(at.w(dp(64.)).flex_shrink_0().text_right())
        .children(did.into_iter().flat_map(|[hit, likely]| {
            [
                hit.w(dp(104.)).flex_shrink_0().text_right(),
                likely.w(dp(64.)).flex_shrink_0().text_right(),
            ]
        }))
}

impl FightsState {
    /// Which uses of an attack the details are about.
    pub(super) fn shown_uses(&self, attack: &Attack) -> Which {
        match self.which {
            Some(Which::Version(place)) if place >= attack.versions.len() => usual(attack),
            Some(which) => which,
            None => usual(attack),
        }
    }
}

impl Desktop {
    pub(super) fn attack_details(
        &mut self,
        context: FeatureContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(lists) = self.fights.lists.clone() else {
            return div().into_any_element();
        };
        let shown = self.fights.form().zip(self.fights.attack());
        let shown = shown.map(|(list, attack)| (list.param, attack.act));
        let found = shown.and_then(|(param, act)| {
            let list = lists.iter().find(|list| list.param == param)?;
            let mut all = list.met.iter().chain(&list.unseen);
            Some((list, all.find(|attack| attack.act == act)?))
        });
        let Some((list, attack)) = found else {
            return div().into_any_element();
        };
        let param = list.param;
        let name = self.act_names(context, Some(param))(attack.act);
        let met = !attack.uses.is_empty();
        let which = self.fights.shown_uses(attack);
        let moves = list.form.moves.as_ref();
        let (parts, other) = match (met, moves) {
            (true, _) => attack.threats(which),
            (false, Some(moves)) => (attack.known_threats(moves), 0),
            (false, None) => (Vec::new(), 0),
        };
        let back = self.fights.one_pane.then(|| {
            self.icon_button(
                "fights-back",
                "back",
                "Back to the attacks",
                Action::Fights(Edit::Back),
                true,
                cx,
            )
        });
        let hit = attack.hit;
        let title = row()
            .flex_shrink_0()
            .px_3()
            .pt_2()
            .gap_2()
            .children(back)
            .child(
                label(name)
                    .flex_1()
                    .truncate()
                    .text_size(dp(16.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .children((hit.all > 0 && attack.can_hit()).then(|| {
                let numbers = match hit.share() {
                    Some(share) => {
                        format!("{} of {}  {}", hit.some, hit.all, attempts::percent(share))
                    }
                    None => format!("{} of {}", hit.some, hit.all),
                };
                row()
                    .flex_shrink_0()
                    .gap(dp(6.))
                    .text_size(dp(13.))
                    .child(muted("Hit you"))
                    .child(label(numbers).font_weight(FontWeight::SEMIBOLD))
            }));
        let versions = self.versions_view(context, param, attack, which, cx);
        if let Some(dodges) = self.dodges_view(context, param, attack, (&parts, other), cx) {
            return column()
                .flex_1()
                .gap_2()
                .child(title)
                .children(versions)
                .child(dodges)
                .into_any_element();
        }
        let lines = parts
            .iter()
            .enumerate()
            .map(|(place, part)| self.part_view(context, param, place, part, met));
        let caption = |text: &'static str| muted(text).text_size(dp(12.));
        let header = part_line(
            caption("Part"),
            caption("Comes at"),
            met.then(|| [caption("Hit you"), caption("Likely")]),
        )
        .h(dp(26.))
        .border_b_1()
        .border_color(rgb(BORDER));
        let others = (other > 0).then(|| {
            let did = [label(other.to_string()), div()];
            part_line(label("Other"), div(), Some(did)).h(dp(32.))
        });
        let table = match parts.is_empty() && others.is_none() {
            true => muted("Can't hit").px_3().into_any_element(),
            false => column()
                .child(header)
                .children(lines.collect::<Vec<_>>())
                .children(others)
                .into_any_element(),
        };
        column()
            .flex_1()
            .gap_2()
            .child(title)
            .children(versions)
            .child(
                div()
                    .id("fights-details")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(table),
            )
            .into_any_element()
    }

    /// The ways in which the attack goes on, when there is more than one.
    fn versions_view(
        &self,
        context: FeatureContext,
        param: u32,
        attack: &Attack,
        which: Which,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let interrupted = attack.count(Which::Interrupted);
        if attack.versions.len() + usize::from(interrupted > 0) < 2 {
            return None;
        }
        let mut choices = vec![(Which::All, "All".to_owned(), attack.uses.len(), None)];
        // Long combos branch into many versions that were each seen once or twice.
        let shown = |place| place < TABS || which == Which::Version(place);
        let mut others = Vec::new();
        for (place, version) in attack.versions.iter().enumerate() {
            let choice = Which::Version(place);
            let name = parts_name(version.parts, version.parts);
            if shown(place) {
                let last = version.attacks.last().copied();
                choices.push((choice, name, version.uses, last));
            } else {
                others.push((format!("{name} · {}", version.uses), choice));
            }
        }
        if interrupted > 0 {
            choices.push((Which::Interrupted, "Interrupted".into(), interrupted, None));
        }
        let accent = self.ui.appearance.accent();
        let choices = choices.into_iter().map(|(choice, name, uses, animation)| {
            let on = choice == which;
            let picture = animation
                .and_then(|animation| self.attack_picture(context, param, Some(animation), None))
                .map(|picture| picture.w(dp(28.)).h(dp(21.)));
            row()
                .id(SharedString::from(format!("version-{choice:?}")))
                .role(Role::RadioButton)
                .aria_label(format!("{name}, {uses} uses"))
                .aria_selected(on)
                .h(dp(28.))
                .px_2()
                .gap(dp(6.))
                .rounded_md()
                .text_size(dp(12.))
                .bg(rgb(TRACK))
                .when(on, |s| s.bg(rgba((accent << 8) | 0x30)))
                .when(!on, |s| {
                    s.cursor_pointer()
                        .text_color(rgb(MUTED))
                        .hover(|s| s.text_color(rgb(TEXT)))
                })
                .children(picture)
                .child(name)
                .child(muted(uses.to_string()).text_size(dp(12.)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::Fights(Edit::Which(choice)), window, cx);
                }))
        });
        Some(
            row()
                .flex_shrink_0()
                .flex_wrap()
                .px_3()
                .gap(dp(6.))
                .children(choices.collect::<Vec<_>>())
                .children((!others.is_empty()).then(|| {
                    let desktop = cx.entity();
                    Button::new("fights-versions")
                        .ghost()
                        .xsmall()
                        .label(format!("{} more", others.len()))
                        .dropdown_caret(true)
                        .dropdown_menu(move |mut menu, _, _| {
                            for (name, choice) in &others {
                                let action = Action::Fights(Edit::Which(*choice));
                                menu = menu.item(Desktop::menu_action(&desktop, name, action));
                            }
                            menu.scrollable(true).max_h(dp(320.))
                        })
                })),
        )
    }

    /// The boss when a part begins to hit.
    pub(super) fn part_picture(
        &self,
        context: FeatureContext,
        param: u32,
        part: &Part,
    ) -> Option<Stateful<Div>> {
        let moves = self.fights.form().and_then(|list| list.form.moves.as_ref());
        let window = moves.and_then(|moves| moves.parts(part.animation)?.get(part.part));
        let seconds = window.map(|window| window.pose());
        self.attack_picture(context, param, Some(part.animation), seconds)
    }

    fn part_view(
        &self,
        context: FeatureContext,
        param: u32,
        place: usize,
        part: &Part,
        met: bool,
    ) -> Div {
        let picture = self.part_picture(context, param, part);
        let likely = part.hit.likely().map_or(String::new(), |(low, high)| {
            format!("{:.0}–{:.0}%", low * 100., high * 100.)
        });
        part_line(
            row()
                .gap_3()
                .children(picture)
                .child(label((place + 1).to_string()).font_weight(FontWeight::SEMIBOLD)),
            label(seconds(part.at)),
            met.then(|| [share_view(part.hit, 104.), muted(likely)]),
        )
        .h(dp(48.))
        .border_b_1()
        .border_color(rgb(DIVIDER))
    }
}
