//! The Hits tab: the splits of a run with the hits in each, counted by the
//! game, keys or clicks.
mod view;

use super::*;
use std::{
    collections::BTreeMap,
    rc::Rc,
    time::{Duration, SystemTime},
};
use veyveytool_core::{
    hits::{Counting, Preferences},
    route::game_id,
};
use veyveytool_hits::{Board, Quick, Seen, Step, Watcher};
use veyveytool_runs::Run;

/// The time that was played is stored this often while nothing else happens.
const KEEP_TIME: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
pub(super) enum HitsAction {
    Do(Quick),
    Step(Step),
    /// Count in this run.
    Show(String),
    FindRun,
    NewRun,
    ImportSplits,
    Rename(String),
    Delete(String),
    EditSplits(bool),
    /// Show the details of this split, or none.
    Select(Option<String>),
    Preferences(Preferences),
}

pub(super) struct Hits {
    pub(super) board: Board,
    /// The run whose hits are counted, by the game's id.
    pub(super) runs: BTreeMap<String, String>,
    pub(super) preferences: Preferences,
    watcher: Watcher,
    /// The process that was asked to count, or not to.
    asked: Option<(Game, u32, bool)>,
    /// The splits are shown as text.
    pub(super) editing: bool,
    /// The split whose details are shown.
    selected: Option<String>,
    /// How big the tab or its pane is.
    room: Rc<std::cell::Cell<gpui::Size<Pixels>>>,
    started: Instant,
    kept: Instant,
}

impl Default for Hits {
    fn default() -> Self {
        Self {
            board: Board::default(),
            runs: BTreeMap::new(),
            preferences: Preferences::default(),
            watcher: Watcher::default(),
            asked: None,
            editing: false,
            selected: None,
            room: Rc::default(),
            started: Instant::now(),
            kept: Instant::now(),
        }
    }
}

fn now_ms() -> u64 {
    (SystemTime::now().duration_since(SystemTime::UNIX_EPOCH))
        .map_or(0, |time| time.as_millis() as u64)
}

impl Desktop {
    pub(super) fn read_hit_settings(&mut self) {
        match Preferences::load() {
            Ok(preferences) => self.hits.preferences = preferences,
            Err(error) => self.set_status(format!("Read hit settings: {error:#}"), true),
        }
    }

    /// The run whose hits are counted in this game.
    fn run_of(&self, game: &str) -> Option<&Run> {
        let run = self.saves.runs.get(self.hits.runs.get(game)?)?;
        run.is_in(game).then_some(run)
    }

    /// The run of the game that's open.
    fn hit_run(&self) -> Option<&Run> {
        self.run_of(game_id(self.context().game))
    }

    /// Count in this run from now on.
    pub(super) fn count_run(&mut self, key: &str, cx: &mut Context<Self>) {
        self.finish_splits(cx);
        let Some(run) = self.saves.runs.get(key) else {
            return;
        };
        // Splits first, hits after.
        self.hits.editing = run.splits.is_empty();
        let game = game_id(self.context().game).to_owned();
        self.hits.runs.insert(game, key.to_owned());
        self.hits.selected = None;
        self.save_now(saver::SaveTarget::Session, cx);
        self.ask_to_count();
        self.show_split(ScrollStrategy::Center);
    }

    /// A run was deleted.
    pub(super) fn forget_run(&mut self, key: &str, cx: &mut Context<Self>) {
        self.hits.board.remove(key);
        self.hits.runs.retain(|_, run| run != key);
        self.save_now(saver::SaveTarget::Tallies, cx);
        self.save_now(saver::SaveTarget::Session, cx);
    }

    /// Have the attached game counted as long as there's a run for it.
    fn ask_to_count(&mut self) {
        let attached = (self.snapshot.game.zip(self.snapshot.pid))
            .filter(|_| self.snapshot.connection.is_some() && self.mock.is_none());
        let Some((game, pid)) = attached else {
            self.hits.asked = None;
            return;
        };
        let rules = self.hits.preferences;
        let is_wanted = (rules.hits || rules.splits || rules.new_game)
            && (self.run_of(game_id(game))).is_some_and(|run| !run.splits.is_empty());
        let ask = (game, pid, is_wanted);
        // Nothing is put into a game unasked, so there's nothing to take out.
        let is_new = self.hits.asked.is_none_or(|(_, last, _)| last != pid);
        if self.hits.asked == Some(ask) || (is_new && !is_wanted) {
            return;
        }
        // Asked again with the next snapshot if the worker is busy.
        if self.client.send(Request::CountHits(is_wanted)).is_ok() {
            self.hits.asked = Some(ask);
        }
    }

    /// Take in what the game counted since the last look.
    pub(super) fn follow_hits(&mut self, cx: &mut Context<Self>) {
        self.ask_to_count();
        let feed = self.snapshot.hits.clone();
        let run = self.snapshot.game.and_then(|game| {
            let run = self.run_of(game_id(game))?;
            (!run.splits.is_empty()).then(|| (game_id(game), run.clone()))
        });
        let Some((game, run)) = run.filter(|_| feed.counting != Counting::Off) else {
            self.hits.watcher = Watcher::default();
            return;
        };
        let flags: Vec<_> = feed.flags.iter().copied().collect();
        let seen = Seen {
            game,
            session: feed.session,
            hits: feed.hits,
            runs: feed.runs,
            play_time: feed.play_time,
            is_playing: self.snapshot.player_loaded,
            flags: &flags,
            now_ms: self.hits.started.elapsed().as_millis() as u64,
        };
        let hits = &mut self.hits;
        let tally = hits.board.get(&run.key);
        let (played, steps) = (hits.watcher).look(&run, tally, hits.preferences.rules(), seen);
        let is_later = hits.board.add_time(&run, played);
        let mut is_changed = false;
        for step in steps {
            is_changed |= hits.board.apply(&run, step, now_ms());
        }
        if is_changed {
            self.hits_changed(cx);
        } else if is_later {
            if self.hits.kept.elapsed() >= KEEP_TIME {
                self.hits.kept = Instant::now();
                self.save_now(saver::SaveTarget::Tallies, cx);
            } else {
                self.mark_unsaved(saver::SaveTarget::Tallies);
            }
        }
    }

    fn hits_changed(&mut self, cx: &mut Context<Self>) {
        self.hits.kept = Instant::now();
        self.save_now(saver::SaveTarget::Tallies, cx);
        self.show_split(ScrollStrategy::Center);
        cx.notify();
    }

    /// Do something to a run; `false` if that changed nothing.
    fn change_run(&mut self, run: &Run, change: Quick, cx: &mut Context<Self>) -> bool {
        let is_changed = match change {
            Quick::Step(step) => self.hits.board.apply(run, step, now_ms()),
            Quick::Undo => self.hits.board.undo(run),
        };
        if is_changed {
            self.hits_changed(cx);
        }
        is_changed
    }

    /// Do what a hotkey is for, in this game's run or else the open one's, and
    /// say how it is now.
    pub(super) fn quick_hit(
        &mut self,
        game: Option<String>,
        value: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let game = game.unwrap_or_else(|| game_id(self.context().game).to_owned());
        let answer = Quick::parse(value.unwrap_or_default())
            .map_err(|error| format!("{error:#}"))
            .and_then(|change| {
                let run = (self.run_of(&game).cloned())
                    .ok_or_else(|| "Choose a run in the Hits tab first".to_owned())?;
                if run.splits.is_empty() {
                    return Err(format!("{} has no splits yet", run.name));
                }
                if !self.change_run(&run, change, cx) {
                    return Ok(match change {
                        Quick::Undo => "Nothing to undo".into(),
                        Quick::Step(_) => "Nothing to change".into(),
                    });
                }
                let tally = self.hits.board.get(&run.key);
                let hits = view::hits(tally.hits(&run));
                Ok(match run.splits.get(tally.position(&run)) {
                    Some(split) => format!("{hits} · {}", split.name),
                    None => format!("{hits} · {} is done", run.name),
                })
            });
        let (text, is_error) = match &answer {
            Ok(text) => (text, false),
            Err(text) => (text, true),
        };
        if is_error {
            self.set_status(text.clone(), true);
        }
        if self.hits.preferences.on_screen || is_error {
            self.show_osd(text.clone(), is_error, cx);
        }
        answer
    }

    pub(super) fn hits_action(
        &mut self,
        action: HitsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use saves::Prompt;
        match action {
            HitsAction::Do(change) => {
                if let Some(run) = self.hit_run().cloned() {
                    self.change_run(&run, change, cx);
                }
            }
            HitsAction::Step(step) => {
                if let Some(run) = self.hit_run().cloned() {
                    self.change_run(&run, Quick::Step(step), cx);
                }
            }
            HitsAction::Show(run) => self.count_run(&run, cx),
            HitsAction::FindRun => {
                let items = (self.saves.runs.of(game_id(self.context().game)))
                    .map(|run| PickItem {
                        title: run.name.clone(),
                        detail: view::splits(run.splits.len()),
                        action: Action::Hits(HitsAction::Show(run.key.clone())),
                        game: None,
                    })
                    .collect();
                self.open_picker(items, "Find a run…", window, cx);
            }
            HitsAction::NewRun => self.ask_for_hits(Prompt::NewRun, "", window, cx),
            HitsAction::ImportSplits => {
                self.saves.for_hits = true;
                self.import_splits(cx);
            }
            HitsAction::Rename(key) => {
                if let Some(name) = self.saves.runs.get(&key).map(|run| run.name.clone()) {
                    self.ask_for_hits(Prompt::RenameRun(key), &name, window, cx);
                }
            }
            HitsAction::Delete(key) => {
                self.ask_for_hits(Prompt::DeleteRun(key), "", window, cx);
            }
            HitsAction::EditSplits(is_editing) => {
                self.finish_splits(cx);
                self.hits.editing = is_editing;
                if !is_editing {
                    window.focus(&self.ui.focus, cx);
                }
            }
            HitsAction::Select(split) => self.hits.selected = split,
            HitsAction::Preferences(preferences) => match preferences.save() {
                Ok(()) => {
                    self.hits.preferences = preferences;
                    self.ask_to_count();
                }
                Err(error) => self.set_status(format!("Save hit settings: {error:#}"), true),
            },
        }
        cx.notify();
    }
}
