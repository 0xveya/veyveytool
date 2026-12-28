//! What Home does: its screens are in `views/home`.
use super::*;
use veyveytool_core::{
    custom::Slot,
    home::{Home, Screen},
    layout::Layout,
    route::game_id,
    workspace::{BrowserPane, ControlPane, MapPane, TargetPanel},
};
use veyveytool_runs::Run;

#[derive(Default)]
pub(super) struct HomeState {
    pub(super) settings: Home,
    /// The run that's looked at, if it isn't the one that's counted.
    pub(super) run: Option<String>,
    /// A save to load as soon as the saves of its game are open.
    wanted: Option<Wanted>,
    /// How often the saves of its game may still be asked for.
    asks: u8,
}

impl HomeState {
    pub(super) fn new(settings: Home) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Wanted {
    /// Only the saves of this game, none of them.
    Library(String),
    /// The first save for a split of a run.
    Split {
        game: String,
        run: String,
        split: String,
    },
}

impl Wanted {
    fn game(&self) -> &str {
        match self {
            Self::Library(game) | Self::Split { game, .. } => game,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum HomeAction {
    Show(Screen),
    /// Look at a run.
    Run(String),
    PickRun,
    SetUpRun(String),
    LoadsSave(bool),
    /// Choose from the ready-made runs, or write one.
    AddRun {
        ready: bool,
    },
    /// This workspace is Home from now on, or a new one.
    UseWorkspace(Option<u64>),
    PickWorkspace,
}

pub(super) fn game_by_id(id: &str) -> Option<Game> {
    GAMES.into_iter().find(|game| game_id(*game) == id)
}

/// The panes that are of use in any run of `game`, side by side: its splits,
/// its saves above the map, and the notes above the switches.
fn run_layout(game: Game) -> Layout<Slot> {
    let pane = |section, pane| Layout::Pane {
        value: Slot::pane(FeatureContext { game, section }, pane),
    };
    let own = |value| Layout::Pane { value };
    let rows = |ratio, a, b| Layout::Split {
        horizontal: true,
        ratio,
        a: Box::new(a),
        b: Box::new(b),
    };
    let columns = |ratio, a, b| Layout::Split {
        horizontal: false,
        ratio,
        a: Box::new(a),
        b: Box::new(b),
    };
    let more = if Section::Map.available(game) {
        pane(Section::Map, Pane::Map(MapPane::Canvas))
    } else {
        pane(Section::Travel, Pane::Browser(BrowserPane::List))
    };
    let switches = pane(Section::Player, Pane::Control(ControlPane::Modifiers));
    columns(
        0.36,
        own(Slot::Hits),
        columns(
            0.55,
            rows(0.5, own(Slot::Saves), more),
            rows(0.4, own(Slot::Notes), switches),
        ),
    )
}

/// What Home starts as when it's a workspace.
fn home_layout(game: Game) -> Layout<Slot> {
    let target = Slot::pane(
        FeatureContext {
            game,
            section: Section::Target,
        },
        Pane::Control(ControlPane::Target(TargetPanel::Overview)),
    );
    let mut layout = run_layout(game);
    if let Layout::Split { b, .. } = &mut layout
        && let Layout::Split { a, .. } = &mut **b
        && let Layout::Split { ratio, b, .. } = &mut **a
    {
        *ratio = 0.75;
        **b = Layout::Pane { value: target };
    }
    layout
}

impl Desktop {
    pub(super) fn home_action(
        &mut self,
        action: HomeAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            HomeAction::Show(screen) => {
                self.home.settings.screen = screen;
                self.save_now(saver::SaveTarget::Home, cx);
                window.focus(&self.ui.focus, cx);
            }
            HomeAction::Run(key) => self.home.run = Some(key),
            HomeAction::PickRun => self.pick_home_run(window, cx),
            HomeAction::SetUpRun(key) => self.set_up_run(&key, window, cx),
            HomeAction::LoadsSave(on) => {
                self.home.settings.loads_save = on;
                self.save_now(saver::SaveTarget::Home, cx);
            }
            HomeAction::AddRun { ready } => {
                self.action(Action::Go(Destination::Tab(Tab::Hits)), window, cx);
                let add = if ready {
                    hits::HitsAction::Runs(hits::PickerAction::OpenReady)
                } else {
                    hits::HitsAction::NewRun
                };
                self.action(Action::Hits(add), window, cx);
            }
            HomeAction::UseWorkspace(id) => {
                let id = id.unwrap_or_else(|| self.make_home_workspace(cx));
                self.use_as_home(id, cx);
            }
            HomeAction::PickWorkspace => {
                let mut items = self.workspace_items();
                for item in &mut items {
                    if let Action::OpenCustom(id) = item.action {
                        item.action = Action::Home(HomeAction::UseWorkspace(Some(id)));
                    }
                }
                items.push(PickItem {
                    title: "New workspace".into(),
                    detail: format!("For {}", self.context().game),
                    action: Action::Home(HomeAction::UseWorkspace(None)),
                    game: None,
                });
                self.open_picker(items, "Use a workspace as Home…", window, cx);
            }
        }
        cx.notify();
    }

    /// Switches to `game`, unless another one is attached.
    pub(super) fn go_to_game(
        &mut self,
        game: Game,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.context().game != game {
            if self.snapshot.connection.is_some() {
                self.set_status(format!("Detach to open {game}"), true);
                return false;
            }
            self.action(Action::Go(Destination::Game(game)), window, cx);
        }
        self.context().game == game
    }

    /// Whether the saves that are open are those of `game`.
    pub(super) fn has_saves_of(&self, game: Game) -> bool {
        self.saves.view.known.and_then(|known| known.game) == Some(game_id(game))
    }

    /// Loads a save once the saves of its game are open.
    fn want_save(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        self.start_saves(cx);
        self.home.wanted = Some(wanted);
        self.home.asks = 5;
        self.load_wanted_save();
    }

    /// Goes on with [`Self::want_save`] when the saves changed.
    pub(super) fn load_wanted_save(&mut self) {
        use veyveytool_saves::Request;
        let Some(wanted) = self.home.wanted.clone() else {
            return;
        };
        let view = self.saves.view.clone();
        if view.known.and_then(|known| known.game) != Some(wanted.game()) {
            let of_game = |row: &&veyveytool_saves::GameRow| {
                row.known.and_then(|known| known.game) == Some(wanted.game())
            };
            // They may still be read.
            let row = view.games.iter().find(of_game);
            if let Some(row) = row.filter(|_| self.home.asks > 0) {
                self.home.asks -= 1;
                self.saves.send(Request::SetGame(row.id));
            } else if !view.games.is_empty() {
                self.home.wanted = None;
            }
            return;
        }
        self.home.wanted = None;
        let save = match &wanted {
            Wanted::Library(_) => return,
            Wanted::Split { run, split, .. } => (self.saves.saves_of(run, split).into_iter())
                .find(|save| save.is_here)
                .map(|save| save.entry),
        };
        match (save, self.saves.has_file()) {
            (Some(save), true) => self.saves.send(Request::Load {
                save,
                mark_active: true,
            }),
            (Some(_), false) => {
                self.set_status("Choose the game's save file in Saves first".into(), true);
            }
            (None, _) => self.set_status("The save doesn't exist anymore".into(), true),
        }
    }

    /// The run Home shows: the one looked at, the one of the game, or the last
    /// one.
    pub(super) fn home_run(&self) -> Option<&Run> {
        let runs = &self.saves.runs;
        (self.home.run.as_ref().and_then(|key| runs.get(key)))
            .or_else(|| self.hit_run())
            .or_else(|| (self.hits.kept.recent.iter()).find_map(|key| runs.get(key)))
            .or_else(|| runs.entries.first())
    }

    /// The split a run is at, and the game that is in.
    pub(super) fn split_now(&self, run: &Run) -> (usize, Option<Game>) {
        let at =
            (self.hits.board.get(&run.key).position(run)).min(run.splits.len().saturating_sub(1));
        let game = game_by_id(run.game_of(at));
        (at, game)
    }

    pub(super) fn splits_done(&self, run: &Run) -> String {
        let at = self.hits.board.get(&run.key).position(run);
        format!("{at} of {}", run.splits.len())
    }

    /// The workspace that is for a run: the one its split is linked to, the
    /// one that was made for it, or one that names it.
    pub(super) fn workspace_of(&self, run: &Run, at: usize) -> Option<u64> {
        let store = &self.workspaces.store;
        let linked = (run.splits.get(at))
            .and_then(|split| split.link("workspace"))
            .and_then(|link| link.id.parse().ok())
            .filter(|id| store.get(*id).is_some());
        linked.or_else(|| {
            let entries = || store.entries.iter();
            let own = entries().find(|one| one.run_id.as_ref() == Some(&run.key));
            let named = || {
                entries().find(|one| {
                    !one.run.is_empty()
                        && one.run.eq_ignore_ascii_case(&run.name)
                        && one.game().is_none_or(|game| run.is_in(game_id(game)))
                })
            };
            own.or_else(named).map(|one| one.id)
        })
    }

    /// A new workspace with these panes, for a run if there's a key of one.
    fn make_workspace(
        &mut self,
        game: Game,
        (name, glyph): (String, &str),
        run: Option<String>,
        layout: Layout<Slot>,
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = (self.workspaces.store).create(Some(game_id(game).to_owned()));
        if let Some(workspace) = self.workspaces.store.get_mut(id) {
            workspace.name = name;
            workspace.glyph = Some(glyph.into());
            workspace.run_id = run;
            workspace.layout = Some(layout);
        }
        self.save_now(saver::SaveTarget::Workspaces, cx);
        id
    }

    /// A workspace for Home in the game that is open.
    fn make_home_workspace(&mut self, cx: &mut Context<Self>) -> u64 {
        let game = self.context().game;
        self.make_workspace(game, ("Main".into(), "home"), None, home_layout(game), cx)
    }

    fn use_as_home(&mut self, id: u64, cx: &mut Context<Self>) {
        let game = game_id(self.context().game).to_owned();
        self.home.settings.workspaces.insert(game, id);
        self.save_now(saver::SaveTarget::Home, cx);
    }

    /// The workspace that is Home in the game that is open, if there is one.
    pub(super) fn chosen_home_workspace(&self) -> Option<u64> {
        let id = (self.home.settings.workspaces).get(game_id(self.context().game));
        id.copied()
            .filter(|id| self.workspaces.store.get(*id).is_some())
    }

    /// [`Self::chosen_home_workspace`], made the first time.
    pub(super) fn home_workspace(&mut self, cx: &mut Context<Self>) -> Option<u64> {
        if !self.persistence.stores_loaded {
            return None;
        }
        if let Some(id) = self.chosen_home_workspace() {
            return Some(id);
        }
        // They couldn't be read, so a new one wouldn't be kept.
        if (self.persistence.load_failed).contains(&saver::SaveTarget::Workspaces) {
            return None;
        }
        let id = self.make_home_workspace(cx);
        self.use_as_home(id, cx);
        Some(id)
    }

    /// Whether Home shows this workspace now.
    pub(super) fn shown_home_workspace(&self) -> Option<u64> {
        let is_home = self.workspaces.open.is_none()
            && self.workspace.location.tab == Tab::Home
            && self.home.settings.screen == Screen::Workspace;
        self.chosen_home_workspace().filter(|_| is_home)
    }

    /// Opens everything a run needs: its game, its splits, the save of the
    /// current one and its workspace.
    fn set_up_run(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.saves.runs.get(key).cloned() else {
            return;
        };
        if run.splits.is_empty() {
            return self.action(Action::OpenRun(run.key), window, cx);
        }
        let (at, game) = self.split_now(&run);
        let game = game.unwrap_or(self.context().game);
        if !self.go_to_game(game, window, cx) {
            return;
        }
        self.count_run(&run.key, cx);
        let split = run.splits[at].key.clone();
        if self.home.settings.loads_save && self.has_save_for(game, &run.key, &split) {
            self.want_save(
                Wanted::Split {
                    game: game_id(game).to_owned(),
                    run: run.key.clone(),
                    split,
                },
                cx,
            );
        } else {
            self.want_save(Wanted::Library(game_id(game).to_owned()), cx);
        }
        let id = self.workspace_of(&run, at).unwrap_or_else(|| {
            let (about, key) = ((run.name.clone(), "hits"), Some(run.key.clone()));
            self.make_workspace(game, about, key, run_layout(game), cx)
        });
        self.action(Action::OpenCustom(id), window, cx);
    }

    /// The runs to look at, where there's no room for a list of them.
    fn pick_home_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let runs = self.runs_by_game().into_iter();
        let runs = runs.flat_map(|(game, runs)| runs.into_iter().map(move |run| (game, run)));
        let mut items: Vec<_> = runs
            .map(|(game, run)| PickItem {
                title: run.name.clone(),
                detail: format!("{} · {}", hits::game_name(game), self.splits_done(run)),
                action: Action::Home(HomeAction::Run(run.key.clone())),
                game: self.split_now(run).1,
            })
            .collect();
        items.push(PickItem {
            title: "Add a run".into(),
            detail: String::new(),
            action: Action::Home(HomeAction::AddRun { ready: true }),
            game: None,
        });
        self.open_picker(items, "Find a run…", window, cx);
    }

    /// Whether any save is for this split, also one of a game that isn't open.
    /// While the saves of another game are open, only their number is known.
    pub(super) fn has_save_for(&self, game: Game, run: &str, split: &str) -> bool {
        let saves = self.saves.saves_of(run, split);
        let are_open = self.has_saves_of(game);
        saves.iter().any(|save| save.is_here || !are_open)
    }
}
