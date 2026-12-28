//! Time that's started and stopped by hand, for games that aren't attached.
use super::*;
use gpui::Task;

/// How often the time is added up.
const TICK: Duration = Duration::from_millis(200);

pub(in crate::app) struct Timer {
    /// The run it's for.
    run: String,
    last: Instant,
    _ticks: Task<()>,
}

impl Desktop {
    pub(super) fn is_timing(&self, run: &str) -> bool {
        (self.hits.timer.as_ref()).is_some_and(|timer| timer.run == run)
    }

    pub(super) fn attached_run(&self, run: &Run) -> bool {
        let game = self
            .snapshot
            .game
            .filter(|_| self.snapshot.connection.is_some());
        game.and_then(|game| self.run_of(game_id(game)))
            .is_some_and(|own| own.key == run.key)
    }

    /// Whether a run's time comes from the game it's played in.
    pub(super) fn has_game_time(&self, run: &Run) -> bool {
        self.attached_run(run) && self.snapshot.hits.counting != Counting::Off
    }

    /// Start a run's time, or stop it.
    pub(super) fn switch_timer(
        &mut self,
        run: &Run,
        action: TimerAction,
        cx: &mut Context<Self>,
    ) -> Result<&'static str, &'static str> {
        let was_running = self.is_timing(&run.key);
        if action.running(was_running) == was_running {
            return Ok(if was_running {
                "Timer already running"
            } else {
                "Timer already stopped"
            });
        }
        if was_running {
            self.stop_timer(cx);
            return Ok("Time stopped");
        }
        if self.hits.board.get(&run.key).now.is_done {
            return Err("The attempt is over");
        }
        if self.has_game_time(run) {
            return Err("The game's own time counts");
        }
        self.stop_timer(cx);
        let ticks = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let is_on = this.update(cx, |this, cx| {
                    let is_on = this.add_hand_time();
                    if !is_on {
                        this.stop_timer(cx);
                    }
                    this.feed_overlay();
                    cx.notify();
                    is_on
                });
                if !is_on.unwrap_or(false) {
                    break;
                }
            }
        });
        self.hits.timer = Some(Timer {
            run: run.key.clone(),
            last: Instant::now(),
            _ticks: ticks,
        });
        self.feed_overlay();
        cx.notify();
        Ok("Time started")
    }

    /// Adds what passed since the last time. `false` if there is nothing to
    /// time anymore: the attempt is over, or the game tells its time.
    fn add_hand_time(&mut self) -> bool {
        let Some(timer) = &mut self.hits.timer else {
            return false;
        };
        // The rest of a millisecond is left for the next time.
        let passed = timer.last.elapsed().as_millis() as u64;
        timer.last += Duration::from_millis(passed);
        let key = timer.run.clone();
        let Some(run) = self.saves.runs.get(&key).cloned() else {
            return false;
        };
        if self.has_game_time(&run) {
            return false;
        }
        let is_added = (self.hits.board).add_time(&run, passed);
        self.mark_unsaved(saver::SaveTarget::Tallies);
        is_added
    }

    fn stop_timer(&mut self, cx: &mut Context<Self>) {
        if self.hits.timer.is_none() {
            return;
        }
        self.add_hand_time();
        self.hits.timer = None;
        self.save_now(saver::SaveTarget::Tallies, cx);
        self.feed_overlay();
        cx.notify();
    }
}
