//! A run to pick, with everything that is set up for it.
use super::*;
use crate::app::{hits::clock, saves};
use veyveytool_core::route::game_id;
use veyveytool_runs::Run;

/// How many splits are listed around the current one.
const BEFORE: usize = 2;
const SPLITS: usize = 10;

/// The splits to list when the run is at `at`: some before it and as many
/// after as there is room for.
fn around(at: usize, count: usize) -> std::ops::Range<usize> {
    let from = (at.saturating_sub(BEFORE)).min(count.saturating_sub(SPLITS));
    from..(from + SPLITS).min(count)
}

fn fact(value: impl Into<SharedString>, name: &'static str) -> Div {
    column()
        .child(
            label(value)
                .text_size(dp(28.))
                .line_height(dp(34.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(muted(name).text_size(dp(12.)))
}

impl Desktop {
    pub(super) fn home_runs(
        &mut self,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(run) = self.home_run().cloned() else {
            #[cfg(feature = "launch")]
            let games = self.home_installed_games(room, window, cx);
            #[cfg(not(feature = "launch"))]
            let games: Option<Div> = {
                let _ = window;
                None
            };
            let add = |id: &'static str, text: &'static str, ready| {
                self.button(
                    id,
                    text,
                    Action::Home(HomeAction::AddRun { ready }),
                    self.persistence.stores_loaded,
                    cx,
                )
            };
            if let Some(games) = games {
                let page = column().items_center().p_6().gap_6().child(games).child(
                    column()
                        .w_full()
                        .max_w(dp(1160.))
                        .gap_3()
                        .child(heading("Runs"))
                        .child(
                            row()
                                .flex_wrap()
                                .gap_2()
                                .child(add("home-ready-runs", "Choose a ready-made run", true))
                                .child(add("home-new-run", "New run", false)),
                        ),
                );
                return self.home_scroll("home-games", page).into_any_element();
            }
            return nothing(
                "No runs yet",
                [
                    add("home-ready-runs", "Choose a ready-made run", true).primary(),
                    add("home-new-run", "New run", false),
                ],
            )
            .into_any_element();
        };
        let _ = window;
        let details = self.home_run_details(&run, room, cx);
        if room < WIDE {
            let page = column().p_4().child(details);
            return self.home_scroll("home-run", page).into_any_element();
        }
        let list = self.home_run_list(&run.key, cx);
        let list = self.home_scroll("home-runs", column().p_3().child(list));
        let details = self.home_scroll(
            "home-run",
            column().items_center().child(
                column()
                    .w_full()
                    .max_w(dp(860.))
                    .px_6()
                    .py_5()
                    .child(details),
            ),
        );
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(
                column()
                    .w(dp(288.))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(BORDER.rgb())
                    .child(list),
            )
            .child(details)
            .into_any_element()
    }

    /// Every run under its game, those that were open last first.
    fn home_run_list(&self, shown: &str, cx: &Context<Self>) -> Div {
        let open = game_id(self.context().game);
        let mut games = self.runs_by_game();
        games.sort_by_key(|(game, _)| *game != open);
        let recent = &self.hits.kept.recent;
        let groups = games.into_iter().map(|(game, mut runs)| {
            runs.sort_by_key(|run| {
                let at = recent.iter().position(|key| *key == run.key);
                (
                    !self.hits.kept.starred.contains(&run.key),
                    at.unwrap_or(usize::MAX),
                )
            });
            column()
                .gap_0p5()
                .child(heading(hits::game_name(game)).px_2().pb_1())
                .children(
                    runs.into_iter()
                        .map(|run| self.home_run_row(run, shown, cx)),
                )
        });
        column().gap_4().children(groups.collect::<Vec<_>>()).child(
            row().child(
                self.button(
                    "home-more-runs",
                    "Add a run",
                    Action::Home(HomeAction::AddRun { ready: true }),
                    true,
                    cx,
                )
                .ghost()
                .small()
                .icon(icon("add").size(dp(16.))),
            ),
        )
    }

    fn home_run_row(&self, run: &Run, shown: &str, cx: &Context<Self>) -> Stateful<Div> {
        let tally = self.hits.board.get(&run.key);
        let at = tally.position(run);
        let done = at as f32 / run.splits.len().max(1) as f32;
        let mut about = self.splits_done(run);
        if let Some(best) = tally.best_hits(run) {
            about.push_str(&format!(" · best {best}"));
        }
        let key = run.key.clone();
        let is_shown = run.key == shown;
        column()
            .id(SharedString::from(format!("home-run-{key}")))
            .w_full()
            .px_2()
            .py_1p5()
            .gap_1()
            .rounded_md()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(run.name.clone())
            .when(is_shown, |s| s.bg(ACCENT.alpha(0x26)))
            .when(!is_shown, |s| s.hover(|s| s.bg(HOVER.rgb())))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let action = if event.click_count() > 1 {
                    HomeAction::SetUpRun(key.clone())
                } else {
                    HomeAction::Run(key.clone())
                };
                this.action(Action::Home(action), window, cx);
            }))
            .child(
                row()
                    .gap_2()
                    .children(self.chosen_icon(&icons::run(&run.key), 18.))
                    .child(label(run.name.clone()).flex_1().truncate()),
            )
            .child(
                row()
                    .gap_2()
                    .child(progress(done).flex_1())
                    .child(muted(about).text_size(dp(12.)).flex_shrink_0()),
            )
    }

    fn home_run_details(&mut self, run: &Run, room: f32, cx: &mut Context<Self>) -> Div {
        let tally = self.hits.board.get(&run.key).clone();
        let (at, game) = self.split_now(run);
        let count = run.splits.len();
        let game_name = game.map_or_else(|| self.context().game.to_string(), |g| g.to_string());
        let next = match run.splits.get(at) {
            _ if tally.now.is_done => "Finished".to_owned(),
            Some(split) => split.name.clone(),
            None => "No splits yet".to_owned(),
        };
        let set_up = self
            .button(
                "home-set-up",
                if count == 0 { "Add splits" } else { "Set up" },
                Action::Home(HomeAction::SetUpRun(run.key.clone())),
                true,
                cx,
            )
            .primary()
            .large()
            .icon(icon("play"));
        let about = format!("{} · {game_name}", run.name);
        let about = if room < WIDE {
            row()
                .ml(dp(-8.))
                .child(
                    self.button(
                        "home-pick-run",
                        about,
                        Action::Home(HomeAction::PickRun),
                        true,
                        cx,
                    )
                    .ghost()
                    .small()
                    .dropdown_caret(true),
                )
                .into_any_element()
        } else {
            muted(about).into_any_element()
        };
        let title = row()
            .gap_4()
            .child(
                column().flex_1().child(about).child(
                    label(next)
                        .text_size(dp(26.))
                        .line_height(dp(34.))
                        .font_weight(FontWeight::SEMIBOLD),
                ),
            )
            .child(div().flex_shrink_0().child(set_up));
        let best = tally.best_hits(run);
        let facts = row()
            .flex_wrap()
            .gap_x_8()
            .gap_y_3()
            .child(fact(tally.hits(run).to_string(), "Hits"))
            .children(best.map(|best| fact(best.to_string(), "Best")))
            .child(fact(
                format!("{}/{count}", tally.position(run)),
                "Splits done",
            ))
            .child(fact(
                tally.attempts.saturating_add(1).to_string(),
                "Attempt",
            ))
            .when(tally.now.time_ms > 0, |facts| {
                facts.child(fact(clock(tally.now.time_ms), "Time"))
            });
        column()
            .gap_5()
            .child(title)
            .child(facts)
            .when(count > 0, |page| {
                page.child(self.home_run_parts(run, at, game, cx))
                    .child(self.home_run_splits(run, &tally, at, cx))
            })
    }

    /// What setting up the run opens.
    fn home_run_parts(&self, run: &Run, at: usize, game: Option<Game>, cx: &Context<Self>) -> Div {
        let workspace = (self.workspace_of(run, at)).and_then(|id| self.workspaces.store.get(id));
        let split = &run.splits[at];
        let saves = self.saves.saves_of(&run.key, &split.key);
        let save = saves.iter().find(|save| save.is_here);
        let line = |glyph: &'static str, name: String, is_there: bool| {
            row()
                .h(dp(40.))
                .gap_3()
                .child(icon(glyph).text_color(MUTED.rgb()))
                .child(
                    label(name)
                        .flex_1()
                        .truncate()
                        .when(!is_there, |s| s.text_color(MUTED.rgb())),
                )
        };
        let small = |id: &'static str, text: &'static str, action| {
            self.button(id, text, action, true, cx).ghost().small()
        };
        let game = game.unwrap_or(self.context().game);
        let workspace_line = match workspace {
            Some(workspace) => line("dashboard", workspace.name.clone(), true).child(small(
                "home-open-workspace",
                "Open",
                Action::OpenCustom(workspace.id),
            )),
            None => line("dashboard", "New workspace for this run".into(), false),
        };
        let loads = self.home.settings.loads_save;
        let toggle = scale::switch("home-loads-save")
            .checked(loads)
            .accessibility_label("Load the save too")
            .tooltip("Load it when setting up")
            .on_click(cx.listener(|this, on: &bool, window, cx| {
                this.action(Action::Home(HomeAction::LoadsSave(*on)), window, cx);
            }));
        let save_line = match save {
            Some(save) => line("saves", save.name.clone(), loads)
                .child(small(
                    "home-load-save",
                    "Load",
                    Action::Saves(saves::SavesAction::Load(save.entry)),
                ))
                .child(toggle),
            None if self.has_save_for(game, &run.key, &split.key) => {
                line("saves", format!("Save for {}", split.name), loads).child(toggle)
            }
            None => {
                let pick = hits::SplitEdit::PickSave;
                let pick = Box::new((run.key.clone(), split.key.clone(), pick));
                line("saves", "No save for this split".into(), false).when(
                    self.saves.has_saves() && self.has_saves_of(game),
                    |line| {
                        line.child(small(
                            "home-pick-save",
                            "Choose",
                            Action::Hits(hits::HitsAction::SplitOf(pick)),
                        ))
                    },
                )
            }
        };
        let lines = [workspace_line, save_line];
        column()
            .px_4()
            .py_1()
            .rounded_lg()
            .bg(SURFACE.rgb())
            .children(lines.into_iter().enumerate().map(|(index, line)| {
                line.when(index > 0, |line| {
                    line.border_t_1().border_color(DIVIDER.rgb())
                })
            }))
    }

    fn home_run_splits(
        &self,
        run: &Run,
        tally: &veyveytool_hits::Tally,
        at: usize,
        cx: &Context<Self>,
    ) -> Div {
        let shown = around(at, run.splits.len());
        let position = tally.position(run);
        let all = shown.len() == run.splits.len();
        let number = |text: String, color: Rgba| {
            label(text)
                .w(dp(44.))
                .flex_shrink_0()
                .text_right()
                .text_color(color)
        };
        let rows = shown.map(|index| {
            let split = &run.splits[index];
            let is_now = index == position;
            let is_done = index < position;
            let mark = tally.mark(&split.key).total();
            let best = tally.best_mark(&split.key).map(|mark| mark.total());
            let (desktop, run_key, split_key) = (cx.entity(), run.key.clone(), split.key.clone());
            let open = hits::HitsAction::OpenSplit(run.key.clone(), split.key.clone());
            row()
                .id(SharedString::from(format!("home-split-{}", split.key)))
                .h(dp(36.))
                .px_3()
                .gap_3()
                .rounded_md()
                .cursor_pointer()
                .when(is_now, |line| line.bg(ACCENT.alpha(0x26)))
                .when(!is_now, |line| line.hover(|s| s.bg(HOVER.rgb())))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::Hits(open.clone()), window, cx);
                }))
                .child(
                    row()
                        .size(dp(18.))
                        .flex_shrink_0()
                        .justify_center()
                        .children(
                            is_done.then(|| icon("check").size(dp(16.)).text_color(GOOD.rgb())),
                        )
                        .children(
                            is_now.then(|| icon("play").size(dp(16.)).text_color(ACCENT.rgb())),
                        ),
                )
                .child(
                    label(split.name.clone())
                        .flex_1()
                        .truncate()
                        .when(is_now, |s| s.font_weight(FontWeight::SEMIBOLD))
                        .when(is_done, |s| s.text_color(MUTED.rgb())),
                )
                .child(number(
                    if is_done || is_now {
                        mark.to_string()
                    } else {
                        String::new()
                    },
                    if mark > 0 { WARNING.rgb() } else { TEXT.rgb() },
                ))
                .child(number(
                    best.map(|best| best.to_string()).unwrap_or_default(),
                    MUTED.rgb(),
                ))
                .context_menu(move |menu, _, cx| {
                    Self::split_menu(&desktop, &run_key, &split_key, menu, cx)
                })
        });
        let columns = |text: &'static str| heading(text).w(dp(44.)).flex_shrink_0().text_right();
        column()
            .gap_0p5()
            .child(
                row()
                    .px_3()
                    .pb_1()
                    .gap_3()
                    .child(heading("Splits").flex_1())
                    .child(columns("Hits"))
                    .child(columns("Best")),
            )
            .children(rows.collect::<Vec<_>>())
            .when(!all, |list| {
                list.child(
                    // Under the names.
                    row().pl(dp(34.)).pt_1().child(
                        self.button(
                            "home-all-splits",
                            format!("All {} splits", run.splits.len()),
                            Action::OpenRun(run.key.clone()),
                            true,
                            cx,
                        )
                        .ghost()
                        .small(),
                    ),
                )
            })
    }
}

/// How much of something is done, from 0 to 1.
fn progress(done: f32) -> Div {
    div().h(dp(3.)).rounded_full().bg(BORDER.rgb()).child(
        div()
            .h_full()
            .rounded_full()
            .bg(ACCENT.rgb())
            .w(relative(done.clamp(0., 1.))),
    )
}

#[cfg(test)]
mod tests {
    use super::{SPLITS, around};

    #[test]
    fn the_current_split_is_always_listed() {
        for count in 1..40 {
            for at in 0..count {
                let shown = around(at, count);
                assert!(shown.contains(&at), "{at} of {count}");
                assert_eq!(shown.len(), count.min(SPLITS));
            }
        }
        assert_eq!(around(0, 0), 0..0);
        assert_eq!(around(10, 30), 8..18);
    }
}
