use crate::{Hit, Tally};
use veyveytool_runs::Run;

/// What can be done to a tally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Hits in the current split; less than none takes some away.
    Hit(Hit, i32),
    /// The same in a split by its index.
    HitIn(usize, Hit, i32),
    Next,
    Previous,
    /// Takes back every hit in a split.
    Clear(usize),
    /// Makes another split the current one.
    Go(usize),
    /// A split is over: the current one, or a later one done early, which is
    /// then left out when it would be its turn.
    Done(usize),
    /// Ends the attempt and starts another.
    Reset,
    /// Compares with this attempt from now on.
    SaveBest,
    /// Changes what a split of the best attempt has.
    Best(usize, i32),
    /// Compares with nothing: no best attempt, best times or farthest split.
    ForgetBest,
    /// The farthest split reached without a hit.
    Farthest(Option<usize>),
    /// The number of attempts before this one.
    Attempts(u32),
}

/// What is counted without a key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub hits: bool,
    pub splits: bool,
    /// A new game starts a new attempt.
    pub new_game: bool,
    /// Hits this close together are one.
    pub apart_ms: u64,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            hits: true,
            splits: true,
            new_game: true,
            apart_ms: 3000,
        }
    }
}

/// The game at one moment. Its counts only go up and may start anywhere.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    /// The game's id.
    pub game: &'a str,
    /// Another one when the counts have started over.
    pub session: u64,
    pub hits: u32,
    /// New games started.
    pub runs: u32,
    /// The character's play time in milliseconds, if one is loaded and the
    /// game tells.
    pub play_time: Option<u32>,
    /// Whether a character is loaded.
    pub is_playing: bool,
    /// Event flags that were set, each with its number, oldest first.
    pub flags: &'a [(u64, u32)],
    /// A clock that never goes back, in milliseconds.
    pub now_ms: u64,
}

/// Longer than this between two looks is no time that was played: another
/// character was loaded.
const LONGEST_LOOK_MS: u64 = 60_000;
/// Some flags are set twice for one thing.
const FLAG_APART_MS: u64 = 5000;

/// Whether the run is through with this game and waits for the next one.
fn is_over_here(run: &Run, tally: &Tally, game: &str) -> bool {
    let at = tally.position(run);
    let here = run.game_of(at);
    if at >= run.splits.len() || here.is_empty() || here == game {
        return false;
    }
    let was_here = at
        .checked_sub(1)
        .is_some_and(|before| run.game_of(before) == game);
    // Someone who forgot to split is still counted.
    was_here || !(at..run.splits.len()).any(|split| run.game_of(split) == game)
}

/// Turns what happens in the game into steps.
#[derive(Clone, Debug, Default)]
pub struct Watcher {
    session: Option<u64>,
    hits: u32,
    runs: u32,
    flag: u64,
    last_hit: Option<u64>,
    last_flags: Vec<(u32, u64)>,
    play_time: Option<u32>,
    clock: Option<u64>,
}

impl Watcher {
    /// What happened since the last look: how many milliseconds were played,
    /// for the split it was in, and then the steps in order.
    pub fn look(&mut self, run: &Run, tally: &Tally, rules: Rules, seen: Seen) -> (u64, Vec<Step>) {
        let mut played = self.played(&seen);
        if is_over_here(run, tally, seen.game) {
            played = 0;
        }
        let first = self.session.replace(seen.session) != Some(seen.session);
        let hits = seen.hits.wrapping_sub(self.hits);
        let runs = seen.runs.wrapping_sub(self.runs);
        let flags = (seen.flags.iter()).filter(|(number, _)| *number > self.flag);
        let flags: Vec<u32> = flags.map(|(_, flag)| *flag).collect();
        self.hits = seen.hits;
        self.runs = seen.runs;
        self.flag = (seen.flags.last()).map_or(self.flag, |(number, _)| *number);
        if first {
            self.last_hit = None;
            self.last_flags.clear();
            return (0, Vec::new());
        }

        let mut steps = Vec::new();
        let mut after = tally.clone();
        let mut step = |step: Step, after: &mut Tally| {
            after.apply(run, step, 0);
            steps.push(step);
        };
        if runs > 0 {
            self.last_flags.clear();
            let at = after.position(run);
            // A run through several games goes on in the next one.
            let next = (at..run.splits.len()).find(|split| run.game_of(*split) == seen.game);
            if !run.starts_game(0) || run.game_of(0) == seen.game {
                let is_unused = after.now.is_fresh(run) && after.now.time_ms == 0;
                if rules.new_game && !is_unused {
                    step(Step::Reset, &mut after);
                }
            } else if let Some(next) = next.filter(|next| rules.new_game && *next != at) {
                step(Step::Go(next), &mut after);
            }
        }
        if hits > 0 {
            let is_new = (self.last_hit).is_none_or(|last| seen.now_ms - last >= rules.apart_ms);
            if is_new {
                self.last_hit = Some(seen.now_ms);
                if rules.hits && !after.now.is_done && !is_over_here(run, &after, seen.game) {
                    // Each on its own if none of them are taken together.
                    let hits = if rules.apart_ms == 0 { hits } else { 1 };
                    let hits = i32::try_from(hits).unwrap_or(1);
                    step(Step::Hit(Hit::Any, hits), &mut after);
                }
            }
        }
        for flag in flags {
            if !self.is_new(flag, seen.now_ms) || !rules.splits {
                continue;
            }
            let at = after.position(run);
            let split = (run.splits.iter().enumerate())
                .skip(at)
                .find(|(at, split)| {
                    let game = run.game_of(*at);
                    split.flag == Some(flag)
                        && (game.is_empty() || game == seen.game)
                        && !after.now.ahead.contains(&split.key)
                })
                .map(|(split, _)| split);
            if let Some(split) = split {
                step(Step::Done(split), &mut after);
            }
        }
        (played, steps)
    }

    fn is_new(&mut self, flag: u32, now_ms: u64) -> bool {
        self.last_flags
            .retain(|(_, at)| now_ms - at < FLAG_APART_MS);
        let is_new = self.last_flags.iter().all(|(last, _)| *last != flag);
        if is_new {
            self.last_flags.push((flag, now_ms));
        }
        is_new
    }

    /// By the game's own time if it ever tells, else by the clock while a
    /// character is loaded.
    fn played(&mut self, seen: &Seen) -> u64 {
        let clock = self
            .clock
            .replace(seen.now_ms)
            .filter(|_| seen.is_playing)
            .map_or(0, |last| seen.now_ms - last);
        let played = match (self.play_time, seen.play_time) {
            (Some(last), Some(now)) => u64::from(now.saturating_sub(last)),
            // Its next time makes up for this.
            (Some(_), None) => 0,
            (None, Some(_)) => 0,
            (None, None) => clock,
        };
        // The next character to be loaded may be another one.
        self.play_time = (seen.play_time.or(self.play_time)).filter(|_| seen.is_playing);
        if played > LONGEST_LOOK_MS { 0 } else { played }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Game {
        id: &'static str,
        run: Run,
        tally: Tally,
        watcher: Watcher,
        hits: u32,
        runs: u32,
        play_time: Option<u32>,
        flags: Vec<(u64, u32)>,
        now_ms: u64,
        rules: Rules,
        is_playing: bool,
    }

    impl Game {
        /// Splits with these flags.
        fn new(flags: &[Option<u32>]) -> Self {
            let names = (0..flags.len()).map(|at| format!("Split {at}"));
            let mut run = Run::new("Any%", names);
            for (split, flag) in run.splits.iter_mut().zip(flags) {
                split.flag = *flag;
            }
            let mut game = Self {
                id: "elden-ring",
                run,
                tally: Tally::default(),
                watcher: Watcher::default(),
                // Left by an earlier start of the app.
                hits: 40,
                runs: 2,
                play_time: None,
                flags: vec![(1, 7)],
                now_ms: 0,
                rules: Rules::default(),
                is_playing: true,
            };
            assert_eq!(game.look(0), []);
            game
        }

        fn look(&mut self, after_ms: u64) -> Vec<Step> {
            self.now_ms += after_ms;
            let seen = Seen {
                game: self.id,
                session: 1,
                hits: self.hits,
                runs: self.runs,
                play_time: self.play_time,
                is_playing: self.is_playing,
                flags: &self.flags,
                now_ms: self.now_ms,
            };
            let (played, steps) = (self.watcher).look(&self.run, &self.tally, self.rules, seen);
            self.tally.add_time(&self.run, played);
            for step in &steps {
                self.tally.apply(&self.run, *step, 0);
            }
            steps
        }

        fn set(&mut self, flag: u32) {
            let number = self.flags.last().unwrap().0 + 1;
            self.flags.push((number, flag));
        }

        fn at(&self) -> usize {
            self.tally.position(&self.run)
        }
    }

    const HIT: Step = Step::Hit(Hit::Any, 1);

    #[test]
    fn hits_close_together_are_one() {
        let mut game = Game::new(&[None]);
        game.hits += 2;
        assert_eq!(game.look(100), [HIT]);
        game.hits += 1;
        assert_eq!(game.look(2900), []);
        game.hits += 1;
        assert_eq!(game.look(200), [HIT]);
        assert_eq!(game.look(9000), []);
    }

    #[test]
    fn every_hit_counts_if_none_are_taken_together() {
        let mut game = Game::new(&[None]);
        game.rules.apart_ms = 0;
        game.hits += 3;
        assert_eq!(game.look(100), [Step::Hit(Hit::Any, 3)]);
        game.hits += 1;
        assert_eq!(game.look(100), [HIT]);
        assert_eq!(game.look(100), []);
    }

    #[test]
    fn a_flag_ends_its_split() {
        let mut game = Game::new(&[Some(10), Some(20), Some(20)]);
        game.set(99);
        assert_eq!(game.look(100), []);
        game.set(10);
        assert_eq!(game.look(100), [Step::Done(0)]);
        game.set(20);
        game.look(100);
        assert_eq!(game.at(), 2);
        // The same thing told twice, then the second time.
        game.set(20);
        assert_eq!(game.look(1000), []);
        game.set(20);
        game.look(60_000);
        assert!(game.tally.now.is_done);
    }

    #[test]
    fn a_boss_out_of_order_is_left_out_later() {
        let mut game = Game::new(&[Some(10), Some(20), Some(30), None]);
        game.set(20);
        game.look(100);
        assert_eq!(game.at(), 0);
        game.set(10);
        game.look(100);
        assert_eq!(game.at(), 2);
    }

    #[test]
    fn splits_that_nothing_ends_are_passed_with_the_next_one() {
        let mut game = Game::new(&[None, None, Some(30), None]);
        game.set(30);
        game.look(100);
        assert_eq!(game.at(), 3);
    }

    #[test]
    fn a_new_game_starts_an_attempt_unless_nothing_happened() {
        let mut game = Game::new(&[None, None]);
        game.runs += 1;
        assert_eq!(game.look(100), []);
        game.hits += 1;
        game.look(100);
        game.runs += 1;
        assert_eq!(game.look(100), [Step::Reset]);
        assert_eq!(game.tally.attempts, 1);
    }

    #[test]
    fn a_new_game_starts_the_time_over_too() {
        let mut game = Game::new(&[None, None]);
        game.look(50_000);
        assert_eq!(game.tally.now.time_ms, 50_000);
        game.runs += 1;
        assert_eq!(game.look(0), [Step::Reset]);
        // Nothing had happened that would make it an attempt.
        assert_eq!((game.tally.now.time_ms, game.tally.attempts), (0, 0));
    }

    #[test]
    fn a_game_the_run_is_through_with_counts_nothing_more() {
        let mut game = Game::new(&[Some(10), Some(20), Some(10)]);
        for (split, id) in game.run.splits.iter_mut().zip([3, 4, 5]) {
            split.game = format!("game-{id}");
        }
        game.id = "game-3";
        game.set(10);
        assert_eq!(game.look(100), [Step::Done(0)]);
        let time = game.tally.now.time_ms;
        game.hits += 1;
        assert_eq!(game.look(9000), []);
        assert_eq!(game.tally.now.time_ms, time);
        game.id = "game-4";
        game.hits += 1;
        assert_eq!(game.look(9000), [HIT]);
        assert_eq!(game.tally.now.time_ms, time + 9000);
        // The split before was forgotten.
        game.id = "game-5";
        game.hits += 1;
        assert_eq!(game.look(9000), [HIT]);
        game.id = "game-3";
        game.hits += 1;
        assert_eq!(game.look(9000), []);
    }

    #[test]
    fn a_run_through_several_games_goes_on_in_the_next() {
        let mut game = Game::new(&[Some(10), None, Some(10), None]);
        for (split, id) in game.run.splits.iter_mut().zip([3, 3, 4, 4]) {
            split.game = format!("game-{id}");
        }
        game.id = "game-3";
        game.set(10);
        assert_eq!(game.look(100), [Step::Done(0)]);
        // The last one there has no flag; the next game's start ends it.
        game.id = "game-4";
        game.runs += 1;
        assert_eq!(game.look(9000), [Step::Go(2)]);
        game.set(10);
        assert_eq!(game.look(9000), [Step::Done(2)]);
        // Only the first game starts it over.
        game.runs += 1;
        assert_eq!(game.look(9000), []);
        game.id = "game-3";
        game.set(10);
        game.runs += 1;
        assert_eq!(game.look(9000), [Step::Reset, Step::Done(0)]);
    }

    #[test]
    fn time_is_the_games_and_never_another_characters() {
        let mut game = Game::new(&[None]);
        game.look(500);
        assert_eq!(game.tally.now.time_ms, 500);
        for (play_time, total) in [
            (10_000, 500),
            (10_100, 600),
            // Another character, and back.
            (9_000_000, 600),
            (9_000_100, 700),
            (10_100, 700),
            (10_200, 800),
        ] {
            game.play_time = Some(play_time);
            game.look(100);
            assert_eq!(game.tally.now.time_ms, total, "{play_time}");
        }
        // Not known for a moment.
        game.play_time = None;
        game.look(100);
        game.play_time = Some(10_400);
        game.look(100);
        assert_eq!(game.tally.now.time_ms, 1000);
        // The menu, and a character that has played a little longer.
        (game.play_time, game.is_playing) = (None, false);
        game.look(100);
        (game.play_time, game.is_playing) = (Some(45_000), true);
        game.look(100);
        assert_eq!(game.tally.now.time_ms, 1000);
        game.play_time = Some(45_100);
        game.look(100);
        assert_eq!(game.tally.now.time_ms, 1100);
    }

    #[test]
    fn what_is_turned_off_is_left_out_and_not_made_up_for() {
        let mut game = Game::new(&[Some(10)]);
        game.rules = Rules {
            hits: false,
            splits: false,
            new_game: false,
            ..Rules::default()
        };
        game.hits += 1;
        game.runs += 1;
        game.set(10);
        assert_eq!(game.look(100), []);
        game.rules = Rules::default();
        assert_eq!(game.look(9000), []);
    }
}
