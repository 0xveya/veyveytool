//! The single attacks of the boss, and what the player did about one of them.
use super::*;
use attacks::share_view;
use gpui::component::{
    ElementExt as _,
    menu::{DropdownMenu as _, PopupMenuItem},
    tooltip::Tooltip,
};
use replies::About;
use veyveytool_core::fights::attacks::{
    replies::During,
    single::{self, Blow, Fair, Row, Single, Singles, Sort, What},
};
use veyveytool_fights::{share::Share, uses::attack};

/// Every order with its name.
const SORTS: [(Sort, &str); 4] = [
    (Sort::Uses, "Most used"),
    (Sort::TimesHit, "Times hit"),
    (Sort::ShareHit, "Share hit"),
    (Sort::Ended, "Failed attempts"),
];
/// The list is never wider than this beside the details, which have more use for the room:
/// a third of both within these bounds.
const LIST: std::ops::RangeInclusive<f32> = 300. ..=420.;
/// Where the list is at least this wide, its pictures are larger and it has percentages.
const ROOMY: f32 = 380.;
/// The weapon has this color in the pictures.
pub(super) const BLOW: u32 = 0xff_963c;
/// How wide the numbers of what the player did are.
const TRIES: f32 = 44.;
const HITS: f32 = 52.;

/// "1st", "2nd" and so on, for the place of something.
pub(super) fn nth(place: usize) -> String {
    let number = place + 1;
    let ending = match (number % 10, number % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{number}{ending}")
}

/// What was chosen or is the most common at each blow of an attack, one after the other,
/// with everything there is to choose from.
struct Block {
    blow: usize,
    rows: Vec<Row>,
    /// The place of the chosen row.
    chosen: usize,
}

/// `way` is what was chosen at the first blows.
fn blocks(attack: &Single, way: &[Option<What>]) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut before: Vec<Option<What>> = Vec::new();
    let mut wanted = way.iter();
    for blow in 0..attack.blows.len() {
        let rows = attack.rows(&before);
        // Once something isn't there anymore, what was chosen after it means nothing.
        let chosen = wanted
            .next()
            .and_then(|what| rows.iter().position(|row| row.what == *what));
        if chosen.is_none() {
            wanted = [].iter();
        }
        let chosen = chosen.unwrap_or(0);
        let Some(row) = rows.get(chosen) else {
            break;
        };
        before.push(row.what);
        blocks.push(Block { blow, rows, chosen });
    }
    blocks
}

/// How many seconds of the animation of an attack are shown, if it is known when it can hit.
#[cfg(feature = "viewer3d")]
pub(super) fn length(attack: &Single) -> Option<f32> {
    Scale::new(&attack.blows).map(|scale| scale.0)
}

/// What the time of an attack is marked on.
pub(super) fn time_track() -> Div {
    div()
        .absolute()
        .w_full()
        .top(dp(9.))
        .h(dp(6.))
        .rounded_full()
        .bg(POPUP_HOVER.rgb())
}

/// Each time that an attack can hit, on its [`time_track`].
pub(super) fn blow_marks(attack: &Single) -> impl Iterator<Item = Stateful<Div>> {
    let several = attack.blows.len() > 1;
    let scale = Scale::new(&attack.blows);
    stretches(&attack.blows)
        .enumerate()
        .filter_map(move |(mark, (place, (from, until)))| {
            let about = match several {
                true => format!("{} hit at {from:.2} s", nth(place)),
                false => format!("Hits at {from:.2} s"),
            };
            let shape = stretch(scale?.place(from, until))
                .bg(rgb(BLOW))
                // Those right after each other stay apart.
                .border_l_1()
                .border_color(BG.rgb())
                .top(dp(6.))
                .h(dp(12.))
                .rounded(dp(2.));
            let shape = shape.id(("blow", mark));
            Some(shape.tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx)))
        })
}

/// Every stretch in which one of the `blows` can hit, with the place of the blow.
fn stretches(blows: &[Blow]) -> impl Iterator<Item = (usize, (f32, f32))> {
    let blows = blows.iter().enumerate();
    blows.flat_map(|(place, blow)| blow.when.iter().map(move |when| (place, *when)))
}

/// The time that the tracks of an attack show, in seconds of its animation.
#[derive(Clone, Copy)]
struct Scale(f32);

impl Scale {
    /// Until its last blow is over, and some of what the player did after that.
    fn new(blows: &[Blow]) -> Option<Self> {
        const AFTER: f32 = 1.;
        let ends = stretches(blows).map(|(_, (_, end))| end);
        ends.reduce(f32::max).map(|end| Self(end + AFTER))
    }

    /// From where to where something is, as shares of the track.
    fn place(self, from: f32, until: f32) -> (f32, f32) {
        let at = |time: f32| (time / self.0).clamp(0., 1.);
        (at(from), at(until))
    }
}

/// A stretch of a track.
pub(super) fn stretch((from, until): (f32, f32)) -> Div {
    let width = (until - from).max(0.004);
    div().absolute().left(relative(from)).w(relative(width))
}

/// Where something hit the player, on a track.
#[cfg(feature = "viewer3d")]
pub(super) fn hit_mark(at: f32) -> Div {
    let mark = div().absolute().left(relative(at)).ml(px(-1.)).w(px(3.));
    mark.top_0().h_full().bg(BAD.rgb())
}

/// When the player began what they did at a blow in each of these tries, under it. What they
/// began before the attack isn't there.
fn begun(attack: &Single, row: &Row, blow: usize, scale: Scale) -> Vec<Div> {
    let steps = row.tries.iter().filter_map(|place| {
        let mut steps = attack.tries[*place].steps.iter();
        steps.find(|step| step.blow == blow)
    });
    let steps = steps.filter(|step| step.from >= 0.);
    let mut steps: Vec<_> = steps.map(|step| (step.hit, step.from)).collect();
    // Those that were hit are over the others.
    steps.sort_by_key(|(is_hit, _)| *is_hit);
    let marks = steps.into_iter().map(|(is_hit, from)| {
        let (at, _) = scale.place(from, from);
        let mark = div().absolute().left(relative(at)).w(px(1.)).bottom_0();
        match is_hit {
            true => mark.h(dp(7.)).bg(BAD.rgb()),
            false => mark.h(dp(5.)).bg(TEXT.alpha(0x60)),
        }
    });
    marks.collect()
}

/// Something the player did, or what those columns are called, with its track between.
fn line(name: impl IntoElement, track: Option<Div>, tries: Div, hits: Div) -> Div {
    row()
        .w_full()
        .h(dp(30.))
        .px_3()
        .gap_2()
        .flex_shrink_0()
        .text_size(dp(13.))
        .child(
            div()
                .min_w_0()
                .map(|s| match track.is_some() {
                    true => s.w(dp(116.)).flex_shrink_0(),
                    false => s.flex_1(),
                })
                .child(name),
        )
        .children(track.map(|track| track.flex_1().min_w_0().h_full().relative()))
        .child(tries.w(dp(TRIES)).flex_shrink_0().text_right())
        .child(hits.w(dp(HITS)).flex_shrink_0().text_right())
}

fn hits_name(hits: usize) -> Div {
    match hits {
        0 => muted("–"),
        hits => label(hits.to_string()).text_color(BAD.rgb()),
    }
}

impl FightsState {
    pub(super) fn singles(&self) -> Option<&Singles> {
        Some(&self.form()?.singles)
    }

    /// The attacks in the order in which they are listed: those that can be compared, those
    /// that can't, and those that never came.
    fn listed_singles(&self) -> [Vec<&Single>; 3] {
        let Some(singles) = self.singles() else {
            return Default::default();
        };
        let all = &singles.attacks;
        let came = |place: &usize| !all[*place].tries.is_empty();
        let named = |places: Vec<usize>| places.into_iter().map(|place| &all[place]).collect();
        let (sorted, few) = single::sorted(all, self.single_sort);
        let (sorted, never): (Vec<usize>, Vec<usize>) = sorted.into_iter().partition(came);
        let (few, others): (Vec<usize>, Vec<usize>) = few.into_iter().partition(came);
        let mut never = [never, others].concat();
        never.sort_unstable();
        if !self.unseen && !(sorted.is_empty() && few.is_empty()) {
            never.clear();
        }
        [named(sorted), named(few), named(never)]
    }

    /// The attack that the details are about.
    pub(super) fn single(&self) -> Option<&Single> {
        let mut all = self.singles()?.attacks.iter();
        let chosen = self.single.and_then(|number| {
            // In another phase it can be another version of it.
            let is_like = |one: &&Single| attack(one.number) == attack(number);
            let exactly = all.clone().find(|one| one.number == number);
            exactly.or_else(|| all.find(is_like))
        });
        chosen.or_else(|| self.listed_singles().into_iter().flatten().next())
    }

    /// The act that an attack was mostly a part of.
    fn usual_act(&self, attack: &Single) -> Option<u8> {
        let entries = self.book.as_deref()?.numbered();
        let mut acts = [0_usize; 256];
        for one in &attack.tries {
            // The fight can be gone already.
            let entry = entries.get(&one.fight);
            let one_use = entry.and_then(|entry| entry.story.uses.get(one.place));
            if let Some(act) = one_use.and_then(|one| one.act()) {
                acts[usize::from(act)] += 1;
            }
        }
        let most = (0..=u8::MAX)
            .rev()
            .max_by_key(|act| acts[usize::from(*act)])?;
        (acts[usize::from(most)] > 0).then_some(most)
    }

    /// Chooses the attack that is `by` places further down the list.
    pub(super) fn step_single(&mut self, by: isize) {
        let all = self.listed_singles();
        let all: Vec<i32> = all.into_iter().flatten().map(|one| one.number).collect();
        let now = self.single().map(|one| one.number);
        let now = all.iter().position(|number| Some(*number) == now);
        let next = now.map_or(0, |now| {
            now.saturating_add_signed(by)
                .min(all.len().saturating_sub(1))
        });
        if let Some(number) = all.get(next) {
            self.open_single(*number);
            self.reveal_single = true;
        }
    }

    pub(super) fn open_single(&mut self, number: i32) {
        if self.single != Some(number) {
            self.way.clear();
            self.reply = None;
        }
        self.single = Some(number);
        self.is_reading = true;
    }

    pub(super) fn choose_way(&mut self, way: Vec<Option<What>>) {
        self.way = way;
        self.about = About::Hits;
        self.replay_on();
    }

    /// What was chosen last of what the player did.
    #[cfg(feature = "viewer3d")]
    pub(super) fn chosen_way(&self, attack: &Single) -> Option<Row> {
        let mut blocks = blocks(attack, &self.way);
        let block = self.way.len().clamp(1, blocks.len().max(1)) - 1;
        let block = (block < blocks.len()).then(|| blocks.swap_remove(block))?;
        block.rows.into_iter().nth(block.chosen)
    }

    /// Chooses the next thing the player did with the arrow keys. Says whether the key did
    /// anything.
    pub(super) fn step_way(&mut self, key: &str) -> bool {
        let Some(attack) = self.single() else {
            return false;
        };
        let blocks = blocks(attack, &self.way);
        let block = self.way.len().clamp(1, blocks.len().max(1)) - 1;
        let Some(now) = blocks.get(block) else {
            return false;
        };
        let (block, place) = match key {
            "down" if now.chosen + 1 < now.rows.len() => (block, now.chosen + 1),
            "up" if now.chosen > 0 => (block, now.chosen - 1),
            "down" if block + 1 < blocks.len() => (block + 1, blocks[block + 1].chosen),
            "up" if block > 0 => (block - 1, blocks[block - 1].chosen),
            "down" | "up" => return true,
            _ => return false,
        };
        let before = blocks[..block].iter().map(|one| one.rows[one.chosen].what);
        self.way = before.chain([blocks[block].rows[place].what]).collect();
        self.replay_on();
        true
    }
}

impl Desktop {
    /// How wide the list of attacks may be at most beside the details, when both together
    /// have this much room.
    pub(in crate::app) fn attacks_width(&self, room: Pixels) -> Option<Pixels> {
        let is_list = !self.fights.combos && self.fights.opened.is_none() && !self.shows_strats();
        let third = (scale::units(room) * 0.34).clamp(*LIST.start(), *LIST.end());
        is_list.then(|| dp(third))
    }

    /// Switches between single attacks and combos, where one of them is listed.
    pub(super) fn kind_switch(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.fights.opened.is_some() || self.shows_strats() {
            return None;
        }
        let combos = self.fights.combos;
        let choices = [
            ("Attacks", !combos, Edit::Combos(false)),
            ("Combos", combos, Edit::Combos(true)),
        ];
        Some(self.segments("fights-kind", choices, cx).into_any_element())
    }

    fn singles_sort(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let sort = self.fights.single_sort;
        let desktop = cx.entity();
        let name = SORTS.iter().find(|(other, _)| *other == sort);
        let name = name.map_or("", |(_, name)| *name);
        Button::new("singles-sort")
            .ghost()
            .xsmall()
            .label(name)
            .accessibility_label(format!("Sorted by {}", name.to_lowercase()))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (other, name) in SORTS {
                    let action = Action::Fights(Edit::SingleSort(other));
                    let item: PopupMenuItem = Desktop::menu_action(&desktop, name, action);
                    menu = menu.item(item.checked(other == sort));
                }
                menu
            })
    }

    pub(super) fn singles_view(
        &mut self,
        context: FeatureContext,
        param: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bounds = self
            .ui
            .bounds
            .entry("fights-attacks".into())
            .or_default()
            .clone();
        let is_roomy = scale::units(bounds.get().size.width) >= ROOMY;
        let chosen = match self.fights.one_pane {
            // The details aren't there to show the first one.
            true => self.fights.single,
            false => self.fights.single().map(|one| one.number),
        };
        let names = self.attack_names(context, param);
        let [sorted, few, never] = self.fights.listed_singles();
        let all = self.fights.singles().map_or(&[][..], |one| &one.attacks);
        let unseen = all.iter().filter(|one| one.tries.is_empty()).count();
        let met = unseen < all.len();
        let others = self.fights.singles().map_or(0, |one| one.others);
        let line = |attack: &Single| {
            let is_chosen = chosen == Some(attack.number);
            let line = self.single_line((context, param), attack, &names, is_chosen, is_roomy, cx);
            (is_chosen, line.into_any_element())
        };
        let mut lines: Vec<(bool, AnyElement)> = sorted.into_iter().map(line).collect();
        if !few.is_empty() {
            let caption = muted("Too few to tell")
                .text_size(dp(12.))
                .px_3()
                .pt_3()
                .pb_1();
            lines.push((false, caption.into_any_element()));
            lines.extend(few.into_iter().map(line));
        }
        if others > 0 {
            let other = row()
                .h(dp(36.))
                .px_3()
                .text_size(dp(13.))
                .child(muted("Other").flex_1())
                .child(label(others.to_string()));
            lines.push((false, other.into_any_element()));
        }
        if met && unseen > 0 {
            lines.push((false, self.unseen_caption(unseen, cx).into_any_element()));
        }
        lines.extend(never.into_iter().map(line));
        let failed = self.fights.single_sort == Sort::Ended;
        let caption = |name: &'static str| muted(name).text_size(dp(12.));
        let header = row()
            .h(dp(28.))
            .flex_shrink_0()
            .pl_2()
            .pr_3()
            .gap_3()
            .border_b_1()
            .border_color(BORDER.rgb())
            .child(self.singles_sort(cx))
            .child(div().flex_1())
            .children(failed.then(|| caption("Failed")))
            .child(caption("Hit you"));
        let scroll = self
            .ui
            .scrolls
            .entry("fights-singles".into())
            .or_default()
            .clone();
        if std::mem::take(&mut self.fights.reveal_single)
            && let Some(line) = lines.iter().position(|(is_chosen, _)| *is_chosen)
        {
            scroll.scroll_to_item(line);
        }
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
                    .id("fights-singles")
                    .role(Role::ListBox)
                    .aria_label("Attacks")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .children(lines.into_iter().map(|(_, line)| line)),
            )
            .into_any_element()
    }

    fn single_line(
        &self,
        (context, param): (FeatureContext, u32),
        attack: &Single,
        names: &AttackNames,
        chosen: bool,
        is_roomy: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (number, animation) = (attack.number, attack.fullest());
        let name = names.called(number);
        let (width, height) = if is_roomy { (60., 45.) } else { (48., 36.) };
        let pictures = [Shows::WindUp, Shows::Swing]
            .into_iter()
            .filter_map(|shows| {
                let picture = self.attack_picture(context, param, Some(animation), shows)?;
                Some(picture.w(dp(width)).h(dp(height)))
            });
        let pictures: Vec<_> = pictures.collect();
        let pictures = (!pictures.is_empty()).then(|| {
            let both = row().flex_shrink_0().w(dp(2. * width + 4.)).gap(dp(4.));
            both.children(pictures)
        });
        let hit = attack.hit;
        let about = match hit.all {
            0 => name.clone(),
            all => format!("{name}, hit you {} of {all}", hit.some),
        };
        let mostly = attack.mostly();
        let mostly = mostly.map(|blow| format!("Mostly {} hit", nth(blow)));
        let failed = (self.fights.single_sort == Sort::Ended).then(|| {
            let ended = match attack.ended {
                0 => "–".to_owned(),
                ended => ended.to_string(),
            };
            muted(ended).flex_shrink_0().text_size(dp(13.))
        });
        let numbers = (hit.all > 0).then(|| {
            let view = match is_roomy {
                true => share_view(hit, 104.),
                false => short_share_view(hit),
            };
            view.id("hit").tooltip(move |window, cx| {
                let likely = attacks::likely_name(hit);
                let about = match hit.share() {
                    Some(share) => format!("{} · {likely}", attempts::percent(share)),
                    None => likely,
                };
                Tooltip::new(about).build(window, cx)
            })
        });
        let accent = ACCENT.get();
        row()
            .id(("single", number as usize))
            .role(Role::ListBoxOption)
            .aria_label(about)
            .aria_selected(chosen)
            .w_full()
            .h(dp(height + 11.))
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(DIVIDER.rgb())
            .cursor_pointer()
            .map(|s| match chosen {
                true => s.bg(rgba((accent << 8) | 0x1c)),
                false => s.hover(|s| s.bg(HOVER.rgb())),
            })
            .children(pictures)
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(
                        row()
                            .gap(dp(6.))
                            .child(
                                label(names.name(number))
                                    .min_w_0()
                                    .text_size(dp(14.))
                                    .truncate(),
                            )
                            .children(names.phase_view(number)),
                    )
                    .children(mostly.map(|text| muted(text).text_size(dp(12.)).truncate())),
            )
            .children(failed)
            .children(numbers)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::Fights(Edit::Single(number)), window, cx);
            }))
    }

    /// One attack: what the player did at each time that it can hit.
    pub(super) fn single_details(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(lists) = self.fights.lists.clone() else {
            return div().into_any_element();
        };
        let shown = self.fights.form().zip(self.fights.single());
        let shown = shown.map(|(list, attack)| (list.param, attack.number));
        let found = shown.and_then(|(param, number)| {
            let list = lists.iter().find(|list| list.param == param)?;
            let mut all = list.singles.attacks.iter();
            Some((list, all.find(|attack| attack.number == number)?))
        });
        let Some((list, attack)) = found else {
            return div().into_any_element();
        };
        let number = attack.number;
        let names = self.attack_names(context, list.param);
        let named = names.named(number);
        let back = self.fights.one_pane.then(|| {
            let back = Action::Fights(Edit::Back);
            self.icon_button("fights-back", "back", "Back to the attacks", back, true, cx)
        });
        let known = || {
            let mut acts = list.form.acts.iter();
            let (act, _) = acts.find(|(_, attacks)| attacks.contains(&named))?;
            Some(*act)
        };
        let inspect = self
            .fights
            .usual_act(attack)
            .or_else(known)
            .and_then(|act| {
                let param = list.param;
                self.inspect_button(context, BossAct { param, act }, &[named], cx)
            });
        let hit = attack.hit;
        let title = row()
            .flex_shrink_0()
            // Typing a name takes this much.
            .min_h(dp(32.))
            .px_3()
            .pt_2()
            .gap_2()
            .children(back)
            .child(self.single_name((context, list.param), number, &names, cx))
            .children((hit.all > 0).then(|| details::hit_view(hit)))
            .children(inspect);
        let bounds = (self.ui.bounds)
            .entry("fights-details".into())
            .or_default()
            .clone();
        let size = bounds.get().size;
        let size = (scale::units(size.width), scale::units(size.height));
        let film = self.film_view((context, list.param), attack, size, window, cx);
        column()
            .flex_1()
            .min_h_0()
            .gap_2()
            .on_prepaint(move |now, window, _| {
                if bounds.replace(now).size != now.size {
                    window.request_animation_frame();
                }
            })
            .child(title)
            .children(film)
            .child(self.about_single(context, list, attack, cx))
            .into_any_element()
    }

    /// What an attack is called, which can be changed right there.
    fn single_name(
        &self,
        (context, param): (FeatureContext, u32),
        number: i32,
        names: &AttackNames,
        cx: &Context<Self>,
    ) -> Div {
        let named = names.named(number);
        let title = |text: String| {
            let title = label(text).truncate().text_size(dp(16.));
            title.font_weight(FontWeight::SEMIBOLD)
        };
        #[cfg(feature = "inspector")]
        let edit = {
            let row_id = format!("attack-{param}-{number}");
            if let Some(input) = self.label_input(&row_id, cx) {
                return input;
            }
            let book = self.fights.book.as_deref();
            let wanted = book.and_then(|book| self.wanted_boss(context, book));
            let edit = wanted
                .and_then(|wanted| self.name_boss_attack(wanted, param, named, row_id))
                .map(Action::Inspector);
            edit.map(|edit| {
                let id = "fights-name-attack";
                let button = self.icon_button(id, "edit", "Rename", edit, true, cx);
                button.xsmall()
            })
        };
        #[cfg(not(feature = "inspector"))]
        let edit: Option<Button> = {
            let _ = (context, param, cx);
            None
        };
        let has_name = names.given(number).is_some();
        row()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(title(names.name(number)))
            .children(has_name.then(|| muted(named.to_string()).flex_shrink_0().text_size(dp(13.))))
            .children(
                names
                    .phase_view(number)
                    .map(|phase| phase.text_size(dp(13.))),
            )
            .children(edit)
    }

    /// When the attack can hit and what the player did at each blow, after the first one only
    /// in the tries that went the chosen way. `titled` says that nothing else tells what this
    /// is about.
    pub(super) fn ways_view(
        &self,
        attack: &Single,
        titled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let scale = Scale::new(&attack.blows);
        let several = attack.blows.len() > 1;
        // The blow that something is about stands out.
        let blows = |about: usize| {
            stretches(&attack.blows).filter_map(move |(place, (from, until))| {
                let color = if about == place { 0x8c } else { 0x38 };
                let blow = stretch(scale?.place(from, until));
                Some(blow.bg(rgba((BLOW << 8) | color)))
            })
        };
        let now = self.fights.film.part_of_attack();
        // The 3D has its own time bar.
        let time = scale.filter(|_| !self.fights.film.is_shown()).map(|_| {
            let track = div().child(time_track()).children(blow_marks(attack));
            line(div(), Some(track), div(), div())
        });
        let caption = |text: &'static str| muted(text).text_size(dp(12.));
        let blocks = blocks(attack, &self.fights.way);
        let mut before: Vec<Option<What>> = Vec::new();
        let mut sections: Vec<AnyElement> = Vec::new();
        for block in &blocks {
            let name = match several {
                true => format!("{} hit", nth(block.blow)),
                false if titled => "What you did".into(),
                false => String::new(),
            };
            let header = line(
                label(name)
                    .text_size(dp(12.))
                    .font_weight(FontWeight::SEMIBOLD),
                None,
                caption("Tries"),
                caption("Hit you"),
            );
            let rows = block.rows.iter().enumerate().map(|(place, one)| {
                let on = place == block.chosen;
                let is_timed = one.what.is_some_and(|what| what.doing.is_timed());
                let track = scale.map(|scale| {
                    let did = one.when.map(|(from, until)| {
                        let did = stretch(scale.place(from, until)).bg(TEXT.rgb());
                        match is_timed {
                            true => did.top(dp(9.)).h(dp(12.)).rounded(dp(3.)).opacity(0.8),
                            false => did.top(dp(14.)).h(dp(2.)).opacity(0.5),
                        }
                    });
                    let begun = (on && is_timed).then(|| begun(attack, one, block.blow, scale));
                    div()
                        .children(blows(block.blow).map(|blow| blow.top_0().h_full()))
                        .children(did)
                        .children(begun.into_iter().flatten())
                        .children(now.map(|now| {
                            let line = div().absolute().left(relative(now)).w(px(1.));
                            line.h_full().bg(TEXT.alpha(0x80))
                        }))
                });
                let way: Vec<Option<What>> = before.iter().copied().chain([one.what]).collect();
                self.way_line(one, track, (block.blow, place, on), (attack, &way), cx)
                    .cursor_pointer()
                    .when(!on, |s| s.hover(|s| s.bg(HOVER.rgb())))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let way = Edit::Way(way.clone());
                        this.action(Action::Fights(way), window, cx);
                    }))
            });
            let rows: Vec<_> = rows.collect();
            let section = column()
                .flex_shrink_0()
                .pt_1()
                .border_t_1()
                .border_color(DIVIDER.rgb())
                .child(header)
                .children(rows);
            sections.push(section.into_any_element());
            before.push(block.rows[block.chosen].what);
        }
        let apart = [
            (Fair::Unlike, self.after_mistakes()),
            (Fair::Forbidden, "With a forbidden move"),
            (Fair::Struck, "Hit by something else"),
        ];
        let apart: Vec<_> = apart
            .into_iter()
            .map(|(fair, name)| (name, fair, attack.share(fair)))
            .filter(|(.., share)| share.all > 0)
            .map(|(name, fair, share)| {
                let tries = muted(share.all.to_string());
                let hits = muted(match share.some {
                    0 => "–".to_owned(),
                    hits => hits.to_string(),
                });
                let all = attack.tries.iter().enumerate();
                let all = all.filter(|(_, one)| one.fair == fair);
                let hit = all.clone().filter(|(_, one)| one.hit.is_some());
                let all = all.map(|(place, _)| (During::Try(place), 0)).collect();
                let hit = hit.map(|(place, _)| (During::Try(place), 0)).collect();
                let tries = self.replayed((name, 0_usize), tries, all, None, cx);
                let hits = self.replayed((name, 1_usize), hits, hit, None, cx);
                line(muted(name).truncate(), None, tries, hits)
            })
            .collect();
        let apart = (!apart.is_empty()).then(|| {
            column()
                .flex_shrink_0()
                .pt_1()
                .border_t_1()
                .border_color(DIVIDER.rgb())
                .children(apart)
        });
        div()
            .id("fights-ways")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(time)
            .children(
                attack
                    .tries
                    .is_empty()
                    .then(|| muted("Not seen here").px_3().py_2()),
            )
            .child(column().gap_1().children(sections).children(apart))
            .into_any_element()
    }

    /// What makes tries say nothing about how well something works.
    pub(super) fn after_mistakes(&self) -> &'static str {
        let book = self.fights.book.as_deref();
        let rules = book.map(|book| book.rules(&self.fights.shown_categories()));
        match rules.is_some_and(|rules| !rules.is_empty()) {
            true => "After a hit or a forbidden move",
            false => "After a hit",
        }
    }

    fn way_line(
        &self,
        one: &Row,
        track: Option<Div>,
        (blow, place, on): (usize, usize, bool),
        (attack, way): (&Single, &[Option<What>]),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let name = one.what.map_or("Didn't come", What::name);
        let tries = one.tries.len();
        let accent = ACCENT.get();
        let all = one.tries.iter();
        let hit = all.clone().filter(|place| {
            let mut steps = attack.tries[**place].steps.iter();
            steps.any(|step| step.blow == blow && step.hit)
        });
        let all = all.map(|place| (During::Try(*place), 0)).collect();
        let hit = hit.map(|place| (During::Try(*place), 0)).collect();
        let choice = || Some(Edit::Way(way.to_vec()));
        let shown = match one.what {
            Some(_) => label(name),
            None => muted(name),
        };
        line(
            shown.truncate(),
            track,
            self.replayed("tries", label(tries.to_string()), all, choice(), cx),
            self.replayed("hits", hits_name(one.hits), hit, choice(), cx),
        )
        .id(("way", blow * 100 + place))
        .role(Role::RadioButton)
        .aria_label(format!("{name}, hit you {} of {tries}", one.hits))
        .aria_selected(on)
        .when(on, |s| s.bg(rgba((accent << 8) | 0x1c)))
    }
}

/// "20 of 99" over a bar.
fn short_share_view(share: Share) -> Div {
    column()
        .w(dp(64.))
        .flex_shrink_0()
        .gap(dp(4.))
        .child(
            label(format!("{} of {}", share.some, share.all))
                .text_right()
                .text_size(dp(13.))
                .whitespace_nowrap(),
        )
        .children(share.share().map(attacks::share_bar))
}

#[cfg(test)]
mod tests {
    use super::nth;

    #[test]
    fn places_end_like_people_say_them() {
        let said = [0, 1, 2, 3, 10, 11, 12, 20, 21, 110].map(nth);
        let right = [
            "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "111th",
        ];
        assert_eq!(said, right);
    }
}
