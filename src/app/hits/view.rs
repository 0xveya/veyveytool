use super::{look::paint, *};
use gpui::component::ElementExt as _;
use gpui::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use std::collections::BTreeSet;
use veyveytool_hits::{Area, Areas, Column, Hit, Paint, Total};

pub(super) const DETAILS: f32 = 300.;
/// The text size the columns' widths are for.
const TEXT_SIZE: f32 = 14.;

/// A row of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    /// The heading of a game, in a run through several, by its first split.
    Game(usize),
    /// The heading of an area: its first split and the one after its last.
    Area(usize, usize),
    /// A split, and whether it's one of every other row.
    Split(usize, bool),
}

/// The rows of a run. Of an area that's folded away only the current split is
/// left.
fn lines(run: &Run, at: usize, folded: &BTreeSet<String>, areas: bool) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut is_folded = false;
    let mut is_stripe = false;
    for split in 0..run.splits.len() {
        let is_game = run.starts_game(split);
        if is_game {
            lines.push(Line::Game(split));
        }
        let group = &run.splits[split].group;
        let starts = !group.is_empty() && (is_game || run.starts_group(split));
        if starts {
            let more = (split + 1..run.splits.len())
                .find(|next| run.splits[*next].group != *group || run.starts_game(*next));
            is_folded = areas && folded.contains(&run.splits[split].key);
            if areas {
                lines.push(Line::Area(split, more.unwrap_or(run.splits.len())));
            }
        } else if group.is_empty() {
            is_folded = false;
        }
        if !is_folded || split == at {
            lines.push(Line::Split(split, is_stripe));
            is_stripe = !is_stripe;
        }
    }
    lines
}

pub(super) fn hits(count: u32) -> String {
    format!("{count} {}", if count == 1 { "hit" } else { "hits" })
}

pub(super) fn splits(count: usize) -> String {
    format!("{count} {}", if count == 1 { "split" } else { "splits" })
}

pub(in crate::app) fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Hits compared with the best attempt's, and what that's painted as.
fn compared(ahead_by: i64) -> (String, Option<Paint>) {
    match ahead_by {
        0 => ("±0".into(), None),
        less @ ..0 => (format!("−{}", less.unsigned_abs()), Some(Paint::Fewer)),
        more => (format!("+{more}"), Some(Paint::More)),
    }
}

fn head(column: Column) -> (&'static str, f32) {
    match column {
        Column::Time => ("Time", 58.),
        Column::BestTime => ("Best time", 62.),
        Column::Way => ("Way", 44.),
        Column::Hits => ("Hits", 44.),
        Column::Difference => ("±", 44.),
        Column::Best => ("Best", 44.),
    }
}

/// The most a name takes with its area beside it.
const NAME: f32 = 340.;
const AREA: f32 = 110.;

/// What the table shows, going by what's wanted, known and has room.
#[derive(Clone, Debug, Default, PartialEq)]
struct Columns {
    number: bool,
    area: bool,
    shown: Vec<Column>,
    /// How much wider than for the usual text.
    scale: f32,
}

impl Columns {
    const LEAST_NAME: f32 = 130.;
    const GAP: f32 = 12.;

    fn new(mut shown: Vec<Column>, number: bool, area: bool, text: f32, room: f32) -> Self {
        let scale = text / TEXT_SIZE;
        let width = |shown: &[Column]| -> f32 {
            let each = |column: &Column| head(*column).1 * scale + Self::GAP;
            shown.iter().map(each).sum()
        };
        let room = room - 32. - Self::LEAST_NAME * scale;
        // What's given up first.
        for column in [
            Column::BestTime,
            Column::Time,
            Column::Way,
            Column::Best,
            Column::Difference,
        ] {
            if width(&shown) > room {
                shown.retain(|shown| *shown != column);
            }
        }
        let mut left = room - width(&shown);
        let mut fits = |wanted: bool, width: f32| {
            let fits = wanted && width * scale + Self::GAP <= left;
            if fits {
                left -= width * scale + Self::GAP;
            }
            fits
        };
        Self {
            number: fits(number, 24.),
            // A name is worth more room than its area.
            area: fits(area, AREA + 40.),
            shown,
            scale,
        }
    }

    fn cell(&self, column: Column) -> Div {
        (row().w(dp(head(column).1 * self.scale)).flex_shrink_0()).justify_end()
    }

    fn number(&self) -> Div {
        div().w(dp(24. * self.scale)).flex_shrink_0()
    }

    fn name(&self) -> Div {
        let name = row().flex_1().min_w_0().gap_2();
        if self.area {
            name.max_w(dp(NAME * self.scale))
        } else {
            name
        }
    }

    fn area(&self) -> Div {
        div().flex_1().min_w(dp(AREA * self.scale))
    }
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
            .child(self.hits_header(cx))
            .children(self.prompt_bar(true, window, cx));
        let Some(run) = self.hit_run().cloned() else {
            return page
                .child(self.no_run(cx))
                .children(self.picker_view(window, cx))
                .into_any_element();
        };
        if self.hits.editing {
            let done = Action::Hits(HitsAction::EditSplits(false));
            return page
                .child(self.splits_editor(&run, done, window, cx))
                .children(self.picker_view(window, cx))
                .into_any_element();
        }
        if run.splits.is_empty() {
            return page
                .child(self.no_splits(cx))
                .children(self.picker_view(window, cx))
                .into_any_element();
        }
        let below = self.hits.room.get().width <= dp(DETAILS * 2.2);
        let details = match self.hits.side {
            Some(Side::Look) => Some(self.look_panel(below, cx)),
            Some(Side::Overlay) => Some(self.overlay_panel(below, window, cx)),
            None => self.hit_details(&run, below, window, cx),
        };
        page.child(
            div()
                .flex()
                .when(below, |body| body.flex_col())
                .flex_1()
                .min_h_0()
                .child(self.split_table(&run, below || details.is_none(), cx))
                .children(details),
        )
        .children(self.picker_view(window, cx))
        .into_any_element()
    }

    /// The run, how it's going and what can be done, all in one line if
    /// there's room.
    fn hits_header(&self, cx: &Context<Self>) -> AnyElement {
        let is_pane = self.workspaces.open.is_some() || self.shown_home_workspace().is_some();
        let run = (self.hit_run()).filter(|run| !run.splits.is_empty() && !self.hits.editing);
        let tools = row()
            .gap_1()
            .ml_auto()
            .flex_wrap()
            .justify_end()
            .when(self.hit_run().is_some(), |tools| {
                tools.child(self.counting_menu(cx))
            })
            .children(run.map(|run| self.hit_buttons(run, cx)))
            .when(run.is_some(), |tools| {
                let side = |id: &'static str, glyph, name: &'static str, side| {
                    let is_open = self.hits.side == Some(side);
                    let to = HitsAction::Side((!is_open).then_some(side));
                    self.icon_button(id, glyph, name, Action::Hits(to), true, cx)
                        .selected(is_open)
                };
                tools
                    .child(side(
                        "hits-overlay",
                        "broadcast",
                        "OBS overlay",
                        Side::Overlay,
                    ))
                    .child(side("hits-look", "tune", "Look", Side::Look))
            })
            .child(self.hits_menu(cx));
        row()
            .flex_shrink_0()
            .flex_wrap()
            .min_h(dp(if is_pane { 40. } else { HEADER_HEIGHT }))
            .px_3()
            .py_1()
            .gap_x_4()
            .gap_y_1()
            .border_b_1()
            .border_color(BORDER.rgb())
            .children(self.run_menu(cx))
            .children(run.map(|run| self.figures(run)))
            .child(tools)
            .into_any_element()
    }

    /// The button that says which run is counted and opens the others.
    fn run_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let open = self.hit_run();
        if open.is_none() && self.saves.runs.entries.is_empty() {
            return None;
        }
        let name = open.map_or("Choose a run", |run| &run.name).to_owned();
        let action = Action::Hits(HitsAction::Runs(PickerAction::Open));
        let chosen = open.and_then(|run| self.chosen_icon(&icons::run(&run.key), 22.));
        let button = self.button("hits-run", "", action, true, cx);
        Some(
            icons::named(button, chosen, &name)
                .ghost()
                .text_size(dp(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .accessibility_label(format!("Run: {name}"))
                .tooltip("Runs")
                .dropdown_caret(true)
                .into_any_element(),
        )
    }

    /// Whether the game counts, and what of it.
    fn counting_menu(&self, cx: &Context<Self>) -> AnyElement {
        let rules = self.hits.preferences;
        let is_attached = self.snapshot.connection.is_some();
        let feed = &self.snapshot.hits;
        let is_wanted = rules.hits || rules.splits || rules.new_game;
        let (text, color, about) = match &feed.counting {
            _ if !is_attached => ("Not attached", MUTED.get(), None),
            _ if self.hit_run().is_some_and(|run| !self.attached_run(run)) => {
                ("Manual", MUTED.get(), None)
            }
            _ if !is_wanted => ("Counting off", MUTED.get(), None),
            _ if rules.paused => ("Paused", WARNING.get(), None),
            Counting::Off => ("Not counting", MUTED.get(), None),
            Counting::On => match &feed.flags_failed {
                Some(error) if rules.splits => ("Hits only", WARNING.get(), Some(error.clone())),
                _ => ("Counting", GOOD.get(), None),
            },
            Counting::Failed(error) => ("Can't count", BAD.get(), Some(error.clone())),
        };
        let desktop = cx.entity();
        Button::new("hits-counting")
            .ghost()
            .accessibility_label(text)
            .child(div().size(dp(8.)).rounded_full().bg(rgb(color)))
            .when(self.hits.room.get().width >= dp(780.), |button| {
                button.child(label(text))
            })
            .tooltip(about.unwrap_or_else(|| format!("{text} · Choose what is counted")))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let item = |text: &'static str, is_on: bool, change: fn(&mut Preferences)| {
                    let mut to = rules;
                    change(&mut to);
                    let action = Action::Hits(HitsAction::Preferences(to));
                    Self::menu_action(&desktop, text, action).checked(is_on)
                };
                menu.item(item("Paused, to practice", rules.paused, |to| {
                    to.paused = !to.paused;
                }))
                .separator()
                .item(item("Count hits", rules.hits, |to| to.hits = !to.hits))
                .item(item("Split when a boss dies", rules.splits, |to| {
                    to.splits = !to.splits;
                }))
                .item(item("New game starts an attempt", rules.new_game, |to| {
                    to.new_game = !to.new_game;
                }))
                .separator()
                .item(item("Split and hits in the corner", rules.in_game, |to| {
                    to.in_game = !to.in_game;
                }))
                .item(item("Show hotkeys over the game", rules.on_screen, |to| {
                    to.on_screen = !to.on_screen;
                }))
                .item(item(
                    "Follow the attached game",
                    rules.follow_game,
                    |to| {
                        to.follow_game = !to.follow_game;
                    },
                ))
            })
            .into_any_element()
    }

    fn hits_menu(&self, cx: &Context<Self>) -> AnyElement {
        let desktop = cx.entity();
        let run = self.hit_run().map(|run| {
            let is_counted = self.hits.board.tallies().contains_key(&run.key);
            let has_areas = run.splits.iter().any(|split| !split.group.is_empty());
            (
                is_counted,
                self.hits.board.get(&run.key).best.is_some(),
                has_areas && self.hits.look.areas == Areas::Headings,
                (!run.splits.is_empty()).then(|| (run.key.clone(), picker::has_notes(run))),
            )
        });
        let is_sending = self.hits.sending.is_on();
        Button::new("hits-more")
            .ghost()
            .icon(icon("more"))
            .tooltip("More")
            .accessibility_label("More")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                let item = |text: SharedString, action| -> PopupMenuItem {
                    Self::menu_action(&desktop, text, Action::Hits(action))
                };
                menu = menu
                    .item(item("New run…".into(), HitsAction::NewRun))
                    .item(item(
                        "Ready-made runs…".into(),
                        HitsAction::Runs(PickerAction::OpenReady),
                    ))
                    .item(item("Import…".into(), HitsAction::FindCounters))
                    .item(Self::menu_action(
                        &desktop,
                        "Hotkeys…",
                        Action::Go(Destination::Settings("Hits")),
                    ))
                    .item(
                        item("Send hits to a web address…".into(), HitsAction::AskAddress)
                            .checked(is_sending),
                    );
                if is_sending {
                    let text = "Name sent with the hits…";
                    menu = menu.item(item(text.into(), HitsAction::AskUser));
                }
                if let Some((is_counted, has_best, has_areas, shared)) = &run {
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
                        .item(
                            item(
                                "Forget the best attempt".into(),
                                HitsAction::Step(Step::ForgetBest),
                            )
                            .disabled(!has_best),
                        )
                        .item(item(
                            "Number of this attempt…".into(),
                            HitsAction::AskAttempts,
                        ));
                    if let Some((key, has_notes)) = shared {
                        let share = |notes| HitsAction::Share(key.clone(), notes);
                        menu = menu.item(item("Share".into(), share(false)));
                        if *has_notes {
                            menu = menu.item(item("Share with notes".into(), share(true)));
                        }
                    }
                    if *has_areas {
                        menu = menu
                            .separator()
                            .item(item("Fold all areas".into(), HitsAction::FoldAll(true)))
                            .item(item("Open all areas".into(), HitsAction::FoldAll(false)));
                    }
                }
                menu
            })
            .into_any_element()
    }

    fn no_run(&self, cx: &Context<Self>) -> AnyElement {
        let has_runs = self.saves.runs.of(self.hits_game()).next().is_some();
        let button = |id: &'static str, text: &'static str, action| {
            self.button(id, text, Action::Hits(action), true, cx)
        };
        column()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_4()
            .child(icon("hits").size(dp(28.)).text_color(MUTED.rgb()))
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
                            button(
                                "hits-find",
                                "Choose a run…",
                                HitsAction::Runs(PickerAction::Open),
                            )
                            .primary(),
                        )
                    })
                    .child(
                        button(
                            "hits-ready",
                            "Ready-made runs…",
                            HitsAction::Runs(PickerAction::OpenReady),
                        )
                        .when(!has_runs, |button| button.primary()),
                    )
                    .child(button("hits-new", "New run…", HitsAction::NewRun))
                    .child(button("hits-import", "Import…", HitsAction::FindCounters)),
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

    /// The attempt in numbers.
    fn figures(&self, run: &Run) -> AnyElement {
        let tally = self.hits.board.get(&run.key);
        let (look, accent) = (&self.hits.look, ACCENT.get());
        let figure = |total: Total, value: String, what: &'static str, about: &'static str| {
            let is_first = total == Total::Hits;
            let color = match total {
                Total::Difference => (tally.ahead_by(run))
                    .and_then(|by| compared(by).1)
                    .map_or(MUTED.rgb(), |what| paint(look, what, accent)),
                Total::Attempt | Total::Splits => MUTED.rgb(),
                _ => TEXT.rgb(),
            };
            row()
                .id(about)
                .flex_shrink_0()
                .items_baseline()
                .gap(dp(5.))
                .child(
                    label(value)
                        .text_size(dp(if is_first { 22. } else { 15. }))
                        .line_height(dp(28.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color),
                )
                .when(!what.is_empty(), |figure| {
                    figure.child(muted(what).text_size(dp(13.)))
                })
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(about).build(window, cx)
                })
                .into_any_element()
        };
        let known = |total: &Total| {
            let total = *total;
            let (value, what, about) = match total {
                Total::Hits => {
                    let hits = tally.hits(run);
                    let what = if hits == 1 { "hit" } else { "hits" };
                    (hits.to_string(), what, "Hits in this attempt")
                }
                Total::Difference => {
                    let (text, _) = compared(tally.ahead_by(run)?);
                    (
                        text,
                        "to best",
                        "Compared with the best run up to this split",
                    )
                }
                Total::BestSoFar if tally.now.is_done => return None,
                Total::BestSoFar => {
                    let best = tally.best_hits_here(run)?;
                    (
                        best.to_string(),
                        "best so far",
                        "The best run's hits up to this split",
                    )
                }
                Total::BestRun => {
                    let best = tally.best_hits(run)?;
                    (best.to_string(), "best", "Hits in the whole best run")
                }
                Total::Time if tally.now.time_ms == 0 => return None,
                Total::Time => (clock(tally.now.time_ms), "", "Time in this attempt"),
                Total::Attempt => {
                    let attempt = tally.attempts.saturating_add(1);
                    (format!("#{attempt}"), "", "Attempt")
                }
                Total::Splits => {
                    let (at, all) = (tally.position(run), run.splits.len());
                    (format!("{}/{all}", (at + 1).min(all)), "", "Split")
                }
            };
            Some(figure(total, value, what, about))
        };
        row()
            .items_baseline()
            .flex_wrap()
            .gap_x_4()
            .children(look.totals.iter().filter_map(known).collect::<Vec<_>>())
            .into_any_element()
    }

    fn hit_buttons(&self, run: &Run, cx: &Context<Self>) -> AnyElement {
        let tally = self.hits.board.get(&run.key);
        let step = |step| Action::Hits(HitsAction::Step(step));
        let tip = |form: &str| self.hit_hotkey_tip(form);
        let running = self.is_timing(&run.key);
        let can_remove = tally
            .hit_split(run)
            .is_some_and(|at| tally.mark(&run.splits[at].key).hits > 0);
        row()
            .gap_1()
            .when(!self.has_game_time(run), |buttons| {
                buttons.child(
                    self.icon_button(
                        "hits-timer",
                        if running { "pause" } else { "play" },
                        tip("timer"),
                        Action::Hits(HitsAction::Do(Quick::Timer(TimerAction::Toggle))),
                        !tally.now.is_done,
                        cx,
                    )
                    .selected(running),
                )
            })
            .child(self.icon_button(
                "hits-undo",
                "undo",
                tip("undo"),
                Action::Hits(HitsAction::Do(Quick::Undo)),
                self.hits.board.can_undo(&run.key),
                cx,
            ))
            .child(self.icon_button(
                "hits-remove",
                "remove",
                tip("remove"),
                step(Step::Hit(Hit::Any, -1)),
                can_remove,
                cx,
            ))
            .child(
                self.button("hits-add", "Hit", step(Step::Hit(Hit::Any, 1)), true, cx)
                    .primary()
                    .icon(icon("add"))
                    .tooltip(tip("add")),
            )
            .child(self.icon_button(
                "hits-previous",
                "back",
                tip("previous"),
                step(Step::Previous),
                tally.position(run) > 0,
                cx,
            ))
            .child(
                self.button(
                    "hits-next",
                    if tally.now.is_done {
                        "Done"
                    } else if tally.position(run) + 1 == run.splits.len() {
                        "Finish"
                    } else {
                        "Split"
                    },
                    step(Step::Next),
                    !tally.now.is_done,
                    cx,
                )
                .tooltip(tip("next")),
            )
            .child(self.icon_button(
                "hits-reset",
                "refresh",
                tip("reset"),
                step(Step::Reset),
                !tally.now.is_fresh(run) || tally.now.time_ms > 0,
                cx,
            ))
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

    /// The wanted columns that have something to say.
    fn columns(&self, run: &Run) -> Columns {
        let look = &self.hits.look;
        let tally = self.hits.board.get(&run.key);
        let best = tally.best.as_ref();
        let marks = || tally.now.marks.values();
        let is_told = |column: &Column| match column {
            Column::Hits => true,
            Column::Way => {
                marks().any(|mark| mark.way > 0)
                    || best.is_some_and(|best| best.marks.values().any(|mark| mark.way > 0))
            }
            Column::Time => tally.now.time_ms > 0 || best.is_some_and(|best| best.time_ms > 0),
            Column::BestTime => best.is_some_and(|best| best.time_ms > 0),
            Column::Difference | Column::Best => best.is_some(),
        };
        let shown = look.columns.iter().copied().filter(is_told).collect();
        let mut room = scale::units(self.hits.room.get().width);
        let is_beside = room > DETAILS * 2.2;
        if is_beside && (self.hits.side.is_some() || self.hits.selected.is_some()) {
            room -= DETAILS;
        }
        let has_areas =
            look.areas == Areas::Column && run.splits.iter().any(|split| !split.group.is_empty());
        Columns::new(shown, look.numbers, has_areas, f32::from(look.text), room)
    }

    fn lines(&self, run: &Run) -> Vec<Line> {
        let at = self.hits.board.get(&run.key).position(run);
        let headings = self.hits.look.areas == Areas::Headings;
        lines(run, at, &self.hits.kept.folded, headings)
    }

    fn split_table(&mut self, run: &Run, is_wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let columns = Rc::new(self.columns(run));
        let small = f32::from(self.hits.look.text) * 0.8;
        let header = row()
            .h(dp(26.))
            .flex_shrink_0()
            .px_4()
            .gap_3()
            .border_b_1()
            .border_color(DIVIDER.rgb())
            .text_size(dp(small.max(11.)))
            .when(columns.number, |line| line.child(columns.number()))
            .child(columns.name().child(muted("Split")))
            .when(columns.area, |line| {
                line.child(columns.area().child(muted("Area")))
            })
            .children(
                (columns.shown.iter())
                    .map(|column| columns.cell(*column).child(muted(head(*column).0))),
            );
        let lines: Rc<[Line]> = self.lines(run).into();
        let scroll = self.ui.lists.entry("hits".into()).or_default().clone();
        let run = Rc::new(run.clone());
        let list = uniform_list(
            "hits",
            lines.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| match lines[index] {
                        Line::Game(at) => this.game_line(&run, at),
                        Line::Area(from, to) => this.area_line(&run, from, to, &columns, cx),
                        Line::Split(at, stripe) => this.split_line(&run, at, stripe, &columns, cx),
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
                    .child(list)
                    .vertical_scrollbar(&scroll),
            )
            .into_any_element()
    }

    fn game_line(&self, run: &Run, at: usize) -> AnyElement {
        let id = run.game_of(at);
        let name = (GAMES.into_iter())
            .find(|game| game_id(*game) == id)
            .map_or_else(|| id.to_owned(), |game| game.to_string());
        row()
            .h(dp(f32::from(self.hits.look.row)))
            .px_4()
            .child(
                label(name)
                    .truncate()
                    .text_size(dp(f32::from(self.hits.look.text)))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .into_any_element()
    }

    /// An area's name with what was counted in all of it.
    fn area_line(
        &self,
        run: &Run,
        from: usize,
        to: usize,
        columns: &Columns,
        cx: &Context<Self>,
    ) -> AnyElement {
        let split = &run.splits[from];
        let tally = self.hits.board.get(&run.key);
        let position = tally.position(run);
        let is_folded = self.hits.kept.folded.contains(&split.key);
        let Area { hits, best, .. } = tally.area(run, from, to);
        let is_reached = from <= position || hits > 0;
        let cell = |column: &Column| {
            let text = match column {
                Column::Hits if is_reached => hits.to_string(),
                Column::Best => best.map(|best| best.to_string()).unwrap_or_default(),
                Column::Difference => (best.filter(|_| to <= position))
                    .map(|best| compared(i64::from(hits) - i64::from(best)).0)
                    .unwrap_or_default(),
                _ => String::new(),
            };
            columns.cell(*column).child(muted(text))
        };
        let fold = HitsAction::Fold(split.key.clone());
        row()
            .id(("hit-area", from))
            .w_full()
            .h(dp(f32::from(self.hits.look.row)))
            .px_4()
            .gap_3()
            .cursor_pointer()
            .text_size(dp(f32::from(self.hits.look.text) - 1.))
            .hover(|style| style.bg(HOVER.rgb()))
            .child(
                columns
                    .name()
                    .child(
                        icon(if is_folded { "chevron" } else { "expand" })
                            .size(dp(14.))
                            .text_color(MUTED.rgb()),
                    )
                    .child(
                        muted(split.group.clone())
                            .truncate()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .when(is_folded, |name| {
                        name.child(muted((to - from).to_string()).text_size(dp(11.)))
                    }),
            )
            .children(columns.shown.iter().map(cell))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.hits_action(fold.clone(), window, cx);
            }))
            .into_any_element()
    }

    fn split_line(
        &self,
        run: &Run,
        at: usize,
        is_stripe: bool,
        columns: &Columns,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let accent = ACCENT.get();
        let look = &self.hits.look;
        let color = |what| paint(look, what, accent);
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
        let has_way = columns.shown.contains(&Column::Way);
        let count = |hits: u32| {
            if !is_known && hits == 0 {
                return (String::new(), MUTED.rgb());
            }
            let color = match hits {
                0 if is_now => TEXT.rgb(),
                0 => color(Paint::Clean),
                _ => color(Paint::Hit),
            };
            (hits.to_string(), color)
        };
        let time = |ms: u64| {
            let text = if ms > 0 { clock(ms) } else { String::new() };
            (text, MUTED.rgb())
        };
        let cell = |column: &Column| {
            let (text, color) = match column {
                Column::Hits if has_way => count(mark.hits),
                Column::Hits => count(mark.total()),
                Column::Way if mark.way > 0 => count(mark.way),
                Column::Way => (String::new(), MUTED.rgb()),
                Column::Difference => match best.filter(|_| is_known) {
                    Some(best) if mark.total() != best.total() => {
                        let by = i64::from(mark.total()) - i64::from(best.total());
                        let (text, what) = compared(by);
                        (text, what.map_or(MUTED.rgb(), color))
                    }
                    _ => (String::new(), MUTED.rgb()),
                },
                Column::Best => {
                    let best = best.map(|best| best.total().to_string());
                    (best.unwrap_or_default(), MUTED.rgb())
                }
                Column::Time => time(mark.ms),
                Column::BestTime => time(best.map_or(0, |best| best.ms)),
            };
            let is_hit = matches!(column, Column::Hits | Column::Way) && mark.total() > 0;
            let is_strong = is_hit || (is_now && *column == Column::Hits);
            columns
                .cell(*column)
                .child(label(text).text_color(color))
                .when(is_strong, |cell| cell.font_weight(FontWeight::SEMIBOLD))
        };
        let under = if is_now {
            color(Paint::Current)
        } else if is_selected {
            HOVER.rgb()
        } else if look.stripes && is_stripe {
            color(Paint::Stripe)
        } else {
            color(Paint::Row)
        };
        let key = split.key.clone();
        let (desktop, run_key) = (cx.entity(), run.key.clone());
        row()
            .id(("hit-split", at))
            .relative()
            .w_full()
            .h(dp(f32::from(look.row)))
            .px_4()
            .gap_3()
            .text_size(dp(f32::from(look.text)))
            .cursor_pointer()
            .bg(under)
            .when(!is_now, |line| line.hover(|style| style.bg(HOVER.rgb())))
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
                line.child(columns.number().child(muted((at + 1).to_string())))
            })
            .child(
                columns
                    .name()
                    .child(
                        label(split.name.clone())
                            .truncate()
                            .when(is_now, |name| name.font_weight(FontWeight::SEMIBOLD))
                            .when(!is_now && !is_known, |name| name.text_color(MUTED.rgb())),
                    )
                    .when(is_early, |name| {
                        name.child(icon("check").size(dp(14.)).text_color(color(Paint::Clean)))
                    })
                    .when(tally.farthest(run) == Some(at), |name| {
                        let text = "Farthest without a hit";
                        name.child(
                            div()
                                .id(("hit-farthest", at))
                                .flex_shrink_0()
                                .child(icon("events").size(dp(14.)).text_color(color(Paint::Hit)))
                                .tooltip(move |window, cx| {
                                    gpui::component::tooltip::Tooltip::new(text).build(window, cx)
                                }),
                        )
                    }),
            )
            .when(columns.area, |line| {
                let is_first = run.starts_group(at) || run.starts_game(at);
                let area = if is_first {
                    split.group.clone()
                } else {
                    String::new()
                };
                let small = f32::from(look.text) - 1.;
                line.child(
                    columns
                        .area()
                        .child(muted(area).truncate().text_size(dp(small))),
                )
            })
            .children(columns.shown.iter().map(cell))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                window.focus(&this.ui.focus, cx);
                if event.click_count() == 2 {
                    this.hits_action(HitsAction::Step(Step::Go(at)), window, cx);
                }
                this.hits.side = None;
                this.hits.selected = Some(key.clone());
                cx.notify();
            }))
            .context_menu({
                let key = split.key.clone();
                move |menu, _, cx| Self::split_menu(&desktop, &run_key, &key, menu, cx)
            })
            .into_any_element()
    }

    /// Bring the current split into view.
    pub(super) fn show_split(&mut self, how: ScrollStrategy) {
        let Some(run) = self.hit_run() else {
            return;
        };
        let at = self.hits.board.get(&run.key).position(run);
        let line = (self.lines(run).iter())
            .position(|line| matches!(line, Line::Split(split, _) if *split == at));
        if let (Some(line), Some(scroll)) = (line, self.ui.lists.get("hits")) {
            scroll.scroll_to_item(line, how);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Column, Columns, Line, Paint, Run, clock, compared, hits, lines};
    use std::collections::BTreeSet;

    #[test]
    fn a_folded_area_keeps_only_the_current_split() {
        use Line::{Area, Game, Split};
        let mut run = Run::new("Any%", []);
        run.edit("Gundyr\n# Settlement\nCurse-Rotted\nDancer\n#\nCinder");
        let mut folded = BTreeSet::new();
        assert_eq!(
            lines(&run, 0, &folded, true),
            [
                Split(0, false),
                Area(1, 3),
                Split(1, true),
                Split(2, false),
                Split(3, true)
            ]
        );
        folded.insert(run.splits[1].key.clone());
        assert_eq!(
            lines(&run, 0, &folded, true),
            [Split(0, false), Area(1, 3), Split(3, true)]
        );
        assert!(lines(&run, 2, &folded, true).contains(&Split(2, true)));
        // Without headings nothing can be folded.
        assert_eq!(lines(&run, 0, &folded, false).len(), 4);
        // The same area in another game is another one.
        run.edit("## a\n# DLC\nOne\n## b\n# DLC\nTwo");
        assert_eq!(
            lines(&run, 0, &folded, true),
            [
                Game(0),
                Area(0, 1),
                Split(0, false),
                Game(1),
                Area(1, 2),
                Split(1, true)
            ]
        );
    }

    #[test]
    fn hits_stay_when_there_is_little_room() {
        use Column::{Best, Difference, Hits, Time};
        let all = vec![Hits, Best, Difference, Time];
        let columns = |room| Columns::new(all.clone(), true, true, 14., room);
        let wide = columns(900.);
        assert_eq!(
            (wide.shown, wide.number, wide.area),
            (all.clone(), true, true)
        );
        let narrow = columns(400.);
        assert_eq!((narrow.number, narrow.area), (false, false));
        assert_eq!(columns(340.).shown, [Hits, Best, Difference]);
        assert_eq!(columns(220.).shown, [Hits]);
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(clock(59_999), "0:59");
        assert_eq!(clock(3_661_000), "1:01:01");
        assert_eq!((hits(1), hits(0)), ("1 hit".into(), "0 hits".into()));
        assert_eq!(compared(-2).0, "−2");
        assert_eq!(compared(3), ("+3".into(), Some(Paint::More)));
    }
}
