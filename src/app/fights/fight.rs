//! One recorded fight from start to end.
use super::*;
use gpui::component::menu::DropdownMenu as _;
use strats::Spot;
use veyveytool_core::fights::{
    behavior::RINGS,
    book::{Moment, What},
};
use veyveytool_fights::{lengths::Usual, openings::Opening};

/// How wide the length of an opening is.
const OPENING: f32 = 56.;

/// How long the player had, muted when they were on the ground at first.
fn opening_view(openings: &[Opening]) -> AnyElement {
    let length: Ticks = openings.iter().map(|one| one.length()).sum();
    if length == 0 {
        return muted("").into_any_element();
    }
    let has = |is: fn(&Opening) -> bool| openings.iter().any(is);
    let (cut, down, far) = (has(|one| one.cut), has(|one| one.down), has(|one| one.far));
    let usual = if cut {
        Usual::AtLeast(length)
    } else {
        Usual::Is(length)
    };
    let about = [
        (down, "Began once you were up"),
        (far, "Ended by an attack out of reach"),
    ];
    let about = about
        .into_iter()
        .filter_map(|(is, text)| is.then_some(text));
    let about = SharedString::from(about.collect::<Vec<_>>().join("\n"));
    label(attacks::usual_name(usual))
        .text_color(if down { MUTED.rgb() } else { GOOD.rgb() })
        .id("opening")
        .when(!about.is_empty(), |s| {
            s.tooltip(move |window, cx| {
                gpui::component::tooltip::Tooltip::new(about.clone()).build(window, cx)
            })
        })
        .into_any_element()
}

/// Rows with something the boss or the player did, and the lines between them.
///
/// `boss` names who did it, in a fight against several. `openings` are those that it
/// left. `star` saves it.
fn moment_view(
    moment: &Moment,
    phases: &[String],
    act_name: &impl Fn(BossAct) -> String,
    boss: Option<&str>,
    openings: &[Opening],
    star: Option<Div>,
) -> Div {
    let (text, color) = match moment.what {
        What::Act(act) => (act_name(act), TEXT.get()),
        What::Stagger(_) => ("Staggered".into(), MUTED.get()),
        What::Pause => ("No attack".into(), MUTED.get()),
        What::Phase(phase) => {
            let name = phases.get(phase).cloned();
            (name.unwrap_or_default(), MUTED.get())
        }
        What::Failed(fatal) => (
            format!("Failed · {}", fatal_name(fatal, act_name)),
            BAD.get(),
        ),
        What::Died => ("You died".into(), BAD.get()),
        What::Killed => ("Killed".into(), GOOD.get()),
        What::Left => ("Left".into(), WARNING.get()),
    };
    let is_event = !matches!(moment.what, What::Act(_) | What::Stagger(_) | What::Pause);
    let taken = match &moment.taken[..] {
        [] => String::new(),
        [one] => one.to_string(),
        several => format!("{}× {}", several.len(), several.iter().sum::<i32>()),
    };
    let landed = match moment.landed {
        0 => String::new(),
        1 => moment.damage.to_string(),
        several => format!("{several}× {}", moment.damage),
    };
    let text = label(text).text_color(rgb(color)).truncate();
    if is_event {
        // It has the whole line for itself.
        let text = text.font_weight(FontWeight::SEMIBOLD);
        return fight_row(muted(clock(moment.at)), text, None);
    }
    let numbers = [
        opening_view(openings),
        label(taken).text_color(BAD.rgb()).into_any_element(),
        label(landed).into_any_element(),
    ];
    let boss = boss.map(|boss| muted(boss.to_owned()).min_w_0().truncate());
    let what = row().min_w_0().gap_2();
    let what = match boss {
        Some(boss) => what.child(text.flex_shrink_0()).child(boss),
        None => what.child(text),
    };
    let what = match star {
        Some(star) => what.child(div().flex_1()).child(star.flex_shrink_0()),
        None => what,
    };
    fight_row(muted(clock(moment.at)), what, Some(numbers))
}

fn fight_row(at: Div, what: Div, numbers: Option<[AnyElement; 3]>) -> Div {
    let numbers = numbers.into_iter().flatten().zip([OPENING, 64., 64.]);
    row()
        .w_full()
        .px_3()
        .gap_3()
        .flex_shrink_0()
        .text_size(dp(13.))
        .child(at.w(dp(40.)).flex_shrink_0())
        .child(what.flex_1())
        .children(numbers.map(|(number, width)| {
            let number = div()
                .w(dp(width))
                .flex_shrink_0()
                .text_right()
                .child(number);
            number.whitespace_nowrap()
        }))
}

impl Desktop {
    pub(super) fn fight_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let entry = self.fights.shown()?;
        let (id, number) = (entry.id, entry.number);
        let (text, mode) = match entry.mode {
            Mode::Attempt => ("Count as practice", Mode::Practice),
            Mode::Practice => ("Count as an attempt", Mode::Attempt),
        };
        let desktop = cx.entity();
        let entry = entry.clone();
        Some(
            Button::new("fight-menu")
                .ghost()
                .xsmall()
                .icon(icon("more").size(dp(16.)))
                .accessibility_label("Change this fight")
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                    let mut menu = menu.item(Desktop::menu_action(
                        &desktop,
                        text,
                        Action::Fights(Edit::SetMode(id, mode)),
                    ));
                    let moves = desktop.read(cx).category_moves(&entry, &desktop);
                    if !moves.is_empty() {
                        menu = menu.separator().label("Move to");
                        menu = moves.into_iter().fold(menu, |menu, one| menu.item(one));
                    }
                    menu.separator().item(Desktop::menu_action(
                        &desktop,
                        "Delete…",
                        Action::Fights(Edit::Ask(Deletion::Fight { id, number })),
                    ))
                })
                .into_any_element(),
        )
    }

    pub(super) fn recorded_fight_view(
        &mut self,
        context: FeatureContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entry) = self.fights.shown().cloned() else {
            return div().into_any_element();
        };
        let Some(fight) = self
            .fights
            .fight
            .clone()
            .filter(|fight| fight.id == entry.id)
        else {
            return div().into_any_element();
        };
        let act_name = self.all_act_names(context);
        let bosses: HashMap<u32, String> = self.boss_names().into_iter().collect();
        let boss = move |state: &FightsState, param| {
            let list = state.list_of(param).filter(|_| bosses.len() > 1)?;
            bosses.get(&list.param).cloned()
        };
        let scroll = self
            .ui
            .lists
            .entry(format!("fight-{}", entry.id))
            .or_default()
            .clone();
        let asked = self.fights.opened_at;
        if asked.is_some()
            && std::mem::take(&mut self.fights.reveal_use)
            && let Some(row) = fight.moments.iter().position(|one| one.used == asked)
        {
            scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        let names = ["Opening", "Hit you", "You hit"];
        let names = names.map(|name| muted(name).text_size(dp(12.)).into_any_element());
        let header = fight_row(div(), div(), Some(names))
            .h(dp(24.))
            .border_b_1()
            .border_color(BORDER.rgb());
        let back = self.icon_button(
            "fights-close",
            "back",
            "Back to the attacks",
            Action::Fights(Edit::Back),
            true,
            cx,
        );
        let book = self.fights.book.as_deref();
        let broken = book.map(|book| categories::broken_names(book, &entry));
        let phases = book.map_or(Vec::new(), |book| book.phases.clone());
        let broken = broken.unwrap_or_default();
        let summary = fight_summary(&entry, &fight, (&phases, broken), back);
        let chosen = self.fights.attack;
        let accent = ACCENT.get();
        let saved = self.saved();
        let rest = Arc::clone(&self.fights.rest);
        let list = uniform_list(
            "fight-moments",
            fight.moments.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let listed = this.fights.form();
                range
                    .map(|place| {
                        let moment = &fight.moments[place];
                        let act = match moment.what {
                            What::Act(act) => Some(act),
                            _ => None,
                        };
                        let boss = act.and_then(|act| boss(&this.fights, act.param));
                        let is_chosen = act.is_some_and(|act| {
                            let list = this.fights.list_of(act.param);
                            Some(act.act) == chosen
                                && list.map(|list| list.param) == listed.map(|list| list.param)
                        });
                        let used = act.and(moment.used).map(|used| strats::Moment {
                            fight: fight.id,
                            place: used,
                            punish: None,
                        });
                        let star = used.and_then(|one| {
                            let star = this.star(&saved, (Spot::Fight, one), "{act}".into(), cx)?;
                            let always = saved.has(one) || this.is_saving(Spot::Fight, one);
                            let star = div().child(star).when(!always, |s| {
                                s.opacity(0.).group_hover("fight-moment", |s| s.opacity(1.))
                            });
                            // The rest of the line opens the attack.
                            let star = star.id("star").on_click(|_, _, cx| cx.stop_propagation());
                            Some(div().child(star))
                        });
                        let followed = |place: usize| rest.get(&fight.id)?.get(place);
                        let openings = match moment.what {
                            What::Act(_) => {
                                let followed = moment.used.and_then(followed);
                                followed.map_or(&[][..], |one| one.after.as_slice())
                            }
                            What::Stagger(place) => {
                                followed(place).map_or(&[][..], |one| &one.stance_breaks)
                            }
                            _ => &[],
                        };
                        moment_view(moment, &phases, &act_name, boss.as_deref(), openings, star)
                            .group("fight-moment")
                            .id(place)
                            .h(dp(28.))
                            .when(place % 2 == 1, |s| s.bg(SURFACE.rgb()))
                            .when(is_chosen, |s| s.bg(rgba((accent << 8) | 0x1c)))
                            .when(asked.is_some() && moment.used == asked, |s| {
                                s.bg(rgba((accent << 8) | 0x40))
                            })
                            .when_some(act, |s, act| {
                                s.cursor_pointer().hover(|s| s.bg(HOVER.rgb())).on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.action(
                                            Action::Fights(Edit::AttackOf(act)),
                                            window,
                                            cx,
                                        );
                                    }),
                                )
                            })
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .flex_1();
        column()
            .flex_1()
            .child(summary)
            .child(header)
            .child(list)
            .into_any_element()
    }
}

/// How long it took, how it went and what the player fought with.
fn fight_summary(
    entry: &Entry,
    fight: &Fight,
    (phases, broken): (&[String], Vec<String>),
    back: impl IntoElement,
) -> Div {
    let fact = |name: String, value: String| {
        row().flex_shrink_0().gap(dp(6.)).child(muted(name)).child(
            label(value)
                .text_size(dp(13.))
                .font_weight(FontWeight::SEMIBOLD),
        )
    };
    let summary = &entry.summary;
    let mut facts = vec![fact("Total".into(), clock(entry.time()))];
    if entry.phases.len() > 1 {
        let named = (entry.phases.iter())
            .filter_map(|phase| Some((phases.get(phase.place)?.clone(), clock(phase.length))));
        facts.extend(named.map(|(name, length)| fact(name, length)));
    }
    if let Some(left) = summary.boss_left.filter(|left| *left > 0.) {
        facts.push(fact("Boss left".into(), attempts::percent(left)));
    }
    facts.push(fact("Hits taken".into(), entry.hits.to_string()));
    let mut facts: Vec<AnyElement> = facts
        .into_iter()
        .map(IntoElement::into_any_element)
        .collect();
    if let Some(spent) = fight.spent {
        let spent = [
            (
                "Hitting",
                spent.hitting,
                "Attacking, whether it landed or not".to_owned(),
            ),
            (
                "Chasing",
                spent.chasing,
                format!("Walking up to a boss more than {} m away", RINGS[0]),
            ),
            (
                "Waiting",
                spent.waiting,
                "Everything else, such as dodging".into(),
            ),
        ];
        facts.extend(spent.map(|(name, ticks, about)| {
            fact(name.into(), clock(ticks))
                .id(name)
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(about.clone()).build(window, cx)
                })
                .into_any_element()
        }));
    }
    let setup = &fight.setup;
    let mut with = Vec::new();
    if setup.level > 0 {
        with.push(format!("Level {}", setup.level));
    }
    if setup.cycle > 0 {
        with.push(format!("NG+{}", setup.cycle));
    }
    // Two of the same weapon, one in each hand.
    match &setup.weapons[..] {
        [right, left] if right == left => with.push(format!("2 {right}")),
        weapons => with.extend(weapons.iter().cloned()),
    }
    row()
        .flex_shrink_0()
        .flex_wrap()
        .px_3()
        .py_2()
        .gap_x_4()
        .gap_y_1()
        .child(back)
        .children(facts)
        .child(muted(with.join(" · ")))
        .children(broken.into_iter().map(|broken| {
            row()
                .flex_shrink_0()
                .gap(dp(6.))
                .text_size(dp(13.))
                .text_color(BAD.rgb())
                .child(icon("close").size(dp(13.)).text_color(BAD.rgb()))
                .child(broken)
        }))
}
