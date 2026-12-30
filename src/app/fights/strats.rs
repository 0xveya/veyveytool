//! Strats: recorded moments that are kept with a name, as notes that belong to an
//! attack.
use super::*;
use gpui::component::popover::Popover;
use timeline::{Clock, Did};
pub(super) use veyveytool_core::fights::strats::Moment;
use veyveytool_fights::uses;
use veyveytool_inspector::Title;
use veyveytool_notes::{Note, Strat};

/// The game whose fights are recorded.
const GAME: Title = Title::EldenRing;

#[derive(Default)]
pub(in crate::app) struct State {
    /// Whether they are listed instead of the attacks.
    listed: bool,
    opened: Option<u64>,
    saving: Option<Saving>,
    /// What a new one is called until its name is changed.
    name: String,
}

/// Moments with the numbers of the notes that they are in.
#[derive(Default)]
pub(super) struct Saved(Vec<(Moment, u64)>);

/// A moment that gets a name.
struct Saving {
    spot: Spot,
    moment: Moment,
    name: Entity<InputState>,
}

/// Where a moment can be saved from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Spot {
    #[cfg(feature = "viewer3d")]
    Replay,
    Fight,
}

#[derive(Clone, Debug)]
pub(in crate::app) enum Change {
    /// Lists the strats, or the attacks again.
    List,
    Open(u64),
    /// Opens one from another page.
    Show(u64),
    /// Goes back to the list.
    Close,
    /// Asks what to call a moment. `{act}` stands for the name of the attack.
    Name(Spot, Moment, String),
    Save,
    Cancel,
}

impl Saved {
    /// The number of the note that a moment is in.
    fn note(&self, moment: Moment) -> Option<u64> {
        let mut all = self.0.iter();
        all.find_map(|(one, note)| (*one == moment).then_some(*note))
    }

    pub(super) fn has(&self, moment: Moment) -> bool {
        self.note(moment).is_some()
    }
}

impl State {
    pub(super) fn is_shown(&self) -> bool {
        self.listed
    }

    /// Goes back to the list, or from there to the attacks. Says whether that did
    /// anything.
    pub(super) fn go_back(&mut self) -> bool {
        self.opened.take().is_some() || std::mem::take(&mut self.listed)
    }

    /// Shows the attacks again.
    pub(super) fn close(&mut self) {
        self.listed = false;
        self.opened = None;
    }

    /// Stops saving one. Says whether that was going on.
    pub(in crate::app) fn cancel(&mut self) -> bool {
        self.saving.take().is_some()
    }

    pub(in crate::app) fn suggested_name(&self) -> String {
        self.name.clone()
    }

    /// Follows notes that were stored under other ids.
    pub(in crate::app) fn renumber(&mut self, ids: &HashMap<u64, u64>) {
        let new = self.opened.and_then(|id| ids.get(&id));
        self.opened = new.copied().or(self.opened);
    }
}

fn ticks(seconds: f32) -> Ticks {
    (f64::from(seconds.max(0.)) * 1e7) as Ticks
}

impl Desktop {
    /// Those against the shown boss.
    fn strats(&self) -> impl Iterator<Item = (&Note, &Strat)> {
        let book = self.fights.book.as_deref();
        let boss = book.and_then(|book| book.boss.as_ref());
        let notes = &self.inspector.notes.book;
        let strats = boss.map(|boss| notes.strats(GAME.short(), &boss.key));
        strats.into_iter().flatten()
    }

    /// The moments that were saved.
    pub(super) fn saved(&self) -> Saved {
        let Some(book) = self.fights.book.as_deref() else {
            return Saved::default();
        };
        let strats = self.strats();
        Saved(
            strats
                .filter_map(|(note, strat)| Some((Moment::of(strat, book)?, note.id)))
                .collect(),
        )
    }

    pub(super) fn load_strats(&mut self, cx: &mut Context<Self>) {
        self.ensure_notes(cx);
    }

    /// Whether there are strats to list, and they are listed or one is open.
    pub(super) fn shows_strats(&self) -> bool {
        self.fights.strats.listed && self.strats().next().is_some()
    }

    pub(super) fn change_strats(
        &mut self,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match change {
            Change::List => {
                let state = &mut self.fights;
                let listed = !state.strats.listed;
                state.strats.close();
                state.strats.listed = listed;
                if state.one_pane {
                    state.close_attack();
                }
            }
            Change::Close => self.fights.strats.opened = None,
            Change::Open(id) => self.open_strat(id),
            Change::Show(id) => {
                let strat = self.inspector.notes.book.get(id);
                let Some(boss) = strat.and_then(|note| Some(note.strat.as_ref()?.boss.clone()))
                else {
                    return;
                };
                self.action(Action::Fights(Edit::ShowBoss(boss, None)), window, cx);
                self.open_strat(id);
            }
            Change::Name(spot, moment, name) => {
                if !self.ensure_notes(cx) {
                    self.notes_not_ready();
                    return;
                }
                let of_fight = |book: &&Arc<Book>| {
                    let mut entries = book.entries.iter();
                    let entry = entries.find(|entry| entry.id == moment.fight)?;
                    let used = entry.story.uses.get(moment.place)?;
                    entry.story.act(used)
                };
                let Some(act) = self.fights.book.as_ref().as_ref().and_then(of_fight) else {
                    return;
                };
                let context = FeatureContext {
                    game: Game::EldenRing,
                    section: Section::Fights,
                };
                let act = self.all_act_names(context)(act);
                self.fights.strats.name = name.replace("{act}", &act);
                self.focus_field(Field::StratName, window, cx);
                let key = self.field_key(self.context(), Field::StratName, window);
                let name = self.ui.inputs[&key].state.clone();
                self.fights.strats.saving = Some(Saving { spot, moment, name });
            }
            Change::Cancel => {
                self.fights.strats.cancel();
            }
            Change::Save => self.save_strat(window, cx),
        }
    }

    /// Shows a strat, and its combo beside it.
    fn open_strat(&mut self, id: u64) {
        let state = &mut self.fights;
        state.strats.listed = true;
        state.strats.opened = Some(id);
        state.opened = None;
        if state.one_pane {
            state.close_attack();
            return;
        }
        let strat = self.inspector.notes.book.get(id);
        if let Some(strat) = strat.and_then(|note| note.strat.as_ref()) {
            let attacks = strat.attacks.iter();
            let path = Path {
                is_start: true,
                attacks: attacks.map(|id| uses::attack(*id).unwrap_or(*id)).collect(),
            };
            let moment = state.book.as_deref();
            let moment = moment.and_then(|book| Moment::of(strat, book));
            state.open_combo(strat.param, path, moment.map(|one| (one.fight, one.place)));
        }
    }

    /// Stops showing a strat that was deleted.
    pub(in crate::app) fn close_strat(&mut self, id: u64) {
        let state = &mut self.fights.strats;
        state.opened.take_if(|opened| *opened == id);
        if self.strats().next().is_none() {
            self.fights.strats.close();
        }
    }

    fn save_strat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.fights;
        let Some(saving) = &state.strats.saving else {
            return;
        };
        let name = saving.name.read(cx).value().trim().to_owned();
        let Some(book) = state.book.as_ref().filter(|_| !name.is_empty()) else {
            return;
        };
        let found = saving.moment.strat(book, &state.outcomes);
        state.strats.saving = None;
        window.focus(&self.ui.focus, cx);
        let Some((strat, targets)) = found else {
            self.set_status("This fight is no longer there".into(), true);
            return;
        };
        let notes = &mut self.inspector.notes.book;
        let id = notes.create(GAME.short(), &name, targets);
        notes.edit(id, |note| note.strat = Some(strat));
        self.save_now(saver::SaveTarget::StrategyNotes, cx);
        self.set_status(format!("Saved {name}"), false);
    }

    /// Saves a moment, or opens it if it was saved before.
    ///
    /// `name` is what it is called at first, where `{act}` stands for the attack.
    pub(super) fn star(
        &self,
        saved: &Saved,
        (spot, moment): (Spot, Moment),
        name: String,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let id = SharedString::from(format!("strat-star-{spot:?}"));
        if let Some(saved) = saved.note(moment) {
            let accent = ACCENT.get();
            let action = Action::Fights(Edit::Strat(Change::Open(saved)));
            let open = self
                .icon_button(id, "star", "Open the strat", action, true, cx)
                .icon(icon("star").size(dp(15.)).text_color(rgb(accent)))
                .xsmall();
            return Some(open.into_any_element());
        }
        let saving = self.fights.strats.saving.as_ref();
        let saving = saving.filter(|one| one.spot == spot && one.moment == moment);
        let input = saving.map(|saving| saving.name.clone());
        let change = |desktop: &Entity<Self>, change: Change, window: &mut Window, cx: &mut App| {
            let action = Action::Fights(Edit::Strat(change));
            desktop.update(cx, |this, cx| this.action(action, window, cx));
        };
        let (desktop, toggle) = (cx.entity(), cx.entity());
        let popover = Popover::new(id.clone())
            .anchor(Anchor::TopLeft)
            .trigger(
                Button::new("save")
                    .ghost()
                    .xsmall()
                    .icon(icon("star-outline").size(dp(15.)))
                    .accessibility_label("Save as a strat")
                    .tooltip("Save as a strat"),
            )
            .open(input.is_some())
            .when_some(input.clone(), |popover, input| {
                popover.track_focus(&input.read(cx).focus_handle(cx))
            })
            .on_open_change(move |open, window, cx| {
                let next = match open {
                    true => Change::Name(spot, moment, name.clone()),
                    false => Change::Cancel,
                };
                change(&toggle, next, window, cx);
            })
            .p_2()
            .content(move |_, _, cx| {
                let Some(input) = &input else {
                    return row();
                };
                let desktop = desktop.clone();
                let is_named = !input.read(cx).value().trim().is_empty();
                row()
                    .gap_2()
                    .child(div().w(dp(260.)).child(Input::new(input).small()))
                    .child(
                        Button::new("strat-save")
                            .primary()
                            .small()
                            .label("Save")
                            .disabled(!is_named)
                            .on_click(move |_, window, cx| {
                                change(&desktop, Change::Save, window, cx);
                            }),
                    )
            });
        Some(popover.into_any_element())
    }

    /// Whether the name of a moment is being asked for there.
    pub(super) fn is_saving(&self, spot: Spot, moment: Moment) -> bool {
        let saving = self.fights.strats.saving.as_ref();
        saving.is_some_and(|one| one.spot == spot && one.moment == moment)
    }

    /// Switches between the attacks and the strats, when there are any.
    pub(super) fn strats_button(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let count = self.strats().count();
        let action = Action::Fights(Edit::Strat(Change::List));
        let button = self
            .button("fights-strats", count.to_string(), action, true, cx)
            .ghost()
            .xsmall()
            .icon(icon("star").size(dp(14.)))
            .selected(self.shows_strats())
            .accessibility_label(format!("Strats: {count}"))
            .tooltip("Strats");
        (count > 0).then(|| button.into_any_element())
    }

    /// The strats against the boss by their attacks, or the one that is open.
    pub(super) fn strats_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.shows_strats() {
            return None;
        }
        let opened = self.fights.strats.opened;
        let opened = opened.and_then(|id| self.strats().find(|(note, _)| note.id == id));
        let opened = opened.map(|(note, strat)| (note.clone(), strat.clone()));
        let (id, content) = match opened {
            Some((note, strat)) => (
                format!("fights-strat-{}", note.id),
                self.strat_view(context, &note, &strat, window, cx),
            ),
            None => {
                let list = self.strat_list(context, cx);
                ("fights-strats".into(), list.into_any_element())
            }
        };
        let scroll = self.ui.scrolls.entry(id.clone()).or_default().clone();
        Some(
            div()
                .id(SharedString::from(id))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .child(content)
                .into_any_element(),
        )
    }

    fn strat_list(&self, context: FeatureContext, cx: &Context<Self>) -> Div {
        let act_name = self.all_act_names(context);
        let bosses = self.boss_names();
        let place = |param| {
            let list = self.fights.list_of(param)?;
            bosses.iter().position(|(one, _)| *one == list.param)
        };
        let mut strats: Vec<(&Note, &Strat)> = self.strats().collect();
        let of = |strat: &Strat| (place(strat.param), strat.act);
        strats.sort_by_key(|(_, strat)| (of(strat), std::cmp::Reverse((strat.began_at, strat.at))));
        let header = row()
            .h(dp(28.))
            .px_3()
            .justify_end()
            .border_b_1()
            .border_color(BORDER.rgb())
            .child(muted("You landed").text_size(dp(12.)));
        let groups = strats.chunk_by(|(_, a), (_, b)| of(a) == of(b));
        let groups = groups.map(|group| {
            let (param, act) = (group[0].1.param, group[0].1.act);
            let boss = place(param).filter(|_| bosses.len() > 1);
            let boss = boss.map(|place| muted(bosses[place].1.clone()));
            let caption = row()
                .px_3()
                .pt_3()
                .pb_1()
                .gap_2()
                .text_size(dp(13.))
                .child(label(act_name(BossAct { param, act })).font_weight(FontWeight::SEMIBOLD))
                .children(boss);
            let lines = group
                .iter()
                .map(|(note, strat)| self.strat_line(context, note, strat, cx));
            column().child(caption).children(lines.collect::<Vec<_>>())
        });
        column().child(header).children(groups.collect::<Vec<_>>())
    }

    fn strat_line(
        &self,
        context: FeatureContext,
        note: &Note,
        strat: &Strat,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = note.id;
        let landed = (strat.damage > 0).then(|| strat.damage.to_string());
        row()
            .id(SharedString::from(format!("strat-{id}")))
            .role(Role::Button)
            .aria_label(note.title.clone())
            .w_full()
            .h(dp(48.))
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(DIVIDER.rgb())
            .cursor_pointer()
            .hover(|s| s.bg(HOVER.rgb()))
            .children(self.attack_picture(
                context,
                strat.param,
                strat.attacks.last().copied(),
                Shows::Swing,
            ))
            .child(
                column()
                    .flex_1()
                    .child(label(note.title.clone()).text_size(dp(14.)).truncate())
                    .children(setup(strat).map(|text| muted(text).text_size(dp(12.)).truncate())),
            )
            .children(landed.map(|landed| muted(landed).flex_shrink_0().text_size(dp(13.))))
            .on_click(cx.listener(move |this, _, window, cx| {
                let action = Action::Fights(Edit::Strat(Change::Open(id)));
                this.action(action, window, cx);
            }))
    }

    fn strat_view(
        &mut self,
        context: FeatureContext,
        note: &Note,
        strat: &Strat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = note.id;
        let act = BossAct {
            param: strat.param,
            act: strat.act,
        };
        let name = self.all_act_names(context)(act);
        let bosses = self.boss_names();
        let list = self.fights.list_of(strat.param).map(|list| list.param);
        let mut bosses = bosses.into_iter().filter(|_| list.is_some());
        let boss = bosses.find(|(param, _)| Some(*param) == list);
        let boss = boss.filter(|_| self.fights.lists.as_ref().is_some_and(|all| all.len() > 1));
        let about = row()
            .gap_2()
            .text_size(dp(13.))
            .child(label(name).font_weight(FontWeight::SEMIBOLD))
            .children(boss.map(|(_, name)| muted(name)))
            .child(muted(match strat.parts.len() {
                0 => "Can't hit".to_owned(),
                1 => "1 part".to_owned(),
                parts => format!("{parts} parts"),
            }));
        let book = self.fights.book.as_deref();
        let moment = book.and_then(|book| Moment::of(strat, book));
        let entry = moment.and_then(|moment| {
            let mut entries = book?.entries.iter();
            let entry = entries.find(|entry| entry.id == moment.fight)?;
            let name = fight_name(entry);
            let name = format!("{name}, {}", clock(entry.played(strat.at)));
            Some((name, Edit::OpenAt(moment.fight, moment.place)))
        });
        let accent = ACCENT.get();
        let fight = entry.map(|(name, edit)| {
            div()
                .id("strat-fight")
                .role(Role::Link)
                .cursor_pointer()
                .text_size(dp(13.))
                .text_color(rgb(accent))
                .hover(|s| s.underline())
                .child(name)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::Fights(edit.clone()), window, cx);
                }))
        });
        let back = Action::Fights(Edit::Strat(Change::Close));
        let title = self.note_title_row(id, note.title.clone(), back, window, cx);
        let moment = self.strat_moment("strat-timeline", strat);
        let content = self.note_content(GAME, note, window, cx);
        self.note_drop(id, cx)
            .child(title)
            .child(about.children(fight.map(|fight| row().flex_1().justify_end().child(fight))))
            .child(moment)
            .children(content)
            .into_any_element()
    }

    /// What happened in a strat: how it was fought, its timeline, and what was done
    /// about each part.
    pub(in crate::app) fn strat_moment(&mut self, id: &'static str, strat: &Strat) -> Div {
        let end = strat.parts.iter().map(|part| part.until);
        let end = end.max_by(f32::total_cmp).unwrap_or(0.);
        let clock = Clock {
            parts: (strat.parts.iter())
                .map(|part| (ticks(part.from), ticks(part.until)))
                .collect(),
            opens: strat.opening.map(|(from, _)| ticks(from.max(end))),
            opening: strat
                .opening
                .map(|(from, until)| ticks(until - from.max(end))),
            you: (strat.deeds.iter())
                .map(|deed| Did {
                    name: deed.name.clone(),
                    from: ticks(deed.from),
                    until: ticks(deed.until),
                    is_attack: deed.attack,
                })
                .collect(),
        };
        let landed = (strat.damage > 0).then(|| {
            row()
                .flex_shrink_0()
                .gap(dp(5.))
                .child(muted("You landed"))
                .child(label(strat.damage.to_string()).font_weight(FontWeight::SEMIBOLD))
        });
        let parts = strat.parts.iter().enumerate().map(|(place, part)| {
            let did = Some(&part.did).filter(|did| !did.is_empty());
            let hit = part.hit.then(|| label("Hit you").text_color(BAD.rgb()));
            row()
                .flex_shrink_0()
                .gap(dp(5.))
                .child(muted((place + 1).to_string()))
                .children(did.map(|did| label(did.clone())))
                .children(hit)
        });
        let parts: Vec<Div> = parts.collect();
        column()
            .flex_shrink_0()
            .px(dp(10.))
            .py(dp(6.))
            .gap(dp(6.))
            .rounded_md()
            .bg(SURFACE.rgb())
            .text_size(dp(13.))
            .child(
                row()
                    .gap_3()
                    .child(muted(setup(strat).unwrap_or_default()).flex_1().truncate())
                    .children(landed),
            )
            .child(self.timeline(id, &clock))
            .child(row().flex_wrap().gap_x_4().gap_y_1().children(parts))
    }

    /// Goes to a strat on the page from its note.
    pub(in crate::app) fn strat_link(&self, id: u64, cx: &Context<Self>) -> Button {
        let action = Action::Fights(Edit::Strat(Change::Show(id)));
        self.button("strat-show", "Boss stats", action, true, cx)
            .link()
            .xsmall()
    }
}

/// "Practice #42".
fn fight_name(entry: &Entry) -> String {
    let mode = match entry.mode {
        Mode::Practice => "Practice",
        Mode::Attempt => "Attempt",
    };
    format!("{mode} #{}", entry.number)
}

/// The category and what the player fought with.
fn setup(strat: &Strat) -> Option<String> {
    let known = [&strat.category, &strat.weapon];
    let known: Vec<&str> = known.map(String::as_str).into();
    let known: Vec<&str> = known.into_iter().filter(|one| !one.is_empty()).collect();
    (!known.is_empty()).then(|| known.join(" · "))
}
