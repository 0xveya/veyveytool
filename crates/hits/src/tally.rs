use crate::Step;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};
use veyveytool_runs::Run;

/// How many attempts are remembered per run.
pub const PAST_LIMIT: usize = 500;

/// What kind of hit is meant. Most only count hits; some keep those on the way
/// to a boss apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hit {
    #[default]
    Any,
    OnTheWay,
}

/// What happened in one split.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hits: u32,
    /// Hits on the way, which aren't in `hits`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub way: u32,
    #[serde(default, skip_serializing_if = "is_none")]
    pub ms: u64,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

fn is_none(ms: &u64) -> bool {
    *ms == 0
}

impl Mark {
    pub fn total(&self) -> u32 {
        self.hits.saturating_add(self.way)
    }
}

/// One go at a run. Splits are named by their keys, so that a run can be
/// edited in the middle of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, Mark>,
    /// The split it's at; the first one if there's none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub at: String,
    /// Splits that were done before it was their turn.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ahead: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub time_ms: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_done: bool,
}

impl Attempt {
    const EMPTY: Self = Self {
        marks: BTreeMap::new(),
        at: String::new(),
        ahead: BTreeSet::new(),
        time_ms: 0,
        is_done: false,
    };

    /// Whether nothing has happened in it.
    pub fn is_fresh(&self, run: &Run) -> bool {
        !self.is_done
            && self.ahead.is_empty()
            && self.marks.values().all(|mark| mark.total() == 0)
            && run.position(&self.at).unwrap_or(0) == 0
    }

    /// Goes on with the next split that's still there if its own isn't
    /// anymore.
    pub(crate) fn edited(&mut self, before: &Run, after: &Run) {
        self.ahead.retain(|split| after.split(split).is_some());
        if after.position(&self.at).is_some() {
            return;
        }
        let from = before.position(&self.at).unwrap_or(0);
        let next =
            (before.splits.iter().skip(from)).find(|split| after.split(&split.key).is_some());
        self.at = match next.or(after.splits.last()) {
            Some(split) if from > 0 => split.key.clone(),
            _ => String::new(),
        };
    }
}

/// The attempt to compare with. It has a mark for every split it got to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Best {
    #[serde(default)]
    pub marks: BTreeMap<String, Mark>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub time_ms: u64,
}

/// What is left of an attempt that's over.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Past {
    /// Unix time in milliseconds.
    pub ended_ms: u64,
    pub hits: u32,
    #[serde(default, skip_serializing_if = "is_none")]
    pub time_ms: u64,
    /// How many splits were done, of how many.
    pub done: u32,
    pub of: u32,
    /// The split it ended in, empty if it was finished.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub at: String,
    /// The split of the first hit.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub first_hit: String,
}

/// Everything counted for a run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    /// Attempts before this one.
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub now: Attempt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best: Option<Best>,
    /// The shortest time for each split.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gold: BTreeMap<String, u64>,
    /// The farthest split reached without a hit.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub farthest: String,
    /// Oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub past: Vec<Past>,
}

impl Tally {
    pub(crate) const EMPTY: Self = Self {
        attempts: 0,
        now: Attempt::EMPTY,
        best: None,
        gold: BTreeMap::new(),
        farthest: String::new(),
        past: Vec::new(),
    };

    /// Whether nothing was ever counted.
    pub fn is_unused(&self, run: &Run) -> bool {
        self.attempts == 0
            && self.now.is_fresh(run)
            && self.now.time_ms == 0
            && self.best_hits(run).is_none_or(|hits| hits == 0)
            && self.gold.is_empty()
            && self.past.is_empty()
    }

    /// The index of the current split; the number of splits when it's done.
    pub fn position(&self, run: &Run) -> usize {
        if self.now.is_done {
            return run.splits.len();
        }
        run.position(&self.now.at).unwrap_or(0)
    }

    /// The split a manual hit would change, including after the finish.
    pub fn hit_split(&self, run: &Run) -> Option<usize> {
        Some(self.position(run).min(run.splits.len().checked_sub(1)?))
    }

    pub fn mark(&self, split: &str) -> Mark {
        self.now.marks.get(split).copied().unwrap_or_default()
    }

    /// The best attempt's, if there is one and it had this split.
    pub fn best_mark(&self, split: &str) -> Option<Mark> {
        self.best.as_ref()?.marks.get(split).copied()
    }

    /// Hits in this attempt, in the splits the run has now.
    pub fn hits(&self, run: &Run) -> u32 {
        sum(run, |key| self.mark(key).total())
    }

    /// The best attempt's hits in the splits the run has now, if there is one.
    pub fn best_hits(&self, run: &Run) -> Option<u32> {
        self.best.as_ref()?;
        Some(sum(run, |key| {
            self.best_mark(key).map_or(0, |mark| mark.total())
        }))
    }

    /// The best attempt's hits up to the current split.
    pub fn best_hits_here(&self, run: &Run) -> Option<u32> {
        self.best.as_ref()?;
        let so_far = run.splits.iter().take(self.position(run) + 1);
        Some(
            so_far
                .filter_map(|split| self.best_mark(&split.key))
                .fold(0, |sum, mark| sum.saturating_add(mark.total())),
        )
    }

    /// What was counted in the splits from one index up to another.
    pub fn area(&self, run: &Run, from: usize, to: usize) -> crate::Area {
        let splits = run.splits.get(from..to).unwrap_or_default();
        let best = (splits.iter()).filter_map(|split| self.best_mark(&split.key));
        crate::Area {
            from,
            to,
            hits: (splits.iter()).fold(0, |sum, split| {
                sum.saturating_add(self.mark(&split.key).total())
            }),
            best: best.map(|mark| mark.total()).reduce(u32::saturating_add),
        }
    }

    /// Whether the best attempt has every split of the run. One that was
    /// saved halfway or before the run was edited doesn't.
    pub fn is_best_whole(&self, run: &Run) -> bool {
        (run.splits.iter()).all(|split| self.best_mark(&split.key).is_some())
    }

    /// Hits so far minus the best attempt's in the splits both have been in.
    pub fn ahead_by(&self, run: &Run) -> Option<i64> {
        self.best.as_ref()?;
        let here = if self.now.is_done {
            run.splits.len()
        } else {
            self.position(run) + 1
        };
        Some((run.splits.iter().take(here)).fold(0, |sum, split| {
            let best = self.best_mark(&split.key);
            sum + best.map_or(0, |best| {
                i64::from(self.mark(&split.key).total()) - i64::from(best.total())
            })
        }))
    }

    /// The index of the farthest split reached without a hit.
    pub fn farthest(&self, run: &Run) -> Option<usize> {
        run.position(&self.farthest)
    }

    pub(crate) fn apply(&mut self, run: &Run, step: Step, now_ms: u64) {
        if run.splits.is_empty() {
            return;
        }
        match step {
            Step::Hit(kind, by) => {
                if let Some(at) = self.hit_split(run) {
                    self.hit(&run.splits[at].key, kind, by);
                }
            }
            Step::HitIn(split, kind, by) => {
                if let Some(split) = run.splits.get(split) {
                    self.hit(&split.key, kind, by);
                }
            }
            Step::Clear(split) => {
                let mark =
                    (run.splits.get(split)).and_then(|split| self.now.marks.get_mut(&split.key));
                if let Some(mark) = mark {
                    (mark.hits, mark.way) = (0, 0);
                }
            }
            Step::Next => self.go(run, self.after(run, self.position(run))),
            Step::Previous => {
                let before = (run.splits.iter().take(self.position(run)))
                    .rposition(|split| !self.now.ahead.contains(&split.key));
                if let Some(before) = before {
                    self.go(run, before);
                }
            }
            Step::Go(to) => {
                if let Some(split) = run.splits.get(to) {
                    self.now.ahead.remove(&split.key);
                }
                self.go(run, to);
            }
            Step::Done(split) => self.done(run, split),
            Step::Reset => self.reset(run, now_ms),
            Step::SaveBest => self.save_best(run),
            Step::Best(split, by) => {
                if let Some(split) = run.splits.get(split) {
                    self.change_best(&split.key, by);
                }
            }
            Step::ForgetBest => {
                self.best = None;
                self.gold.clear();
                self.farthest.clear();
                return;
            }
            Step::Farthest(split) => {
                let split = split.and_then(|split| run.splits.get(split));
                self.farthest = split.map(|split| split.key.clone()).unwrap_or_default();
                return;
            }
            Step::Attempts(attempts) => self.attempts = attempts,
        }
        if self.hits(run) == 0 {
            let at = self.position(run).min(run.splits.len() - 1);
            if self.farthest(run).is_none_or(|farthest| farthest < at) && !self.now.is_fresh(run) {
                self.farthest.clone_from(&run.splits[at].key);
            }
        }
    }

    /// Adds hits to a split, or takes some away.
    pub(crate) fn hit(&mut self, split: &str, kind: Hit, by: i32) {
        let mut mark = self.mark(split);
        let count = match kind {
            Hit::Any => &mut mark.hits,
            Hit::OnTheWay => &mut mark.way,
        };
        *count = count.saturating_add_signed(by);
        if mark == Mark::default() {
            self.now.marks.remove(split);
        } else {
            self.now.marks.insert(split.to_owned(), mark);
        }
    }

    pub(crate) fn go(&mut self, run: &Run, to: usize) {
        let from = self.position(run);
        if to >= run.splits.len() {
            if !self.now.is_done {
                self.now.is_done = true;
                self.finish(run);
            }
            return;
        }
        self.now.is_done = false;
        if to != from {
            self.now.at.clone_from(&run.splits[to].key);
        }
    }

    /// The next split after this one that wasn't done early.
    fn after(&self, run: &Run, split: usize) -> usize {
        let next = (run.splits.iter().skip(split + 1))
            .position(|split| !self.now.ahead.contains(&split.key));
        next.map_or(run.splits.len(), |next| split + 1 + next)
    }

    /// A split is over, whether it was its turn or not.
    fn done(&mut self, run: &Run, split: usize) {
        let at = self.position(run);
        let (Some(passed), Some(over)) = (run.splits.get(at..split), run.splits.get(split)) else {
            return;
        };
        // Those before it that nothing tells the end of must be over as well.
        if passed.iter().any(|split| split.flag.is_some()) {
            self.now.ahead.insert(over.key.clone());
            return;
        }
        self.go(run, self.after(run, split));
    }

    /// The last split is done. An attempt that's better than the best is the
    /// best from now on.
    fn finish(&mut self, run: &Run) {
        for split in &run.splits {
            let ms = self.mark(&split.key).ms;
            if ms > 0 {
                let gold = self.gold.entry(split.key.clone()).or_insert(ms);
                *gold = ms.min(*gold);
            }
        }
        let is_better = match &self.best {
            None => true,
            Some(best) => {
                // In the splits both have, as the run may have been edited.
                let both = |key: &str| best.marks.contains_key(key);
                let hits = sum(
                    run,
                    |key| {
                        if both(key) { self.mark(key).total() } else { 0 }
                    },
                );
                let is_faster =
                    self.now.time_ms > 0 && (best.time_ms == 0 || self.now.time_ms < best.time_ms);
                match hits.cmp(&self.best_hits(run).unwrap_or(0)) {
                    Ordering::Less => true,
                    Ordering::Equal => is_faster || !self.is_best_whole(run),
                    Ordering::Greater => false,
                }
            }
        };
        if is_better {
            self.save_best(run);
        }
    }

    /// Splits this attempt hasn't been in keep what the best one had.
    fn save_best(&mut self, run: &Run) {
        let here = self.position(run);
        let old = self.best.take().unwrap_or_default().marks;
        let marks: BTreeMap<_, _> = (run.splits.iter().enumerate())
            .filter_map(|(at, split)| {
                let is_known = at <= here || self.now.ahead.contains(&split.key);
                let mark = if is_known {
                    self.mark(&split.key)
                } else {
                    *old.get(&split.key)?
                };
                Some((split.key.clone(), mark))
            })
            .collect();
        self.best = Some(Best {
            time_ms: marks.values().map(|mark| mark.ms).sum(),
            marks,
        });
    }

    /// A split of the best attempt with more hits than it has, or fewer.
    fn change_best(&mut self, split: &str, by: i32) {
        let marks = &mut self.best.get_or_insert_default().marks;
        let mark = marks.entry(split.to_owned()).or_default();
        // Hits on the way go once there are no others left.
        let hits = mark.hits.saturating_add_signed(by);
        let more = by.saturating_add_unsigned(mark.hits).min(0);
        mark.way = mark.way.saturating_add_signed(more);
        mark.hits = hits;
    }

    fn reset(&mut self, run: &Run, now_ms: u64) {
        if self.now.is_fresh(run) {
            self.now = Attempt::default();
            return;
        }
        let done = self.position(run);
        let name = |split: Option<&veyveytool_runs::Split>| {
            split.map(|split| split.name.clone()).unwrap_or_default()
        };
        let first_hit = (run.splits.iter()).find(|split| self.mark(&split.key).total() > 0);
        self.past.push(Past {
            ended_ms: now_ms,
            hits: self.hits(run),
            time_ms: self.now.time_ms,
            done: done as u32,
            of: run.splits.len() as u32,
            at: name(run.splits.get(done)),
            first_hit: name(first_hit),
        });
        let old = self.past.len().saturating_sub(PAST_LIMIT);
        self.past.drain(..old);
        self.attempts = self.attempts.saturating_add(1);
        self.now = Attempt::default();
    }

    pub(crate) fn add_time(&mut self, run: &Run, ms: u64) -> bool {
        if self.now.is_done {
            return false;
        }
        self.keep_time(run, ms);
        true
    }

    /// Adds time to the current split, the last one if it's done.
    pub(crate) fn keep_time(&mut self, run: &Run, ms: u64) {
        let split = &run.splits[self.position(run).min(run.splits.len() - 1)].key;
        self.now.marks.entry(split.clone()).or_default().ms += ms;
        self.now.time_ms += ms;
    }
}

fn sum(run: &Run, hits: impl Fn(&str) -> u32) -> u32 {
    (run.splits.iter()).fold(0, |sum, split| sum.saturating_add(hits(&split.key)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> Run {
        Run::new("Any%", ["Asylum", "Gargoyles", "Gwyn"].map(str::to_owned))
    }

    fn after(run: &Run, steps: &[Step]) -> Tally {
        let mut tally = Tally::default();
        for step in steps {
            tally.apply(run, *step, 7);
        }
        tally
    }

    const HIT: Step = Step::Hit(Hit::Any, 1);

    #[test]
    fn the_best_can_be_changed_and_forgotten() {
        let run = run();
        let done = [HIT, Step::Hit(Hit::OnTheWay, 1), Step::Next, Step::SaveBest];
        let mut tally = after(&run, &done);
        assert_eq!(tally.best_hits(&run), Some(2));
        for (by, hits) in [(-1, 1), (-1, 0), (-1, 0), (3, 3)] {
            tally.apply(&run, Step::Best(0, by), 0);
            assert_eq!(tally.best_hits(&run), Some(hits));
        }
        tally.apply(&run, Step::ForgetBest, 0);
        assert!(tally.best.is_none() && tally.gold.is_empty() && tally.farthest.is_empty());
        // One that never was written down before.
        tally.apply(&run, Step::Best(2, 4), 0);
        assert_eq!(tally.best_hits(&run), Some(4));
        tally.apply(&run, Step::Attempts(66), 0);
        assert_eq!((tally.attempts, tally.hits(&run)), (66, 2));
    }

    #[test]
    fn hits_go_to_the_split_it_is_at() {
        let run = run();
        let tally = after(
            &run,
            &[HIT, Step::Next, HIT, HIT, Step::Hit(Hit::OnTheWay, 1)],
        );
        let mark = |at: usize| tally.mark(&run.splits[at].key);
        assert_eq!((mark(0).hits, mark(1).hits, mark(1).way), (1, 2, 1));
        assert_eq!((tally.position(&run), tally.hits(&run)), (1, 4));
    }

    #[test]
    fn the_first_finished_attempt_is_the_best_until_a_better_one() {
        let run = run();
        let finish = [Step::Next; 3];
        let mut tally = after(&run, &[HIT, HIT]);
        for step in finish {
            tally.apply(&run, step, 0);
        }
        assert!(tally.now.is_done);
        assert_eq!(tally.best_hits(&run), Some(2));
        // Counted late, and it's not the best's.
        tally.apply(&run, HIT, 0);
        assert_eq!((tally.hits(&run), tally.best_hits(&run)), (3, Some(2)));
        tally.apply(&run, Step::Reset, 0);
        for step in [HIT, HIT, HIT] {
            tally.apply(&run, step, 0);
        }
        for step in finish {
            tally.apply(&run, step, 0);
        }
        assert_eq!(tally.best_hits(&run), Some(2));
        tally.apply(&run, Step::Reset, 0);
        for step in finish {
            tally.apply(&run, step, 0);
        }
        assert_eq!(tally.best_hits(&run), Some(0));
        assert_eq!(tally.attempts, 2);
    }

    #[test]
    fn a_reset_remembers_how_it_went_unless_nothing_happened() {
        let run = run();
        let mut tally = after(&run, &[Step::Reset]);
        assert_eq!((tally.attempts, tally.past.len()), (0, 0));
        for step in [Step::Next, HIT, Step::Reset] {
            tally.apply(&run, step, 7);
        }
        assert_eq!(tally.attempts, 1);
        let expected = Past {
            ended_ms: 7,
            hits: 1,
            time_ms: 0,
            done: 1,
            of: 3,
            at: "Gargoyles".into(),
            first_hit: "Gargoyles".into(),
        };
        assert_eq!(tally.past, [expected]);
        assert_eq!(tally.farthest(&run), Some(1));
    }

    #[test]
    fn the_hits_of_one_split_and_the_farthest_can_be_corrected() {
        let run = run();
        let way = Step::HitIn(1, Hit::OnTheWay, 2);
        let mut tally = after(&run, &[HIT, Step::Next, HIT, way]);
        tally.apply(&run, Step::Clear(1), 0);
        assert_eq!((tally.hits(&run), tally.position(&run)), (1, 1));
        assert_eq!(tally.mark(&run.splits[0].key).hits, 1);

        tally.apply(&run, Step::Farthest(Some(2)), 0);
        assert_eq!(tally.farthest(&run), Some(2));
        tally.apply(&run, Step::Farthest(None), 0);
        assert_eq!(tally.farthest(&run), None);
    }

    #[test]
    fn counts_stay_with_their_splits_when_the_run_is_edited() {
        let mut run = run();
        let tally = after(&run, &[HIT, Step::Next, HIT]);
        run.edit("Gargoyles\nTaurus\nAsylum\nGwyn");
        assert_eq!(tally.position(&run), 0);
        assert_eq!(tally.mark(&run.splits[2].key).hits, 1);
        // One that's gone doesn't count anymore.
        run.edit("Taurus\nAsylum\nGwyn");
        assert_eq!((tally.position(&run), tally.hits(&run)), (0, 1));
    }

    #[test]
    fn time_goes_to_the_current_split_and_golds_are_the_shortest() {
        let run = run();
        let mut tally = Tally::default();
        for ms in [100, 200, 300] {
            assert!(tally.add_time(&run, ms));
            tally.apply(&run, Step::Next, 0);
        }
        assert!(!tally.add_time(&run, 5));
        assert_eq!(tally.now.time_ms, 600);
        assert_eq!(tally.gold[&run.splits[2].key], 300);
        assert_eq!(tally.best.as_ref().unwrap().time_ms, 600);
        // Back from the end goes to the last split.
        tally.apply(&run, Step::Previous, 0);
        assert_eq!((tally.position(&run), tally.now.is_done), (2, false));
    }

    #[test]
    fn manual_corrections_only_affect_the_current_or_final_split() {
        let run = run();
        let mut tally = after(&run, &[HIT, Step::Next]);
        let current = |tally: &Tally| tally.mark(&run.splits[tally.hit_split(&run).unwrap()].key);
        assert_eq!(current(&tally).hits, 0);
        tally.apply(&run, Step::Previous, 0);
        assert_eq!(current(&tally).hits, 1);
        for step in [Step::Next, Step::Next, HIT, Step::Next] {
            tally.apply(&run, step, 0);
        }
        assert_eq!(current(&tally).hits, 1);
        tally.apply(&run, Step::Hit(Hit::Any, -1), 0);
        assert_eq!((current(&tally).hits, tally.hits(&run)), (0, 1));
    }

    #[test]
    fn a_split_done_early_is_passed_over_by_hand_too() {
        let mut run = run();
        run.splits[0].flag = Some(1);
        let mut tally = after(&run, &[Step::Done(1)]);
        assert_eq!(tally.position(&run), 0);
        tally.apply(&run, Step::Next, 0);
        assert_eq!(tally.position(&run), 2);
        tally.apply(&run, Step::Previous, 0);
        assert_eq!(tally.position(&run), 0);
        // Chosen on purpose, it's to be done again.
        tally.apply(&run, Step::Go(1), 0);
        tally.apply(&run, Step::Next, 0);
        tally.apply(&run, Step::Previous, 0);
        assert_eq!(tally.position(&run), 1);
        tally.apply(&run, Step::Done(3), 0);
        assert_eq!(tally.position(&run), 1);
    }

    #[test]
    fn a_split_the_best_never_had_is_not_one_without_hits() {
        let mut run = run();
        let mut tally = after(&run, &[HIT, Step::Next, HIT, Step::SaveBest]);
        assert_eq!(tally.best_mark(&run.splits[2].key), None);
        assert!(!tally.is_best_whole(&run));
        // The whole run is worth more than half of one, if it's no worse.
        for step in [Step::Next, HIT, Step::Next] {
            tally.apply(&run, step, 0);
        }
        assert!(tally.is_best_whole(&run));
        assert_eq!(tally.best_hits(&run), Some(3));
        // An added split doesn't make the old best unbeatable.
        run.edit("Asylum\nGargoyles\nSif\nGwyn");
        tally.apply(&run, Step::Reset, 0);
        let steps = [HIT, Step::Next, HIT, Step::Next, HIT, Step::Next, HIT, HIT];
        for step in steps {
            tally.apply(&run, step, 0);
        }
        assert_eq!(tally.ahead_by(&run), Some(1));
        tally.apply(&run, Step::Next, 0);
        assert_eq!(tally.best_hits(&run), Some(3));
        tally.apply(&run, Step::Reset, 0);
        let steps = [HIT, Step::Next, HIT, Step::Next, HIT, Step::Next, HIT];
        for step in steps {
            tally.apply(&run, step, 0);
        }
        tally.apply(&run, Step::Next, 0);
        assert_eq!(tally.best_hits(&run), Some(4));
    }

    #[test]
    fn a_best_saved_halfway_keeps_the_splits_still_to_come() {
        let run = run();
        let mut tally = Tally::default();
        for ms in [100, 200, 300] {
            tally.apply(&run, HIT, 0);
            tally.add_time(&run, ms);
            tally.apply(&run, Step::Next, 0);
        }
        tally.apply(&run, Step::Reset, 0);
        tally.apply(&run, Step::Next, 0);
        assert_eq!(tally.best_hits_here(&run), Some(2));
        tally.apply(&run, Step::SaveBest, 0);
        assert!(tally.is_best_whole(&run));
        assert_eq!(tally.best_hits(&run), Some(1));
        assert_eq!(tally.best.as_ref().unwrap().time_ms, 300);
    }

    #[test]
    fn a_run_without_splits_counts_nothing() {
        let run = Run::new("Empty", []);
        let tally = after(&run, &[HIT, Step::Next, Step::Reset, Step::SaveBest]);
        assert_eq!(tally, Tally::default());
    }
}
