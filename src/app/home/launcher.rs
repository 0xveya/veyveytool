//! The launcher: everything there is to open, in one list for the keyboard.
use super::*;
use veyveytool_fuzzy::Finder;

/// How many features of the app are listed beside its things.
const FEATURES: usize = 40;
/// How many things that were used are listed.
const RECENT: usize = 12;

/// One thing to open.
#[derive(Clone)]
pub(in crate::app) struct Row {
    /// The heading it's under. Neighbours with the same one are together.
    pub(in crate::app) group: &'static str,
    pub(in crate::app) icon: &'static str,
    pub(in crate::app) item: PickItem,
    /// What can be pinned.
    pub(in crate::app) thing: Option<Thing>,
    pub(in crate::app) is_pinned: bool,
}

impl Row {
    fn of(
        group: &'static str,
        icon: &'static str,
        title: String,
        detail: String,
        action: Action,
    ) -> Self {
        Self {
            group,
            icon,
            item: PickItem {
                title,
                detail,
                action,
                game: None,
            },
            thing: None,
            is_pinned: false,
        }
    }
}

/// What the rows depend on: they are only made again when it's another one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Stamp {
    query: String,
    game: Option<Game>,
    connection: Option<String>,
    things: [usize; 5],
    last: Option<Thing>,
    run: Option<(String, usize)>,
    page: Option<Section>,
    pinned: Vec<Thing>,
    bosses: usize,
}

#[derive(Default)]
pub(in crate::app) struct Launcher {
    pub(in crate::app) query: String,
    pub(in crate::app) selected: usize,
    pub(in crate::app) rows: Vec<Row>,
    stamp: Option<Stamp>,
}

impl Launcher {
    pub(in crate::app) fn search(&mut self, query: String) {
        self.query = query;
        self.selected = 0;
    }

    /// Moves the selection, around the ends if it's by one row.
    fn step(&mut self, amount: isize) {
        let last = self.rows.len().saturating_sub(1);
        self.selected = match amount {
            1 if self.selected >= last => 0,
            -1 if self.selected == 0 => last,
            _ => self.selected.saturating_add_signed(amount).min(last),
        };
    }
}

impl Desktop {
    fn launcher_stamp(&self, bosses: usize) -> Stamp {
        Stamp {
            query: self.home.launcher.query.clone(),
            game: Some(self.context().game),
            connection: self.snapshot.connection.clone(),
            things: [
                self.workspaces.store.entries.len(),
                self.saves.runs.entries.len(),
                self.saves.every_save().count(),
                self.home.recent.iter().count(),
                self.snapshot.processes.len(),
            ],
            last: (self.home.recent.iter().next()).map(|used| used.thing.clone()),
            run: (self.home_run()).map(|run| (run.key.clone(), self.split_now(run).0)),
            page: Some(self.context().section),
            pinned: self.home.settings.pinned.clone(),
            bosses,
        }
    }

    /// Makes the rows anew if anything they show changed.
    pub(in crate::app) fn refresh_launcher(&mut self) {
        let bosses = self.known_bosses(self.context().game).unwrap_or_default();
        let stamp = self.launcher_stamp(bosses.len());
        if self.home.launcher.stamp.as_ref() == Some(&stamp) {
            return;
        }
        let rows = if stamp.query.trim().is_empty() {
            let mut rows = self.launcher_actions();
            rows.extend(self.pinned_rows());
            rows.extend(self.recent_rows());
            rows.extend(Self::launcher_starts());
            rows
        } else {
            self.found_rows(&stamp.query, &bosses)
        };
        let launcher = &mut self.home.launcher;
        launcher.rows = rows;
        launcher.selected = launcher.selected.min(launcher.rows.len().saturating_sub(1));
        launcher.stamp = Some(stamp);
    }

    /// What to do now, the most useful first.
    fn launcher_actions(&self) -> Vec<Row> {
        let game = self.context().game;
        let row = |icon, title: String, detail: String, action| {
            Row::of("Now", icon, title, detail, action)
        };
        let mut rows = Vec::new();
        if let Some(run) = self.home_run().filter(|run| !run.splits.is_empty()) {
            let (at, _) = self.split_now(run);
            rows.push(row(
                "play",
                format!("Set up {}", run.name),
                run.splits[at].name.clone(),
                Action::Home(HomeAction::SetUpRun(run.key.clone())),
            ));
        }
        let is_attached = self.snapshot.connection.is_some();
        #[cfg(feature = "launch")]
        if !is_attached
            && let Some(target) = veyveytool_core::launch::LaunchGame::from_practice_game(game)
            && self.can_launch(target)
        {
            rows.push(row(
                "play",
                format!("Start {}", target.label()),
                String::new(),
                Action::Launch(crate::app::game_launch::LaunchAction::Start {
                    game: target,
                    ignore_missing: false,
                }),
            ));
        }
        if !is_attached {
            let title = format!("Attach to {game}");
            rows.push(row("refresh", title, String::new(), Action::AttachRunning));
        }
        let page = self.context().section;
        rows.push(row(
            section_icon(page),
            page.label().to_owned(),
            game.to_string(),
            Action::Go(Destination::Tab(Tab::Practice)),
        ));
        rows.push(if is_attached {
            let title = format!("Detach from {game}");
            row("close", title, String::new(), Action::Detach)
        } else {
            let title = "Switch game".to_owned();
            row("gamepad", title, game.to_string(), Action::GamePicker)
        });
        rows
    }

    /// Where to start something new.
    fn launcher_starts() -> [Row; 4] {
        let show = |screen| Action::Home(HomeAction::Show(screen));
        let row =
            |icon, title: &str, action| Row::of("Start", icon, title.into(), String::new(), action);
        let ready = Action::Home(HomeAction::AddRun { ready: true });
        [
            row("target", "Pick a boss", show(Screen::Bosses)),
            row("hits", "Choose a ready-made run", ready),
            row("saves", "Saves", Action::Go(Destination::Tab(Tab::Saves))),
            row("dashboard", "New workspace", Action::NewCustom),
        ]
    }

    /// A row for something that was used or pinned, `None` if it's gone.
    fn thing_row(&self, group: &'static str, thing: &Thing, when: Option<String>) -> Option<Row> {
        let (does, action) = match thing {
            Thing::Run(key) => ("Set up", HomeAction::SetUpRun(key.clone())),
            Thing::Boss { game, name, .. } => (
                "Practise",
                HomeAction::PractiseBoss(game_by_id(game)?, name.clone()),
            ),
            Thing::Save(_) => ("Load", HomeAction::Open(thing.clone())),
            Thing::Workspace(_) => ("Workspace", HomeAction::Open(thing.clone())),
            Thing::Note(_) => ("Note", HomeAction::Open(thing.clone())),
        };
        let about = Some(self.detail_of(thing)).filter(|about| !about.is_empty());
        let parts: Vec<_> = (Some(does.to_owned()).into_iter())
            .chain(about)
            .chain(when)
            .collect();
        let mut row = Row::of(
            group,
            thing_icon(thing),
            self.name_of(thing)?,
            parts.join(" · "),
            Action::Home(action),
        );
        row.item.game = self.game_of(thing);
        row.is_pinned = self.home.settings.pinned.contains(thing);
        row.thing = Some(thing.clone());
        Some(row)
    }

    fn pinned_rows(&self) -> Vec<Row> {
        (self.home.settings.pinned.iter())
            .filter_map(|thing| self.thing_row("Pinned", thing, None))
            .collect()
    }

    fn recent_rows(&self) -> Vec<Row> {
        let now = now_ms();
        let pinned = &self.home.settings.pinned;
        (self.home.recent.iter())
            .filter(|used| !pinned.contains(&used.thing))
            .filter_map(|used| {
                let ago = veyveytool_core::home::ago(used.at_ms, now);
                self.thing_row("Recent", &used.thing, Some(ago))
            })
            .take(RECENT)
            .collect()
    }

    /// Everything that matches: the user's own things and bosses by how well
    /// they do, and then the features of the app.
    fn found_rows(&self, query: &str, bosses: &[Listed]) -> Vec<Row> {
        let game = self.context().game;
        let mut rows = self.launcher_actions();
        let runs = self.saves.runs.entries.iter();
        let own = self.workspaces.store.entries.iter();
        let saves = (self.saves.every_save()).filter_map(|(entry, ..)| self.save_place(*entry));
        let notes = (self.home.recent.iter())
            .map(|used| &used.thing)
            .filter(|thing| matches!(thing, Thing::Note(_)));
        let things = (runs.map(|run| Thing::Run(run.key.clone())))
            .chain(own.map(|workspace| Thing::Workspace(workspace.id)))
            .chain(saves.map(Thing::Save))
            .chain(notes.cloned())
            .chain(bosses.iter().map(|boss| Thing::Boss {
                game: game_id(game).to_owned(),
                key: boss.key.clone().unwrap_or_default(),
                name: boss.name.clone(),
            }));
        rows.extend(things.filter_map(|thing| self.thing_row("", &thing, None)));
        rows.extend(Self::launcher_starts());
        let mut finder = Finder::default();
        finder.set_rows(rows.iter().map(|row| (&row.item.title, &row.item.detail)));
        let mut found: Vec<Row> = (finder.search(query).into_iter())
            .map(|at| Row {
                group: "",
                ..rows[at].clone()
            })
            .collect();
        if let Some(index) = &self.snapshot.search {
            let features = index.search(query).into_iter().take(FEATURES);
            found.extend(features.filter_map(|at| {
                let entry = index.entries.get(at)?;
                Some(Row::of(
                    "In the app",
                    "open",
                    entry.label.clone(),
                    entry.detail.clone(),
                    Action::Go(entry.destination.clone()),
                ))
            }));
        }
        found
    }

    pub(super) fn launch(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.home.launcher.rows.get(row) else {
            return;
        };
        let action = row.item.action.clone();
        self.home.launcher.search(String::new());
        // The field shows what's in it, not this.
        let field = self.field_key(self.context(), Field::Launcher, window);
        if let Some(input) = self.ui.inputs.get(&field) {
            let state = input.state.clone();
            state.update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.action(action, window, cx);
    }

    pub(super) fn launcher_key(
        &mut self,
        key: &str,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ctrl = modifiers == Modifiers::CTRL;
        let amount = match key {
            "down" | "tab" if modifiers.is_empty() => 1,
            "up" if modifiers.is_empty() => -1,
            "tab" if modifiers == Modifiers::SHIFT => -1,
            "n" if ctrl => 1,
            "p" if ctrl => -1,
            "pagedown" if modifiers.is_empty() => 7,
            "pageup" if modifiers.is_empty() => -7,
            "enter" if modifiers.is_empty() => {
                let selected = self.home.launcher.selected;
                self.action(Action::Home(HomeAction::Launch(selected)), window, cx);
                return true;
            }
            "d" if ctrl => {
                let launcher = &self.home.launcher;
                let thing =
                    (launcher.rows.get(launcher.selected)).and_then(|row| row.thing.clone());
                if let Some(thing) = thing {
                    self.action(Action::Home(HomeAction::Pin(thing)), window, cx);
                }
                return true;
            }
            "escape" if modifiers.is_empty() && !self.home.launcher.query.is_empty() => {
                self.home.launcher.search(String::new());
                self.focus_field(Field::Launcher, window, cx);
                let field = self.field_key(self.context(), Field::Launcher, window);
                if let Some(input) = self.ui.inputs.get(&field) {
                    let state = input.state.clone();
                    state.update(cx, |state, cx| state.set_value("", window, cx));
                }
                cx.notify();
                return true;
            }
            _ => return false,
        };
        self.home.launcher.step(amount);
        let selected = self.home.launcher.selected;
        if let Some(scroll) = self.ui.scrolls.get("home-launcher") {
            scroll.scroll_to_item(selected);
        }
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Launcher, Row};

    #[test]
    fn the_selection_goes_around_the_ends_by_one_and_stops_at_them_by_more() {
        let row = Row::of("", "play", String::new(), String::new(), Action::Detach);
        let mut launcher = Launcher {
            rows: vec![row; 3],
            ..Launcher::default()
        };
        launcher.step(-1);
        assert_eq!(launcher.selected, 2);
        launcher.step(1);
        assert_eq!(launcher.selected, 0);
        launcher.step(7);
        assert_eq!(launcher.selected, 2);
        launcher.step(-7);
        assert_eq!(launcher.selected, 0);
        let mut empty = Launcher::default();
        empty.step(1);
        empty.step(-1);
        assert_eq!(empty.selected, 0);
    }
}
