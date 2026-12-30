//! The Hits tab: the splits of a run with the hits in each, counted by the
//! game, keys or clicks.
mod details;
mod import;
mod look;
mod overlay;
mod picker;
mod sending;
mod sidebar;
mod timer;
mod view;
mod wheel;

use super::*;
use std::{
    rc::Rc,
    time::{Duration, SystemTime},
};
use veyveytool_core::{
    hits::{Counting, Kept, Preferences},
    route::game_id,
};
use veyveytool_hits::{Board, Look, Quick, Seen, Step, TimerAction, To, Watcher};
use veyveytool_runs::Run;

pub(super) use {
    details::SplitEdit,
    look::LookEdit,
    overlay::OverlayEdit,
    picker::{PickerAction, game_name},
    view::clock,
    wheel::{Swatch, WheelEdit},
};

/// The time that was played is stored this often while nothing else happens.
const KEEP_TIME: Duration = Duration::from_secs(30);
/// How many runs are remembered as the last ones.
const RECENT: usize = 20;

#[derive(Clone, Debug)]
pub(super) enum HitsAction {
    Do(Quick),
    Step(Step),
    /// Ask which attempt this is.
    AskAttempts,
    /// Ask where hits are sent.
    AskAddress,
    /// Ask who the sent hits are from.
    AskUser,
    /// Count in this run.
    Show(String),
    Runs(PickerAction),
    NewRun,
    ImportSplits,
    /// Look for other hit counters on this computer.
    FindCounters,
    /// Take over what one of those has, or only one of its runs.
    Import(import::Source, Option<usize>),
    Rename(String),
    Duplicate(String),
    Delete(String),
    /// Copy a run as a code for others, maybe with the notes on its splits.
    Share(String, bool),
    /// Add a run someone shared.
    AddShared(Rc<Run>),
    Star(String),
    /// Fold an area away, or show it again, by its first split.
    Fold(String),
    FoldAll(bool),
    /// Open what is beside the splits, or close it.
    Side(Option<Side>),
    Look(LookEdit),
    Overlay(OverlayEdit),
    Wheel(WheelEdit),
    EditSplits(bool),
    /// Tie the selected split to other things.
    Split(SplitEdit),
    /// Do it to this split of a run.
    SplitOf(Box<(String, String, SplitEdit)>),
    /// Show this split of a run.
    OpenSplit(String, String),
    /// Show the details of this split, or none.
    Select(Option<String>),
    Preferences(Preferences),
}

/// What is beside the splits, instead of a split's details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Look,
    Overlay,
}

pub(super) struct Hits {
    pub(super) board: Board,
    pub(super) kept: Kept,
    /// Id of the game whose run is shown, if that's not the open one's.
    game: Option<String>,
    attached: Option<Game>,
    pub(super) look: Look,
    side: Option<Side>,
    pub(super) overlay: overlay::Overlay,
    sending: sending::Sending,
    wheel: Option<wheel::Wheel>,
    pub(super) picker: Option<picker::Picker>,
    pub(super) preferences: Preferences,
    watcher: Watcher,
    pub(super) timer: Option<timer::Timer>,
    /// The game and attachment that was asked to count, or not to.
    asked: Option<(Game, u64, bool)>,
    /// The splits are shown as text.
    pub(super) editing: bool,
    /// The split whose details are shown.
    selected: Option<String>,
    note: Option<details::SplitNote>,
    /// How big the tab or its pane is.
    room: Rc<std::cell::Cell<gpui::Size<Pixels>>>,
    started: Instant,
    stored: Instant,
}

impl Default for Hits {
    fn default() -> Self {
        Self {
            board: Board::default(),
            kept: Kept::default(),
            game: None,
            attached: None,
            look: Look::default(),
            side: None,
            overlay: overlay::Overlay::default(),
            sending: sending::Sending::default(),
            wheel: None,
            picker: None,
            preferences: Preferences::default(),
            watcher: Watcher::default(),
            timer: None,
            asked: None,
            editing: false,
            selected: None,
            note: None,
            room: Rc::default(),
            started: Instant::now(),
            stored: Instant::now(),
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
    pub(super) fn run_of(&self, game: &str) -> Option<&Run> {
        let run = self.saves.runs.get(self.hits.kept.runs.get(game)?)?;
        run.is_in(game).then_some(run)
    }

    /// Id of the game whose run is shown.
    pub(super) fn hits_game(&self) -> &str {
        (self.hits.game.as_deref()).unwrap_or_else(|| game_id(self.context().game))
    }

    /// The run that's shown.
    pub(super) fn hit_run(&self) -> Option<&Run> {
        self.run_of(self.hits_game())
    }

    /// Show this run and count in it from now on. The one before stays as it
    /// is.
    pub(super) fn count_run(&mut self, key: &str, cx: &mut Context<Self>) {
        let game = self.hits_game().to_owned();
        self.count_run_in(key, game, cx);
    }

    /// The same, for a run of any game in this one.
    fn count_run_in(&mut self, key: &str, game: String, cx: &mut Context<Self>) {
        self.finish_splits(cx);
        let Some(run) = self.saves.runs.get(key).cloned() else {
            return;
        };
        // Splits first, hits after.
        self.hits.editing = run.splits.is_empty();
        let open = game_id(self.context().game);
        let mut games = run.games();
        if games.is_empty() {
            games.push(&game);
        }
        let game = if games.contains(&open) {
            open
        } else {
            games[0]
        };
        let is_kept = game != open || !self.hits.preferences.follow_game;
        let (game, games) = (
            is_kept.then(|| game.to_owned()),
            games.into_iter().map(ToOwned::to_owned).collect::<Vec<_>>(),
        );
        self.hits.game = game;
        let kept = &mut self.hits.kept;
        for game in games {
            kept.runs.insert(game, key.to_owned());
        }
        kept.recent.retain(|recent| recent != key);
        kept.recent.insert(0, key.to_owned());
        kept.recent.truncate(RECENT);
        self.hits.selected = None;
        self.used(veyveytool_core::home::Thing::Run(key.to_owned()), cx);
        self.save_now(saver::SaveTarget::Session, cx);
        self.ask_to_count();
        self.show_split(ScrollStrategy::Center);
        self.feed_overlay();
    }

    /// Show another run: the next one of this game, or one by its name.
    fn switch_run(
        &mut self,
        game: String,
        to: &To,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let runs: Vec<_> = self.saves.runs.of(&game).collect();
        let by = |by: isize| {
            let at =
                (self.run_of(&game)).and_then(|open| runs.iter().position(|r| r.key == open.key));
            let at = at.map_or(0, |at| at as isize + by);
            runs.get(at.rem_euclid(runs.len().max(1) as isize) as usize)
                .copied()
        };
        let run = match to {
            To::Next => by(1),
            To::Previous => by(-1),
            To::Named(name) => (runs.iter().copied())
                .chain(&self.saves.runs.entries)
                .find(|run| run.key == *name || run.name.eq_ignore_ascii_case(name)),
        };
        let (key, name) = match (run, to) {
            (Some(run), _) => (run.key.clone(), run.name.clone()),
            (None, To::Named(name)) => return Err(format!("There's no run called {name}")),
            (None, _) => return Err("There are no runs yet".into()),
        };
        self.count_run_in(&key, game, cx);
        cx.notify();
        Ok(name)
    }

    /// The game's run is shown when it's attached.
    fn follow_game(&mut self) {
        let attached = (self.snapshot.game).filter(|_| self.snapshot.connection.is_some());
        if self.hits.attached != attached {
            self.hits.attached = attached;
            if attached.is_some() && self.hits.preferences.follow_game {
                self.hits.game = None;
            }
        }
    }

    /// A run was deleted.
    pub(super) fn forget_run(&mut self, key: &str, cx: &mut Context<Self>) {
        self.hits.board.remove(key);
        let kept = &mut self.hits.kept;
        kept.runs.retain(|_, run| run != key);
        kept.recent.retain(|run| run != key);
        kept.starred.remove(key);
        self.save_now(saver::SaveTarget::Tallies, cx);
        self.save_now(saver::SaveTarget::Session, cx);
    }

    /// Have the attached game counted as long as there's a run for it.
    fn ask_to_count(&mut self) {
        let attached = (self.snapshot.game)
            .filter(|_| self.snapshot.connection.is_some() && self.mock.is_none());
        let Some(game) = attached else {
            self.hits.asked = None;
            return;
        };
        let rules = self.hits.preferences;
        let is_wanted = (rules.hits || rules.splits || rules.new_game)
            && (self.run_of(game_id(game))).is_some_and(|run| !run.splits.is_empty());
        let attachment = self.snapshot.hits.attachment;
        let ask = (game, attachment, is_wanted);
        // Nothing is put into a game unasked, so there's nothing to take out.
        let is_new = self
            .hits
            .asked
            .is_none_or(|(_, last, _)| last != attachment);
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
        self.follow_game();
        self.ask_to_count();
        self.take_in_hits(cx);
        self.tell_sending_problem(cx);
        self.feed_overlay();
    }

    fn take_in_hits(&mut self, cx: &mut Context<Self>) {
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
        if hits.preferences.paused {
            return;
        }
        let is_later = hits.board.add_time(&run, played);
        let mut is_changed = false;
        for step in steps {
            let is_hit = matches!(step, Step::Hit(..));
            let is_applied = hits.board.apply(&run, step, now_ms());
            is_changed |= is_applied;
            if is_hit && is_applied {
                hits.sending.send(game, &run, hits.board.get(&run.key));
            }
        }
        if is_changed {
            self.hits_changed(cx);
        } else if is_later {
            if self.hits.stored.elapsed() >= KEEP_TIME {
                self.hits.stored = Instant::now();
                self.save_now(saver::SaveTarget::Tallies, cx);
            } else {
                self.mark_unsaved(saver::SaveTarget::Tallies);
            }
        }
    }

    pub(in crate::app) fn set_hit_preferences(
        &mut self,
        preferences: Preferences,
        cx: &mut Context<Self>,
    ) {
        match preferences.save() {
            Ok(()) => {
                self.hits.preferences = preferences;
                self.ask_to_count();
            }
            Err(error) => self.set_status(format!("Save hit settings: {error:#}"), true),
        }
        cx.notify();
    }

    /// The game's hits, splits and time count again, or for now they don't.
    fn pause_hits(&mut self, cx: &mut Context<Self>) -> &'static str {
        let mut to = self.hits.preferences;
        to.paused = !to.paused;
        self.set_hit_preferences(to, cx);
        if to.paused {
            "Counting paused"
        } else {
            "Counting again"
        }
    }

    /// Which attempt of a run this is, as typed.
    pub(super) fn set_attempt(&mut self, run: &str, text: &str, cx: &mut Context<Self>) {
        if let Some(run) = self.saves.runs.get(run).cloned()
            && let Ok(attempt) = text.trim().parse::<u32>()
        {
            let step = Step::Attempts(attempt.saturating_sub(1));
            self.change_run(&run, Quick::Step(step), cx);
        }
    }

    /// Keep a new run and count in it.
    pub(super) fn add_run(&mut self, run: Run, cx: &mut Context<Self>) {
        let key = run.key.clone();
        self.saves.runs.entries.push(run);
        self.save_now(saver::SaveTarget::Runs, cx);
        self.count_run(&key, cx);
    }

    fn hits_changed(&mut self, cx: &mut Context<Self>) {
        self.hits.stored = Instant::now();
        self.save_now(saver::SaveTarget::Tallies, cx);
        self.show_split(ScrollStrategy::Center);
        self.feed_overlay();
        self.fill_panel(cx);
        #[cfg(feature = "lua")]
        self.tell_lua(cx);
        cx.notify();
    }

    /// Do something to a run; `false` if that changed nothing.
    pub(super) fn change_run(&mut self, run: &Run, change: Quick, cx: &mut Context<Self>) -> bool {
        let is_changed = match change {
            Quick::Step(step) => self.hits.board.apply(run, step, now_ms()),
            Quick::Undo => self.hits.board.undo(run),
            Quick::Pause | Quick::Timer(_) | Quick::Run(_) => false,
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
        let game = game.unwrap_or_else(|| self.hits_game().to_owned());
        let answer = Quick::parse(value.unwrap_or_default())
            .map_err(|error| format!("{error:#}"))
            .and_then(|change| {
                match &change {
                    Quick::Run(to) => return self.switch_run(game.clone(), to, cx),
                    Quick::Pause => return Ok(self.pause_hits(cx).into()),
                    _ => {}
                }
                let run = (self.run_of(&game).cloned())
                    .ok_or_else(|| "Choose a run in the Hits tab first".to_owned())?;
                if run.splits.is_empty() {
                    return Err(format!("{} has no splits yet", run.name));
                }
                if let Quick::Timer(action) = change {
                    return (self.switch_timer(&run, action, cx))
                        .map(Into::into)
                        .map_err(Into::into);
                }
                let is_undo = change == Quick::Undo;
                if !self.change_run(&run, change, cx) {
                    return Ok(if is_undo {
                        "Nothing to undo".into()
                    } else {
                        "Nothing to change".into()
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
            self.show_osd("hits", text.clone(), is_error, cx);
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
        if matches!(
            action,
            HitsAction::NewRun
                | HitsAction::ImportSplits
                | HitsAction::Rename(_)
                | HitsAction::Duplicate(_)
                | HitsAction::Delete(_)
        ) {
            self.hits.picker = None;
        }
        match action {
            HitsAction::Do(Quick::Pause) => {
                self.pause_hits(cx);
            }
            HitsAction::Do(Quick::Timer(action)) => {
                if let Some(run) = self.hit_run().cloned()
                    && let Err(error) = self.switch_timer(&run, action, cx)
                {
                    self.set_status(error.into(), true);
                }
            }
            HitsAction::AskAttempts => {
                if let Some(run) = self.hit_run() {
                    let attempt = self.hits.board.get(&run.key).attempts.saturating_add(1);
                    let prompt = Prompt::Attempt(run.key.clone());
                    self.ask_for_hits(prompt, &attempt.to_string(), window, cx);
                }
            }
            HitsAction::AskAddress => {
                let address = self.hits.sending.settings.address.clone();
                self.ask_for_hits(Prompt::HitAddress, &address, window, cx);
            }
            HitsAction::AskUser => {
                let user = self.hits.sending.settings.user.clone();
                self.ask_for_hits(Prompt::HitUser, &user, window, cx);
            }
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
            HitsAction::Runs(action) => self.picker_action(action, window, cx),
            HitsAction::NewRun => self.ask_for_hits(Prompt::NewRun, "", window, cx),
            HitsAction::ImportSplits => {
                self.saves.for_hits = true;
                self.import_splits(cx);
            }
            HitsAction::FindCounters => self.find_counters(cx),
            HitsAction::Import(found, run) => self.import_counter(&found, run, cx),
            HitsAction::Rename(key) => {
                if let Some(name) = self.saves.runs.get(&key).map(|run| run.name.clone()) {
                    self.ask_for_hits(Prompt::RenameRun(key), &name, window, cx);
                }
            }
            HitsAction::Duplicate(key) => {
                let copy =
                    (self.saves.runs.get(&key)).map(|run| run.copy(format!("{} (copy)", run.name)));
                if let Some(copy) = copy {
                    self.add_run(copy, cx);
                }
            }
            HitsAction::Share(key, with_notes) => self.share_run(&key, with_notes, cx),
            HitsAction::AddShared(run) => {
                self.set_status(format!("Added {}", run.name), false);
                self.add_run(run.copy(run.name.clone()), cx);
            }
            HitsAction::Star(key) => {
                let starred = &mut self.hits.kept.starred;
                if !starred.remove(&key) {
                    starred.insert(key);
                }
                self.save_now(saver::SaveTarget::Session, cx);
            }
            HitsAction::Fold(split) => {
                let folded = &mut self.hits.kept.folded;
                if !folded.remove(&split) {
                    folded.insert(split);
                }
                self.save_now(saver::SaveTarget::Session, cx);
            }
            HitsAction::FoldAll(is_folded) => {
                if let Some(run) = self.hit_run().cloned() {
                    let splits = run.splits.iter().map(|split| &split.key);
                    if is_folded {
                        self.hits.kept.folded.extend(splits.cloned());
                    } else {
                        for split in splits {
                            self.hits.kept.folded.remove(split);
                        }
                    }
                    self.show_split(ScrollStrategy::Center);
                    self.save_now(saver::SaveTarget::Session, cx);
                }
            }
            HitsAction::Side(side) => {
                self.hits.side = side;
                self.hits.wheel = None;
                if side == Some(Side::Overlay) {
                    self.read_designs();
                }
            }
            HitsAction::Look(edit) => self.edit_look(edit, cx),
            HitsAction::Overlay(edit) => self.edit_overlay(edit, window, cx),
            HitsAction::Wheel(edit) => self.edit_wheel(edit, window, cx),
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
            HitsAction::Split(edit) => self.edit_split(edit, window, cx),
            HitsAction::SplitOf(edit) => {
                let (run, split, edit) = *edit;
                self.edit_split_of(&run, &split, edit, window, cx);
            }
            HitsAction::OpenSplit(run, split) => self.open_split(&run, split, cx),
            HitsAction::Select(split) => self.hits.selected = split,
            HitsAction::Preferences(preferences) => self.set_hit_preferences(preferences, cx),
        }
        self.feed_overlay();
        cx.notify();
    }
}
