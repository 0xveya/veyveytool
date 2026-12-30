//! Works out how close attacks came in the fights that are shown, where that isn't known.
use super::*;
use std::collections::HashSet;
use veyveytool_fights::gaps;

/// How far that is.
struct Measuring {
    done: usize,
    all: usize,
}

#[derive(Default)]
pub(super) struct Measured {
    now: Option<Measuring>,
    /// The fights in which it failed since the start.
    failed: HashSet<i64>,
}

impl Desktop {
    /// Goes through the fights against the shown boss in the background. Stops while a
    /// fight is recorded, so that the game has the computer for itself, and when another
    /// boss is shown. Called while the page is drawn.
    pub(super) fn measure_gaps(&mut self, context: FeatureContext, cx: &mut Context<Self>) {
        let state = &self.fights;
        if state.measured.now.is_some()
            || state.reading
            || self.mock.is_some()
            || context.game != Game::EldenRing
            || self.is_boss_fought()
        {
            return;
        }
        let Some((book, boss)) = state.book.clone().zip(state.shown_boss()) else {
            return;
        };
        let wanted = book.entries.iter().filter(|entry| entry.is_unmeasured);
        let wanted = wanted.filter(|entry| !state.measured.failed.contains(&entry.id));
        // The newest ones are what is looked at first.
        let fights: Vec<Entry> = wanted.rev().cloned().collect();
        if fights.is_empty() {
            return;
        }
        let name = book.boss.as_ref().map_or("", |boss| &boss.name);
        let Some(mut bodies) = self.boss_bodies(name) else {
            return;
        };
        self.fights.measured.now = Some(Measuring {
            done: 0,
            all: fights.len(),
        });
        cx.spawn(async move |this, cx| {
            for entry in fights {
                let id = entry.id;
                let work = cx.background_executor().spawn(async move {
                    let done = measure(&mut bodies, &entry);
                    (bodies, done)
                });
                let done;
                (bodies, done) = work.await;
                let goes_on = this.update(cx, |this, cx| {
                    let is_fought = this.is_boss_fought();
                    let state = &mut this.fights;
                    let goes_on = !is_fought && state.shown_boss().as_ref() == Some(&boss);
                    if let Some(now) = &mut state.measured.now {
                        now.done += 1;
                    }
                    if let Err(error) = done {
                        state.measured.failed.insert(id);
                        this.set_status(format!("Work out distances: {error:#}"), true);
                    }
                    cx.notify();
                    cx.refresh_windows();
                    goes_on
                });
                if !matches!(goes_on, Ok(true)) {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.fights.measured.now = None;
                // Reads what was stored.
                this.fights.edits += 1;
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
    }

    /// How far working out distances is.
    pub(super) fn measuring(&self) -> Option<Div> {
        let Measuring { done, all } = self.fights.measured.now.as_ref()?;
        let text = format!("Working out distances · {done} of {all}");
        Some(muted(text).text_size(dp(12.)))
    }

    fn is_boss_fought(&self) -> bool {
        let status = &self.snapshot.fights;
        status.current.is_some() || matches!(status.state, State::Recording { .. })
    }
}

impl FightsState {
    /// The key of the boss whose fights were read.
    fn shown_boss(&self) -> Option<String> {
        let boss = self.book.as_ref()?.boss.as_ref()?;
        self.is_shown_boss(&boss.key).then(|| boss.key.clone())
    }

    /// Whether nobody chose another one since.
    fn is_shown_boss(&self, key: &str) -> bool {
        self.boss.as_deref().is_none_or(|chosen| chosen == key)
    }
}

fn measure(bodies: &mut super::super::inspector::Bodies, entry: &Entry) -> anyhow::Result<()> {
    let fights = store(false)?.context("There are no recorded fights")?;
    let file = fights.movement_path(entry.id, entry.began_at);
    let passed = bodies.measure(entry, &file)?;
    fights.save_passed(entry.id, gaps::VERSION, passed)
}
