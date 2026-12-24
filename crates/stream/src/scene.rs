use serde::Serialize;
use veyveytool_hits::Tally;
use veyveytool_runs::Run;

/// What a page shows. It's all of it: a page never needs an earlier one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    /// The game's name.
    pub game: String,
    pub run: String,
    /// Attempts before this one.
    pub attempts: u32,
    pub splits: Vec<Row>,
    /// The index of the current split; the number of splits when it's done.
    pub at: usize,
    pub hits: u32,
    pub best_hits: Option<u32>,
    /// Hits minus the best attempt's in the splits so far.
    pub ahead_by: Option<i64>,
    /// The index of the farthest split reached without a hit.
    pub farthest: Option<usize>,
    pub time_ms: u64,
    pub best_time_ms: u64,
    /// Whether time passes.
    pub is_running: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// All of them, also those on the way.
    pub hits: u32,
    pub way: u32,
    pub best: Option<u32>,
    pub is_done: bool,
    pub ms: u64,
    pub best_ms: u64,
    pub gold_ms: u64,
}

impl Scene {
    pub fn of(game: &str, run: &Run, tally: &Tally, is_running: bool) -> Self {
        let at = tally.position(run);
        let row = |(index, split): (usize, &veyveytool_runs::Split)| {
            let (mark, best) = (tally.mark(&split.key), tally.best_mark(&split.key));
            Row {
                name: split.name.clone(),
                group: split.group.clone(),
                hits: mark.total(),
                way: mark.way,
                best: best.map(|best| best.total()),
                is_done: index < at || tally.now.ahead.contains(&split.key),
                ms: mark.ms,
                best_ms: best.map_or(0, |best| best.ms),
                gold_ms: tally.gold.get(&split.key).copied().unwrap_or(0),
            }
        };
        Self {
            game: game.into(),
            run: run.name.clone(),
            attempts: tally.attempts,
            splits: run.splits.iter().enumerate().map(row).collect(),
            at,
            hits: tally.hits(run),
            best_hits: tally.best_hits(run),
            ahead_by: tally.ahead_by(run),
            farthest: tally.farthest(run),
            time_ms: tally.now.time_ms,
            best_time_ms: tally.best.as_ref().map_or(0, |best| best.time_ms),
            is_running,
        }
    }

    pub fn is_done(&self) -> bool {
        !self.splits.is_empty() && self.at >= self.splits.len()
    }
}
