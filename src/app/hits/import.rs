//! Taking over what other hit counters have, all at once or a single run.
use super::*;
use crate::import::{
    Folders, Imported,
    hits::{Here, detail, find, left, library, wanted},
    tools,
};
use palette::PickItem;
use veyveytool_hits::import::Found;

pub(in crate::app) type Source = Rc<Found>;

/// The run in a code someone shared, as a row that adds it.
fn shared_run(text: &str, from: &str) -> Option<PickItem> {
    let run = Run::from_code(text).ok()?;
    let game = match run.games().as_slice() {
        [game] => picker::game_name(game),
        [] => String::new(),
        games => format!("{} games", games.len()),
    };
    let about = [from.into(), game, view::splits(run.splits.len())];
    let about: Vec<_> = about.into_iter().filter(|part| !part.is_empty()).collect();
    Some(PickItem {
        title: run.name.clone(),
        detail: about.join(" · "),
        action: Action::Hits(HitsAction::AddShared(Rc::new(run))),
        game: None,
    })
}

impl Desktop {
    /// Copies a run for others to add. Saves, counts and links that are only
    /// of use here stay out of it.
    pub(super) fn share_run(&mut self, key: &str, with_notes: bool, cx: &mut Context<Self>) {
        let Some(run) = self.saves.runs.get(key) else {
            return;
        };
        match run.code(with_notes) {
            Ok(code) => {
                let note = veyveytool_core::share::size_note(&code);
                let done = format!("Copied {} as a code · {note}", run.name);
                cx.write_to_clipboard(ClipboardItem::new_string(code));
                self.set_status(done, false);
            }
            Err(error) => self.set_status(format!("Share the run: {error:#}"), true),
        }
    }

    /// Offers what was found on this computer, and a file of one's own.
    pub(super) fn find_counters(&mut self, cx: &mut Context<Self>) {
        let search = cx.background_spawn(async { find(&Folders::all()) });
        cx.spawn(async move |this, cx| {
            let found = search.await;
            let _ = this.update(cx, |this, cx| {
                let text = cx.read_from_clipboard().and_then(|item| item.text());
                let shared = text.and_then(|text| shared_run(&text, "Clipboard"));
                let found = found.into_iter().map(|found| {
                    let place = veyveytool_saves::paths::short(&found.at);
                    PickItem {
                        title: found.tool.name().into(),
                        detail: format!("{} · {place}", detail(&found)),
                        action: Action::Hits(HitsAction::Import(Rc::new(found), None)),
                        game: None,
                    }
                });
                let mut items: Vec<_> = shared.into_iter().chain(found).collect();
                items.push(PickItem {
                    title: "Choose a file…".into(),
                    detail: "AutoHitCounter, HitCounterManager, LiveSplit or text".into(),
                    action: Action::Hits(HitsAction::ImportSplits),
                    game: None,
                });
                let typed = |text: &str| shared_run(text, "Shared run");
                this.offer_items(items, "Import from, or paste a code…", typed, cx);
            });
        })
        .detach();
    }

    /// Asks which runs of a chosen file to take.
    pub(in crate::app) fn offer_counter(&mut self, found: Found, cx: &mut Context<Self>) {
        let found = Rc::new(found);
        if found.sets.len() == 1
            && found.designs.is_empty()
            && found.keys.is_empty()
            && found.options == Default::default()
            && found.sending.is_none()
        {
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
            let game = picker::game_name(&set.run.game);
            item(set.run.name.clone(), format!("{game} · {detail}"), Some(at))
        });
        let items = std::iter::once(all).chain(runs).collect();
        self.offer_items(items, "Import…", |_| None, cx);
    }

    fn offer_items(
        &mut self,
        items: Vec<PickItem>,
        placeholder: &'static str,
        typed: impl Fn(&str) -> Option<PickItem> + 'static,
        cx: &mut Context<Self>,
    ) {
        let desktop = cx.entity();
        let window = self.ui.main_window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                desktop.update(cx, |this, cx| {
                    this.open_combo(items, placeholder, typed, window, cx);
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
        let mut imported = self.take_counter(found, run, false, cx);
        let left = left(found);
        if run.is_none() && !left.is_empty() {
            imported
                .messages
                .push(format!("Skipped {}", left.join(", ")));
        }
        let is_error = !imported.errors.is_empty();
        let text = [imported.messages, imported.errors].concat().join("; ");
        self.set_status(text, is_error);
        cx.notify();
    }

    /// What an import would add to.
    pub(in crate::app) fn what_counts_here(&self) -> Result<Here> {
        Ok(Here {
            runs: self.saves.runs.clone(),
            tallies: self.hits.board.tallies().clone(),
            kept: self.hits.kept.clone(),
            hotkeys: self.hotkeys.config.clone(),
            preferences: self.hits.preferences,
            overlay: self.hits.overlay.settings().clone(),
            sending: self.hits.sending.settings.clone(),
            library: library()?,
        })
    }

    /// Takes over a single run, or everything.
    pub(in crate::app) fn take_counter(
        &mut self,
        found: &Found,
        run: Option<usize>,
        may_replace: bool,
        cx: &mut Context<Self>,
    ) -> Imported {
        let mut here = match self.what_counts_here() {
            Ok(here) => here,
            Err(error) => {
                return Imported {
                    errors: vec![format!("{error:#}")],
                    ..Imported::default()
                };
            }
        };
        let mut imported = Imported::default();
        let mut single;
        let (found, runs) = match run {
            // Only that run, without hotkeys and overlays.
            Some(at) => {
                single = found.clone();
                single.keys.clear();
                single.options = Default::default();
                single.sending = None;
                single.designs.clear();
                (&single, vec![at])
            }
            None => (found, wanted(found)),
        };
        here.take(found, &runs, may_replace, &mut imported);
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
        let has_new_keys = here.hotkeys.entries != self.hotkeys.config.entries;
        self.hotkeys.config = here.hotkeys;
        if here.preferences != self.hits.preferences {
            self.set_hit_preferences(here.preferences, cx);
        }
        if here.sending != self.hits.sending.settings {
            self.set_sending(|settings| *settings = here.sending, cx);
        }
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
        if has_new_keys {
            self.hand_over_hotkeys(cx);
        }
        if let Some(run) = shown {
            self.count_run(&run, cx);
        }
        imported
    }

    /// What other practice tools' hotkeys and options would add to.
    pub(in crate::app) fn what_is_set_here(&self) -> tools::Here {
        let shortcuts = self.snapshot.ds1_settings.hotkeys.clone();
        // Damaged, saving it says so.
        let huds = veyveytool_core::game_hud::Huds::load().unwrap_or_default();
        tools::Here::with(self.hotkeys.config.clone(), shortcuts, huds)
    }

    /// Takes over other practice tools' hotkeys and options.
    pub(in crate::app) fn take_tools(
        &mut self,
        found: &[(Box<tools::Found>, bool)],
        imported: &mut Imported,
        cx: &mut Context<Self>,
    ) {
        let mut here = self.what_is_set_here();
        for (found, may_replace) in found {
            tools::take(&mut here, found, *may_replace, imported);
        }
        if let Err(error) = here.save_options() {
            imported.errors.push(format!("Attach options: {error:#}"));
        }
        if let Err(error) = here.save_presets() {
            imported.errors.push(format!("Presets: {error:#}"));
        }
        match here.save_huds() {
            #[cfg(feature = "overlay")]
            Ok(true) => self.game_panel.reload(),
            Ok(_) => {}
            Err(error) => imported.errors.push(format!("Game panel: {error:#}")),
        }
        if here.shortcuts != self.snapshot.ds1_settings.hotkeys {
            // Not `request`, which drops it while another one is on its way.
            let change = veyveytool_core::ds1_practice::Action::Shortcuts(here.shortcuts);
            if let Err(error) = self.client.send(Request::Ds1Practice(change)) {
                imported.errors.push(format!("Shortcuts: {error:#}"));
            }
        }
        self.hotkeys.config = here.hotkeys;
        self.save_now(saver::SaveTarget::Hotkeys, cx);
        self.restart_hotkey_listener(cx);
        // Reads the options anew, which an attached game does all the time.
        if self.snapshot.connection.is_none() && self.practice.pending.is_none() {
            self.request(Request::Game(self.context().game));
        }
    }
}
