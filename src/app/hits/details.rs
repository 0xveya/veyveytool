//! The details of a split: its hits, and what it's tied to in the rest of the
//! app.
use super::{
    view::{DETAILS, clock},
    *,
};
use gpui::component::{input::TextareaState, menu::DropdownMenu as _};
use veyveytool_core::{maps::links, ready};
use veyveytool_hits::Hit;
use veyveytool_runs::Split;
use veyveytool_saves::meta::{Edit, Link};
use widgets::card_title;

/// What can be done to the selected split.
#[derive(Clone, Debug)]
pub(in crate::app) enum SplitEdit {
    PickBoss,
    PickLink,
    PickSave,
    /// End it with this event flag, or only by hand.
    Flag(Option<u32>),
    /// Tie it to something, or not anymore.
    Link(Link, bool),
    /// Show the boss with this name on the game's map.
    ShowBoss(Game, String),
}

/// The editor of a split's note.
pub(super) struct SplitNote {
    split: String,
    state: Entity<TextareaState>,
    _subscription: Subscription,
}

fn game_of(run: &Run, at: usize) -> Option<Game> {
    (GAMES.into_iter()).find(|game| game_id(*game) == run.game_of(at))
}

impl Desktop {
    /// The selected split of the run that's shown.
    fn selected_split(&self) -> Option<(&Run, usize)> {
        let run = self.hit_run()?;
        Some((run, run.position(self.hits.selected.as_deref()?)?))
    }

    pub(super) fn edit_split(
        &mut self,
        edit: SplitEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((run, at)) = self.selected_split() else {
            return;
        };
        let (run_key, split_key) = (run.key.clone(), run.splits[at].key.clone());
        let games = game_of(run, at).map_or_else(|| GAMES.to_vec(), |game| vec![game]);
        let act = |edit| Action::Hits(HitsAction::Split(edit));
        match edit {
            SplitEdit::PickBoss => {
                let items = games.iter().flat_map(|game| {
                    ready::boss_flags(*game).map(|(name, area, flag)| PickItem {
                        title: name,
                        detail: area.into(),
                        action: act(SplitEdit::Flag(Some(flag))),
                        game: Some(*game),
                    })
                });
                let items = items.collect();
                let typed = move |text: &str| {
                    let flag = text.trim().parse().ok().filter(|flag| *flag > 0)?;
                    Some(PickItem {
                        title: format!("Event {flag}"),
                        detail: "By its number".into(),
                        action: Action::Hits(HitsAction::Split(SplitEdit::Flag(Some(flag)))),
                        game: None,
                    })
                };
                self.open_combo(items, "Boss, or an event's number…", typed, window, cx);
            }
            SplitEdit::PickLink => {
                let editions: Vec<_> = games.into_iter().map(Into::into).collect();
                let items = (self.link_targets(&editions).into_iter())
                    .map(|(link, detail, game)| PickItem {
                        title: link.name.clone(),
                        detail,
                        action: act(SplitEdit::Link(link, true)),
                        game,
                    })
                    .collect();
                self.open_picker(items, "Link a place, item, workspace…", window, cx);
            }
            SplitEdit::PickSave => {
                let split = run.splits[at].key.clone();
                let items = self.saves_for(&run_key, &split);
                self.open_picker(items, "Find a save…", window, cx);
            }
            SplitEdit::ShowBoss(game, name) => {
                let place = (links::catalog(&[game.into()]).into_iter()).find(|target| {
                    matches!(target, links::Target::Place { kind, name: own, .. }
                        if kind == "boss" && *own == name)
                });
                match place {
                    Some(links::Target::Place { place, .. }) => {
                        let id = format!("place|{}|{}", game_id(game), place.place_id);
                        self.open_link(&id, window, cx);
                    }
                    _ => self.set_status(format!("{name} isn't on the map"), true),
                }
            }
            SplitEdit::Flag(flag) => self.change_split(&run_key, &split_key, cx, |split| {
                split.flag = flag;
            }),
            SplitEdit::Link(link, is_tied) => {
                self.change_split(&run_key, &split_key, cx, |split| {
                    split.links.retain(|own| !own.same_target(&link));
                    if is_tied {
                        split.links.push(link);
                    }
                });
            }
        }
    }

    fn change_split(
        &mut self,
        run: &str,
        split: &str,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Split),
    ) {
        let runs = &mut self.saves.runs;
        if let Some(split) = runs.get_mut(run).and_then(|run| run.split_mut(split)) {
            change(split);
            self.save_now(saver::SaveTarget::Runs, cx);
            cx.notify();
        }
    }

    /// Show a split of any run in the Hits tab.
    pub(super) fn open_split(&mut self, run: &str, split: String, cx: &mut Context<Self>) {
        self.workspaces.open = None;
        self.workspace.location.tab = Tab::Hits;
        self.count_run(run, cx);
        self.hits.side = None;
        self.hits.selected = Some(split);
    }

    /// The splits that are tied to a place, or end with the boss there, for its
    /// details on the map.
    pub(in crate::app) fn splits_at_place(
        &self,
        game: Game,
        place: &str,
        name: &str,
    ) -> Vec<(String, Action)> {
        if self.saves.runs.entries.is_empty() {
            return Vec::new();
        }
        let mut bosses = ready::boss_flags(game);
        let boss = bosses
            .find(|(boss, ..)| boss == name)
            .map(|(.., flag)| flag);
        let is_it =
            |link: &Link| link.kind == "place" && link.game == game_id(game) && link.id == place;
        let runs = self.saves.runs.entries.iter();
        runs.flat_map(|run| (0..run.splits.len()).map(move |at| (run, at)))
            .filter(|(run, at)| {
                let split = &run.splits[*at];
                let is_boss = boss.is_some() && split.flag == boss;
                split.links.iter().any(is_it) || (is_boss && run.game_of(*at) == game_id(game))
            })
            .map(|(run, at)| {
                let split = &run.splits[at];
                let open = HitsAction::OpenSplit(run.key.clone(), split.key.clone());
                (
                    format!("Split · {} · {}", split.name, run.name),
                    Action::Hits(open),
                )
            })
            .collect()
    }

    /// The title of a part, with a button to add to it.
    fn split_part(
        &self,
        title: &'static str,
        add: Option<(&'static str, SplitEdit)>,
        cx: &Context<Self>,
    ) -> Div {
        row()
            .child(card_title(title).flex_1())
            .children(add.map(|(tip, edit)| {
                let edit_glyph = matches!(edit, SplitEdit::PickBoss);
                let action = Action::Hits(HitsAction::Split(edit));
                // There's only one boss, so it's another one.
                let glyph = match edit_glyph {
                    true => "edit",
                    false => "add",
                };
                self.icon_button(format!("split-add-{title}"), glyph, tip, action, true, cx)
            }))
    }

    /// Something a split is tied to, with a button that unties it and maybe
    /// others.
    fn tied(
        &self,
        id: String,
        (glyph, name): (&'static str, &str),
        open: Option<Action>,
        others: Option<Button>,
        untie: Action,
        cx: &Context<Self>,
    ) -> Div {
        let is_open = open.is_some();
        let open = open.unwrap_or(Action::Hits(HitsAction::Select(None)));
        row()
            .gap_1()
            .child(
                self.button(id.clone(), "", open, is_open, cx)
                    .ghost()
                    .small()
                    .flex_1()
                    .min_w_0()
                    .accessibility_label(name.to_owned())
                    .child(
                        row()
                            .w_full()
                            .gap_2()
                            .child(icon(glyph).size(dp(15.)).text_color(rgb(MUTED)))
                            .child(label(name.to_owned()).truncate()),
                    ),
            )
            .children(others)
            .child(
                self.icon_button(
                    format!("{id}-untie"),
                    "close",
                    format!("Remove {name}"),
                    untie,
                    true,
                    cx,
                )
                .xsmall(),
            )
    }

    fn split_boss(&self, run: &Run, at: usize, cx: &Context<Self>) -> Option<Div> {
        let flag = run.splits[at].flag?;
        let game = game_of(run, at);
        let name = game.and_then(|game| {
            let mut bosses = ready::boss_flags(game);
            Some((game, bosses.find(|(.., own)| *own == flag)?.0))
        });
        let split = |edit| Action::Hits(HitsAction::Split(edit));
        let (name, open) = match name {
            Some((game, name)) => {
                let open = SplitEdit::ShowBoss(game, name.clone());
                (name, Some(split(open)))
            }
            None => (format!("Event {flag}"), None),
        };
        let row = self.tied(
            "split-boss".into(),
            ("target", &name),
            open,
            None,
            split(SplitEdit::Flag(None)),
            cx,
        );
        let title = self.split_part("Ends with", Some(("Another boss", SplitEdit::PickBoss)), cx);
        Some(column().gap_1().child(title).child(row))
    }

    fn split_links(&self, _: &Run, split: &Split, cx: &Context<Self>) -> Option<Div> {
        if split.links.is_empty() {
            return None;
        }
        let add = ("Link a place, item or workspace", SplitEdit::PickLink);
        let rows = split.links.iter().enumerate().map(|(index, link)| {
            self.tied(
                format!("split-link-{index}"),
                (saves::link_glyph(link), &link.name),
                Some(Action::Saves(saves::SavesAction::OpenLink(link.clone()))),
                None,
                Action::Hits(HitsAction::Split(SplitEdit::Link(link.clone(), false))),
                cx,
            )
        });
        let rows: Vec<_> = rows.collect();
        let title = self.split_part("Links", Some(add), cx);
        Some(column().gap_1().child(title).children(rows))
    }

    fn split_saves(&self, run: &Run, split: &Split, cx: &Context<Self>) -> Option<Div> {
        let saves = self.saves.saves_of(&run.key, &split.key);
        if saves.is_empty() {
            return None;
        }
        let act = Action::Saves;
        let rows = saves.into_iter().map(|save| {
            let load = save.is_here.then(|| {
                self.icon_button(
                    format!("split-load-{:?}", save.entry),
                    "play",
                    "Load · Copies it over the game's save",
                    act(saves::SavesAction::Load(save.entry)),
                    self.saves.has_file(),
                    cx,
                )
                .xsmall()
            });
            let edit = Edit::Pair(save.pair, false);
            let untie = saves::SavesAction::Edit(Rc::new([save.holder]), Rc::new([edit]));
            self.tied(
                format!("split-save-{:?}", save.entry),
                ("saves", &save.name),
                Some(act(saves::SavesAction::Reveal(save.entry))),
                load,
                act(untie),
                cx,
            )
        });
        let rows: Vec<_> = rows.collect();
        let title = self.split_part("Saves", Some(("Add a save", SplitEdit::PickSave)), cx);
        Some(column().gap_1().child(title).children(rows))
    }

    /// What the split isn't tied to yet, in one menu.
    fn add_to_split(&self, run: &Run, split: &Split, cx: &Context<Self>) -> Option<Div> {
        let has_saves = !self.saves.saves_of(&run.key, &split.key).is_empty();
        let missing: Vec<_> = [
            (
                split.flag.is_none(),
                "Boss that ends it",
                SplitEdit::PickBoss,
            ),
            (
                split.links.is_empty(),
                "Link to a place or item",
                SplitEdit::PickLink,
            ),
            (
                !has_saves && self.saves.has_saves(),
                "Save",
                SplitEdit::PickSave,
            ),
        ]
        .into_iter()
        .filter_map(|(is_missing, text, edit)| is_missing.then_some((text, edit)))
        .collect();
        if missing.is_empty() {
            return None;
        }
        let desktop = cx.entity();
        Some(
            row().child(
                Button::new("split-add")
                    .label("Add")
                    .icon(icon("add").size(dp(14.)))
                    .ghost()
                    .small()
                    .dropdown_caret(true)
                    .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                        missing.iter().fold(menu, |menu, (text, edit)| {
                            let action = Action::Hits(HitsAction::Split(edit.clone()));
                            menu.item(Self::menu_action(&desktop, (*text).to_owned(), action))
                        })
                    }),
            ),
        )
    }

    fn split_note(
        &mut self,
        run: &Run,
        split: &Split,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if (self.hits.note.as_ref()).is_none_or(|note| note.split != split.key) {
            self.hits.note = Some(self.open_split_note(run, split, window, cx));
        }
        let state = self
            .hits
            .note
            .as_ref()
            .expect("it was just made")
            .state
            .clone();
        // Changed elsewhere, like by an import.
        if state.read(cx).value().as_ref() != split.note
            && !state.read(cx).focus_handle(cx).is_focused(window)
        {
            state.update(cx, |state, cx| {
                state.set_value(split.note.clone(), window, cx);
            });
        }
        column()
            .gap_1()
            .child(card_title("Notes"))
            .child(self.note_editor(&state, cx).h(dp(110.)))
            .into_any_element()
    }

    fn open_split_note(
        &mut self,
        run: &Run,
        split: &Split,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SplitNote {
        let text = split.note.clone();
        let state = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).placeholder("Note");
            state.set_value(text, window, cx);
            state
        });
        let editions: Vec<_> = (run.position(&split.key))
            .and_then(|at| game_of(run, at))
            .map(Into::into)
            .into_iter()
            .collect();
        self.refresh_note_tokens(&state, &editions, cx);
        let (run, split) = (run.key.clone(), split.key.clone());
        let key = split.clone();
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |this, state, event: &InputEvent, _, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let text = state.read(cx).value().to_string();
                let runs = &mut this.saves.runs;
                let own = runs.get_mut(&run).and_then(|run| run.split_mut(&split));
                if let Some(own) = own.filter(|own| own.note != text) {
                    own.note = text;
                    this.schedule_save(saver::SaveTarget::Runs, cx);
                    this.refresh_note_tokens(state, &editions, cx);
                }
            },
        );
        SplitNote {
            split: key,
            state,
            _subscription: subscription,
        }
    }

    /// Everything about the selected split.
    pub(super) fn hit_details(
        &mut self,
        run: &Run,
        below: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let at = run.position(self.hits.selected.as_deref()?)?;
        let split = &run.splits[at];
        let note = self.split_note(run, split, window, cx);
        let cx: &Context<Self> = cx;
        let tally = self.hits.board.get(&run.key);
        let mark = tally.mark(&split.key);
        let stepper = |id: &'static str,
                       name: &'static str,
                       count: u32,
                       step: &dyn Fn(i32) -> Step| {
            let change = |by| Action::Hits(HitsAction::Step(step(by)));
            row()
                .gap_2()
                .child(label(name).flex_1())
                .child(
                    self.icon_button(
                        format!("{id}-less"),
                        "remove",
                        "One less",
                        change(-1),
                        count > 0,
                        cx,
                    )
                    .small(),
                )
                .child(
                    label(count.to_string())
                        .w(dp(28.))
                        .text_center()
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    self.icon_button(format!("{id}-more"), "add", "One more", change(1), true, cx)
                        .small(),
                )
        };
        let fact = |name: &'static str, value: String| {
            row()
                .gap_2()
                .child(muted(name).flex_1())
                .child(label(value))
        };
        let best = (tally.best_mark(&split.key)).map_or(0, |best| best.total());
        let gold = tally.gold.get(&split.key).copied().unwrap_or(0);
        let facts: Vec<_> = [
            (mark.ms > 0).then(|| fact("Time", clock(mark.ms))),
            (gold > 0).then(|| fact("Best time", clock(gold))),
        ]
        .into_iter()
        .flatten()
        .collect();
        let is_now = at == tally.position(run);
        // In a column of its own, as those of the scrolling one would shrink.
        let body = column()
            .flex_shrink_0()
            .p_4()
            .gap_4()
            .child(
                row()
                    .gap_2()
                    .child(card_title(split.name.clone()).flex_1())
                    .child(
                        self.icon_button(
                            "hit-details-close",
                            "close",
                            "Close",
                            Action::Hits(HitsAction::Select(None)),
                            true,
                            cx,
                        )
                        .small(),
                    ),
            )
            .child(
                column()
                    .gap_1()
                    .child(stepper("hit-any", "Hits", mark.hits, &|by| {
                        Step::HitIn(at, Hit::Any, by)
                    }))
                    .child(stepper("hit-way", "On the way", mark.way, &|by| {
                        Step::HitIn(at, Hit::OnTheWay, by)
                    }))
                    .child(stepper("hit-best", "In the best attempt", best, &|by| {
                        Step::Best(at, by)
                    })),
            )
            .when(!facts.is_empty(), |panel| {
                panel.child(column().gap_2().children(facts))
            })
            .when(!is_now, |panel| {
                panel.child(row().child(self.button(
                    "hit-go",
                    "Go to this split",
                    Action::Hits(HitsAction::Step(Step::Go(at))),
                    true,
                    cx,
                )))
            })
            .children(self.split_boss(run, at, cx))
            .children(self.split_links(run, split, cx))
            .children(self.split_saves(run, split, cx))
            .children(self.add_to_split(run, split, cx))
            .child(note);
        let panel = column()
            .id("hit-details")
            .flex_shrink_0()
            .overflow_y_scroll()
            .border_color(rgb(BORDER))
            .map(|panel| {
                if below {
                    panel.w_full().max_h(dp(320.)).border_t_1()
                } else {
                    panel.w(dp(DETAILS)).h_full().border_l_1()
                }
            })
            .child(body);
        Some(panel.into_any_element())
    }
}
