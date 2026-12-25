//! Tells a web address about each hit of a run. What is sent is what
//! [AutoHitCounter](https://github.com/borgCode/AutoHitCounter) sends, so a
//! page or bot made for it works with ours too.
mod send;

pub use send::{Sender, check};

use serde::Serialize;
use veyveytool_hits::Tally;
use veyveytool_runs::Run;

/// One hit and how the run is after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Post {
    /// Who plays, as they call themselves there.
    pub user_id: String,
    pub game_name: String,
    /// The run's name.
    pub game_profile: String,
    pub split_name: String,
    pub split_hits: u32,
    pub total_hits: u32,
    /// In UTC, like `2026-12-25T13:00:00Z`.
    pub timestamp: String,
    /// Attempts before this one.
    pub attempt_count: u32,
    /// The best attempt's hits, nought without one.
    #[serde(rename = "SplitPB")]
    pub split_best: u32,
    #[serde(rename = "TotalPB")]
    pub total_best: u32,
    pub igt_milliseconds: u64,
    pub igt_formatted: String,
}

impl Post {
    /// `game` is the one that's played; `None` if the run is over.
    pub fn of(user: &str, game: &str, run: &Run, tally: &Tally, timestamp: String) -> Option<Self> {
        let split = run.splits.get(tally.position(run))?;
        Some(Self {
            user_id: user.to_owned(),
            game_name: game.to_owned(),
            game_profile: run.name.clone(),
            split_name: split.name.clone(),
            split_hits: tally.mark(&split.key).total(),
            total_hits: tally.hits(run),
            timestamp,
            attempt_count: tally.attempts,
            split_best: (tally.best_mark(&split.key)).map_or(0, |best| best.total()),
            total_best: tally.best_hits(run).unwrap_or(0),
            igt_milliseconds: tally.now.time_ms,
            igt_formatted: clock(tally.now.time_ms),
        })
    }
}

fn clock(ms: u64) -> String {
    let (seconds, ms) = (ms / 1000, ms % 1000);
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!("{hours:02}:{minutes:02}:{:02}:{ms:03}", seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_hits::{Board, Hit, Step};

    #[test]
    fn a_hit_reads_like_one_of_autohitcounter() {
        let run = Run::new("Any%", ["Gundyr".to_owned(), "Vordt".to_owned()]);
        let mut board = Board::default();
        for step in [Step::Hit(Hit::Any, 1), Step::Next, Step::Hit(Hit::Any, 2)] {
            assert!(board.apply(&run, step, 0));
        }
        board.add_time(&run, 3_723_045);
        let at = "2026-12-25T13:00:00Z".to_owned();
        let post = Post::of("vey", "Dark Souls III", &run, board.get(&run.key), at).unwrap();
        assert_eq!(
            serde_json::to_value(&post).unwrap(),
            serde_json::json!({
                "UserId": "vey",
                "GameName": "Dark Souls III",
                "GameProfile": "Any%",
                "SplitName": "Vordt",
                "SplitHits": 2,
                "TotalHits": 3,
                "Timestamp": "2026-12-25T13:00:00Z",
                "AttemptCount": 0,
                "SplitPB": 0,
                "TotalPB": 0,
                "IgtMilliseconds": 3_723_045,
                "IgtFormatted": "01:02:03:045",
            })
        );
        board.apply(&run, Step::Next, 0);
        let over = Post::of("", "", &run, board.get(&run.key), String::new());
        assert_eq!(over, None);
    }
}
