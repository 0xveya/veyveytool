//! Works out what bosses decided in the fights that are shown, and what else they could
//! have.
use super::*;
use std::collections::HashSet;
use veyveytool_core::fights::{book::Story, choices::Decided};

#[derive(Default)]
pub(super) struct Choices {
    is_running: bool,
    /// By the ID of the fight.
    pub(super) decided: HashMap<i64, Decided>,
    /// What each fight was like when that was worked out, or when it failed. One that isn't
    /// complete can still grow.
    stories: HashMap<i64, Arc<Story>>,
}

impl Choices {
    fn has(&self, entry: &Entry) -> bool {
        let story = self.stories.get(&entry.id);
        story.is_some_and(|story| Arc::ptr_eq(story, &entry.story))
    }
}

impl Desktop {
    /// Goes through the fights against the shown boss in the background, a few hundredths
    /// of a second each. Called while the page is drawn.
    pub(super) fn find_choices(&mut self, context: FeatureContext, cx: &mut Context<Self>) {
        let state = &self.fights;
        if state.choices.is_running || state.reading || self.mock.is_some() {
            return;
        }
        let Some(book) = state.book.clone() else {
            return;
        };
        let fights = book.entries.iter();
        let fights: Vec<Entry> = fights
            .filter(|entry| !state.choices.has(entry))
            .cloned()
            .collect();
        if fights.is_empty() {
            return;
        }
        let wanted = self.wanted_boss(context, &book);
        let Some(mut minds) = wanted.and_then(|wanted| self.boss_minds(wanted)) else {
            return;
        };
        self.fights.choices.is_running = true;
        cx.spawn(async move |this, cx| {
            let work = cx.background_executor().spawn(async move {
                let mut failed = None;
                let found: Vec<_> = fights
                    .into_iter()
                    .map(|entry| {
                        let decided = decided(&mut minds, &entry).unwrap_or_else(|error| {
                            failed = Some(error);
                            Decided::default()
                        });
                        (entry.id, entry.story, decided)
                    })
                    .collect();
                (found, failed)
            });
            let (found, failed) = work.await;
            let _ = this.update(cx, |this, cx| {
                let choices = &mut this.fights.choices;
                choices.is_running = false;
                for (id, story, decided) in found {
                    choices.stories.insert(id, story);
                    choices.decided.insert(id, decided);
                }
                if let Some(error) = failed {
                    this.set_status(format!("Work out what bosses decided: {error:#}"), true);
                }
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
    }
}

fn decided(minds: &mut super::super::inspector::Minds, entry: &Entry) -> anyhow::Result<Decided> {
    let params: HashSet<u32> = entry.story.bosses().map(|(_, param)| param).collect();
    minds.read(&params.into_iter().collect::<Vec<_>>())?;
    let fights = store(false)?.context("There are no recorded fights")?;
    let events = fights.events(entry.id)?;
    Ok(Decided::new(&entry.story, &events, |param| minds.of(param)))
}
