//! The windows of the panel and the pieces beside it, filled from what the app
//! knows.
use super::{saves::runs::summary, *};
#[path = "status.rs"]
mod status;
use std::{collections::HashSet, time::Duration};
use veyveytool_core::{
    config,
    custom::GAMES,
    game::Command,
    game_hud::{Hud, Huds, Value},
    game_message,
    game_panel::{
        Along, Arrangement, Button, Entrance, Event, FILE, GamePanel, Line, Motion, Page, Piece,
        Place, Row, Shown, Speed, Tone, key,
    },
    groups, own, practice_status,
    route::game_id,
};
use veyveytool_hits::Tally;
use veyveytool_runs::Run;
use veyveytool_saves::{EntryId, Node, View, filter::Filter};

const SAVES: &str = "Saves";
const HITS: &str = "Hits";
const OVERLAY: &str = "Overlay";
/// The pages of the app with commands that need no typing, a window each.
const SECTIONS: [Section; 3] = [Section::Player, Section::Target, Section::Utility];

/// Not in the panel: what draws the game's data for looking into it, what is
/// set once and for all, and what can't be undone.
const LEFT_OUT: [&str; 20] = [
    "Draw Low Hit",
    "Draw High Hit",
    "Draw Ragdolls",
    "Draw Navigation Route",
    "Draw Events",
    "Draw Map Tiles",
    "Draw Map Tiles (Detail)",
    "Draw Debug Minimap",
    "Show Tiles On Map",
    "Targeting View (All Enemies)",
    "Reduced Targeting View",
    "Hide Map",
    "Disable Events",
    "Stutter Fix",
    "Effects FPS Fix",
    "Disable Logos",
    "Skip Credits",
    "Disable Double Click",
    "Unlock Bonfire Warps",
    "Trigger New Game",
];

type Values = [(Section, Vec<Option<String>>)];

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Control(Section, usize),
    Load(EntryId),
    /// Go to this split.
    Split(usize),
    /// What a hotkey for saves or hits does.
    Saves(&'static str),
    Hits(&'static str),
    ShowHits,
    ShowRun,
    ShowList,
    ShowCode,
    ShowValue(Value),
    /// How the windows come in.
    Move(Motion),
    /// Move everything around, or back to where it was at first.
    Arrange,
    Reset,
}

#[derive(Default)]
pub(in crate::app) struct PanelState {
    panel: Option<(Game, GamePanel<Act>)>,
    /// It was opened, and the library may still be at another game.
    wants_saves: bool,
    pub(in crate::app) hidden: HashSet<gpui::WindowId>,
    huds: Huds,
    pub(in crate::app) motion: Motion,
    /// Another one when something else than the panel moved its windows.
    arrangement: u64,
    leaving: Option<Leaving>,
    /// When it was opened or closed, and whether by the key in the game. The
    /// desktop may have told of the same press.
    switched: Option<(Instant, bool)>,
    /// The game listens for the key.
    listens: bool,
    /// The game that showed the key.
    told: Option<u32>,
    /// The play time when the player was seen in the world.
    arrived: Option<u32>,
}

/// A save to load once the game is out of its world and wrote its own.
struct Leaving {
    game: Game,
    act: Act,
    since: Instant,
    /// When the character was gone.
    left: Option<Instant>,
}

impl Leaving {
    /// The games write their save before the character is gone; a bit more for
    /// a slow disk.
    const WRITES: Duration = Duration::from_secs(1);
    const PATIENCE: Duration = Duration::from_secs(30);

    /// Whether the save can be loaded now, `Err` when the game stayed.
    fn is_out(&mut self, is_playing: bool, now: Instant) -> Result<bool, ()> {
        if is_playing {
            self.left = None;
            return if now.duration_since(self.since) > Self::PATIENCE {
                Err(())
            } else {
                Ok(false)
            };
        }
        let left = *self.left.get_or_insert(now);
        Ok(now.duration_since(left) >= Self::WRITES)
    }
}

/// Whether an entry of the panel puts another save in the game's place.
fn loads(act: &Act) -> bool {
    matches!(
        act,
        Act::Load(_) | Act::Saves("load" | "previous" | "next" | "split")
    )
}

impl PanelState {
    pub(in crate::app) fn load() -> Self {
        Self {
            huds: Huds::load().unwrap_or_default(),
            motion: config::load(FILE).unwrap_or_default(),
            ..Default::default()
        }
    }

    /// The settings were changed by something else, like an import.
    pub(in crate::app) fn reload(&mut self) {
        self.huds = Huds::load().unwrap_or_default();
        self.motion = config::load(FILE).unwrap_or_default();
        self.arrangement += 1;
    }

    #[cfg(feature = "lua")]
    pub(in crate::app) fn load_again(
        &mut self,
        before: &veyveytool_core::config::Layer,
    ) -> anyhow::Result<()> {
        self.huds = self.huds.load_again(before)?;
        self.arrangement += 1;
        Ok(())
    }
}

fn button(label: &str, action: Act) -> Button<Act> {
    Button {
        label: label.to_owned(),
        action,
    }
}

/// A row that only says something.
fn said(text: &str) -> Row<Act> {
    Row::Item {
        label: text.to_owned(),
        value: String::new(),
        is_current: false,
        action: None,
    }
}

/// What can be switched and done on one page of the app.
fn practice(game: Game, section: Section, values: &Values) -> Page<Act> {
    let values = (values.iter()).find(|(other, _)| *other == section);
    let values = values.map_or(&[][..], |(_, values)| values);
    let controls = catalog::controls(game, section);
    let simple = (controls.iter().enumerate()).filter(|(index, command)| match command {
        // What can't be read can't be switched right now.
        Command::Toggle(_) => values.get(*index).is_some_and(Option::is_some),
        Command::Unit(_) => !values.is_empty(),
        _ => false,
    });
    let simple = simple.filter(|(_, command)| !LEFT_OUT.contains(&&*command.to_string()));
    let mut groups = groups::grouped(section, simple);
    // What is pressed most often, like healing.
    groups.sort_by_key(|(title, _)| !title.is_empty());
    let mut rows = Vec::new();
    for (title, placed) in groups {
        if !title.is_empty() {
            rows.push(Row::Title(title.to_owned()));
        }
        rows.extend(placed.into_iter().map(|placed| {
            let action = Act::Control(section, placed.index);
            match controls[placed.index] {
                Command::Toggle(_) => Row::Switch {
                    label: placed.name,
                    is_on: values[placed.index].as_deref() == Some("On"),
                    action,
                },
                _ => Row::Item {
                    label: placed.name,
                    value: String::new(),
                    is_current: false,
                    action: Some(action),
                },
            }
        }));
    }
    if rows.is_empty() {
        rows.push(said("Nothing to switch right now"));
    }
    Page {
        name: section.label(),
        search: None,
        rows,
        buttons: Vec::new(),
    }
}

/// The saves for the split the run is at, and all of the profile.
fn saves(game: Game, view: &View, search: &str, at: Option<(&Run, &Tally)>) -> Page<Act> {
    if view.known.and_then(|known| known.game) != Some(game_id(game)) {
        return Page {
            name: SAVES,
            search: None,
            rows: vec![said("No saves yet")],
            buttons: Vec::new(),
        };
    }
    let filter = Filter::parse(search);
    let found: HashSet<EntryId> = if filter.is_empty() {
        HashSet::new()
    } else {
        (filter.saves(view).into_iter())
            .map(|at| view.nodes[at].id)
            .collect()
    };
    let is_found = |node: &&Node| filter.is_empty() || found.contains(&node.id);
    let load = |node: &Node| Row::Item {
        label: node.name.clone(),
        value: (node.meta.as_deref().and_then(summary)).unwrap_or_default(),
        is_current: view.active_save == Some(node.id),
        action: Some(Act::Load(node.id)),
    };
    let mut rows = Vec::new();
    if let Some((run, tally)) = at
        && let Some(split) = run.splits.get(tally.position(run))
    {
        let here = (view.paired.iter())
            .filter(|paired| paired.pair.run == run.key && paired.pair.split == split.key)
            .filter_map(|paired| view.node(paired.save))
            .filter(is_found);
        rows.push(Row::Title(split.name.clone()));
        rows.extend(here.map(load));
        if rows.len() == 1 {
            rows.clear();
        }
    }
    let profile = (view.profiles.iter()).find(|row| Some(row.id) == view.profile);
    let is_nested = |node: &Node| node.depth > 0;
    if let Some(profile) = profile
        && (view.nodes.iter())
            .filter(is_found)
            .any(|node| !node.is_folder && !is_nested(node))
    {
        rows.push(Row::Title(profile.name.clone()));
    }
    // Saves beside folders come first, so that each is under its own heading.
    let loose =
        (view.nodes.iter()).filter(|node| !node.is_folder && !is_nested(node) && is_found(node));
    rows.extend(loose.map(load));
    let mut folder = None;
    for node in view
        .nodes
        .iter()
        .filter(|node| !node.is_folder && is_nested(node) && is_found(node))
    {
        if folder != Some(node.parent) {
            folder = Some(node.parent);
            let name = node.parent.and_then(|at| view.nodes.get(at));
            rows.push(Row::Title(
                name.map_or_else(String::new, |folder| folder.name.clone()),
            ));
        }
        rows.push(load(node));
    }
    if rows.is_empty() {
        let is_all = filter.is_empty();
        rows.push(said(if is_all {
            "No saves yet"
        } else {
            "No saves found"
        }));
    }
    Page {
        name: SAVES,
        search: Some(search.to_owned()),
        rows,
        buttons: [
            Some(button("Load again", Act::Saves("load"))),
            Some(button("Previous", Act::Saves("previous"))),
            Some(button("Next", Act::Saves("next"))),
            at.map(|_| button("This split", Act::Saves("split"))),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

fn hits(at: Option<(&Run, &Tally)>) -> Page<Act> {
    let Some((run, tally)) = at else {
        return Page {
            name: HITS,
            search: None,
            rows: vec![said("No run for this game yet")],
            buttons: Vec::new(),
        };
    };
    let now = tally.position(run);
    let mut rows = Vec::new();
    let mut area = "";
    for (at, split) in run.splits.iter().enumerate() {
        if split.group != area {
            area = &split.group;
            if !area.is_empty() {
                rows.push(Row::Title(area.to_owned()));
            }
        }
        let hits = tally.mark(&split.key).total();
        rows.push(Row::Item {
            label: split.name.clone(),
            value: if at <= now || hits > 0 {
                hits.to_string()
            } else {
                String::new()
            },
            is_current: at == now,
            action: Some(Act::Split(at)),
        });
    }
    Page {
        name: HITS,
        search: None,
        rows,
        buttons: vec![
            button("Next split", Act::Hits("next")),
            button("+1", Act::Hits("add")),
            button("Undo", Act::Hits("undo")),
            button("New attempt", Act::Hits("reset")),
        ],
    }
}

/// What else is over the game, and where.
fn overlay(game: Game, hud: &Hud, shows_hits: bool, motion: Motion) -> Page<Act> {
    let switch = |label: &str, is_on, action| Row::Switch {
        label: label.to_owned(),
        is_on,
        action,
    };
    let mut rows = vec![
        switch(HITS, shows_hits, Act::ShowHits),
        switch("Run", hud.run, Act::ShowRun),
        switch("List of what is on", hud.list, Act::ShowList),
        switch("Code of what is on", hud.code, Act::ShowCode),
        Row::Title("Values".to_owned()),
    ];
    let values = Value::ALL.into_iter().filter(|value| value.is_for(game));
    rows.extend(values.map(|value| {
        let is_on = hud.values.contains(&value);
        switch(value.label(), is_on, Act::ShowValue(value))
    }));
    // Each choice shows what it does, as the windows come in again.
    let next = |label: &str, value: &str, motion| Row::Item {
        label: label.to_owned(),
        value: value.to_owned(),
        is_current: false,
        action: Some(Act::Move(motion)),
    };
    let (entrance, speed) = (motion.entrance, motion.speed);
    rows.extend([
        Row::Title("Opening".to_owned()),
        next(
            "Animation",
            entrance.label(),
            Motion {
                entrance: after(&Entrance::ALL, entrance),
                ..motion
            },
        ),
        next(
            "Speed",
            speed.label(),
            Motion {
                speed: after(&Speed::ALL, speed),
                ..motion
            },
        ),
        switch(
            "Darken the game",
            motion.dims,
            Act::Move(Motion {
                dims: !motion.dims,
                ..motion
            }),
        ),
        Row::Title("Look".to_owned()),
        switch(
            "Rainbow outlines",
            motion.rainbow,
            Act::Move(Motion {
                rainbow: !motion.rainbow,
                ..motion
            }),
        ),
    ]);
    Page {
        name: OVERLAY,
        search: None,
        rows,
        buttons: vec![
            button("Arrange", Act::Arrange),
            button("Reset places", Act::Reset),
        ],
    }
}

/// The next one, and the first after the last.
fn after<T: Copy + PartialEq>(all: &[T], now: T) -> T {
    let at = all.iter().position(|one| *one == now).unwrap_or(0);
    all[(at + 1) % all.len()]
}

/// A piece of the overlay that can be switched off.
fn piece(name: &'static str, x: Along, y: Along, lines: Vec<Line>) -> Piece {
    Piece {
        name,
        place: Place::new(x, y),
        lines,
        footer: String::new(),
        is_kept: false,
    }
}

/// Where the run is, its hits there and in all.
fn hits_lines((run, tally): (&Run, &Tally)) -> Vec<Line> {
    let Some(split) = run.splits.get(tally.position(run)) else {
        return Vec::new();
    };
    let here = tally.mark(&split.key).total();
    let tone = if here > 0 { Tone::Accent } else { Tone::Plain };
    vec![
        Line::new(&split.name, here.to_string()).toned(tone),
        Line::new("Total", tally.hits(run).to_string()).toned(Tone::Muted),
    ]
}

/// The splits around the one the run is at, with their hits.
fn run_lines((run, tally): (&Run, &Tally)) -> Vec<Line> {
    const BEFORE: usize = 1;
    const SHOWN: usize = 5;
    let now = tally.position(run);
    let from = (now.saturating_sub(BEFORE)).min(run.splits.len().saturating_sub(SHOWN));
    (run.splits.iter().enumerate().skip(from).take(SHOWN))
        .map(|(at, split)| {
            let hits = tally.mark(&split.key).total();
            let value = if at <= now || hits > 0 {
                hits.to_string()
            } else {
                String::new()
            };
            Line::new(&split.name, value).toned(match at.cmp(&now) {
                std::cmp::Ordering::Less => Tone::Muted,
                std::cmp::Ordering::Equal => Tone::Accent,
                std::cmp::Ordering::Greater => Tone::Plain,
            })
        })
        .collect()
}

impl Desktop {
    /// The run of a game with how it goes, once it has splits.
    fn run_in_game(&self, game: Game) -> Option<(&Run, &Tally)> {
        let run = self.run_of(game_id(game))?;
        (!run.splits.is_empty()).then(|| (run, self.hits.board.get(&run.key)))
    }

    fn panel_content(&self, game: Game, is_open: bool) -> Shown<Act> {
        let at = self.run_in_game(game);
        let hud = self.game_panel.huds.of(game);
        Shown {
            // They take a moment, and a closed panel doesn't need them.
            pages: if is_open {
                let sections = SECTIONS.map(|of| practice(game, of, &self.snapshot.values));
                let others = [
                    saves(game, &self.saves.view, &self.saves.filter, at),
                    hits(at),
                    overlay(
                        game,
                        &hud,
                        self.hits.preferences.in_game,
                        self.game_panel.motion,
                    ),
                ];
                sections.into_iter().chain(others).collect()
            } else {
                Vec::new()
            },
            pieces: self.pieces(game, &hud, at),
            arrangement: (self.game_panel.arrangement, hud.places),
            colors: (&self.ui.look.themes.current().palette()).into(),
            motion: self.game_panel.motion,
            key: self.panel_key(game),
        }
    }

    /// The key the game itself listens for, so that the desktop doesn't have
    /// to know it.
    fn panel_key(&self, game: Game) -> Option<u32> {
        let is_paused = self.hotkeys.desktop_kind.in_process() && !self.hotkeys.active;
        if is_paused || game == Game::Bloodborne {
            return None;
        }
        key(self.hotkeys.config.panel_combo(game)?)
    }

    /// Everything that stays over the game.
    fn pieces(&self, game: Game, hud: &Hud, at: Option<(&Run, &Tally)>) -> Vec<Piece> {
        let on = practice_status::piece(hud, || self.practice_status(game));
        let of_run = |is_shown: bool, lines: fn((&Run, &Tally)) -> Vec<Line>| {
            is_shown.then(|| at.map_or_else(Vec::new, lines))
        };
        let values = (!hud.values.is_empty()).then(|| {
            let read: Vec<_> = (hud.values.iter())
                .filter(|value| value.is_for(game))
                .map(|value| (value.label(), value.read(&self.snapshot)))
                .collect();
            // Nothing is known on the title screen.
            if read.iter().all(|(_, value)| value.is_none()) {
                return Vec::new();
            }
            (read.into_iter())
                .map(|(label, value)| Line::new(label, value.unwrap_or_else(|| "–".into())))
                .collect()
        });
        let right = Along::end(16.);
        let others = [
            (
                HITS,
                right,
                40.,
                of_run(self.hits.preferences.in_game, hits_lines),
            ),
            ("Run", right, 124., of_run(hud.run, run_lines)),
            ("Values", Along::start(16.), 300., values),
        ];
        let others = (others.into_iter())
            .filter_map(|(name, x, y, lines)| Some(piece(name, x, Along::start(y), lines?)));
        on.into_iter().chain(others).collect()
    }

    /// Whether every game shows the code of what is on.
    pub(in crate::app) fn shows_code(&self) -> bool {
        (GAMES.into_iter()).all(|game| self.game_panel.huds.of(game).code)
    }

    pub(in crate::app) fn show_code(&mut self, is_on: bool, cx: &mut Context<Self>) {
        for game in GAMES {
            self.game_panel.huds.change(game, |hud| hud.code = is_on);
        }
        self.save_huds();
        self.fill_panel(cx);
        cx.notify();
    }

    /// How the windows of the panel come and go from now on.
    pub(in crate::app) fn move_panel(&mut self, motion: Motion, cx: &mut Context<Self>) {
        self.game_panel.motion = motion;
        if let Err(error) = config::save(FILE, &motion) {
            self.set_status(format!("Save the game panel: {error:#}"), true);
        }
        self.fill_panel(cx);
        cx.notify();
    }

    /// Keeps what is shown over a game, and where.
    fn change_hud(&mut self, game: Game, change: impl FnOnce(&mut Hud)) {
        self.game_panel.huds.change(game, change);
        self.save_huds();
    }

    fn save_huds(&mut self) {
        if let Err(error) = self.game_panel.huds.save() {
            self.set_status(format!("Save the game panel: {error:#}"), true);
        }
    }

    /// Once the library is there, turn it to the game the panel opened in, as
    /// the hotkeys for saves do.
    fn turn_to_saves_of(&mut self, game: Game) {
        if !self.game_panel.wants_saves || self.saves.view.games.is_empty() {
            return;
        }
        self.game_panel.wants_saves = false;
        let id = Some(game_id(game));
        let is_its =
            |known: Option<&veyveytool_saves::games::Known>| known.and_then(|k| k.game) == id;
        let view = &self.saves.view;
        if !is_its(view.known)
            && let Some(row) = view.games.iter().find(|row| is_its(row.known))
        {
            let turn = veyveytool_saves::Request::SetGame(row.id);
            self.saves.send(turn);
        }
    }

    pub(in crate::app) fn panel_game(&self) -> Option<Game> {
        (self.snapshot.game).filter(|_| self.snapshot.connection.is_some() && self.mock.is_none())
    }

    /// Show in the game what changed. A panel for another game goes away.
    pub(in crate::app) fn fill_panel(&mut self, cx: &mut Context<Self>) {
        let game = self.panel_game();
        if self.game_panel.panel.as_ref().map(|(game, _)| *game) != game {
            self.game_panel.panel = None;
        }
        let Some(game) = game else {
            self.game_panel.leaving = None;
            return;
        };
        self.load_once_out(game, cx);
        let is_open = (self.game_panel.panel.as_ref()).is_some_and(|(_, panel)| panel.is_open());
        if is_open {
            self.turn_to_saves_of(game);
        }
        let shown = self.panel_content(game, is_open);
        match &self.game_panel.panel {
            Some((_, panel)) => panel.show(shown),
            // Nothing is loaded into a game without a reason.
            None if shown.key.is_some() || (shown.pieces.iter()).any(|piece| !piece.is_empty()) => {
                if let Err(problem) = self.start_panel(game, shown, cx) {
                    self.set_status(problem, true);
                }
            }
            None => {}
        }
        self.tell_panel_key(game);
    }

    fn start_panel(
        &mut self,
        game: Game,
        shown: Shown<Act>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (panel, mut events) =
            GamePanel::start(game, shown).map_err(|error| format!("{error:#}"))?;
        self.game_panel.panel = Some((game, panel));
        self.game_panel.listens = false;
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.recv().await {
                if (this.update(cx, |this, cx| this.panel_event(game, event, cx))).is_err() {
                    break;
                }
            }
        })
        .detach();
        Ok(())
    }

    /// Open the panel at a window, or close it.
    pub(in crate::app) fn switch_panel(
        &mut self,
        value: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<Option<Opening>, String> {
        let page = match value.map(str::trim).unwrap_or("toggle") {
            "toggle" | "" => None,
            "practice" => Some(Section::Player.label()),
            "saves" => Some(SAVES),
            "hits" => Some(HITS),
            other => return Err(format!("Supply {}, not {other:?}", own::PANEL.argument)),
        };
        if self.mock.is_some() {
            return Err("The demo has no game to draw in".into());
        }
        let game = self.panel_game().ok_or("Attach to a game first")?;
        if let Some((_, panel)) = &self.game_panel.panel
            && panel.is_open()
        {
            panel.close();
            return Ok(None);
        }
        self.start_saves(cx);
        self.game_panel.wants_saves = true;
        self.turn_to_saves_of(game);
        let shown = self.panel_content(game, true);
        if self.game_panel.panel.is_none() {
            self.start_panel(game, shown, cx)?;
        } else if let Some((_, panel)) = &self.game_panel.panel {
            panel.show(shown);
        }
        let (_, panel) = self
            .game_panel
            .panel
            .as_ref()
            .ok_or("Panel did not start")?;
        Ok(Some(panel.open(page)))
    }

    /// Its key was pressed in the game.
    fn panel_pressed(&mut self, cx: &mut Context<Self>) {
        if self.is_same_press(true) {
            return;
        }
        if let Err(problem) = self.switch_panel(None, cx) {
            self.set_status(format!("Game panel: {problem}"), true);
            cx.notify();
        }
    }

    /// Whether the other one of the desktop and the game just told of this
    /// press.
    pub(in crate::app) fn is_same_press(&mut self, is_from_game: bool) -> bool {
        const TOGETHER: Duration = Duration::from_millis(400);
        let is_same = (self.game_panel.switched).is_some_and(|(at, was_from_game)| {
            was_from_game != is_from_game && at.elapsed() < TOGETHER
        });
        self.game_panel.switched = (!is_same).then(|| (Instant::now(), is_from_game));
        is_same
    }

    /// Whether the player types something in the game, which isn't meant for a
    /// hotkey without Ctrl, Alt or Super.
    pub(in crate::app) fn is_typed_in_game(&self, combo: &str) -> bool {
        let is_shortcut = ["Ctrl+", "Alt+", "Super+"]
            .iter()
            .any(|held| combo.contains(held));
        let is_typing = |(_, panel): &(Game, GamePanel<Act>)| panel.is_typing();
        !is_shortcut && self.game_panel.panel.as_ref().is_some_and(is_typing)
    }

    /// Says once in each game how to open the panel, when the player is in the
    /// world.
    fn tell_panel_key(&mut self, game: Game) {
        let pid = self.snapshot.pid;
        if pid.is_none() || self.game_panel.told == pid || !self.game_panel.listens {
            return;
        }
        if !self.snapshot.player_loaded {
            self.game_panel.arrived = None;
            return;
        }
        // The time stands still on the loading screen.
        if let Some(time) = self.snapshot.hits.play_time
            && *self.game_panel.arrived.get_or_insert(time) == time
        {
            return;
        }
        if let Some(combo) = self.hotkeys.config.panel_combo(game) {
            let combo = match combo {
                "RShift" => "Right Shift",
                "RCtrl" => "Right Ctrl",
                combo => combo,
            };
            let colors = (&self.ui.look.themes.current().palette()).into();
            let text = format!("Panel  ·  {combo}");
            if !game_message::show(game, &text, false, colors, game_message::LONG) {
                // The player looks elsewhere.
                return;
            }
        }
        self.game_panel.told = pid;
    }

    fn panel_event(&mut self, game: Game, event: Event<Act>, cx: &mut Context<Self>) {
        let act = match event {
            Event::Closed => return,
            Event::Pressed => return self.panel_pressed(cx),
            Event::Listens => {
                self.game_panel.listens = true;
                return self.tell_panel_key(game);
            }
            Event::Failed(problem) => {
                self.set_status(format!("Game panel: {problem}"), true);
                return cx.notify();
            }
            Event::Moved(places) => {
                return self.change_hud(game, |hud| hud.places = places);
            }
            Event::Searched(_, text) => {
                self.filter_saves(text);
                self.fill_panel(cx);
                return cx.notify();
            }
            Event::Chose(act) => act,
        };
        // The world keeps running on the old save, and overwrites the new one.
        if loads(&act) && self.snapshot.player_loaded {
            self.leave_to_load(game, act);
        } else {
            self.act(game, act, cx);
        }
        self.fill_panel(cx);
        cx.notify();
    }

    /// Quit to the title screen, and load the save there.
    fn leave_to_load(&mut self, game: Game, act: Act) {
        let section = Section::Utility;
        let quits = |command: &Command| command.key() == Some("quitout");
        let Some(index) = catalog::controls(game, section).iter().position(quits) else {
            return self.set_status(format!("{game} can't be quit from here"), true);
        };
        if let Some((_, panel)) = &self.game_panel.panel {
            panel.close();
        }
        self.game_panel.leaving = Some(Leaving {
            game,
            act,
            since: Instant::now(),
            left: None,
        });
        self.request(Request::Control {
            section,
            index,
            input: String::new(),
            clear: false,
        });
    }

    fn load_once_out(&mut self, game: Game, cx: &mut Context<Self>) {
        let is_playing = self.snapshot.player_loaded;
        let leaving = &mut self.game_panel.leaving;
        let Some(wanted) = leaving else {
            return;
        };
        match wanted.is_out(is_playing, Instant::now()) {
            _ if wanted.game != game => *leaving = None,
            Ok(false) => {}
            Ok(true) => {
                if let Some(Leaving { act, .. }) = leaving.take() {
                    self.act(game, act, cx);
                }
            }
            Err(()) => {
                *leaving = None;
                let problem = "The game didn't quit out, so no save was loaded";
                self.saves_notice(problem.into(), true, cx);
            }
        }
    }

    fn act(&mut self, game: Game, act: Act, cx: &mut Context<Self>) {
        let targets = [game_id(game).to_owned()];
        match act {
            Act::Control(section, index) => self.request(Request::Control {
                section,
                index,
                input: String::new(),
                clear: false,
            }),
            Act::Load(save) => {
                self.saves.is_from_game = true;
                self.saves.send(veyveytool_saves::Request::Load {
                    save,
                    mark_active: true,
                });
            }
            Act::Split(at) => {
                if let Some(run) = self.run_of(game_id(game)).cloned() {
                    let step = veyveytool_hits::Step::Go(at);
                    self.change_run(&run, veyveytool_hits::Quick::Step(step), cx);
                }
            }
            Act::Saves(value) => self.own_hotkey(&own::SAVES, &targets, Some(value), cx),
            Act::Hits(value) => self.own_hotkey(&own::HITS, &targets, Some(value), cx),
            Act::ShowHits => {
                let mut to = self.hits.preferences;
                to.in_game = !to.in_game;
                self.set_hit_preferences(to, cx);
            }
            Act::ShowRun => self.change_hud(game, |hud| hud.run = !hud.run),
            Act::ShowList => self.change_hud(game, |hud| hud.list = !hud.list),
            Act::ShowCode => self.change_hud(game, |hud| hud.code = !hud.code),
            Act::ShowValue(value) => self.change_hud(game, |hud| {
                if !hud.values.remove(&value) {
                    hud.values.insert(value);
                }
            }),
            Act::Move(motion) => self.move_panel(motion, cx),
            Act::Arrange => {
                if let Some((_, panel)) = &self.game_panel.panel {
                    panel.arrange();
                }
            }
            Act::Reset => {
                self.change_hud(game, |hud| hud.places = Arrangement::default());
                self.game_panel.arrangement += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Act, Duration, Entrance, Game, Hud, Instant, LEFT_OUT, Leaving, Motion, Page, Row, Run,
        SECTIONS, Section, Value, View, catalog, game_id, hits, hits_lines, overlay, practice,
        run_lines, saves,
    };
    use veyveytool_runs::Split;

    fn labels(page: &Page<Act>) -> Vec<&str> {
        (page.rows.iter())
            .map(|row| match row {
                Row::Title(label) | Row::Switch { label, .. } | Row::Item { label, .. } => label,
            })
            .map(String::as_str)
            .collect()
    }

    #[test]
    fn every_game_has_switches_under_their_headings() {
        for game in veyveytool_core::custom::GAMES {
            let values: Vec<_> = SECTIONS
                .map(|section| {
                    let count = catalog::controls(game, section).len();
                    (section, vec![Some("On".to_owned()); count])
                })
                .into();
            for section in SECTIONS {
                let page = practice(game, section, &values);
                assert_eq!(page.name, section.label());
                assert!(!labels(&page).contains(&"New Game Plus"), "{game}");
                assert!(
                    (page.rows.iter()).all(|row| !matches!(row, Row::Switch { is_on: false, .. })),
                    "{game}"
                );
            }
            let player = practice(game, Section::Player, &values);
            assert!(labels(&player).contains(&"No Death"), "{game}");
        }
        // A name that no game has any more is a typo.
        for name in LEFT_OUT {
            let has = |game| {
                let all = SECTIONS.map(|section| catalog::controls(game, section));
                (all.iter()).any(|all| all.iter().any(|command| command.to_string() == name))
            };
            assert!(
                veyveytool_core::custom::GAMES.into_iter().any(has),
                "{name}"
            );
        }
        // Nothing can be read on the title screen.
        let page = practice(Game::EldenRing, Section::Player, &[]);
        assert_eq!(labels(&page), ["Nothing to switch right now"]);
    }

    #[test]
    fn a_save_is_loaded_a_moment_after_the_game_quit_out() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut leaving = Leaving {
            game: Game::EldenRing,
            act: Act::Saves("load"),
            since: start,
            left: None,
        };
        assert_eq!(leaving.is_out(true, after(1)), Ok(false));
        assert_eq!(leaving.is_out(false, after(2)), Ok(false));
        assert_eq!(leaving.is_out(false, after(3)), Ok(true));
        // It came back, or never left.
        assert_eq!(leaving.is_out(true, after(4)), Ok(false));
        assert_eq!(leaving.is_out(true, after(31)), Err(()));
    }

    #[test]
    fn only_the_saves_of_the_game_are_shown() {
        let mut view = View::default();
        view.known = (veyveytool_saves::games::KNOWN.iter())
            .find(|known| known.game == Some(game_id(Game::EldenRing)));
        assert!(!saves(Game::EldenRing, &view, "", None).buttons.is_empty());
        let other = saves(Game::DarkSouls3, &view, "", None);
        assert_eq!(labels(&other), ["No saves yet"]);
        assert!(other.buttons.is_empty());
    }

    #[test]
    fn hits_show_the_run_up_to_where_it_is() {
        let split = |name: &str, group: &str| Split {
            key: name.to_lowercase(),
            name: name.to_owned(),
            group: group.to_owned(),
            ..Default::default()
        };
        let run = Run {
            key: "run".into(),
            splits: vec![split("A", "First"), split("B", "First"), split("C", "Then")],
            ..Default::default()
        };
        let mut board = veyveytool_hits::Board::default();
        for change in ["add", "add", "next"] {
            if let Ok(veyveytool_hits::Quick::Step(step)) = veyveytool_hits::Quick::parse(change) {
                board.apply(&run, step, 0);
            }
        }
        let at = Some((&run, board.get("run")));
        let page = hits(at);
        assert_eq!(labels(&page), ["First", "A", "B", "Then", "C"]);
        let shown: Vec<_> = (page.rows.iter())
            .filter_map(|row| match row {
                Row::Item {
                    value, is_current, ..
                } => Some((value.as_str(), *is_current)),
                _ => None,
            })
            .collect();
        assert_eq!(shown, [("2", false), ("0", true), ("", false)]);

        let texts = |lines: Vec<super::Line>| {
            let texts = lines
                .into_iter()
                .map(|line| format!("{} {}", line.label, line.value));
            texts.collect::<Vec<_>>()
        };
        let at = (&run, board.get("run"));
        assert_eq!(texts(hits_lines(at)), ["B 0", "Total 2"]);
        assert_eq!(texts(run_lines(at)), ["A 2", "B 0", "C "]);
    }

    #[test]
    fn the_overlay_window_has_a_switch_for_each_piece() {
        let mut hud = Hud::default();
        hud.values.insert(Value::Position);
        let page = overlay(Game::DarkSouls3, &hud, true, Motion::default());
        let on: Vec<_> = (page.rows.iter())
            .filter_map(|row| match row {
                Row::Switch { label, is_on, .. } => is_on.then_some(label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(on, ["Hits", "Position"]);
        assert!(labels(&page).contains(&"Code of what is on"));
        assert!(!labels(&page).contains(&"Target posture"));
        // Pressing it again and again goes through all of them.
        let mut motion = Motion::default();
        for entrance in Entrance::ALL {
            assert_eq!(motion.entrance, entrance);
            let page = overlay(Game::DarkSouls3, &hud, true, motion);
            let next = page.rows.iter().find_map(|row| match row {
                Row::Item { label, action, .. } if label == "Animation" => action.clone(),
                _ => None,
            });
            let Some(Act::Move(to)) = next else {
                panic!("{entrance:?} goes nowhere")
            };
            motion = to;
        }
        assert_eq!(motion, Motion::default());
    }
}
