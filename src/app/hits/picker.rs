//! Choosing the run that's counted: every game's runs with how they went, and
//! ready-made ones to start from.
use super::*;
use gpui::component::menu::{DropdownMenu as _, PopupMenuItem};
use veyveytool_core::ready;

const LINE: f32 = 44.;
const HEADING: f32 = 32.;
const WIDTH: f32 = 560.;

#[derive(Default)]
pub(in crate::app) struct Picker {
    pub(in crate::app) query: String,
    /// The run that Enter opens, by its place in the list.
    selected: usize,
    /// Ready-made runs instead of one's own.
    ready: Option<Ready>,
}

impl Picker {
    pub(in crate::app) fn search(&mut self, query: String) {
        self.query = query;
        self.selected = 0;
    }
}

struct Ready {
    runs: Vec<(Game, Run)>,
    /// Those that were chosen, in that order.
    chosen: Vec<usize>,
}

#[derive(Clone, Debug)]
pub(in crate::app) enum PickerAction {
    Open,
    OpenReady,
    /// From the ready-made runs to one's own.
    Back,
    Close,
    Move(isize),
    /// What Enter does.
    Pick,
    Choose(usize),
    AddReady,
}

/// A run in the list, with what's said about it.
struct Known {
    key: String,
    name: String,
    about: String,
    is_starred: bool,
    is_open: bool,
    has_notes: bool,
}

/// Whether every word is in one of the texts.
fn matches(query: &str, texts: &[&str]) -> bool {
    let texts: Vec<_> = texts.iter().map(|text| text.to_lowercase()).collect();
    (query.to_lowercase().split_whitespace())
        .all(|word| texts.iter().any(|text| text.contains(word)))
}

pub(super) fn has_notes(run: &Run) -> bool {
    run.splits.iter().any(|split| !split.note.trim().is_empty())
}

/// Stands for the game of runs through more than one.
const SEVERAL: &str = "several";

pub(super) fn game_name(id: &str) -> String {
    if id == SEVERAL {
        return "Several games".into();
    }
    (GAMES.into_iter())
        .find(|game| game_id(*game) == id)
        .map_or_else(|| "Any game".into(), |game| game.to_string())
}

impl Desktop {
    fn known(&self, run: &Run) -> Known {
        let tally = self.hits.board.get(&run.key);
        let mut about = vec![view::splits(run.splits.len())];
        let games = run.games().len();
        if games > 1 {
            about.push(format!("{games} games"));
        }
        if self.hits.board.tallies().contains_key(&run.key) {
            about.push(format!("attempt {}", tally.attempts.saturating_add(1)));
        }
        if let Some(best) = tally.best_hits(run) {
            about.push(format!("best {best}"));
        }
        Known {
            key: run.key.clone(),
            name: run.name.clone(),
            about: about.join(" · "),
            is_starred: self.hits.kept.starred.contains(&run.key),
            is_open: self.hit_run().is_some_and(|open| open.key == run.key),
            has_notes: has_notes(run),
        }
    }

    /// Every run under the id of its game, in the order they were made.
    pub(super) fn runs_by_game(&self) -> Vec<(&'static str, Vec<&Run>)> {
        let ids = (GAMES.into_iter().map(game_id)).chain([SEVERAL, ""]);
        ids.map(|id| {
            let runs =
                (self.saves.runs.entries.iter()).filter(|run| match run.games().as_slice() {
                    [] => id.is_empty(),
                    [game] => *game == id,
                    _ => id == SEVERAL,
                });
            (id, runs.collect::<Vec<_>>())
        })
        .filter(|(_, runs)| !runs.is_empty())
        .collect()
    }

    /// The runs that match, under their games: the one that's shown first, and
    /// in each the starred ones and then those that were open last.
    fn known_runs(&self, query: &str) -> Vec<(String, Vec<Known>)> {
        let open = self.hits_game();
        let kept = &self.hits.kept;
        let mut games = self.runs_by_game();
        games.sort_by_key(|(id, _)| match *id {
            id if id == open => 0,
            SEVERAL => 1,
            _ => 2,
        });
        (games.into_iter())
            .filter_map(|(id, mut runs)| {
                runs.sort_by_key(|run| {
                    let recent = kept.recent.iter().position(|key| *key == run.key);
                    (
                        !kept.starred.contains(&run.key),
                        recent.unwrap_or(usize::MAX),
                    )
                });
                let game = game_name(id);
                let known: Vec<_> = (runs.into_iter())
                    .filter(|run| matches(query, &[&run.name, &game]))
                    .map(|run| self.known(run))
                    .collect();
                (!known.is_empty()).then_some((game, known))
            })
            .collect()
    }

    pub(super) fn picker_action(
        &mut self,
        action: PickerAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            PickerAction::Open if self.hits.picker.is_some() => self.close_picker(window, cx),
            PickerAction::Open | PickerAction::Back => {
                self.finish_splits(cx);
                self.hits.picker = Some(Picker::default());
                self.focus_field(Field::HitRuns, window, cx);
            }
            PickerAction::OpenReady => {
                self.finish_splits(cx);
                let open = self.hits_game().to_owned();
                let mut games = GAMES;
                games.sort_by_key(|game| game_id(*game) != open);
                let runs = (games.into_iter())
                    .flat_map(|game| ready::runs(game).into_iter().map(move |run| (game, run)))
                    .collect();
                self.hits.picker = Some(Picker {
                    ready: Some(Ready {
                        runs,
                        chosen: Vec::new(),
                    }),
                    ..Picker::default()
                });
                self.focus_field(Field::HitRuns, window, cx);
            }
            PickerAction::Close => self.close_picker(window, cx),
            PickerAction::Move(by) => {
                let count = self.picker_keys().len();
                if let Some(picker) = &mut self.hits.picker {
                    let last = count.saturating_sub(1);
                    picker.selected = picker.selected.saturating_add_signed(by).min(last);
                }
            }
            PickerAction::Pick => {
                let selected = self
                    .hits
                    .picker
                    .as_ref()
                    .map_or(0, |picker| picker.selected);
                match self.picker_keys().into_iter().nth(selected) {
                    Some(Pick::Run(key)) => {
                        self.close_picker(window, cx);
                        self.count_run(&key, cx);
                    }
                    Some(Pick::Ready(at)) => {
                        self.picker_action(PickerAction::Choose(at), window, cx);
                    }
                    None => {}
                }
            }
            PickerAction::Choose(at) => {
                if let Some(ready) = self.hits.picker.as_mut().and_then(|p| p.ready.as_mut()) {
                    match ready.chosen.iter().position(|chosen| *chosen == at) {
                        Some(place) => {
                            ready.chosen.remove(place);
                        }
                        None => ready.chosen.push(at),
                    }
                }
            }
            PickerAction::AddReady => {
                let ready = self.hits.picker.as_mut().and_then(|p| p.ready.take());
                if let Some(ready) = ready {
                    let chosen = ready.chosen.iter().map(|at| &ready.runs[*at]);
                    let (games, runs): (Vec<_>, Vec<_>) =
                        chosen.map(|(game, run)| (*game, run.clone())).unzip();
                    if let [first, rest @ ..] = runs.as_slice() {
                        let name = if rest.is_empty() {
                            first.name.clone()
                        } else if games.iter().any(|game| *game != games[0]) {
                            format!("{} games in a row", runs.len())
                        } else {
                            let names: Vec<_> = runs.iter().map(|run| run.name.as_str()).collect();
                            names.join(" + ")
                        };
                        let run = ready::in_a_row(&name, &runs);
                        self.add_run(run, cx);
                    }
                }
                self.close_picker(window, cx);
            }
        }
    }

    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hits.picker = None;
        window.focus(&self.ui.focus, cx);
    }

    /// What the rows stand for, in order.
    fn picker_keys(&self) -> Vec<Pick> {
        let Some(picker) = &self.hits.picker else {
            return Vec::new();
        };
        match &picker.ready {
            Some(ready) => (ready.runs.iter().enumerate())
                .filter(|(_, (game, run))| matches(&picker.query, &[&run.name, &game.to_string()]))
                .map(|(at, _)| Pick::Ready(at))
                .collect(),
            None => (self.known_runs(&picker.query).into_iter())
                .flat_map(|(_, runs)| runs)
                .map(|run| Pick::Run(run.key))
                .collect(),
        }
    }

    pub(super) fn picker_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let picker = self.hits.picker.as_ref()?;
        let (query, selected) = (picker.query.clone(), picker.selected);
        let is_ready = picker.ready.is_some();
        let input = self.input(
            self.context(),
            Field::HitRuns,
            query.clone(),
            "Search runs",
            window,
            cx,
        );
        let input = input.prefix(icon("search").size(dp(16.)).text_color(rgb(MUTED)));
        let rows = if is_ready {
            self.ready_rows(&query, selected, cx)
        } else {
            self.run_rows_of_all(&query, selected, cx)
        };
        let act = |action| Action::Hits(HitsAction::Runs(action));
        let head = row()
            .p_2()
            .gap_2()
            .border_b_1()
            .border_color(rgb(BORDER))
            .when(is_ready, |head| {
                head.child(self.icon_button(
                    "hit-runs-back",
                    "undo",
                    "Back to your runs",
                    act(PickerAction::Back),
                    true,
                    cx,
                ))
            })
            .child(div().flex_1().child(input));
        let chosen = (self.hits.picker.as_ref()).and_then(|picker| picker.ready.as_ref());
        let foot = row()
            .p_2()
            .gap_2()
            .border_t_1()
            .border_color(rgb(BORDER))
            .map(|foot| match chosen {
                Some(ready) => foot.child(div().flex_1()).child(
                    self.button(
                        "hit-ready-add",
                        match ready.chosen.len() {
                            0 | 1 => "Add".to_owned(),
                            many => format!("Add {many} in a row"),
                        },
                        act(PickerAction::AddReady),
                        !ready.chosen.is_empty(),
                        cx,
                    )
                    .primary(),
                ),
                None => foot
                    .child(self.button(
                        "hit-runs-new",
                        "New run…",
                        Action::Hits(HitsAction::NewRun),
                        true,
                        cx,
                    ))
                    .child(self.button(
                        "hit-runs-ready",
                        "Ready-made…",
                        act(PickerAction::OpenReady),
                        true,
                        cx,
                    ))
                    .child(self.button(
                        "hit-runs-import",
                        "Import…",
                        Action::Hits(HitsAction::ImportSplits),
                        true,
                        cx,
                    )),
            });
        let room = self.hits.room.get();
        let width = (scale::units(room.width) - 24.).clamp(240., WIDTH);
        let height = (scale::units(room.height) - HEADER_HEIGHT - 24.).max(200.);
        let panel = column()
            .id("hit-runs")
            .occlude()
            .absolute()
            .top(dp(HEADER_HEIGHT + 4.))
            .left(dp(12.))
            .w(dp(width))
            .max_h(dp(height))
            .rounded_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(SURFACE))
            .shadow_lg()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let action = match event.keystroke.key.as_str() {
                    "up" => PickerAction::Move(-1),
                    "down" => PickerAction::Move(1),
                    "enter" => PickerAction::Pick,
                    "escape" => PickerAction::Close,
                    _ => return,
                };
                cx.stop_propagation();
                this.hits_action(HitsAction::Runs(action), window, cx);
            }))
            .child(head)
            .child(
                column()
                    .id("hit-runs-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_2()
                    .children(rows),
            )
            .child(foot);
        Some(
            div()
                .id("hit-runs-back")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.hits_action(HitsAction::Runs(PickerAction::Close), window, cx);
                    }),
                )
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }

    fn run_rows_of_all(&self, query: &str, selected: usize, cx: &Context<Self>) -> Vec<AnyElement> {
        let accent = self.ui.appearance.accent();
        let known = self.known_runs(query);
        if known.is_empty() {
            let text = if query.trim().is_empty() {
                "No runs yet"
            } else {
                "No matches"
            };
            return vec![div().p_3().child(muted(text)).into_any_element()];
        }
        let mut rows = Vec::new();
        let mut at = 0;
        for (game, runs) in known {
            rows.push(heading(game));
            for run in runs {
                let is_selected = at == selected;
                let show = HitsAction::Show(run.key.clone());
                let star = self
                    .icon_button(
                        format!("hit-star-{}", run.key),
                        if run.is_starred {
                            "star"
                        } else {
                            "star-outline"
                        },
                        if run.is_starred {
                            "Not a favorite anymore"
                        } else {
                            "Favorite"
                        },
                        Action::Hits(HitsAction::Star(run.key.clone())),
                        true,
                        cx,
                    )
                    .small();
                let star = div()
                    .id(SharedString::from(format!("hit-star-box-{}", run.key)))
                    // The row under it is not meant.
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(star);
                rows.push(
                    row()
                        .id(SharedString::from(format!("hit-run-{}", run.key)))
                        .h(dp(LINE))
                        .flex_shrink_0()
                        .px_2()
                        .gap_2()
                        .rounded_md()
                        .cursor_pointer()
                        .map(|line| {
                            if is_selected {
                                line.bg(rgba((accent << 8) | 0x26))
                            } else {
                                line.hover(|style| style.bg(rgb(HOVER)))
                            }
                        })
                        .child(star)
                        .children(self.chosen_icon(&icons::run(&run.key), 26.))
                        .child(
                            column()
                                .flex_1()
                                .min_w_0()
                                .child(label(run.name.clone()).truncate().when(
                                    run.is_open,
                                    |name| {
                                        name.text_color(rgb(accent))
                                            .font_weight(FontWeight::SEMIBOLD)
                                    },
                                ))
                                .child(muted(run.about.clone()).truncate().text_size(dp(12.))),
                        )
                        .child(self.run_actions(&run, cx))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.close_picker(window, cx);
                            this.hits_action(show.clone(), window, cx);
                        }))
                        .into_any_element(),
                );
                at += 1;
            }
        }
        rows
    }

    /// What can be done with a run in the list.
    fn run_actions(&self, run: &Known, cx: &Context<Self>) -> AnyElement {
        let desktop = cx.entity();
        let key = run.key.clone();
        let has_notes = run.has_notes;
        div()
            .id(SharedString::from(format!("hit-run-menu-{key}")))
            // The row under it is not meant.
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                Button::new(SharedString::from(format!("hit-run-more-{key}")))
                    .ghost()
                    .small()
                    .icon(icon("more"))
                    .tooltip("More")
                    .accessibility_label(format!("More for {}", run.name))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let item = |text: &'static str, action| -> PopupMenuItem {
                            Self::menu_action(&desktop, text, Action::Hits(action))
                        };
                        menu.item(item("Rename…", HitsAction::Rename(key.clone())))
                            .item(icons::change_icon(&desktop, icons::run(&key)))
                            .item(item("Duplicate", HitsAction::Duplicate(key.clone())))
                            .item(item("Share", HitsAction::Share(key.clone(), false)))
                            .when(has_notes, |menu| {
                                let share = HitsAction::Share(key.clone(), true);
                                menu.item(item("Share with notes", share))
                            })
                            .separator()
                            .item(item("Delete…", HitsAction::Delete(key.clone())))
                    }),
            )
            .into_any_element()
    }

    fn ready_rows(&self, query: &str, selected: usize, cx: &Context<Self>) -> Vec<AnyElement> {
        let accent = self.ui.appearance.accent();
        let Some(ready) = (self.hits.picker.as_ref()).and_then(|picker| picker.ready.as_ref())
        else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        let (mut last, mut place) = (None, 0);
        for (at, (game, run)) in ready.runs.iter().enumerate() {
            if !matches(query, &[&run.name, &game.to_string()]) {
                continue;
            }
            if last.replace(*game) != Some(*game) {
                rows.push(heading(game.to_string()));
            }
            let is_selected = place == selected;
            place += 1;
            let number = ready.chosen.iter().position(|chosen| *chosen == at);
            let mark = row()
                .size(dp(20.))
                .flex_shrink_0()
                .justify_center()
                .rounded_md()
                .text_size(dp(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .map(|mark| match number {
                    Some(number) if ready.chosen.len() > 1 => mark
                        .bg(rgb(accent))
                        .text_color(rgb(BG))
                        .child((number + 1).to_string()),
                    Some(_) => mark
                        .bg(rgb(accent))
                        .child(icon("check").size(dp(14.)).text_color(rgb(BG))),
                    None => mark.border_1().border_color(rgb(BORDER_STRONG)),
                });
            rows.push(
                row()
                    .id(("hit-ready", at))
                    .h(dp(LINE - 6.))
                    .flex_shrink_0()
                    .px_2()
                    .gap_3()
                    .rounded_md()
                    .cursor_pointer()
                    .map(|line| {
                        if is_selected {
                            line.bg(rgba((accent << 8) | 0x26))
                        } else {
                            line.hover(|style| style.bg(rgb(HOVER)))
                        }
                    })
                    .child(mark)
                    .child(label(run.name.clone()).flex_1().truncate())
                    .child(muted(view::splits(run.splits.len())).text_size(dp(12.)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let choose = PickerAction::Choose(at);
                        this.hits_action(HitsAction::Runs(choose), window, cx);
                    }))
                    .into_any_element(),
            );
        }
        if rows.is_empty() {
            rows.push(div().p_3().child(muted("No matches")).into_any_element());
        }
        rows
    }
}

enum Pick {
    Run(String),
    Ready(usize),
}

fn heading(game: String) -> AnyElement {
    row()
        .h(dp(HEADING))
        .flex_shrink_0()
        .px_2()
        .child(
            muted(game)
                .text_size(dp(12.))
                .font_weight(FontWeight::MEDIUM),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn a_run_is_found_by_its_name_and_game() {
        let texts = ["All bosses", "Dark Souls III"];
        assert!(matches("", &texts) && matches("boss iii", &texts));
        assert!(!matches("boss elden", &texts));
    }
}
