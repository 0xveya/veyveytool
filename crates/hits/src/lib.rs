#![doc = include_str!("../README.md")]
pub mod import;
mod look;
mod quick;
mod tally;
mod watch;

use std::collections::BTreeMap;
use veyveytool_runs::Run;
pub use {
    look::{Area, Areas, Color, Column, Look, Paint, Total},
    quick::{Quick, TimerAction, To},
    tally::{Attempt, Best, Hit, Mark, PAST_LIMIT, Past, Tally},
    watch::{Rules, Seen, Step, Watcher},
};

/// How many steps can be undone.
const UNDO_LIMIT: usize = 50;

/// The tallies of all runs by the runs' keys, and what can be undone.
#[derive(Clone, Debug, Default)]
pub struct Board {
    tallies: BTreeMap<String, Tally>,
    undo: Vec<Undo>,
}

#[derive(Clone, Debug)]
struct Undo {
    run: String,
    before: Tally,
    /// The time goes back as well, as the attempt is another one.
    is_reset: bool,
}

impl Board {
    pub fn new(tallies: BTreeMap<String, Tally>) -> Self {
        Self {
            tallies,
            undo: Vec::new(),
        }
    }

    pub fn tallies(&self) -> &BTreeMap<String, Tally> {
        &self.tallies
    }

    /// The tally of a run, an empty one if nothing was counted yet.
    pub fn get(&self, run: &str) -> &Tally {
        static EMPTY: Tally = Tally::EMPTY;
        self.tallies.get(run).unwrap_or(&EMPTY)
    }

    /// Puts in what was imported, instead of what was there.
    pub fn set(&mut self, run: &str, tally: Tally) {
        self.undo.retain(|undo| undo.run != run);
        self.tallies.insert(run.to_owned(), tally);
    }

    pub fn remove(&mut self, run: &str) {
        self.undo.retain(|undo| undo.run != run);
        self.tallies.remove(run);
    }

    /// Does something to a run's tally, to be undone. Returns whether it
    /// changed anything.
    pub fn apply(&mut self, run: &Run, step: Step, now_ms: u64) -> bool {
        let before = self.get(&run.key).clone();
        let tally = self.tallies.entry(run.key.clone()).or_default();
        tally.apply(run, step, now_ms);
        if *tally == before {
            return false;
        }
        if self.undo.len() == UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.undo.push(Undo {
            run: run.key.clone(),
            before,
            is_reset: step == Step::Reset,
        });
        true
    }

    /// The splits of a run were edited. An attempt whose current split is gone
    /// is at the next one that is still there.
    pub fn edited(&mut self, before: &Run, after: &Run) {
        if let Some(tally) = self.tallies.get_mut(&after.key) {
            tally.now.edited(before, after);
        }
        for undo in self.undo.iter_mut().filter(|undo| undo.run == after.key) {
            undo.before.now.edited(before, after);
        }
    }

    /// Whether anything can be undone in this run.
    pub fn can_undo(&self, run: &str) -> bool {
        self.undo.iter().any(|undo| undo.run == run)
    }

    /// Takes back the last step in this run. The time since then stays, but in
    /// the split it's at again.
    pub fn undo(&mut self, run: &Run) -> bool {
        let Some(at) = self.undo.iter().rposition(|undo| undo.run == run.key) else {
            return false;
        };
        let undo = self.undo.remove(at);
        let mut before = undo.before;
        if !undo.is_reset && !run.splits.is_empty() {
            let time_ms = self.get(&run.key).now.time_ms;
            let since = time_ms.saturating_sub(before.now.time_ms);
            if since > 0 {
                before.keep_time(run, since);
            }
        }
        self.tallies.insert(run.key.clone(), before);
        true
    }

    /// Adds time to the current split of an attempt that is going on.
    pub fn add_time(&mut self, run: &Run, ms: u64) -> bool {
        if ms == 0 || run.splits.is_empty() {
            return false;
        }
        let tally = self.tallies.entry(run.key.clone()).or_default();
        tally.add_time(run, ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> Run {
        Run::new("Any%", ["Asylum", "Gargoyles", "Gwyn"].map(str::to_owned))
    }

    #[test]
    fn steps_are_undone_one_by_one_and_only_in_their_run() {
        let (mut board, a, b) = (Board::default(), run(), run());
        assert!(board.apply(&a, Step::Hit(Hit::Any, 1), 0));
        assert!(board.apply(&b, Step::Next, 0));
        assert!(board.apply(&a, Step::Next, 0));
        // Nothing to take away.
        assert!(!board.apply(&a, Step::Hit(Hit::Any, -1), 0));
        assert!(board.undo(&a));
        assert_eq!(board.get(&a.key).position(&a), 0);
        assert_eq!(board.get(&a.key).hits(&a), 1);
        assert!(board.undo(&a));
        assert!(!board.undo(&a));
        assert_eq!(board.get(&a.key).hits(&a), 0);
        assert_eq!(board.get(&b.key).position(&b), 1);
    }

    #[test]
    fn an_attempt_goes_on_at_the_next_split_when_its_own_is_removed() {
        let (mut board, mut run) = (Board::default(), run());
        board.apply(&run, Step::Next, 0);
        let before = run.clone();
        run.edit("Asylum\nGwyn");
        board.edited(&before, &run);
        assert_eq!(board.get(&run.key).position(&run), 1);
        let before = run.clone();
        run.edit("Asylum");
        board.edited(&before, &run);
        assert_eq!(board.get(&run.key).position(&run), 0);
        // Not back to one that's gone.
        board.apply(&run, Step::Hit(Hit::Any, 1), 0);
        while board.undo(&run) {}
        assert_eq!(board.get(&run.key).now.at, "");
    }

    #[test]
    fn time_goes_on_when_a_step_is_undone_but_a_reset_gives_it_back() {
        let (mut board, run) = (Board::default(), run());
        board.apply(&run, Step::Next, 0);
        board.add_time(&run, 500);
        board.undo(&run);
        assert_eq!(board.get(&run.key).now.time_ms, 500);
        assert_eq!(board.get(&run.key).mark(&run.splits[0].key).ms, 500);
        assert_eq!(board.get(&run.key).mark(&run.splits[1].key).ms, 0);
        board.apply(&run, Step::Reset, 0);
        assert_eq!(board.get(&run.key).now.time_ms, 0);
        board.add_time(&run, 20);
        board.undo(&run);
        assert_eq!(board.get(&run.key).now.time_ms, 500);
        assert_eq!(board.get(&run.key).attempts, 0);
    }
}
