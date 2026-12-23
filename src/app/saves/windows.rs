//! bawa's windows of games and profiles, and the one of runs: pickers that
//! take keys of their own.
use super::{view::counted, *};

/// The window to go back to once a prompt that it opened is answered.
pub(super) struct ReturnTo {
    list: List,
    /// The row to select.
    select: Option<String>,
    query: String,
}

impl ReturnTo {
    pub(super) fn selecting(self, row: String) -> Self {
        Self {
            select: Some(row),
            ..self
        }
    }

    #[cfg(test)]
    pub(super) fn for_test(list: List) -> Self {
        Self {
            list,
            select: None,
            query: String::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn selected(&self) -> Option<&str> {
        self.select.as_deref()
    }
}

fn window_row(title: &str, detail: String, action: SavesAction) -> PickItem {
    PickItem {
        title: title.to_owned(),
        detail,
        action: Action::Saves(action),
        game: None,
    }
}

/// Whether a row is what's open, and how many saves are in it.
fn window_detail(active: bool, saves: Option<usize>) -> String {
    let saves = saves.map(|count| counted(count, "save", "saves"));
    let parts: Vec<_> = (active.then(|| "Active".to_owned()).into_iter())
        .chain(saves)
        .collect();
    parts.join(" · ")
}

/// What a command does in a window whose selected row does `target`.
fn window_action(
    command: WindowCommand,
    list: List,
    target: Option<SavesAction>,
) -> Option<SavesAction> {
    use SavesAction as Do;
    use WindowCommand as On;
    Some(match (command, target) {
        (On::Create, _) => match list {
            List::Games => Do::ChooseFile(None),
            List::Profiles => Do::NewProfile,
            List::Runs => Do::NewRun,
        },
        (On::Select, Some(target)) => target,
        (On::Rename, Some(Do::Game(game))) => Do::RenameGame(game),
        (On::Delete, Some(Do::Game(game))) => Do::DeleteGame(game),
        (On::SetSaveFile, Some(Do::Game(game))) => Do::ChooseFile(Some(game)),
        (On::Rename, Some(Do::Profile(profile))) => Do::RenameProfile(profile),
        (On::Delete, Some(Do::Profile(profile))) => Do::DeleteProfile(profile),
        (On::Rename, Some(Do::ShowRun(Some(run)))) => Do::RenameRun(run),
        (On::Delete, Some(Do::ShowRun(Some(run)))) => Do::DeleteRun(run),
        _ => return None,
    })
}

/// How far a command moves the selection, which goes around the ends unless it
/// has a count.
fn window_step(
    command: Command,
    count: Option<usize>,
    selected: usize,
    rows: usize,
) -> Option<isize> {
    Some(match (command, count) {
        (Command::OnDown, None) => 1,
        (Command::OnDown, Some(count)) => count.min(rows.saturating_sub(selected + 1)) as isize,
        (Command::OnUp, None) => -1,
        (Command::OnUp, Some(count)) => -(count.min(selected) as isize),
        (Command::SelectFirst | Command::SelectLast, Some(count)) => {
            count.min(rows.max(1)) as isize - 1 - selected as isize
        }
        (Command::SelectFirst, None) => -(rows as isize),
        (Command::SelectLast, None) => rows as isize,
        _ => return None,
    })
}

impl Desktop {
    /// One of bawa's windows, as a picker that takes bawa's keys until a search
    /// is typed. With `search`, that's right away, and what the list's menu
    /// would have comes after the list.
    pub(super) fn open_window(
        &mut self,
        list: List,
        search: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mut items, selected, placeholder) = self.window_rows(list);
        if search {
            let extras = self.list_actions(list);
            items.extend(
                (extras.into_iter()).map(|(text, action)| window_row(&text, String::new(), action)),
            );
        }
        self.open_picker(items, placeholder, window, cx);
        if let Some(palette) = &mut self.ui.palette {
            palette.window = Some(match list {
                List::Games => Picker::Games,
                // bawa has no runs. Their window has the keys of the profiles'.
                List::Profiles | List::Runs => Picker::Profiles,
            });
            palette.selected = selected.unwrap_or_default();
        }
        self.show_picked(ScrollStrategy::Nearest);
        if !search {
            window.focus(&self.ui.focus, cx);
        }
    }

    /// What a window lists, the row that's open now, and what its search says.
    fn window_rows(&self, list: List) -> (Vec<PickItem>, Option<usize>, &'static str) {
        let view = &self.saves.view;
        match list {
            List::Games => (
                view.games
                    .iter()
                    .map(|game| {
                        let active = Some(game.id) == view.game;
                        let detail = window_detail(active, None);
                        window_row(&game.name, detail, SavesAction::Game(game.id))
                    })
                    .collect(),
                view.games.iter().position(|row| Some(row.id) == view.game),
                "Open a game…",
            ),
            List::Profiles => (
                view.profiles
                    .iter()
                    .map(|profile| {
                        let active = Some(profile.id) == view.profile;
                        let detail = window_detail(active, Some(view.saves_in(profile.id)));
                        window_row(&profile.name, detail, SavesAction::Profile(profile.id))
                    })
                    .collect(),
                view.profiles
                    .iter()
                    .position(|row| Some(row.id) == view.profile),
                "Open a profile…",
            ),
            List::Runs => {
                let open = self.open_run().map(|run| run.key.clone());
                let runs = self.listed_runs();
                let selected = (runs.iter()).position(|(run, _)| Some(&run.key) == open.as_ref());
                let detail = window_detail(open.is_none(), Some(view.save_count()));
                let all = window_row("All saves", detail, SavesAction::ShowRun(None));
                let runs = runs.into_iter().map(|(run, saves)| {
                    let active = Some(&run.key) == open.as_ref();
                    let splits = counted(run.splits.len(), "split", "splits");
                    let detail = match window_detail(active, (saves > 0).then_some(saves)) {
                        detail if detail.is_empty() => splits,
                        detail => format!("{detail} · {splits}"),
                    };
                    let action = SavesAction::ShowRun(Some(run.key.clone()));
                    window_row(&run.name, detail, action)
                });
                (
                    std::iter::once(all).chain(runs).collect(),
                    selected.map(|row| row + 1),
                    "Open a run…",
                )
            }
        }
    }

    pub(super) fn reopen_window(
        &mut self,
        ReturnTo {
            list,
            select,
            query,
        }: ReturnTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_window(list, false, window, cx);
        if let Some(palette) = &mut self.ui.palette {
            if !query.is_empty() {
                palette.query = query;
                palette.pick();
            }
            if let Some(title) = select
                && let Some(pos) = palette.picked.iter().position(|idx| {
                    palette
                        .items
                        .get(*idx)
                        .is_some_and(|item| item.title == title)
                })
            {
                palette.selected = pos;
            }
        }
        self.show_picked(ScrollStrategy::Nearest);
    }

    /// `false` if the key does nothing in the window.
    pub(super) fn picker_key(
        &mut self,
        picker: Picker,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let count = self.saves.count.take();
        let Some(palette) = &self.ui.palette else {
            return false;
        };
        let (selected, rows) = (palette.selected, palette.rows());
        let picked_item = (palette.picked.get(selected)).and_then(|item| palette.items.get(*item));
        let selected_title = picked_item.map(|item| item.title.clone());
        let query = palette.query.clone();
        let target = picked_item.map(|item| item.action.clone());
        let target = match target {
            Some(Action::Saves(action)) => Some(action),
            _ => None,
        };
        let is_runs = (palette.items.first())
            .is_some_and(|item| matches!(item.action, Action::Saves(SavesAction::ShowRun(_))));
        let list = if is_runs {
            List::Runs
        } else if picker == Picker::Games {
            List::Games
        } else {
            List::Profiles
        };
        let config = self.saves.config.clone();
        if let Some(command) = config.window_command(picker, chord) {
            let action = window_action(command, list, target);
            if action.is_none() && command != WindowCommand::Abort {
                // Nothing is selected.
                return true;
            }
            self.ui.palette = None;
            if action.is_some() && command != WindowCommand::Select {
                self.saves.return_to = Some(ReturnTo {
                    list,
                    select: selected_title,
                    query,
                });
            }
            if let Some(action) = action {
                self.saves_action(action, window, cx);
            }
            cx.notify();
            return true;
        }
        if list == List::Runs && *chord == Chord::new("i", false, false, false) {
            self.ui.palette = None;
            self.saves_action(SavesAction::ImportSplits, window, cx);
            cx.notify();
            return true;
        }
        let command = config.command(chord);
        if let Some(by) = command.and_then(|c| window_step(c, count, selected, rows)) {
            if let Some(palette) = &mut self.ui.palette {
                palette.step(by);
            }
            self.show_picked(ScrollStrategy::Nearest);
            cx.notify();
            return true;
        }
        match command {
            Some(Command::EnterSearch) => self.focus_field(Field::Palette, window, cx),
            Some(Command::OpenGameWindow) => self.open_window(List::Games, false, window, cx),
            Some(Command::OpenProfileWindow) => {
                self.open_window(List::Profiles, false, window, cx);
            }
            // Nothing happens behind the window.
            _ => return !matches!(chord.key.as_str(), "pageup" | "pagedown" | "tab"),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Command, List, SavesAction, WindowCommand, fixture::Library, window_action, window_detail,
        window_step,
    };

    #[test]
    fn counts_stop_at_the_ends_of_a_window() {
        let step = |command, count, selected| window_step(command, count, selected, 5);
        assert_eq!(step(Command::OnDown, None, 4), Some(1));
        assert_eq!(step(Command::OnDown, Some(9), 1), Some(3));
        assert_eq!(step(Command::OnDown, Some(1), 4), Some(0));
        assert_eq!(step(Command::OnUp, Some(9), 3), Some(-3));
        // `3G` is the third row, wherever the selection is.
        assert_eq!(step(Command::SelectLast, Some(3), 4), Some(-2));
        assert_eq!(step(Command::SelectLast, Some(99), 0), Some(4));
        assert_eq!(window_step(Command::SelectLast, Some(3), 0, 0), Some(0));
        assert_eq!(step(Command::DeleteFile, None, 0), None);
    }

    #[test]
    fn window_commands_are_for_the_kind_of_row() {
        let library = Library::new();
        let game = library.view().game.unwrap();
        let on = |command, list, target| window_action(command, list, target);
        assert!(matches!(
            on(WindowCommand::Create, List::Runs, None),
            Some(SavesAction::NewRun)
        ));
        assert!(matches!(
            on(WindowCommand::Delete, List::Games, Some(SavesAction::Game(game))),
            Some(SavesAction::DeleteGame(own)) if own == game
        ));
        assert!(on(WindowCommand::Delete, List::Games, None).is_none());
        // "All saves" isn't a run.
        let all = Some(SavesAction::ShowRun(None));
        assert!(on(WindowCommand::Rename, List::Runs, all.clone()).is_none());
        assert!(on(WindowCommand::Select, List::Runs, all).is_some());
    }

    #[test]
    fn details_leave_out_what_is_not_there() {
        assert_eq!(window_detail(true, Some(1)), "Active · 1 save");
        assert_eq!(window_detail(true, None), "Active");
        assert_eq!(window_detail(false, Some(0)), "0 saves");
        assert_eq!(window_detail(false, None), "");
    }
}
