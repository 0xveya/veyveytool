//! The combos of a boss, followed from attack to attack: a column for each step, and what was
//! chosen in 3D and on the map below them.
use super::*;
use gpui::component::{ElementExt as _, scroll::ScrollableElement as _, tooltip::Tooltip};
use veyveytool_core::fights::attacks::combos::{Beside, Choice};
use veyveytool_fights::share::Share;

/// How wide a column is, and how high its header and its lines.
const COLUMN: f32 = 212.;
const HEADER: f32 = 32.;
const LINE: f32 = 44.;
/// How much of the height the 3D can have below the columns.
const SHARE: f32 = 0.55;

/// Another choice in the last column, or a step further or back, by the key that was pressed.
/// `next` has what came after a path.
fn stepped(path: &Path, key: &str, next: impl Fn(&Path) -> Vec<Choice>) -> Option<Path> {
    let last = path.attacks.len().checked_sub(1)?;
    let before = Path {
        is_start: path.is_start,
        attacks: path.attacks[..last].to_vec(),
    };
    let attacks = |path: &Path| -> Vec<i32> {
        let next = next(path).into_iter();
        let numbers = next.filter_map(|choice| match choice.what {
            Beside::Attack(number) => Some(number),
            Beside::End | Beside::Cut => None,
        });
        numbers.collect()
    };
    let beside = |by: isize| {
        let all = attacks(&before);
        let now = all.iter().position(|one| *one == path.attacks[last])?;
        Some(path.then(last, *all.get(now.checked_add_signed(by)?)?))
    };
    match key {
        "up" => beside(-1),
        "down" => beside(1),
        "right" => Some(path.then(last + 1, *attacks(path).first()?)),
        "left" => (last > 0).then_some(before),
        _ => None,
    }
}

impl FightsState {
    /// The combos of the shown form, and how far they are followed. `None` if there are none.
    fn followed(&self) -> Option<(&Attacks, Path)> {
        let list = self.form()?;
        let path = list.combos.known(&self.path);
        (!path.attacks.is_empty()).then_some((list, path))
    }

    pub(super) fn follow(&mut self, path: Path) {
        self.path = path;
        self.reveal_step = true;
        self.wanted_act = None;
        #[cfg(feature = "viewer3d")]
        {
            self.wanted_try = None;
        }
    }

    pub(super) fn open_path(&mut self, path: Path) {
        self.follow(path);
        self.combos = true;
        self.shows_combo = true;
        self.is_reading = true;
    }

    /// Follows the combos of a form of the boss, beginning with one of them, which is known by
    /// its fight and its place in there.
    pub(super) fn open_combo(&mut self, param: u32, path: Path, first: Option<(i64, usize)>) {
        self.show_form(param);
        self.open_path(path);
        #[cfg(feature = "viewer3d")]
        {
            self.wanted_try = first;
        }
        #[cfg(not(feature = "viewer3d"))]
        let _ = first;
    }

    /// Shows the combo that a use was, or others of its act if that one is filtered out.
    pub(super) fn open_combo_of(&mut self, (fight, place): (i64, usize), act: Option<BossAct>) {
        let mut lists = self.lists.iter().flat_map(|lists| lists.iter());
        let found = lists.find_map(|list| Some((list.param, list.combos.of(fight, place)?)));
        match (found, act) {
            (Some((param, path)), _) => self.open_combo(param, path, Some((fight, place))),
            (None, Some(act)) => self.open_act(act),
            (None, None) => {}
        }
    }

    /// Shows the combos that mostly come of an act, or does so once the boss was read.
    pub(super) fn open_act(&mut self, act: BossAct) {
        self.open_combo(act.param, Path::default(), None);
        self.wanted_act = Some(act);
        self.find_act();
    }

    /// Shows new numbers.
    pub(super) fn take_lists(&mut self, lists: Vec<Attacks>) {
        self.lists = Some(Arc::new(lists));
        self.renew_replay();
        self.find_act();
    }

    fn find_act(&mut self) {
        // Another boss can have the same parameters.
        if !self.is_read() || self.lists.is_none() {
            return;
        }
        if let Some(BossAct { param, act }) = self.wanted_act.take() {
            let list = self.list_of(param);
            let opener = list.and_then(|list| list.combos.opener(act));
            self.path.attacks.extend(opener);
        }
    }

    /// Lists whole combos or single attacks, and goes on with the attack that was open.
    pub(super) fn show_combos(&mut self, combos: bool) {
        if combos == self.combos {
            return;
        }
        if combos {
            if let Some(number) = self.single
                && self.path.attacks.last() != Some(&number)
            {
                self.follow(Path {
                    is_start: false,
                    attacks: vec![number],
                });
            }
            self.shows_combo = self.single.is_some();
        } else if self.shows_combo
            && let Some((_, path)) = self.followed()
            && let Some(number) = path.attacks.last()
        {
            self.open_single(*number);
        }
        self.combos = combos;
    }

    /// Keeps what is shown before nothing was chosen, for when other fights are shown.
    pub(super) fn keep_path(&mut self) {
        if self.path.attacks.is_empty()
            && let Some((_, path)) = self.followed()
        {
            self.path = path;
        }
    }

    /// Follows other combos with the arrow keys. Says whether the key does that.
    pub(super) fn step_path(&mut self, key: &str) -> bool {
        if !matches!(key, "up" | "down" | "left" | "right") {
            return false;
        }
        let Some((list, path)) = self.followed() else {
            return false;
        };
        if let Some(path) = stepped(&path, key, |path| list.combos.next(path)) {
            self.open_path(path);
        }
        true
    }

    /// Which uses of a fight went the shown path.
    pub(super) fn went_in(&self, fight: i64) -> Vec<usize> {
        let Some((list, path)) = self.followed().filter(|_| self.combos) else {
            return Vec::new();
        };
        let combos = &list.combos;
        let went = combos.went(&path).map(|went| &combos.all[went.combo]);
        let here = went.filter(|combo| combo.fight == fight);
        here.map(|combo| combo.place).collect()
    }
}

/// A column of what came after or before something.
struct Column<'a> {
    /// The place of the first attack in it, 0 for the one before the path.
    place: usize,
    title: AnyElement,
    choices: Vec<Choice>,
    /// The attack in it that the path goes through.
    chosen: Option<i32>,
    /// Whether to say how often each came instead of its share.
    counts: bool,
    names: &'a AttackNames,
    /// Where a line leads to.
    open: Box<dyn Fn(Beside) -> Option<Path> + 'a>,
}

impl Desktop {
    /// Whether the combos are what the pane of the attacks shows.
    pub(in crate::app) fn lists_combos(&self) -> bool {
        self.fights.combos && self.fights.opened.is_none() && !self.shows_strats()
    }

    /// The combos as steps, what was chosen in them, or both where one pane has the room.
    pub(super) fn combos_view(
        &mut self,
        context: FeatureContext,
        pane: FightsPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_both = self.fights.is_whole || !self.lists_combos();
        let has_steps = has_both || pane == FightsPane::Attacks;
        let has_film = has_both || pane == FightsPane::Details;
        let (Some(lists), Some((param, path))) = (
            self.fights.lists.clone(),
            (self.fights.followed()).map(|(list, path)| (list.param, path)),
        ) else {
            let nothing = has_steps.then(|| muted("No combos yet"));
            return column().p_3().children(nothing).into_any_element();
        };
        let Some(list) = lists.iter().find(|list| list.param == param) else {
            return div().into_any_element();
        };
        let key = match pane {
            FightsPane::Details => "fights-details",
            _ => "fights-attacks",
        };
        let bounds = self.ui.bounds.entry(key.into()).or_default().clone();
        let size = bounds.get().size;
        let (width, height) = (scale::units(size.width), scale::units(size.height));
        let names = self.attack_names(context, param);
        let has_back = self.fights.one_pane && !self.fights.is_whole;
        let back = has_back.then(|| {
            let back = Action::Fights(Edit::Back);
            self.icon_button("fights-back", "back", "Back to the attacks", back, true, cx)
        });
        let title = has_film.then(|| {
            let title = self.combo_title(context, list, &path, &names, cx);
            row()
                .flex_shrink_0()
                .px_3()
                .pt_2()
                .gap_3()
                .children(back)
                .child(title)
        });
        // The way back is at the top.
        let (above, below) = match has_back {
            true => (title, None),
            false => (None, title),
        };
        let most = match has_steps {
            true => height * SHARE,
            false => height - HEADER,
        };
        let film = has_film
            .then(|| self.combos_film(context, list, &path, (width, most), window, cx))
            .flatten();
        let room = (size, film.is_some());
        if has_steps && std::mem::replace(&mut self.fights.steps_room, room) != room {
            self.fights.reveal_step = true;
        }
        let steps = has_steps.then(|| self.steps_view(context, list, &path, &names, cx));
        column()
            .flex_1()
            .min_h_0()
            .gap_2()
            .on_prepaint(move |now, window, _| {
                if bounds.replace(now).size != now.size {
                    window.request_animation_frame();
                }
            })
            .children(above)
            .children(steps)
            .children(below)
            .children(film.map(|film| div().flex_shrink_0().pb_2().child(film)))
            .into_any_element()
    }

    /// What was chosen, and how often it hit the player.
    fn combo_title(
        &self,
        context: FeatureContext,
        list: &Attacks,
        path: &Path,
        names: &AttackNames,
        cx: &Context<Self>,
    ) -> Div {
        let combos = &list.combos;
        let called = path.attacks.iter().map(|number| names.called(*number));
        let called = called.collect::<Vec<_>>().join(" › ");
        let times = match combos.went(path).count() {
            1 => "once".to_owned(),
            times => format!("{times} times"),
        };
        let hit = combos.hit(path);
        let param = list.param;
        let act = combos.act(path).map(|act| BossAct { param, act });
        let attacks: Vec<i32> = path.attacks.iter().map(|one| names.named(*one)).collect();
        let inspect = act.and_then(|act| self.inspect_button(context, act, &attacks, cx));
        row()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        label(called)
                            .truncate()
                            .text_size(dp(16.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(muted(times).flex_shrink_0().text_size(dp(13.))),
            )
            .children((hit.all > 0).then(|| details::hit_view(hit)))
            .children(inspect)
    }

    /// A column for each step, with what came there out of all that went the path so far.
    fn steps_view(
        &mut self,
        context: FeatureContext,
        list: &Attacks,
        path: &Path,
        names: &AttackNames,
        cx: &mut Context<Self>,
    ) -> Div {
        let combos = &list.combos;
        let caption = |text: &'static str| {
            let caption = muted(text).text_size(dp(12.));
            caption.into_any_element()
        };
        let mut columns: Vec<Column> = Vec::new();
        if !path.is_start {
            columns.push(Column {
                place: 0,
                title: caption("Before"),
                choices: combos.before(path),
                chosen: None,
                counts: false,
                names,
                open: Box::new(|before| (before != Beside::Cut).then(|| path.after(before))),
            });
        }
        for count in 0..=path.attacks.len() {
            let so_far = Path {
                is_start: path.is_start,
                attacks: path.attacks[..count].to_vec(),
            };
            let from = |is_start: bool| {
                Edit::Path(Path {
                    is_start,
                    attacks: path.attacks.clone(),
                })
            };
            columns.push(Column {
                place: count + 1,
                title: match count {
                    0 => {
                        let choices = [
                            ("Starts", path.is_start, from(true)),
                            ("Anywhere", !path.is_start, from(false)),
                        ];
                        let choice = self.segments("combos-from", choices, cx);
                        choice.into_any_element()
                    }
                    _ => caption("Next"),
                },
                choices: combos.next(&so_far),
                chosen: path.attacks.get(count).copied(),
                counts: count == 0,
                names,
                open: Box::new(move |next| match next {
                    Beside::Attack(number) => Some(path.then(count, number)),
                    Beside::End | Beside::Cut => None,
                }),
            });
        }
        let reveal = std::mem::take(&mut self.fights.reveal_step);
        let last = columns.len() - 1;
        let steps = columns
            .into_iter()
            .map(|one| self.step_view((context, list), one, reveal, cx));
        let steps: Vec<Div> = steps.collect();
        let map = match path.attacks[..] {
            [first] if path.is_start => self.opener_view(list, first),
            _ => None,
        };
        let scroll = (self.ui.scrolls)
            .entry("fights-steps".into())
            .or_default()
            .clone();
        if reveal {
            scroll.scroll_to_item(last);
        }
        let steps = div()
            .id("fights-steps")
            .size_full()
            .flex()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&scroll)
            .children(steps)
            .children(map);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .border_b_1()
            .border_color(BORDER.rgb())
            .child(steps)
            .horizontal_scrollbar(&scroll)
    }

    fn step_view(
        &mut self,
        (context, list): (FeatureContext, &Attacks),
        shown: Column,
        reveal: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let Column {
            place,
            title,
            choices,
            chosen,
            counts,
            names,
            open,
        } = shown;
        let all: usize = choices.iter().map(|choice| choice.times).sum();
        let scroll = (self.ui.scrolls)
            .entry(format!("fights-step-{place}"))
            .or_default()
            .clone();
        if reveal {
            let is_chosen = |choice: &Choice| {
                chosen.is_some_and(|chosen| choice.what == Beside::Attack(chosen))
            };
            scroll.scroll_to_item(choices.iter().position(is_chosen).unwrap_or(0));
        }
        let lines = choices.into_iter().enumerate().map(|(nth, choice)| {
            let share = Share {
                some: choice.times,
                all,
            };
            let (name, picture) = match choice.what {
                // Its phase comes after it.
                Beside::Attack(number) => {
                    let animation = Some(list.singles.fullest(number));
                    let picture = self.attack_picture(context, list.param, animation, Shows::Swing);
                    (names.name(number), picture)
                }
                Beside::Cut => ("Cut short".into(), None),
                Beside::End if place == 0 => ("Combo start".into(), None),
                Beside::End => ("Combo over".into(), None),
            };
            let is_attack = matches!(choice.what, Beside::Attack(_));
            let (phase, called) = match choice.what {
                Beside::Attack(number) => (names.phase_view(number), names.called(number)),
                Beside::Cut | Beside::End => (None, name.clone()),
            };
            let is_chosen = is_attack && choice.what == chosen.map_or(Beside::End, Beside::Attack);
            let numbers = match share.share() {
                _ if counts => choice.times.to_string(),
                Some(part) => attempts::percent(part),
                None => format!("{} of {all}", choice.times),
            };
            let about = format!("{} of {all}", choice.times);
            let opens = open(choice.what);
            let accent = ACCENT.get();
            row()
                .id(nth)
                .role(Role::ListBoxOption)
                .aria_label(format!("{called}, {about}"))
                .aria_selected(is_chosen)
                .w_full()
                .h(dp(LINE))
                .flex_shrink_0()
                .px_2()
                .gap_2()
                .border_b_1()
                .border_color(DIVIDER.rgb())
                .text_size(dp(13.))
                .when(is_chosen, |s| s.bg(rgba((accent << 8) | 0x1c)))
                .when(!is_attack, |s| s.text_color(MUTED.rgb()))
                .children(picture.map(|picture| picture.w(dp(48.)).h(dp(36.))))
                .child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap(dp(6.))
                        .child(div().min_w_0().truncate().child(name))
                        .children(phase),
                )
                .child(
                    div()
                        .id("share")
                        .flex_shrink_0()
                        .child(numbers)
                        .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx)),
                )
                .when_some(opens, |s, path| {
                    s.cursor_pointer()
                        .when(!is_chosen, |s| s.hover(|s| s.bg(HOVER.rgb())))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let path = Edit::Path(path.clone());
                            this.action(Action::Fights(path), window, cx);
                        }))
                })
        });
        let lines: Vec<Stateful<Div>> = lines.collect();
        column()
            .w(dp(COLUMN))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(BORDER.rgb())
            .child(
                row()
                    .h(dp(HEADER))
                    .flex_shrink_0()
                    .px_2()
                    .justify_between()
                    .border_b_1()
                    .border_color(BORDER.rgb())
                    .child(title)
                    .child(muted(all.to_string()).text_size(dp(12.))),
            )
            .child(
                div()
                    .id(("fights-step", place))
                    .role(Role::ListBox)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .children(lines),
            )
    }

    /// From where the boss begins with an attack.
    fn opener_view(&self, list: &Attacks, number: i32) -> Option<Div> {
        let map = self.position_map(&list.combos, number)?;
        let all = list.combos.all.iter();
        let forced = all.filter(|one| one.is_forced && one.attacks[0].number == number);
        let forced = Some(forced.count()).filter(|count| *count > 0);
        let forced = forced.map(|count| format!("Picked by a practice tool: {count}"));
        let view = column()
            .h_full()
            .flex_shrink_0()
            .child(
                row()
                    .h(dp(HEADER))
                    .flex_shrink_0()
                    .px_3()
                    .child(muted("How often by position").text_size(dp(12.))),
            )
            .child(
                div()
                    .id("fights-positions")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_2()
                    .child(map)
                    .children(forced.map(|forced| muted(forced).text_size(dp(12.)))),
            );
        Some(view)
    }
}

#[cfg(test)]
mod tests {
    use super::{Beside, Choice, FightsState, Path, stepped};

    #[test]
    fn the_arrow_keys_go_through_attacks_and_not_through_ends() {
        let path = |attacks: &[i32]| Path {
            is_start: true,
            attacks: attacks.to_vec(),
        };
        // 3001 follows 3000, but most of its combos were over then.
        let next = |path: &Path| {
            let next: &[(Beside, usize)] = match path.attacks[..] {
                [] => &[
                    (Beside::Attack(3000), 5),
                    (Beside::Cut, 2),
                    (Beside::Attack(3002), 1),
                ],
                [3000] => &[(Beside::End, 4), (Beside::Attack(3001), 1)],
                _ => &[(Beside::End, 1)],
            };
            let next = next.iter();
            next.map(|(what, times)| Choice {
                what: *what,
                times: *times,
            })
            .collect()
        };
        let step = |from: &[i32], key: &str| stepped(&path(from), key, next);
        assert_eq!(step(&[3000], "down"), Some(path(&[3002])));
        assert_eq!(step(&[3002], "up"), Some(path(&[3000])));
        assert_eq!(step(&[3002], "down"), None);
        assert_eq!(step(&[3000], "right"), Some(path(&[3000, 3001])));
        assert_eq!(step(&[3000, 3001], "right"), None);
        assert_eq!(step(&[3000, 3001], "left"), Some(path(&[3000])));
        // The first column always has a choice.
        assert_eq!(step(&[3000], "left"), None);
    }

    #[test]
    fn an_attack_stays_open_between_attacks_and_combos() {
        let mut state = FightsState::default();
        state.open_single(3005);
        state.show_combos(true);
        let anywhere = Path {
            is_start: false,
            attacks: vec![3005],
        };
        assert_eq!(state.path, anywhere);
        // Someone who followed it to there and only looked at it comes back to the same combo.
        let path = Path {
            is_start: true,
            attacks: vec![3028, 3005],
        };
        state.open_path(path.clone());
        state.combos = false;
        state.show_combos(true);
        assert_eq!(state.path, path);
    }
}
