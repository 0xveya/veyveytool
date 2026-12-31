//! One recorded fight from start to end.
use super::*;
use gpui::component::menu::DropdownMenu as _;
use strats::Spot;
use veyveytool_core::fights::{
    book::{Moment, What},
    course,
};
use veyveytool_fights::openings::Opening;

/// How wide the length of an opening is.
const OPENING: f32 = 56.;

/// How long the player had, muted when they were on the ground at first. "≥ 1.20 s" when
/// something else than an attack ended it.
fn opening_view(openings: &[Opening]) -> AnyElement {
    let length: Ticks = openings.iter().map(|one| one.length()).sum();
    if length == 0 {
        return muted("").into_any_element();
    }
    let has = |is: fn(&Opening) -> bool| openings.iter().any(is);
    let (cut, down, far) = (has(|one| one.cut), has(|one| one.down), has(|one| one.far));
    let length = attacks::seconds(length);
    let length = if cut { format!("≥ {length}") } else { length };
    let about = [
        (down, "Began once you were up"),
        (far, "Ended by an attack out of reach"),
    ];
    let about = about
        .into_iter()
        .filter_map(|(is, text)| is.then_some(text));
    let about = SharedString::from(about.collect::<Vec<_>>().join("\n"));
    label(length)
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
/// left. `star` saves it. `attack` is what an attack without an act is called.
fn moment_view(
    moment: &Moment,
    phases: &[String],
    (act_name, attack): (&impl Fn(BossAct) -> String, Option<&str>),
    boss: Option<&str>,
    openings: &[Opening],
    star: Option<Div>,
) -> Div {
    let (text, color) = match moment.what {
        What::Act(act) => (act_name(act), TEXT.get()),
        What::Attack(_) => (attack.unwrap_or_default().to_owned(), TEXT.get()),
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
    let is_event = !matches!(
        moment.what,
        What::Act(_) | What::Attack(_) | What::Stagger(_) | What::Pause
    );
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

    /// What the attacks without an act are called, by the places of their moments.
    fn lone_attacks(
        &self,
        context: FeatureContext,
        entry: &Entry,
        moments: &[Moment],
    ) -> HashMap<usize, String> {
        let bosses: HashMap<u32, u32> = entry.story.bosses().collect();
        let mut names: HashMap<u32, AttackNames> = HashMap::new();
        let mut called = HashMap::new();
        for (place, moment) in moments.iter().enumerate() {
            let What::Attack(animation) = moment.what else {
                continue;
            };
            let by = moment.used.and_then(|used| entry.story.uses.get(used));
            let param = by.and_then(|by| bosses.get(&by.thing)).copied();
            let param = param.unwrap_or_default();
            let list = self.fights.list_of(param);
            let param = list.map_or(param, |list| list.param);
            let names = names
                .entry(param)
                .or_insert_with(|| self.attack_names(context, param));
            called.insert(place, names.of_animation(animation));
        }
        called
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
        let attacks = self.lone_attacks(context, &entry, &fight.moments);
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
        let used = self.fights.opened_at;
        let asked = used.and_then(|_| fight.moments.iter().position(|one| one.used == used));
        let asked = asked.or(self.fights.opened_line);
        if let Some(line) = asked
            && std::mem::take(&mut self.fights.reveal_line)
        {
            scroll.scroll_to_item(line, ScrollStrategy::Center);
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
        let from = book.and_then(|book| self.save_of_fight(book, &entry, cx));
        let summary = fight_summary(&entry, &fight, (&phases, broken), back, from);
        let strip = self.course_strip(&fight, &phases, cx);
        let chosen = self.fights.went_in(entry.id);
        let accent = ACCENT.get();
        let saved = self.saved();
        let outcomes = Arc::clone(&self.fights.outcomes);
        let list = uniform_list(
            "fight-moments",
            fight.moments.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|place| {
                        let moment = &fight.moments[place];
                        let act = match moment.what {
                            What::Act(act) => Some(act),
                            _ => None,
                        };
                        let boss = act.and_then(|act| boss(&this.fights, act.param));
                        let attacked = matches!(moment.what, What::Act(_) | What::Attack(_));
                        let attacked = moment.used.filter(|_| attacked);
                        let is_chosen = attacked.is_some_and(|used| chosen.contains(&used));
                        let outcome = |place: usize| outcomes.get(&fight.id)?.get(place);
                        let used = act.and(moment.used);
                        let used = used.filter(|used| outcome(*used).is_some());
                        let used = used.map(|used| strats::Moment {
                            fight: fight.id,
                            place: used,
                        });
                        let star = used.and_then(|one| {
                            let star = this.star(&saved, (Spot::Fight, one), "{act}".into(), cx)?;
                            let always = saved.has(one) || this.is_saving(Spot::Fight, one);
                            let star = div().child(star).when(!always, |s| {
                                s.opacity(0.).group_hover("fight-moment", |s| s.opacity(1.))
                            });
                            // The rest of the line opens the combo.
                            let star = star.id("star").on_click(|_, _, cx| cx.stop_propagation());
                            Some(div().child(star))
                        });
                        let openings = match moment.what {
                            What::Act(_) | What::Attack(_) => {
                                let outcome = moment.used.and_then(outcome);
                                outcome.map_or(&[][..], |one| one.after.as_slice())
                            }
                            What::Stagger(place) => {
                                outcome(place).map_or(&[][..], |one| &one.stance_breaks)
                            }
                            _ => &[],
                        };
                        {
                            let attack = attacks.get(&place).map(String::as_str);
                            let names = (&act_name, attack);
                            moment_view(moment, &phases, names, boss.as_deref(), openings, star)
                        }
                        .group("fight-moment")
                        .id(place)
                        .h(dp(28.))
                        .when(place % 2 == 1, |s| s.bg(SURFACE.rgb()))
                        .when(is_chosen, |s| s.bg(rgba((accent << 8) | 0x1c)))
                        .when(asked == Some(place), |s| s.bg(rgba((accent << 8) | 0x40)))
                        .when_some(attacked, |s, used| {
                            let combo = Edit::ComboOf(fight.id, used, act);
                            s.cursor_pointer()
                                .hover(|s| s.bg(HOVER.rgb()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.action(Action::Fights(combo.clone()), window, cx);
                                }))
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
            .child(strip)
            .child(header)
            .child(list)
            .into_any_element()
    }

    /// The save that a fight was played from. It opens there if it still exists.
    fn save_of_fight(&self, book: &Book, entry: &Entry, cx: &Context<Self>) -> Option<AnyElement> {
        let save = book.saves.iter().find(|save| Some(save.id) == entry.save)?;
        let name = filters::save_name(book, save.id);
        let text = row()
            .gap(dp(6.))
            .child(icon("saves").size(dp(13.)))
            .child(name.clone());
        let Some(there) = self.fought_save(save) else {
            return Some(
                text.text_color(MUTED.rgb())
                    .text_size(dp(13.))
                    .into_any_element(),
            );
        };
        let open = Action::Saves(crate::app::saves::SavesAction::Reveal(there));
        let button = self
            .button("fight-save", "", open, true, cx)
            .ghost()
            .small();
        let button = button.accessibility_label(format!("Show the save {name}"));
        Some(button.child(text).into_any_element())
    }

    /// The whole fight, with a mark for each hit on a boss. The times between them lead
    /// to where they begin.
    fn course_strip(&self, fight: &Fight, phases: &[String], cx: &Context<Self>) -> Div {
        const HEIGHT: f32 = 20.;
        let course = &fight.course;
        let whole = course.length.max(1) as f32;
        let share = |at: Ticks| relative(at as f32 / whole);
        let longest = course.longest_gap();
        let opens = |gap: &std::ops::Range<Ticks>| {
            let line = line_at(&fight.moments, gap.start);
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.action(Action::Fights(Edit::Line(line)), window, cx);
            })
        };
        let gaps = course.gaps().enumerate().map(|(place, gap)| {
            let phase = course.phases.partition_point(|(at, _)| *at <= gap.start);
            let phase = phase.checked_sub(1).map(|place| course.phases[place].1);
            let phase = phase.filter(|_| course.phases.len() > 1);
            let phase = phase.and_then(|phase| phases.get(phase));
            let about = format!("{} without a hit", clock(course::length(&gap)));
            let about = match phase {
                Some(phase) => format!("{about} · {phase}"),
                None => about,
            };
            let about = SharedString::from(about);
            let is_longest = longest.as_ref() == Some(&gap);
            div()
                .id(("gap", place))
                .role(Role::Button)
                .aria_label(about.clone())
                .absolute()
                .top_0()
                .bottom_0()
                .left(share(gap.start))
                .w(share(course::length(&gap)))
                .cursor_pointer()
                .when(is_longest, |s| s.bg(WARNING.alpha(0x40)))
                .hover(|s| s.bg(POPUP_HOVER.rgb()))
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(about.clone()).build(window, cx)
                })
                .on_click(opens(&gap))
        });
        let mark = |at: Ticks, color: u32| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(share(at))
                .w(px(1.))
                .bg(rgb(color))
        };
        let hits = course.hits.iter().map(|at| mark(*at, YOU.get()));
        let begins = course.phases.iter().skip(1);
        let begins = begins.map(|(at, _)| mark(*at, TEXT.get()).w(px(2.)));
        let strip = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h(dp(HEIGHT))
            .rounded(dp(3.))
            .overflow_hidden()
            .bg(HOVER.rgb())
            .children(gaps.collect::<Vec<_>>())
            .children(hits)
            .children(begins);
        let longest = longest.map(|gap| {
            row()
                .id("longest-gap")
                .role(Role::Button)
                .flex_shrink_0()
                .gap(dp(6.))
                .cursor_pointer()
                .on_click(opens(&gap))
                .child(muted("Longest gap"))
                .child(
                    label(clock(course::length(&gap)))
                        .text_size(dp(13.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
        });
        row()
            .flex_shrink_0()
            .px_3()
            .pb_2()
            .gap_3()
            .child(strip)
            .children(longest)
    }
}

/// The line of a fight in which something at this time is.
fn line_at(moments: &[Moment], at: Ticks) -> usize {
    let begun = moments.partition_point(|moment| moment.at <= at);
    begun.saturating_sub(1)
}

/// How long it took, how it went and what the player fought with.
fn fight_summary(
    entry: &Entry,
    fight: &Fight,
    (phases, broken): (&[String], Vec<String>),
    back: impl IntoElement,
    from: Option<AnyElement>,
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
        .children(from)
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
