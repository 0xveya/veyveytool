//! The pages of the panel, filled from what the app knows.
use super::{saves::runs::summary, *};
#[path = "status.rs"]
mod status;
use veyveytool_core::{
    game::Command,
    game_panel::{Button, Event, GamePanel, Line, Page, Row, Shown},
    groups,
    hits::Preferences,
    own,
    route::game_id,
};
use veyveytool_hits::Tally;
use veyveytool_runs::Run;
use veyveytool_saves::{EntryId, Node, View};

const PRACTICE: &str = "Practice";
const SAVES: &str = "Saves";
const HITS: &str = "Hits";
/// The pages of the app with commands that need no typing.
const SECTIONS: [Section; 3] = [Section::Player, Section::Target, Section::Utility];

/// Not in the panel: what draws the game's data for looking into it, what is
/// set once and for all, and what can't be undone.
const LEFT_OUT: [&str; 19] = [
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
}

#[derive(Default)]
pub(in crate::app) struct PanelState {
    panel: Option<(Game, GamePanel<Act>)>,
    /// It was opened, and the library may still be at another game.
    wants_saves: bool,
    pub(in crate::app) hidden: std::collections::HashSet<gpui::WindowId>,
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

fn practice(game: Game, values: &Values) -> Page<Act> {
    let mut rows = Vec::new();
    for section in SECTIONS {
        let Some((_, values)) = values.iter().find(|(other, _)| *other == section) else {
            continue;
        };
        let controls = catalog::controls(game, section);
        let simple = (controls.iter().enumerate()).filter(|(index, command)| match command {
            // What can't be read can't be switched right now.
            Command::Toggle(_) => values.get(*index).is_some_and(Option::is_some),
            Command::Unit(_) => true,
            _ => false,
        });
        let simple = simple.filter(|(_, command)| !LEFT_OUT.contains(&&*command.to_string()));
        let mut groups = groups::grouped(section, simple);
        // What is pressed most often, like healing.
        groups.sort_by_key(|(title, _)| !title.is_empty());
        for (title, placed) in groups {
            let title = match (title, section) {
                ("", _) => section.label().to_owned(),
                (title, Section::Target) => format!("Target · {title}"),
                (title, _) => title.to_owned(),
            };
            rows.push(Row::Title(title));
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
    }
    if rows.is_empty() {
        rows.push(said("Nothing to switch right now"));
    }
    Page {
        name: PRACTICE,
        rows,
        buttons: Vec::new(),
    }
}

/// The saves for the split the run is at, and all of the profile.
fn saves(game: Game, view: &View, at: Option<(&Run, &Tally)>) -> Page<Act> {
    if view.known.and_then(|known| known.game) != Some(game_id(game)) {
        return Page {
            name: SAVES,
            rows: vec![said("No saves yet")],
            buttons: Vec::new(),
        };
    }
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
            .filter_map(|paired| view.node(paired.save));
        rows.push(Row::Title(split.name.clone()));
        rows.extend(here.map(load));
        if rows.len() == 1 {
            rows.clear();
        }
    }
    let profile = (view.profiles.iter()).find(|row| Some(row.id) == view.profile);
    let is_nested = |node: &Node| node.depth > 0;
    if let Some(profile) = profile
        && (view.nodes.iter()).any(|node| !node.is_folder && !is_nested(node))
    {
        rows.push(Row::Title(profile.name.clone()));
    }
    // Saves beside folders come first, so that each is under its own heading.
    let loose = (view.nodes.iter()).filter(|node| !node.is_folder && !is_nested(node));
    rows.extend(loose.map(load));
    let mut folder = None;
    for node in view
        .nodes
        .iter()
        .filter(|node| !node.is_folder && is_nested(node))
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
        rows.push(said("No saves yet"));
    }
    Page {
        name: SAVES,
        rows,
        buttons: vec![
            button("Load again", Act::Saves("load")),
            button("Previous", Act::Saves("previous")),
            button("Next", Act::Saves("next")),
        ],
    }
}

fn hits(at: Option<(&Run, &Tally)>) -> Page<Act> {
    let Some((run, tally)) = at else {
        return Page {
            name: HITS,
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
        rows,
        buttons: vec![
            button("Next split", Act::Hits("next")),
            button("+1", Act::Hits("add")),
            button("Undo", Act::Hits("undo")),
            button("New attempt", Act::Hits("reset")),
        ],
    }
}

fn line(at: Option<(&Run, &Tally)>, preferences: Preferences) -> Option<Line> {
    let (run, tally) = at.filter(|_| preferences.in_game)?;
    let split = run.splits.get(tally.position(run))?;
    Some(Line {
        split: split.name.clone(),
        here: tally.mark(&split.key).total(),
        all: tally.hits(run),
    })
}

impl Desktop {
    /// The run of a game with how it goes, once it has splits.
    fn run_in_game(&self, game: Game) -> Option<(&Run, &Tally)> {
        let run = self.run_of(game_id(game))?;
        (!run.splits.is_empty()).then(|| (run, self.hits.board.get(&run.key)))
    }

    fn panel_content(&self, game: Game, is_open: bool) -> Shown<Act> {
        let at = self.run_in_game(game);
        Shown {
            // They take a moment, and a closed panel doesn't need them.
            pages: if is_open {
                vec![
                    practice(game, &self.snapshot.values),
                    saves(game, &self.saves.view, at),
                    hits(at),
                ]
            } else {
                Vec::new()
            },
            line: line(at, self.hits.preferences),
            status: self.practice_status(game),
            colors: (&self.ui.look.themes.current().palette()).into(),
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
            return;
        };
        let is_open = (self.game_panel.panel.as_ref()).is_some_and(|(_, panel)| panel.is_open());
        if is_open {
            self.turn_to_saves_of(game);
        }
        let shown = self.panel_content(game, is_open);
        match &self.game_panel.panel {
            Some((_, panel)) => panel.show(shown),
            // Nothing is loaded into a game that isn't asked for.
            None if shown.line.is_some() || !shown.status.is_empty() => {
                if let Err(problem) = self.start_panel(game, shown, cx) {
                    self.set_status(problem, true);
                }
            }
            None => {}
        }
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

    /// Open the panel at a page, or close it.
    pub(in crate::app) fn switch_panel(
        &mut self,
        value: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<Option<Opening>, String> {
        let page = match value.map(str::trim).unwrap_or("toggle") {
            "toggle" | "" => None,
            "practice" => Some(PRACTICE),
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

    fn panel_event(&mut self, game: Game, event: Event<Act>, cx: &mut Context<Self>) {
        let act = match event {
            Event::Closed => return,
            Event::Failed(problem) => {
                self.set_status(format!("Game panel: {problem}"), true);
                return cx.notify();
            }
            Event::Chose(act) => act,
        };
        let targets = [game_id(game).to_owned()];
        match act {
            Act::Control(section, index) => self.request(Request::Control {
                section,
                index,
                input: String::new(),
                clear: false,
            }),
            Act::Load(save) => self.saves.send(veyveytool_saves::Request::Load {
                save,
                mark_active: true,
            }),
            Act::Split(at) => {
                if let Some(run) = self.run_of(game_id(game)).cloned() {
                    let step = veyveytool_hits::Step::Go(at);
                    self.change_run(&run, veyveytool_hits::Quick::Step(step), cx);
                }
            }
            Act::Saves(value) => self.own_hotkey(&own::SAVES, &targets, Some(value), cx),
            Act::Hits(value) => self.own_hotkey(&own::HITS, &targets, Some(value), cx),
        }
        self.fill_panel(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Act, Game, LEFT_OUT, Page, Preferences, Row, Run, SECTIONS, View, catalog, game_id, hits,
        line, practice, saves,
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
            let page = practice(game, &values);
            assert!(matches!(page.rows[0], Row::Title(_)), "{game}");
            assert!(labels(&page).contains(&"No Death"), "{game}");
            assert!(!labels(&page).contains(&"New Game Plus"), "{game}");
            assert!(
                (page.rows.iter()).all(|row| !matches!(row, Row::Switch { is_on: false, .. })),
                "{game}"
            );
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
        let page = practice(Game::EldenRing, &[]);
        assert_eq!(labels(&page), ["Nothing to switch right now"]);
    }

    #[test]
    fn only_the_saves_of_the_game_are_shown() {
        let mut view = View::default();
        view.known = (veyveytool_saves::games::KNOWN.iter())
            .find(|known| known.game == Some(game_id(Game::EldenRing)));
        assert!(!saves(Game::EldenRing, &view, None).buttons.is_empty());
        let other = saves(Game::DarkSouls3, &view, None);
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

        let mut preferences = Preferences::default();
        assert_eq!(line(at, preferences), None);
        preferences.in_game = true;
        let shown = line(at, preferences).unwrap();
        assert_eq!((shown.split.as_str(), shown.here, shown.all), ("B", 0, 2));
    }
}
