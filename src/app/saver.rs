//! Background saves for user data edited by typing (workspaces, strategy notes).
//!
//! Each target has one writer at a time: edits bump a revision, a short debounce
//! coalesces typing, the data is snapshotted on the UI thread (a cheap clone) and
//! written on the background executor. A save that finishes while newer edits
//! are waiting starts the next one, so saves never overlap or run out of order.
use super::*;

const DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SaveTarget {
    Workspaces,
    Layouts,
    Presets,
    MapInstances,
    /// The runs saves are for.
    Runs,
    /// Detached windows and canvas views in session.sqlite.
    Session,
    ActNames,
    #[cfg(feature = "inspector")]
    StrategyNotes,
}

/// Everything loaded from `data.sqlite` at startup, each on its own so one
/// unreadable store doesn't hide the others.
pub(super) struct Stored {
    warnings: Vec<String>,
    acts: anyhow::Result<veyveytool_core::acts::ActBook>,
    custom: anyhow::Result<veyveytool_core::custom::Workspaces>,
    presets: anyhow::Result<veyveytool_core::presets::Presets>,
    layouts: anyhow::Result<veyveytool_core::workspace::SavedLayouts>,
    instances: anyhow::Result<veyveytool_core::maps::instances::Instances>,
    runs: anyhow::Result<veyveytool_runs::Runs>,
    /// The run that was open in the Saves tab.
    run: Option<String>,
    /// Other organizers' saves that were imported or dismissed.
    imported: std::collections::BTreeSet<String>,
    windows: anyhow::Result<veyveytool_core::workspace::WindowConfig>,
    cameras: std::collections::HashMap<u64, [f32; 2]>,
}

/// Open storage (migrating and importing the first time) and load every
/// store. Blocks; run it on a background thread at startup so it overlaps with
/// window and GPU initialization.
///
/// Readable-name seeding/loading runs separately via [`load_names_background`]
/// because `veyveytool-names` already serves the bundled tables instantaneously
/// before database overrides are installed.
pub(super) fn load_stored() -> anyhow::Result<Stored> {
    std::thread::scope(|scope| {
        // Open session.sqlite in parallel with data.sqlite.
        let session_job = scope.spawn(|| {
            let mut session_warnings = Vec::new();
            let session = veyveytool_storage::session();
            if let Ok(session) = &session {
                session_warnings.extend(session.warnings().iter().cloned());
            }
            let windows = match &session {
                Ok(session) => session
                    .load("detached-panes")
                    .map(Option::unwrap_or_default),
                Err(error) => Err(anyhow::anyhow!("{error:#}")),
            };
            let session = session.ok();
            let cameras = (session.as_ref())
                .and_then(|s| s.load("canvas-cameras").ok().flatten())
                .unwrap_or_default();
            let run = (session.as_ref()).and_then(|s| s.load("saves-run").ok().flatten());
            let imported = session
                .and_then(|s| s.load("saves-imported").ok().flatten())
                .unwrap_or_default();
            (session_warnings, windows, cameras, run, imported)
        });

        let storage = veyveytool_storage::global()?;
        let mut warnings = storage.warnings().to_vec();
        let acts = veyveytool_core::acts::ActBook::load();
        let custom = veyveytool_core::custom::load();
        let presets = veyveytool_core::presets::Presets::load();
        let layouts = veyveytool_core::workspace::SavedLayouts::load();
        let instances = veyveytool_core::maps::instances::Instances::load();

        let runs = veyveytool_core::saves::load_runs();

        let (session_warnings, windows, cameras, run, imported) =
            session_job.join().unwrap_or_else(|_| {
                (
                    Vec::new(),
                    Ok(Default::default()),
                    Default::default(),
                    None,
                    Default::default(),
                )
            });
        warnings.extend(session_warnings);

        Ok(Stored {
            warnings,
            windows,
            cameras,
            acts,
            custom,
            presets,
            layouts,
            instances,
            runs,
            run,
            imported,
        })
    })
}

/// Seed and load database-backed readable names off the startup critical path.
pub(super) fn load_names_background() -> anyhow::Result<()> {
    let storage = veyveytool_storage::global()?;
    load_names(storage)
}

/// Copy the bundled readable-name tables into the database when they changed,
/// then serve every name lookup from what the database holds.
fn load_names(storage: &veyveytool_storage::Storage) -> anyhow::Result<()> {
    use veyveytool_names::{Game, Kind, Names};
    storage.seed_name_aliases(
        veyveytool_names::SOURCE,
        veyveytool_names::DATA_VERSION,
        veyveytool_names::all_bundled()
            .map(|(game, kind, id, name)| (game.id(), kind.id(), id, name)),
    )?;
    let mut names = Names::default();
    for (game, kind, id, name) in storage.name_aliases()? {
        if let (Some(game), Some(kind)) = (Game::from_id(&game), Kind::from_id(&kind)) {
            names.insert(game, kind, &id, &name);
        }
    }
    veyveytool_names::install(names);
    Ok(())
}

/// How notes editors show Markdown, after Obsidian's views.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum NoteMode {
    /// Rendered only.
    Read,
    /// The editor with the rendered note under it, updating as you type.
    Live,
    /// The editor only.
    #[default]
    Source,
}

impl NoteMode {
    pub(super) const ALL: [Self; 3] = [Self::Read, Self::Live, Self::Source];

    fn label(self) -> &'static str {
        match self {
            Self::Read => "Read",
            Self::Live => "Live",
            Self::Source => "Source",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Self::Read => "Reading view: the rendered note",
            Self::Live => "Live preview: edit with the rendered note below",
            Self::Source => "Source: just the Markdown",
        }
    }

    pub(super) fn editor(self) -> bool {
        self != Self::Read
    }

    pub(super) fn rendered(self) -> bool {
        self != Self::Source
    }
}

impl SaveTarget {
    fn what(self) -> &'static str {
        match self {
            Self::Workspaces => "workspaces",
            Self::Layouts => "pane layouts",
            Self::Presets => "saved layouts",
            Self::MapInstances => "map notes",
            Self::Runs => "runs",
            Self::Session => "window positions",
            Self::ActNames => "act names",
            #[cfg(feature = "inspector")]
            Self::StrategyNotes => "strategy notes",
        }
    }

    fn what_capitalized(self) -> String {
        let what = self.what();
        let mut chars = what.chars();
        chars
            .next()
            .map(|first| first.to_uppercase().chain(chars).collect())
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub(super) struct Saver {
    revision: u64,
    saved: u64,
    in_flight: bool,
    failed: Option<String>,
}

/// What a save indicator shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SaveState {
    /// Nothing edited this session.
    Idle,
    Saving,
    Saved,
    Failed(String),
}

impl Saver {
    pub(super) fn state(&self) -> SaveState {
        if let Some(error) = &self.failed {
            SaveState::Failed(error.clone())
        } else if self.revision == 0 {
            SaveState::Idle
        } else if self.saved < self.revision {
            SaveState::Saving
        } else {
            SaveState::Saved
        }
    }
}

impl Desktop {
    fn saver(&mut self, target: SaveTarget) -> &mut Saver {
        self.persistence.savers.entry(target).or_default()
    }

    pub(super) fn save_state(&self, target: SaveTarget) -> SaveState {
        self.persistence
            .savers
            .get(&target)
            .map(Saver::state)
            .unwrap_or(SaveState::Idle)
    }

    /// Save after typing pauses.
    pub(super) fn schedule_save(&mut self, target: SaveTarget, cx: &mut Context<Self>) {
        // New edits need a new warning before a close may discard anything.
        self.persistence.discard_on_close = false;
        let saver = self.saver(target);
        saver.revision += 1;
        let revision = saver.revision;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                if this.saver(target).revision == revision {
                    this.start_save(target, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Note that `target` changed without starting a save; the close path
    /// (which starts every pending save) picks it up.
    /// Leaves a confirmed "close again to discard" in place: this runs on the
    /// close path itself, not for a new edit.
    pub(super) fn mark_unsaved(&mut self, target: SaveTarget) {
        self.saver(target).revision += 1;
    }

    /// Save now (structural edits such as adding a pane or deleting a note).
    pub(super) fn save_now(&mut self, target: SaveTarget, cx: &mut Context<Self>) {
        self.persistence.discard_on_close = false;
        self.saver(target).revision += 1;
        self.start_save(target, cx);
    }

    fn start_save(&mut self, target: SaveTarget, cx: &mut Context<Self>) {
        let saver = self.saver(target);
        if saver.in_flight || saver.saved == saver.revision {
            return;
        }
        saver.in_flight = true;
        let revision = saver.revision;
        // A write returns the `(old, new)` ids of notes stored under a new id.
        type Write = Box<dyn FnOnce() -> anyhow::Result<Vec<(u64, u64)>> + Send>;
        if self.persistence.load_failed.contains(&target) {
            let saver = self.saver(target);
            saver.in_flight = false;
            let message = format!(
                "{} could not be loaded, so changes are not saved; restart to try again",
                target.what_capitalized()
            );
            saver.failed = Some(message.clone());
            self.set_status(message, true);
            return;
        }
        let write: Write = match target {
            SaveTarget::Layouts => {
                let layouts = self.panes.layouts.clone();
                Box::new(move || layouts.save().map(|()| Vec::new()))
            }
            SaveTarget::Presets => {
                let presets = self.presets.store.clone();
                Box::new(move || presets.save().map(|()| Vec::new()))
            }
            SaveTarget::Session => {
                let windows = self.window_config();
                let cameras = self.camera_snapshot();
                let run = self.saves.run.clone();
                let imported = self.saves.sources.handled.clone();
                Box::new(move || {
                    let session = veyveytool_storage::session()?;
                    session.set("detached-panes", &windows)?;
                    session.set("canvas-cameras", &cameras)?;
                    session.set("saves-run", &run)?;
                    session.set("saves-imported", &imported)?;
                    Ok(Vec::new())
                })
            }
            SaveTarget::MapInstances => {
                let instances = self.maps.instances.clone();
                Box::new(move || instances.save().map(|()| Vec::new()))
            }
            SaveTarget::Runs => {
                let runs = self.saves.runs.clone();
                Box::new(move || veyveytool_core::saves::save_runs(&runs).map(|()| Vec::new()))
            }
            SaveTarget::Workspaces => {
                let workspaces = self.workspaces.store.clone();
                Box::new(move || veyveytool_core::custom::save(&workspaces).map(|()| Vec::new()))
            }
            SaveTarget::ActNames => {
                let acts = self.acts.book.clone();
                Box::new(move || acts.save().map(|()| Vec::new()))
            }
            #[cfg(feature = "inspector")]
            SaveTarget::StrategyNotes => {
                if self.inspector.notes.failed {
                    let saver = self.saver(target);
                    saver.in_flight = false;
                    saver.failed =
                        Some("Strategy notes could not be loaded, so changes are not saved".into());
                    self.set_status(
                        "Strategy notes could not be loaded, so changes are not saved (see the error above, then restart)".into(),
                        true,
                    );
                    return;
                }
                let notes = self.inspector.notes.book.clone();
                Box::new(move || crate::tools::save_notes(&notes))
            }
        };
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { write() }).await;
            let _ = this.update(cx, |this, cx| {
                let saver = this.saver(target);
                saver.in_flight = false;
                match result {
                    Ok(moved) => {
                        #[cfg(feature = "inspector")]
                        this.renumber_notes(&moved);
                        #[cfg(not(feature = "inspector"))]
                        let _ = moved;
                        let saver = this.saver(target);
                        saver.saved = saver.saved.max(revision);
                        saver.failed = None;
                        if !this.persistence.savers.values().any(|s| s.failed.is_some()) {
                            this.persistence.discard_on_close = false;
                        }
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        saver.failed = Some(message.clone());
                        let what = target.what();
                        let close_hint = if this.persistence.discard_on_close {
                            ". Close again to discard these changes"
                        } else {
                            ""
                        };
                        this.set_status(format!("Save {what}: {message}{close_hint}"), true);
                    }
                }
                // Edits made while this save ran.
                if this.saver(target).revision > revision
                    && !(this.persistence.quitting && this.persistence.discard_on_close)
                {
                    this.start_save(target, cx);
                }
                if this.persistence.quitting && this.persistence.discard_on_close {
                    if !this.persistence.savers.values().any(|s| s.in_flight) {
                        this.quit_now(cx);
                    }
                } else if this.persistence.quitting {
                    if this.persistence.savers.values().any(|s| s.failed.is_some()) {
                        // Stay open so the error can be read and the edit isn't lost.
                        this.persistence.quitting = false;
                    } else if !this.pending() {
                        this.quit_now(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Storage opened (or failed to) at startup: take what's stored, show
    /// import and load problems, and bring back detached panes.
    pub(super) fn storage_opened(
        &mut self,
        result: anyhow::Result<Stored>,
        cx: &mut Context<Self>,
    ) {
        let mut problems = Vec::new();
        let mut windows = Ok(Default::default());
        match result {
            Ok(stored) => {
                problems.extend(stored.warnings);
                windows = stored.windows;
                self.restore_cameras(stored.cameras);
                match stored.acts {
                    Ok(acts) => {
                        self.acts.book = acts;
                        self.acts.loaded = true;
                    }
                    Err(error) => {
                        self.acts.failed = true;
                        problems.push(format!("Load act names: {error:#}"));
                    }
                }
                let mut failed = |target: SaveTarget, error: anyhow::Error| {
                    problems.push(format!("Load {}: {error:#}", target.what()));
                    self.persistence.load_failed.insert(target);
                };
                match stored.custom {
                    Ok(custom) => self.workspaces.store = custom,
                    Err(error) => failed(SaveTarget::Workspaces, error),
                }
                match stored.presets {
                    Ok(presets) => self.presets.store = presets,
                    Err(error) => failed(SaveTarget::Presets, error),
                }
                match stored.layouts {
                    Ok(layouts) => self.panes.layouts = layouts,
                    Err(error) => failed(SaveTarget::Layouts, error),
                }
                match stored.instances {
                    Ok(instances) => self.maps.instances = instances,
                    Err(error) => failed(SaveTarget::MapInstances, error),
                }
                self.saves.sources.handled.extend(stored.imported);
                match stored.runs {
                    Ok(runs) => {
                        self.saves.run = stored.run.filter(|run| runs.get(run).is_some());
                        self.saves.runs = runs;
                    }
                    Err(error) => failed(SaveTarget::Runs, error),
                }
            }
            Err(error) => {
                self.acts.failed = true;
                self.persistence.load_failed.extend([
                    SaveTarget::Workspaces,
                    SaveTarget::Presets,
                    SaveTarget::Layouts,
                    SaveTarget::MapInstances,
                    SaveTarget::Runs,
                ]);
                problems.push(format!("Open user data: {error:#}"));
            }
        }
        self.persistence.stores_loaded = true;
        for feature in &mut self.workspace.features {
            feature.load_layout(&self.panes.layouts);
        }
        // Defer secondary detached windows so opening them never re-enters the
        // main window's `open_window` callback and never delays frame #0.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| this.restore_windows(windows, cx));
        })
        .detach();
        if !problems.is_empty() {
            self.set_status(problems.join("; "), true);
        }
        cx.notify();
    }

    pub(super) fn acts_not_ready(&self) -> &'static str {
        if self.acts.failed {
            "Act names could not be loaded; restart to try again"
        } else {
            "Act names are still loading"
        }
    }

    fn pending(&self) -> bool {
        self.persistence
            .savers
            .values()
            .any(|s| s.in_flight || (s.saved < s.revision && s.failed.is_none()))
    }

    /// The main window wants to close: true closes now; false keeps it open
    /// until pending saves land (then quits), or shows why they failed.
    pub(super) fn close_requested(&mut self, cx: &mut Context<Self>) -> bool {
        self.finish_splits(cx);
        if self.persistence.discard_on_close {
            // Confirmed: no more retries; only let a write already running finish.
            if self.persistence.savers.values().any(|s| s.in_flight) {
                self.persistence.quitting = true;
                return false;
            }
            return self.quit_now(cx);
        }
        let unsaved: Vec<String> = self
            .persistence
            .savers
            .values()
            .filter(|s| s.saved < s.revision)
            .filter_map(|s| s.failed.clone())
            .collect();
        let targets: Vec<SaveTarget> = self.persistence.savers.keys().copied().collect();
        for target in targets {
            // Start debounced saves (and retry failed ones) instead of waiting.
            self.start_save(target, cx);
        }
        if !unsaved.is_empty() {
            // A second close request discards them.
            self.persistence.discard_on_close = true;
            self.set_status(
                format!(
                    "Not saved: {}. Close again to discard these changes",
                    unsaved.join("; ")
                ),
                true,
            );
            return false;
        }
        if self.pending() {
            self.persistence.quitting = true;
            self.feedback.status = "Saving before closing…".into();
            cx.notify();
            return false;
        }
        self.quit_now(cx)
    }

    /// "Not saved" (with the reason on hover) when a background save failed.
    /// Saving itself is automatic, so success shows nothing.
    pub(super) fn save_indicator(&self, target: SaveTarget) -> Option<AnyElement> {
        let SaveState::Failed(error) = self.save_state(target) else {
            return None;
        };
        Some(
            div()
                .id(SharedString::from(format!("save-state-{target:?}")))
                .flex_shrink_0()
                .text_size(px(11.))
                .text_color(rgb(0xf85149))
                .child("Not saved")
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(error.clone()).build(window, cx)
                })
                .into_any_element(),
        )
    }

    /// Read / Live / Source switch for a notes editor, plus the failed-save
    /// label and any extra buttons, as one row above the note.
    pub(super) fn note_toolbar(
        &self,
        id: &str,
        target: SaveTarget,
        extra: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut modes = row().gap_0p5();
        for mode in NoteMode::ALL {
            modes = modes.child(
                self.button(
                    format!("note-mode-{id}-{mode:?}"),
                    mode.label(),
                    Action::NoteMode(mode),
                    true,
                    cx,
                )
                .ghost()
                .xsmall()
                .selected(self.persistence.note_mode == mode)
                .tooltip(mode.tip()),
            );
        }
        row()
            .h(px(28.))
            .gap_1()
            .flex_shrink_0()
            .child(modes)
            .child(div().flex_1())
            .children(self.save_indicator(target))
            .children(extra)
    }
}

/// Note text as Markdown for the preview: each `[[link]]` shows as `label(inner)`
/// (or its inner text) in code style.
pub(super) fn markdown_with_links(text: &str, label: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        let Some(close) = rest[open + 2..].find("]]") else {
            break;
        };
        let inner = &rest[open + 2..open + 2 + close];
        out.push_str(&rest[..open]);
        out.push('`');
        out.push_str(
            &label(inner)
                .unwrap_or_else(|| inner.to_owned())
                .replace('`', "'"),
        );
        out.push('`');
        rest = &rest[open + 2 + close + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn links_become_code_spans() {
        let text = "Dodge **left** at [[attack:3000]] then [[act:1]].";
        assert_eq!(
            super::markdown_with_links(text, |inner| (inner == "act:1").then(|| "Act 1".into())),
            "Dodge **left** at `attack:3000` then `Act 1`."
        );
        assert_eq!(super::markdown_with_links("[[open", |_| None), "[[open");
    }
}
