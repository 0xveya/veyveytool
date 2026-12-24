use super::*;
use gpui::component::ElementExt as _;
use gpui::component::menu::{DropdownMenu as _, PopupMenuItem};
use veyveytool_hits::Hit;
use widgets::{card_title, page_header, page_title};

const ROW: f32 = 34.;
const DETAILS: f32 = 300.;
/// A list with more than this is searched, not shown in a menu.
const LONG: usize = 12;
const FEWER: u32 = 0x5cc98a;
const MORE: u32 = 0xf0766d;

/// A row of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    /// The heading of the split with this index.
    Group(usize),
    Split(usize),
}

fn lines(run: &Run) -> Vec<Line> {
    (0..run.splits.len())
        .flat_map(|at| {
            let group = run.starts_group(at).then_some(Line::Group(at));
            group.into_iter().chain([Line::Split(at)])
        })
        .collect()
}

pub(super) fn hits(count: u32) -> String {
    format!("{count} {}", if count == 1 { "hit" } else { "hits" })
}

pub(super) fn splits(count: usize) -> String {
    format!("{count} {}", if count == 1 { "split" } else { "splits" })
}

fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Hits compared with the best attempt's.
fn compared(ahead_by: i64) -> (String, u32) {
    match ahead_by {
        0 => ("±0".into(), MUTED),
        less @ ..0 => (format!("−{}", less.unsigned_abs()), FEWER),
        more => (format!("+{more}"), MORE),
    }
}

/// A number with what it is above it, and maybe another beside it.
fn figure(
    name: &'static str,
    value: impl Into<SharedString>,
    color: u32,
    beside: Option<Div>,
) -> Div {
    let value = label(value)
        .text_size(dp(20.))
        .line_height(dp(26.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(color));
    column()
        .flex_shrink_0()
        .child(muted(name).text_size(dp(11.)))
        .child(row().gap_2().child(value).children(beside))
}

/// A cell at the end of a row.
fn cell(width: f32) -> Div {
    row().w(dp(width)).flex_shrink_0().justify_end()
}

/// The most a name takes, so that the numbers stay near it in a wide window.
const NAME: f32 = 460.;

/// What the table has room for.
#[derive(Clone, Copy)]
struct Columns {
    number: bool,
    time: bool,
}

impl Desktop {
    pub(in crate::app) fn hits_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Saves for the splits are named in the library.
        self.start_saves(cx);
        let room = self.hits.room.clone();
        let desktop = cx.entity().downgrade();
        let page = column()
            .id("hits-page")
            .flex_1()
            .min_h_0()
            .h_full()
            .relative()
            .on_prepaint(move |bounds, _, cx| {
                if room.replace(bounds.size) != bounds.size {
                    let desktop = desktop.clone();
                    cx.defer(move |cx| {
                        let _ = desktop.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .child(self.hits_header(cx));
        let Some(run) = self.hit_run().cloned() else {
            return page
                .child(self.no_run(cx))
                .children(self.prompt_bar(true, window, cx))
                .into_any_element();
        };
        if self.hits.editing {
            let done = Action::Hits(HitsAction::EditSplits(false));
            return page
                .child(self.splits_editor(&run, done, window, cx))
                .children(self.prompt_bar(true, window, cx))
                .into_any_element();
        }
        if run.splits.is_empty() {
            return page
                .child(self.no_splits(cx))
                .children(self.prompt_bar(true, window, cx))
                .into_any_element();
        }
        let below = self.hits.room.get().width <= dp(DETAILS * 2.2);
        let details = self.hit_details(&run, below, cx);
        page.child(self.score(&run, cx))
            .child(
                div()
                    .flex()
                    .when(below, |body| body.flex_col())
                    .flex_1()
                    .min_h_0()
                    .child(self.split_table(&run, below || details.is_none(), cx))
                    .children(details),
            )
            .children(self.prompt_bar(true, window, cx))
            .into_any_element()
    }

    fn hits_header(&self, cx: &Context<Self>) -> AnyElement {
        let is_pane = self.workspaces.open.is_some();
        let is_narrow = self.hits.room.get().width < dp(620.);
        let header = if is_pane {
            row()
                .flex_shrink_0()
                .min_h(dp(36.))
                .px_3()
                .py_1()
                .gap_2()
                .border_b_1()
                .border_color(rgb(BORDER))
        } else {
            page_header().when(is_narrow, |header| header.px_3().gap_2())
        };
        let is_attached = self.snapshot.connection.is_some();
        header
            .when(!is_pane && !is_narrow, |header| {
                header.child(page_title("Hits"))
            })
            .when(!is_attached && !is_pane, |header| {
                header.child(
                    div()
                        .w(dp(if is_narrow { 150. } else { 208. }))
                        .flex_shrink_0()
                        .child(self.game_picker(cx)),
                )
            })
            .children(self.run_menu(cx))
            .child(div().flex_1())
            .when(self.hit_run().is_some(), |header| {
                header.child(self.counting_menu(is_narrow, cx))
            })
            .child(self.hits_menu(cx))
            .into_any_element()
    }

    /// The button that says which run is counted and opens the others.
    fn run_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let game = game_id(self.context().game);
        let open = self.hit_run();
        let runs: Vec<_> = (self.saves.runs.of(game))
            .map(|run| (run.name.clone(), run.key.clone()))
            .collect();
        if runs.is_empty() {
            return None;
        }
        let name = open.map_or("Choose a run", |run| &run.name).to_owned();
        let button = Button::new("hits-run")
            .label(name.clone())
            .accessibility_label(format!("Run: {name}"))
            .tooltip("Run")
            .dropdown_caret(true);
        if runs.len() > LONG {
            return Some(
                button
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hits_action(HitsAction::FindRun, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        let desktop = cx.entity();
        let open = open.map(|run| run.key.clone());
        Some(
            button
                .dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _, _| {
                    for (name, key) in &runs {
                        let show = Action::Hits(HitsAction::Show(key.clone()));
                        menu = menu.item(
                            Self::menu_action(&desktop, name.clone(), show)
                                .checked(open.as_ref() == Some(key)),
                        );
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    /// Whether the game counts, and what of it.
    fn counting_menu(&self, is_narrow: bool, cx: &Context<Self>) -> AnyElement {
        let rules = self.hits.preferences;
        let is_attached = self.snapshot.connection.is_some();
        let feed = &self.snapshot.hits;
        let is_wanted = rules.hits || rules.splits || rules.new_game;
        let (text, color, about) = match &feed.counting {
            _ if !is_attached => ("Not attached", MUTED, None),
            _ if !is_wanted => ("Counting off", MUTED, None),
            Counting::Off => ("Not counting", MUTED, None),
            Counting::On => match &feed.flags_failed {
                Some(error) if rules.splits => ("Hits only", 0xe0c35c, Some(error.clone())),
                _ => ("Counting", FEWER, None),
            },
            Counting::Failed(error) => ("Can't count", MORE, Some(error.clone())),
        };
        let desktop = cx.entity();
        Button::new("hits-counting")
            .ghost()
            .accessibility_label(text)
            .child(
                row()
                    .gap_2()
                    .child(div().size(dp(8.)).rounded_full().bg(rgb(color)))
                    .when(!is_narrow, |state| state.child(label(text))),
            )
            .tooltip(about.unwrap_or_else(|| format!("{text} · Choose what is counted")))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let item = |text: &'static str, is_on: bool, change: fn(&mut Preferences)| {
                    let mut to = rules;
                    change(&mut to);
                    let action = Action::Hits(HitsAction::Preferences(to));
                    Self::menu_action(&desktop, text, action).checked(is_on)
                };
                menu.item(item("Count hits", rules.hits, |to| to.hits = !to.hits))
                    .item(item("Split when a boss dies", rules.splits, |to| {
                        to.splits = !to.splits;
                    }))
                    .item(item("New game starts an attempt", rules.new_game, |to| {
                        to.new_game = !to.new_game;
                    }))
                    .separator()
                    .item(item("Show hotkeys over the game", rules.on_screen, |to| {
                        to.on_screen = !to.on_screen;
                    }))
            })
            .into_any_element()
    }

    fn hits_menu(&self, cx: &Context<Self>) -> AnyElement {
        let desktop = cx.entity();
        let run = self.hit_run().map(|run| {
            let is_counted = self.hits.board.tallies().contains_key(&run.key);
            (run.name.clone(), run.key.clone(), is_counted)
        });
        Button::new("hits-more")
            .ghost()
            .icon(icon("more"))
            .tooltip("More")
            .accessibility_label("More")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                let item = |text: String, action| -> PopupMenuItem {
                    Self::menu_action(&desktop, text, Action::Hits(action))
                };
                menu = menu
                    .item(item("New run…".into(), HitsAction::NewRun))
                    .item(item("Import splits…".into(), HitsAction::ImportSplits))
                    .item(Self::menu_action(
                        &desktop,
                        "Hotkeys…",
                        Action::Go(Destination::Settings("Hits")),
                    ));
                if let Some((name, key, is_counted)) = &run {
                    menu = menu
                        .separator()
                        .item(item("Edit splits".into(), HitsAction::EditSplits(true)))
                        .item(
                            item(
                                "Save the attempt as the best".into(),
                                HitsAction::Step(Step::SaveBest),
                            )
                            .disabled(!is_counted),
                        )
                        .separator()
                        .item(item(
                            format!("Rename {name}…"),
                            HitsAction::Rename(key.clone()),
                        ))
                        .item(item(
                            format!("Delete {name}…"),
                            HitsAction::Delete(key.clone()),
                        ));
                }
                menu
            })
            .into_any_element()
    }

    fn no_run(&self, cx: &Context<Self>) -> AnyElement {
        let has_runs = (self.saves.runs.of(game_id(self.context().game)))
            .next()
            .is_some();
        let button = |id: &'static str, text: &'static str, action| {
            self.button(id, text, Action::Hits(action), true, cx)
        };
        column()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_4()
            .child(icon("hits").size(dp(28.)).text_color(rgb(MUTED)))
            .child(label(if has_runs {
                "No run chosen"
            } else {
                "No runs yet"
            }))
            .child(
                row()
                    .gap_2()
                    .when(has_runs, |line| {
                        line.child(
                            button("hits-find", "Choose a run…", HitsAction::FindRun).primary(),
                        )
                    })
                    .child(
                        button("hits-new", "New run…", HitsAction::NewRun)
                            .when(!has_runs, |button| button.primary()),
                    )
                    .child(button(
                        "hits-import",
                        "Import splits…",
                        HitsAction::ImportSplits,
                    )),
            )
            .into_any_element()
    }

    fn no_splits(&self, cx: &Context<Self>) -> AnyElement {
        column()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .child(muted("No splits"))
            .child(self.button(
                "hits-edit",
                "Edit splits",
                Action::Hits(HitsAction::EditSplits(true)),
                true,
                cx,
            ))
            .into_any_element()
    }

    /// The attempt in numbers, and the buttons that change it.
    fn score(&self, run: &Run, cx: &Context<Self>) -> AnyElement {
        let tally = self.hits.board.get(&run.key);
        let against = tally.ahead_by(run).map(|ahead_by| {
            let (text, color) = compared(ahead_by);
            label(text).text_color(rgb(color))
        });
        let mut figures =
            row()
                .gap_6()
                .child(figure("Hits", tally.hits(run).to_string(), TEXT, against));
        if !tally.now.is_done
            && let Some(best) = tally.best_hits_here(run)
        {
            figures = figures.child(figure("Best so far", best.to_string(), MUTED, None));
        }
        if let Some(best) = tally.best_hits(run) {
            figures = figures.child(figure("Best run", best.to_string(), MUTED, None));
        }
        let attempt = tally.attempts.saturating_add(1);
        figures = figures.child(figure("Attempt", attempt.to_string(), MUTED, None));
        if tally.now.time_ms > 0 {
            figures = figures.child(figure("Time", clock(tally.now.time_ms), MUTED, None));
        }
        let step = |step| Action::Hits(HitsAction::Step(step));
        let tip = |form: &str| self.hit_hotkey_tip(form);
        let buttons = row()
            .gap_2()
            .flex_shrink_0()
            .child(self.icon_button(
                "hits-remove",
                "remove",
                tip("remove"),
                step(Step::Hit(Hit::Any, -1)),
                tally.hits(run) > 0,
                cx,
            ))
            .child(
                self.button("hits-add", "Hit", step(Step::Hit(Hit::Any, 1)), true, cx)
                    .primary()
                    .icon(icon("add"))
                    .tooltip(tip("add")),
            )
            .child(
                self.button(
                    "hits-next",
                    "Split",
                    step(Step::Next),
                    !tally.now.is_done,
                    cx,
                )
                .icon(icon("skip-next"))
                .tooltip(tip("next")),
            )
            .child(self.icon_button(
                "hits-undo",
                "undo",
                tip("undo"),
                Action::Hits(HitsAction::Do(Quick::Undo)),
                self.hits.board.can_undo(&run.key),
                cx,
            ))
            .child(div().w_2())
            .child(self.icon_button(
                "hits-reset",
                "refresh",
                tip("reset"),
                step(Step::Reset),
                !tally.now.is_fresh(run) || tally.now.time_ms > 0,
                cx,
            ));
        row()
            .flex_shrink_0()
            .flex_wrap()
            .px_4()
            .py_3()
            .gap_x_6()
            .gap_y_2()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(figures)
            .child(div().flex_1())
            .child(buttons)
            .into_any_element()
    }

    /// What a button does, with the hotkey for it.
    fn hit_hotkey_tip(&self, form: &str) -> String {
        let hits = &veyveytool_core::own::HITS;
        let what = hits.description(Some(form));
        let hotkey = (self.hotkeys.config.entries.iter()).find(|hotkey| {
            hotkey.command == hits.name && hotkey.argument().as_deref() == Some(form)
        });
        match hotkey.map(|hotkey| (hotkey.combo.trim(), hotkey.pad.trim())) {
            None | Some(("", "")) => what.to_owned(),
            Some(("", keys) | (keys, _)) => format!("{what} · {keys}"),
        }
    }

    fn split_table(&mut self, run: &Run, is_wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let width = self.hits.room.get().width;
        let tally = self.hits.board.get(&run.key);
        let has_time = tally.now.time_ms > 0 || tally.best.as_ref().is_some_and(|b| b.time_ms > 0);
        let columns = Columns {
            number: width > dp(420.),
            time: has_time && is_wide && width > dp(560.),
        };
        let has_best = tally.best.is_some();
        let head =
            |width: f32, text: &'static str| cell(width).child(muted(text).text_size(dp(11.)));
        let header = row()
            .h(dp(28.))
            .flex_shrink_0()
            .px_4()
            .gap_3()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .when(columns.number, |line| line.child(div().w(dp(24.))))
            .child(muted("Split").flex_1().max_w(dp(NAME)).text_size(dp(11.)))
            .when(columns.time, |line| line.child(head(64., "Time")))
            .child(head(44., "Hits"))
            .when(has_best, |line| {
                line.child(head(44., "Best")).child(head(44., ""))
            });
        let lines: Rc<[Line]> = lines(run).into();
        let scroll = self.ui.lists.entry("hits".into()).or_default().clone();
        let run = Rc::new(run.clone());
        let list = uniform_list(
            "hits",
            lines.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| match lines[index] {
                        Line::Group(at) => row()
                            .h(dp(ROW))
                            .px_4()
                            .pt_2()
                            .child(
                                muted(run.splits[at].group.clone())
                                    .truncate()
                                    .text_size(dp(12.))
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .into_any_element(),
                        Line::Split(at) => this.split_line(&run, at, columns, cx),
                    })
                    .collect()
            }),
        )
        .track_scroll(&scroll)
        .h_full();
        column()
            .flex_1()
            .min_h_0()
            .when(is_wide, |table| table.w_full())
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .py_1()
                    .child(list)
                    .vertical_scrollbar(&scroll),
            )
            .into_any_element()
    }

    fn split_line(
        &self,
        run: &Run,
        at: usize,
        columns: Columns,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let accent = self.ui.appearance.accent();
        let split = &run.splits[at];
        let tally = self.hits.board.get(&run.key);
        let position = tally.position(run);
        let is_now = at == position;
        let is_early = tally.now.ahead.contains(&split.key);
        // Nothing is known about what's still to come.
        let is_known = at <= position || is_early;
        let mark = tally.mark(&split.key);
        let best = tally.best_mark(&split.key);
        let is_selected = self.hits.selected.as_deref() == Some(&split.key);
        let count = |text: String, color: u32| cell(44.).child(label(text).text_color(rgb(color)));
        let own = if is_known || mark.total() > 0 {
            let color = match mark.total() {
                0 if is_now => TEXT,
                0 => FEWER,
                _ => TEXT,
            };
            count(mark.total().to_string(), color)
        } else {
            count(String::new(), MUTED)
        };
        let (against, against_color) = match best.filter(|_| is_known) {
            Some(best) if mark.total() != best.total() => {
                compared(i64::from(mark.total()) - i64::from(best.total()))
            }
            _ => (String::new(), MUTED),
        };
        let key = split.key.clone();
        row()
            .id(("hit-split", at))
            .relative()
            .w_full()
            .h(dp(ROW))
            .px_4()
            .gap_3()
            .cursor_pointer()
            .map(|line| match (is_selected, is_now) {
                (true, _) => line.bg(rgba((accent << 8) | 0x26)),
                (_, true) => line.bg(rgb(SURFACE)),
                _ => line.hover(|style| style.bg(rgb(HOVER))),
            })
            .when(is_now, |line| {
                line.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(dp(3.))
                        .bg(rgb(accent)),
                )
            })
            .when(columns.number, |line| {
                line.child(
                    muted((at + 1).to_string())
                        .w(dp(24.))
                        .flex_shrink_0()
                        .text_size(dp(12.)),
                )
            })
            .child(
                row()
                    .flex_1()
                    .max_w(dp(NAME))
                    .gap_2()
                    .child(
                        label(split.name.clone())
                            .truncate()
                            .when(is_now, |name| name.font_weight(FontWeight::SEMIBOLD))
                            .when(!is_now && !is_known, |name| name.text_color(rgb(MUTED))),
                    )
                    .when(is_early, |name| {
                        name.child(icon("check").size(dp(14.)).text_color(rgb(FEWER)))
                    }),
            )
            .when(columns.time, |line| {
                let time = if mark.ms > 0 {
                    clock(mark.ms)
                } else {
                    String::new()
                };
                line.child(cell(64.).child(muted(time)))
            })
            .child(own.when(is_now, |own| own.font_weight(FontWeight::SEMIBOLD)))
            .when(tally.best.is_some(), |line| {
                let best = best.map(|best| best.total().to_string());
                line.child(count(best.unwrap_or_default(), MUTED))
                    .child(count(against, against_color).text_size(dp(12.)))
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                window.focus(&this.ui.focus, cx);
                if event.click_count() == 2 {
                    this.hits_action(HitsAction::Step(Step::Go(at)), window, cx);
                }
                this.hits.selected = Some(key.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    fn hit_details(&self, run: &Run, below: bool, cx: &Context<Self>) -> Option<AnyElement> {
        let at = run.position(self.hits.selected.as_deref()?)?;
        let split = &run.splits[at];
        let tally = self.hits.board.get(&run.key);
        let mark = tally.mark(&split.key);
        let stepper = |id: &'static str, name: &'static str, count: u32, kind| {
            let change = |by| Action::Hits(HitsAction::Step(Step::HitIn(at, kind, by)));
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
        let best = tally.best_mark(&split.key);
        let gold = tally.gold.get(&split.key).copied().unwrap_or(0);
        let facts: Vec<_> = [
            best.map(|best| fact("Best attempt", hits(best.total()))),
            (mark.ms > 0).then(|| fact("Time", clock(mark.ms))),
            (gold > 0).then(|| fact("Best time", clock(gold))),
        ]
        .into_iter()
        .flatten()
        .collect();
        let is_now = at == tally.position(run);
        let panel = column()
            .id("hit-details")
            .flex_shrink_0()
            .overflow_y_scroll()
            .p_4()
            .gap_4()
            .border_color(rgb(BORDER))
            .map(|panel| {
                if below {
                    panel.w_full().max_h(dp(220.)).border_t_1()
                } else {
                    panel.w(dp(DETAILS)).h_full().border_l_1()
                }
            })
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
                    .child(stepper("hit-any", "Hits", mark.hits, Hit::Any))
                    .child(stepper("hit-way", "On the way", mark.way, Hit::OnTheWay)),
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
            });
        Some(panel.into_any_element())
    }

    /// Bring the current split into view.
    pub(super) fn show_split(&mut self, how: ScrollStrategy) {
        let Some(run) = self.hit_run() else {
            return;
        };
        let at = self.hits.board.get(&run.key).position(run);
        let line = lines(run).iter().position(|line| *line == Line::Split(at));
        if let (Some(line), Some(scroll)) = (line, self.ui.lists.get("hits")) {
            scroll.scroll_to_item(line, how);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, MORE, Run, clock, compared, hits, lines};

    #[test]
    fn headings_come_before_their_splits() {
        let mut run = Run::new("Any%", []);
        run.edit("Gundyr\n# Settlement\nCurse-Rotted\nDancer\n#\nCinder");
        use Line::{Group, Split};
        assert_eq!(
            lines(&run),
            [Split(0), Group(1), Split(1), Split(2), Split(3)]
        );
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(clock(59_999), "0:59");
        assert_eq!(clock(3_661_000), "1:01:01");
        assert_eq!((hits(1), hits(0)), ("1 hit".into(), "0 hits".into()));
        assert_eq!(compared(-2).0, "−2");
        assert_eq!(compared(3), ("+3".into(), MORE));
    }
}
