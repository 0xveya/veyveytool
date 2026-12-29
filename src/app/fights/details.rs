//! One attack of the boss: how it goes, and when it hit the player.
use super::*;
use attacks::{parts_name, seconds, share_view};
use gpui::component::{ElementExt as _, menu::DropdownMenu as _};
use veyveytool_core::fights::attacks::{Attack, Part};
use veyveytool_fights::share::Share;

/// What the details are about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum Tab {
    #[default]
    Dodges,
    Punishes,
    Behavior,
}

const TABS: [(Tab, &str); 3] = [
    (Tab::Dodges, "Dodges"),
    (Tab::Punishes, "Punishes"),
    (Tab::Behavior, "Behavior"),
];
/// Where there is this much room, the dodges are beside the other tabs.
const WIDE: f32 = 940.;
/// Where there is this much room, everything is shown at once.
const WIDEST: f32 = 1240.;
/// How wide the behavior is then.
const BEHAVIOR: f32 = 300.;
/// How many versions have a tab. The rest are in a menu.
const VERSIONS: usize = 3;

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

/// "Hit you 20 of 99  20%".
pub(super) fn hit_view(hit: Share) -> Div {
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
}

impl FightsState {
    /// Which uses of an attack the details are about.
    pub(super) fn shown_uses(&self, attack: &Attack) -> Which {
        match self.which {
            Some(Which::Version(place)) if place >= attack.versions.len() => usual(attack),
            Some(Which::Interrupted) if attack.count(Which::Interrupted) == 0 => usual(attack),
            Some(which) => which,
            None => usual(attack),
        }
    }
}

impl Desktop {
    pub(super) fn attack_details(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.fights.film.hide();
        if !self.fights.combos {
            return self.single_details(context, window, cx);
        }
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
        let name = self.act_names(context, param)(attack.act);
        let which = self.fights.shown_uses(attack);
        let met = attack.count(which) > 0;
        let (parts, other) = attack.shown_threats(which, &list.form);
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
        let version = match which {
            Which::Version(place) => attack.versions.get(place),
            _ => attack.versions.first(),
        };
        let chain = version.map_or(&attack.known, |version| &version.attacks);
        let act = BossAct {
            param,
            act: attack.act,
        };
        let inspect = self.inspect_button(context, act, chain, cx);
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
            .children((hit.all > 0 && attack.can_hit()).then(|| hit_view(hit)))
            .children(inspect);
        let versions = self.versions_view(context, param, attack, which, cx);
        let bounds = self
            .ui
            .bounds
            .entry("fights-details".into())
            .or_default()
            .clone();
        let width = scale::units(bounds.get().size.width);
        let widest = width >= WIDEST;
        let wide = width >= WIDE;
        let chosen = match self.fights.tab {
            Tab::Dodges if wide => Tab::Punishes,
            chosen => chosen,
        };
        let shown: Vec<(Tab, AnyElement)> = TABS
            .into_iter()
            .filter(|(tab, _)| widest || *tab == chosen || wide && *tab == Tab::Dodges)
            .map(|(tab, _)| {
                let view = match tab {
                    Tab::Dodges => {
                        let parts = (&parts[..], other);
                        self.dodges_view(context, param, attack, parts, cx)
                            .unwrap_or_else(|| self.parts_view(context, param, met, parts))
                    }
                    Tab::Punishes => self.punishes_view(context, list, attack, &parts, cx),
                    Tab::Behavior => self.behavior_view(context, list, attack, cx),
                };
                (tab, view)
            })
            .collect();
        let accent = ACCENT.get();
        let choices = TABS
            .into_iter()
            .filter(|(tab, _)| !wide || *tab != Tab::Dodges);
        let tabs = choices.map(|(tab, name)| {
            let on = tab == chosen;
            div()
                .id(name)
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(on)
                .h_full()
                .px_3()
                .flex()
                .items_center()
                .text_size(dp(13.))
                .border_b_2()
                .border_color(if on {
                    rgb(accent).into()
                } else {
                    transparent_black()
                })
                .when(!on, |s| {
                    s.cursor_pointer()
                        .text_color(MUTED.rgb())
                        .hover(|s| s.text_color(TEXT.rgb()))
                })
                .child(name)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::Fights(Edit::Tab(tab)), window, cx);
                }))
        });
        let tabs = row()
            .h(dp(28.))
            .flex_shrink_0()
            .px_1()
            .border_b_1()
            .border_color(BORDER.rgb())
            .children(tabs.collect::<Vec<_>>());
        let mut tabs = Some(tabs);
        let over = (!wide).then(|| tabs.take()).flatten();
        let sections = shown.into_iter().enumerate().map(|(place, (tab, view))| {
            let name = TABS.iter().find(|(other, _)| *other == tab);
            let name = name.map_or("", |(_, name)| *name);
            let named = widest || wide && tab == Tab::Dodges;
            let title = match named {
                true => {
                    let name = label(name)
                        .flex_shrink_0()
                        .px_3()
                        .text_size(dp(13.))
                        .font_weight(FontWeight::SEMIBOLD);
                    // As high as the tabs beside it.
                    let name = name.when(!widest, |s| s.h(dp(28.)).flex().items_center());
                    Some(name)
                }
                false => tabs.take(),
            };
            column()
                .map(|s| match widest && tab == Tab::Behavior {
                    true => s.w(dp(BEHAVIOR)).flex_shrink_0(),
                    false => s.flex_1().min_w_0(),
                })
                .h_full()
                .gap_1()
                .when(place > 0, |s| s.border_l_1().border_color(BORDER.rgb()))
                .children(title)
                .child(view)
        });
        column()
            .flex_1()
            .gap_2()
            .on_prepaint(move |now, window, _| {
                if bounds.replace(now).size.width != now.size.width {
                    window.request_animation_frame();
                }
            })
            .child(title)
            .children(versions)
            .children(over)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .children(sections.collect::<Vec<_>>()),
            )
            .into_any_element()
    }

    /// Shows the attack in Bosses & AI.
    pub(super) fn inspect_button(
        &self,
        context: FeatureContext,
        BossAct { param, act }: BossAct,
        attacks: &[i32],
        cx: &Context<Self>,
    ) -> Option<Button> {
        #[cfg(feature = "inspector")]
        {
            let wanted = self.wanted_boss(context, self.fights.book.as_deref()?)?;
            let action = self.boss_link(wanted, param, act, attacks)?;
            let tooltip = "Show in Bosses & AI";
            let action = Action::Inspector(action);
            let button = self.icon_button("fights-inspect", "flow", tooltip, action, true, cx);
            Some(button.xsmall())
        }
        #[cfg(not(feature = "inspector"))]
        {
            let _ = (context, param, act, attacks, cx);
            None
        }
    }

    /// The parts of an attack when it isn't known what the player did about them.
    fn parts_view(
        &self,
        context: FeatureContext,
        param: u32,
        met: bool,
        (parts, other): (&[Part], usize),
    ) -> AnyElement {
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
        .border_color(BORDER.rgb());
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
        div()
            .id("fights-details")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(table)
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
        let shown = |place: usize| {
            let common = place < VERSIONS && attack.versions[place].uses > 0;
            common || which == Which::Version(place)
        };
        let mut others = Vec::new();
        for (place, version) in attack.versions.iter().enumerate() {
            let choice = Which::Version(place);
            let name = parts_name(version.parts, version.parts);
            if shown(place) {
                let last = version.attacks.last().copied();
                choices.push((choice, name, version.uses, last));
            } else {
                let name = match version.uses {
                    0 => format!("{name} · not seen here"),
                    uses => format!("{name} · {uses}"),
                };
                others.push((name, choice));
            }
        }
        if interrupted > 0 {
            choices.push((Which::Interrupted, "Interrupted".into(), interrupted, None));
        }
        let accent = ACCENT.get();
        let choices = choices.into_iter().map(|(choice, name, uses, animation)| {
            let on = choice == which;
            let picture = animation
                .and_then(|animation| {
                    self.attack_picture(context, param, Some(animation), Shows::Swing)
                })
                .map(|picture| picture.w(dp(28.)).h(dp(21.)));
            row()
                .id(SharedString::from(format!("version-{choice:?}")))
                .role(Role::RadioButton)
                .aria_label(match uses {
                    0 => name.clone(),
                    1 => format!("{name}, 1 use"),
                    uses => format!("{name}, {uses} uses"),
                })
                .aria_selected(on)
                .h(dp(28.))
                .px_2()
                .gap(dp(6.))
                .rounded_md()
                .text_size(dp(12.))
                .bg(HOVER.rgb())
                .when(on, |s| s.bg(rgba((accent << 8) | 0x30)))
                .when(!on, |s| {
                    s.cursor_pointer()
                        .text_color(MUTED.rgb())
                        .hover(|s| s.text_color(TEXT.rgb()))
                })
                .children(picture)
                .child(name)
                .children((uses > 0).then(|| muted(uses.to_string()).text_size(dp(12.))))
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
        let window = moves.and_then(|moves| moves.parts(part.animation)?.get(part.id.part));
        let shows = window.map_or(Shows::Swing, |window| Shows::At(window.pose()));
        self.attack_picture(context, param, Some(part.animation), shows)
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
        .border_color(DIVIDER.rgb())
    }
}
