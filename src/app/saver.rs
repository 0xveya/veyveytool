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
    /// Pins and groups.
    Sidebar,
    /// The size of the interface.
    Scale,
    NoteSettings,
    /// Which screen Home is.
    Home,
    /// The one in use, and its file.
    Theme,
    Layouts,
    /// The order of groups, and what is hidden.
    Pages,
    Presets,
    MapInstances,
    /// The runs saves are for.
    Runs,
    /// The hits counted in the runs.
    Tallies,
    /// How the splits look in the Hits tab.
    HitLook,
    /// What has an icon.
    Icons,
    /// Detached windows and canvas views in session.sqlite.
    Session,
    ActNames,
    /// Global hotkeys.
    Hotkeys,
    #[cfg(feature = "inspector")]
    StrategyNotes,
}

/// What was stored, by database, as one opens without the other.
pub(super) struct Stored {
    warnings: Vec<String>,
    data: anyhow::Result<Data>,
    session: anyhow::Result<SessionItems>,
}

/// Everything loaded from `data.sqlite` at startup, each on its own so one
/// unreadable store doesn't hide the others.
struct Data {
    acts: anyhow::Result<veyveytool_core::acts::ActBook>,
    custom: anyhow::Result<veyveytool_core::custom::Workspaces>,
    presets: anyhow::Result<veyveytool_core::presets::Presets>,
    layouts: anyhow::Result<veyveytool_core::workspace::SavedLayouts>,
    instances: anyhow::Result<veyveytool_core::maps::instances::Instances>,
    runs: anyhow::Result<veyveytool_runs::Runs>,
    tallies: anyhow::Result<std::collections::BTreeMap<String, veyveytool_hits::Tally>>,
    icons: anyhow::Result<veyveytool_icons::Icons>,
}

/// What `session.sqlite` holds: how things were left, not data.
#[derive(Default)]
struct SessionItems {
    windows: veyveytool_core::workspace::WindowConfig,
    cameras: std::collections::HashMap<u64, [f32; 2]>,
    /// The run that was open in the Saves tab.
    run: Option<String>,
    /// Other organizers' saves that were imported or dismissed.
    imported: std::collections::BTreeSet<String>,
    hits: veyveytool_core::hits::Kept,
    /// What was used last.
    recent: veyveytool_core::home::Recent,
    #[cfg(feature = "inspector")]
    /// How fights are shown.
    look: super::inspector::Look,
    #[cfg(feature = "inspector")]
    pictures: super::inspector::Pictures,
}

impl SessionItems {
    fn load(session: &veyveytool_storage::Session) -> anyhow::Result<Self> {
        Ok(Self {
            windows: session.load("detached-panes")?.unwrap_or_default(),
            cameras: session.load("canvas-cameras")?.unwrap_or_default(),
            run: session.load("saves-run")?,
            imported: session.load("saves-imported")?.unwrap_or_default(),
            hits: session.load("hits")?.unwrap_or_default(),
            // Ones of a newer version are no reason to lose the rest.
            recent: session.load("recent").ok().flatten().unwrap_or_default(),
            #[cfg(feature = "inspector")]
            look: session
                .load("fight-look")
                .ok()
                .flatten()
                .unwrap_or_default(),
            #[cfg(feature = "inspector")]
            pictures: session
                .load("fight-pictures")
                .ok()
                .flatten()
                .unwrap_or_default(),
        })
    }

    fn save(&self, session: &veyveytool_storage::Session) -> anyhow::Result<()> {
        session.set("detached-panes", &self.windows)?;
        session.set("canvas-cameras", &self.cameras)?;
        session.set("saves-run", &self.run)?;
        session.set("saves-imported", &self.imported)?;
        session.set("hits", &self.hits)?;
        session.set("recent", &self.recent)?;
        #[cfg(feature = "inspector")]
        {
            session.set("fight-look", &self.look)?;
            session.set("fight-pictures", &self.pictures)?;
        }
        Ok(())
    }
}

/// Open storage (migrating and importing the first time) and load every
/// store. Blocks; run it on a background thread at startup so it overlaps with
/// window and GPU initialization.
pub(super) fn load_stored() -> Stored {
    let mut stored = Stored::load(Data::load, || {
        SessionItems::load(veyveytool_storage::session()?)
    });
    if let Ok(data) = veyveytool_storage::global() {
        stored.warnings.extend(data.warnings().iter().cloned());
    }
    if let Ok(session) = veyveytool_storage::session() {
        stored.warnings.extend(session.warnings().iter().cloned());
    }
    stored
}

impl Stored {
    fn load(
        data: impl FnOnce() -> anyhow::Result<Data>,
        session: impl FnOnce() -> anyhow::Result<SessionItems> + Send,
    ) -> Self {
        std::thread::scope(|scope| {
            let session = scope.spawn(session);
            let data = data();
            let session = (session.join()).unwrap_or_else(|_| Err(anyhow::anyhow!("it panicked")));
            Self {
                warnings: Vec::new(),
                data,
                session,
            }
        })
    }
}

impl Data {
    fn load() -> anyhow::Result<Self> {
        veyveytool_storage::global()?;
        Ok(Self {
            acts: veyveytool_core::acts::ActBook::load(),
            custom: veyveytool_core::custom::load(),
            presets: veyveytool_core::presets::Presets::load(),
            layouts: veyveytool_core::workspace::SavedLayouts::load(),
            instances: veyveytool_core::maps::instances::Instances::load(),
            runs: veyveytool_core::saves::load_runs(),
            tallies: veyveytool_core::hits::load_tallies(),
            icons: veyveytool_core::icons::load(),
        })
    }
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
            Self::Sidebar => "the sidebar",
            Self::Scale => "the size",
            Self::NoteSettings => "how notes are written",
            Self::Home => "Home",
            Self::Theme => "the theme",
            Self::HitLook => "how hits look",
            Self::Layouts => "pane layouts",
            Self::Pages => "how pages are arranged",
            Self::Presets => "saved layouts",
            Self::MapInstances => "map notes",
            Self::Runs => "runs",
            Self::Tallies => "hits",
            Self::Icons => "icons",
            Self::Session => "window positions",
            Self::ActNames => "act names",
            Self::Hotkeys => "hotkeys",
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
            SaveTarget::Sidebar => {
                let sidebar = self.ui.pins.clone();
                Box::new(move || sidebar.save().map(|()| Vec::new()))
            }
            SaveTarget::Scale => {
                let scale = self.ui.scale;
                Box::new(move || scale.save().map(|()| Vec::new()))
            }
            SaveTarget::NoteSettings => {
                let settings = self.notes.settings;
                Box::new(move || settings.save().map(|()| Vec::new()))
            }
            SaveTarget::Home => {
                let home = self.home.settings.clone();
                Box::new(move || home.save().map(|()| Vec::new()))
            }
            SaveTarget::Theme => {
                let themes = self.ui.look.themes.clone();
                Box::new(move || themes.save().map(|()| Vec::new()))
            }
            SaveTarget::Layouts => {
                let layouts = self.panes.layouts.clone();
                Box::new(move || layouts.save().map(|()| Vec::new()))
            }
            SaveTarget::Pages => {
                let pages = self.panes.pages.clone();
                Box::new(move || pages.save().map(|()| Vec::new()))
            }
            SaveTarget::Presets => {
                let presets = self.presets.store.clone();
                Box::new(move || presets.save().map(|()| Vec::new()))
            }
            SaveTarget::Session => {
                #[cfg(feature = "inspector")]
                let shown = self.fights_kept(&config::layer());
                let items = SessionItems {
                    windows: self.window_config(),
                    cameras: self.camera_snapshot(),
                    run: (self.saves.run.clone()).or_else(|| self.persistence.unread_run.clone()),
                    imported: self.saves.sources.handled.clone(),
                    hits: self.hits.kept.clone(),
                    recent: self.home.recent.clone(),
                    #[cfg(feature = "inspector")]
                    look: shown.flowchart,
                    #[cfg(feature = "inspector")]
                    pictures: shown.pictures,
                };
                Box::new(move || {
                    items.save(veyveytool_storage::session()?)?;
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
            SaveTarget::Tallies => {
                let tallies = self.hits.board.tallies().clone();
                Box::new(move || veyveytool_core::hits::save_tallies(tallies).map(|()| Vec::new()))
            }
            SaveTarget::HitLook => {
                let look = self.hits.look.clone();
                Box::new(move || veyveytool_core::hits::save_look(&look).map(|()| Vec::new()))
            }
            SaveTarget::Icons => {
                let icons = self.icons.all.clone();
                Box::new(move || veyveytool_core::icons::save(&icons).map(|()| Vec::new()))
            }
            SaveTarget::Workspaces => {
                let workspaces = self.workspaces.store.clone();
                Box::new(move || veyveytool_core::custom::save(&workspaces).map(|()| Vec::new()))
            }
            SaveTarget::ActNames => {
                let acts = self.acts.book.clone();
                Box::new(move || acts.save().map(|()| Vec::new()))
            }
            SaveTarget::Hotkeys => {
                let hotkeys = self.hotkeys.config.clone();
                Box::new(move || hotkeys.save().map(|()| Vec::new()))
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
    pub(super) fn storage_opened(&mut self, stored: Stored, cx: &mut Context<Self>) {
        let mut problems = stored.warnings;
        let mut session = stored.session.unwrap_or_else(|error| {
            problems.push(format!("Load {}: {error:#}", SaveTarget::Session.what()));
            self.persistence.load_failed.insert(SaveTarget::Session);
            SessionItems::default()
        });
        match stored.data {
            Ok(stored) => {
                match stored.acts {
                    Ok(acts) => {
                        self.acts.book = acts;
                        self.acts.changes += 1;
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
                    Ok(mut custom) => {
                        let before = veyveytool_core::config::Layer::default();
                        veyveytool_core::custom::written::add(&mut custom, &before);
                        self.workspaces.store = custom;
                    }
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
                match stored.runs {
                    Ok(runs) => {
                        self.saves.run = session.run.take().filter(|run| runs.get(run).is_some());
                        self.saves.runs = runs;
                    }
                    Err(error) => failed(SaveTarget::Runs, error),
                }
                match stored.tallies {
                    Ok(tallies) => self.hits.board = veyveytool_hits::Board::new(tallies),
                    Err(error) => failed(SaveTarget::Tallies, error),
                }
                match stored.icons {
                    Ok(icons) => self.icons.all = icons,
                    Err(error) => failed(SaveTarget::Icons, error),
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
                    SaveTarget::Tallies,
                    SaveTarget::Icons,
                ]);
                problems.push(format!("Open user data: {error:#}"));
            }
        }
        // Still there when the runs weren't read, for the next start.
        self.persistence.unread_run = session.run;
        self.hits.kept = session.hits;
        self.home.recent = session.recent;
        #[cfg(feature = "inspector")]
        {
            self.persistence.fights = inspector::Shown {
                flowchart: session.look,
                pictures: session.pictures,
            };
            let shown = config::layer().over("bosses", self.persistence.fights);
            self.show_fights(shown);
        }
        self.restore_cameras(session.cameras);
        self.saves.sources.handled.extend(session.imported);
        self.persistence.stores_loaded = true;
        // Nothing else does without an attached game.
        self.feed_overlay();
        for feature in &mut self.workspace.features {
            let page = self.panes.pages.page(feature.context);
            feature.load_layout(&self.panes.layouts, page.hidden_panes());
        }
        // Defer secondary detached windows so opening them never re-enters the
        // main window's `open_window` callback and never delays frame #0.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| this.restore_windows(session.windows, cx));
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
                .text_size(dp(11.))
                .text_color(BAD.rgb())
                .child("Not saved")
                .tooltip(move |window, cx| crate::app::widgets::tip(error.clone(), window, cx))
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
        let vim = self.notes.settings.vim;
        let vim = self
            .button(
                format!("note-vim-{id}"),
                "Vim",
                Action::NoteVim(!vim),
                true,
                cx,
            )
            .ghost()
            .xsmall()
            .selected(vim)
            .tooltip("Vim's keys in every note");
        row()
            .h(dp(28.))
            .gap_1()
            .flex_shrink_0()
            .child(modes)
            .child(vim)
            .child(div().flex_1())
            .child(
                self.icon_button(
                    format!("note-find-{id}"),
                    "search",
                    "Search in every note · Ctrl+Shift+F",
                    Action::FindNote { in_text: true },
                    true,
                    cx,
                )
                .xsmall(),
            )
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

    #[test]
    fn a_session_opens_without_the_other_database() {
        let stored = super::Stored::load(
            || anyhow::bail!("no such disk"),
            || {
                Ok(super::SessionItems {
                    run: Some("any%".into()),
                    ..Default::default()
                })
            },
        );
        assert!(stored.data.is_err());
        assert_eq!(stored.session.unwrap().run.as_deref(), Some("any%"));
    }

    #[test]
    fn a_session_reads_back_what_it_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let session = veyveytool_storage::Session::open(dir.path(), None).unwrap();
        let mut recent = veyveytool_core::home::Recent::default();
        recent.add(veyveytool_core::home::Thing::Run("any%".into()), 5);
        for run in [None, Some("any%".to_owned()), None] {
            let items = super::SessionItems {
                run,
                recent: recent.clone(),
                cameras: [(3, [1.5, -2.0])].into(),
                imported: ["organizer".to_owned()].into(),
                hits: veyveytool_core::hits::Kept {
                    runs: [("dark-souls-3".to_owned(), "any%".to_owned())].into(),
                    ..Default::default()
                },
                #[cfg(feature = "inspector")]
                look: crate::app::inspector::Look::List,
                #[cfg(feature = "inspector")]
                pictures: crate::app::inspector::Pictures {
                    moves: false,
                    play: true,
                },
                ..Default::default()
            };
            items.save(&session).unwrap();
            let read = super::SessionItems::load(&session).unwrap();
            assert_eq!(read.run, items.run);
            assert_eq!(read.recent, items.recent);
            assert_eq!(read.cameras, items.cameras);
            assert_eq!(read.imported, items.imported);
            assert_eq!(read.hits, items.hits);
            #[cfg(feature = "inspector")]
            assert_eq!((read.look, read.pictures), (items.look, items.pictures));
        }
    }
}
