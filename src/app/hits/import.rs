//! Taking over what other hit counters have, all at once or a single run.
use super::*;
use crate::import::{
    Imported,
    hits::{Here, detail, find, library, wanted},
};
use palette::PickItem;
use veyveytool_hits::import::Found;

pub(in crate::app) type Source = Rc<Found>;

impl Desktop {
    /// Offers what was found on this computer, and a file of one's own.
    pub(super) fn find_counters(&mut self, cx: &mut Context<Self>) {
        let search = cx.background_spawn(async { find() });
        cx.spawn(async move |this, cx| {
            let found = search.await;
            let _ = this.update(cx, |this, cx| {
                let mut items: Vec<_> = (found.into_iter())
                    .map(|found| {
                        let place = veyveytool_saves::paths::short(&found.at);
                        PickItem {
                            title: found.tool.name().into(),
                            detail: format!("{} · {place}", detail(&found)),
                            action: Action::Hits(HitsAction::Import(Rc::new(found), None)),
                            game: None,
                        }
                    })
                    .collect();
                items.push(PickItem {
                    title: "Choose a file…".into(),
                    detail: "AutoHitCounter, HitCounterManager, LiveSplit or text".into(),
                    action: Action::Hits(HitsAction::ImportSplits),
                    game: None,
                });
                this.offer_items(items, "Import from…", cx);
            });
        })
        .detach();
    }

    /// Asks which runs of a chosen file to take.
    pub(in crate::app) fn offer_counter(&mut self, found: Found, cx: &mut Context<Self>) {
        let found = Rc::new(found);
        if found.sets.len() == 1 {
            self.import_counter(&found, Some(0), cx);
            return;
        }
        let item = |title: String, detail: String, run| PickItem {
            title,
            detail,
            action: Action::Hits(HitsAction::Import(found.clone(), run)),
            game: None,
        };
        let all = item(
            format!("All from {}", found.tool.name()),
            detail(&found),
            None,
        );
        let runs = found.sets.iter().enumerate().map(|(at, set)| {
            let splits = view::splits(set.run.splits.len());
            let detail = match set.tally.attempts {
                0 => splits,
                attempts => format!("{splits} · attempt {}", attempts.saturating_add(1)),
            };
            item(set.run.name.clone(), detail, Some(at))
        });
        let items = std::iter::once(all).chain(runs).collect();
        self.offer_items(items, "Import…", cx);
    }

    fn offer_items(
        &mut self,
        items: Vec<PickItem>,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) {
        let desktop = cx.entity();
        let window = self.ui.main_window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                desktop.update(cx, |this, cx| {
                    this.open_picker(items, placeholder, window, cx);
                    cx.notify();
                });
            });
        });
    }

    pub(super) fn import_counter(
        &mut self,
        found: &Found,
        run: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let imported = self.take_counter(found, run, cx);
        let is_error = !imported.errors.is_empty();
        let text = [imported.messages, imported.errors].concat().join("; ");
        self.set_status(text, is_error);
        cx.notify();
    }

    /// Takes over a single run, or everything.
    pub(in crate::app) fn take_counter(
        &mut self,
        found: &Found,
        run: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Imported {
        let library = match library() {
            Ok(library) => library,
            Err(error) => {
                return Imported {
                    errors: vec![format!("{error:#}")],
                    ..Imported::default()
                };
            }
        };
        let mut here = Here {
            runs: self.saves.runs.clone(),
            tallies: self.hits.board.tallies().clone(),
            kept: self.hits.kept.clone(),
            hotkeys: self.hotkeys.config.clone(),
            overlay: self.hits.overlay.settings().clone(),
            library,
        };
        let mut imported = Imported::default();
        let mut single;
        let (found, runs) = match run {
            // Only that run, without hotkeys and overlays.
            Some(at) => {
                single = found.clone();
                single.keys.clear();
                single.designs.clear();
                (&single, vec![at])
            }
            None => (found, wanted(found)),
        };
        here.take(found, &runs, false, &mut imported);
        let shown = (runs.first())
            .and_then(|_| found.current.filter(|at| runs.contains(at)))
            .or(runs.first().copied())
            .and_then(|at| here.imported(found, at))
            .map(ToOwned::to_owned);
        self.saves.runs = here.runs;
        for (run, tally) in here.tallies {
            if self.hits.board.tallies().get(&run) != Some(&tally) {
                self.hits.board.set(&run, tally);
            }
        }
        self.hits.kept = here.kept;
        self.hotkeys.config = here.hotkeys;
        self.set_overlay(here.overlay);
        for target in [
            saver::SaveTarget::Runs,
            saver::SaveTarget::Tallies,
            saver::SaveTarget::Session,
            saver::SaveTarget::Hotkeys,
        ] {
            self.save_now(target, cx);
        }
        self.restart_hotkey_listener(cx);
        if let Some(run) = shown {
            self.count_run(&run, cx);
        }
        imported
    }
}
