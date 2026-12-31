//! Pick what travels, then preview the same plan the command line uses.
use super::*;
use anyhow::Context as _;
use saver::{SaveState, SaveTarget};
use std::{path::PathBuf, sync::Arc};
use veyveytool_note_files::{
    self as files, Choice as Resolution, Library as Notes, Plan, Selection, State,
};

#[derive(Clone)]
pub(in crate::app) enum FileAction {
    Import,
    Choose { folder: bool, run: bool },
    Read(PathBuf, bool),
    Paste,
    Export(Option<Selection>),
    Format(Selection),
    Save(Selection, &'static str),
    Write(Selection, PathBuf),
    Resolve(Resolution),
    Apply,
    Undo,
    Close,
}

#[derive(Default)]
pub(super) struct Dialog {
    busy: bool,
    preview: Option<(Arc<Plan>, Resolution)>,
    report: Option<(String, Vec<String>, bool)>,
}

fn item(title: impl Into<String>, detail: impl Into<String>, action: FileAction) -> PickItem {
    PickItem {
        title: title.into(),
        detail: detail.into(),
        action: Action::NoteFile(action),
        game: None,
    }
}

pub(in crate::app) fn commands() -> [PickItem; 3] {
    [
        item(
            "Import notes",
            "Markdown · .veynote · JSON",
            FileAction::Import,
        ),
        item(
            "Export notes",
            "Markdown · .veynote",
            FileAction::Export(None),
        ),
        item("Undo note import", "Notes", FileAction::Undo),
    ]
}

impl Desktop {
    pub(in crate::app) fn note_file_buttons(
        &self,
        id: &str,
        scope: Option<Selection>,
        cx: &Context<Self>,
    ) -> Div {
        row()
            .child(
                self.icon_button(
                    format!("notes-in-{id}"),
                    "arrow-down",
                    "Import notes",
                    Action::NoteFile(FileAction::Import),
                    true,
                    cx,
                )
                .xsmall(),
            )
            .child(
                self.icon_button(
                    format!("notes-out-{id}"),
                    "arrow-up",
                    "Export notes",
                    Action::NoteFile(FileAction::Export(scope)),
                    true,
                    cx,
                )
                .xsmall(),
            )
    }

    fn note_scopes(&self, scope: Option<Selection>) -> Vec<PickItem> {
        let mut items = Vec::new();
        let mut add = |name: String, detail: &str, selection| {
            items.push(item(name, detail, FileAction::Format(selection)))
        };
        if let Some(scope) = scope {
            let title = match &scope {
                Selection::Boss(_, _) => "This boss",
                Selection::Workspace(_) => "This workspace",
                Selection::Maps(_) => "This map",
                Selection::Split(run, _) => {
                    add("This run".into(), "All splits", Selection::Run(run.clone()));
                    "This split"
                }
                _ => "This note",
            };
            add(title.into(), "", scope);
        }
        add("All notes".into(), "", Selection::All);
        add("Map notes".into(), "All maps", Selection::Maps(None));
        add("Blank run template".into(), "Markdown", Selection::Template);
        for game in veyveytool_core::custom::GAMES {
            add(
                game.to_string(),
                "Game",
                Selection::Game(veyveytool_core::route::game_id(game).into()),
            );
        }
        #[cfg(feature = "inspector")]
        add("Sekiro".into(), "Game", Selection::Game("sekiro".into()));
        for r in &self.saves.runs.entries {
            add(r.name.clone(), "Run", Selection::Run(r.key.clone()));
        }
        for w in &self.workspaces.store.entries {
            if !w.notes.is_empty() {
                add(w.name.clone(), "Workspace", Selection::Workspace(w.id));
            }
        }
        #[cfg(feature = "inspector")]
        for note in &self.inspector.notes.book.notes {
            add(note.title.clone(), &note.game, Selection::Note(note.id));
        }
        items
    }

    fn notes_writable(&mut self) -> bool {
        for target in [
            SaveTarget::Workspaces,
            SaveTarget::MapInstances,
            SaveTarget::Runs,
            #[cfg(feature = "inspector")]
            SaveTarget::StrategyNotes,
        ] {
            if self.persistence.load_failed.contains(&target)
                || !matches!(self.save_state(target), SaveState::Idle | SaveState::Saved)
            {
                self.set_status(
                    "Notes have unsaved changes or could not be loaded".into(),
                    true,
                );
                return false;
            }
        }
        #[cfg(feature = "inspector")]
        if !self.strategy_import_ready() {
            self.set_status(
                "Strategy notes or names are busy or failed to load".into(),
                true,
            );
            return false;
        }
        true
    }

    pub(in crate::app) fn note_file_action(
        &mut self,
        action: FileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use FileAction::*;
        if self.notes.files.busy {
            return;
        }
        match action {
            Import => {
                let mut items = vec![
                    item(
                        "Choose file…",
                        "Markdown · .veynote · JSON",
                        Choose {
                            folder: false,
                            run: false,
                        },
                    ),
                    item(
                        "Choose folder…",
                        "Obsidian · Markdown",
                        Choose {
                            folder: true,
                            run: false,
                        },
                    ),
                    item(
                        "Run from headings…",
                        "Markdown",
                        Choose {
                            folder: false,
                            run: true,
                        },
                    ),
                    item("Paste path or JSON", "Clipboard", Paste),
                    commands()[2].clone(),
                ];
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text())
                    && text.trim().ends_with(".md")
                {
                    items.push(item(
                        "Run from clipboard path",
                        "Markdown",
                        Read(PathBuf::from(text.trim()), true),
                    ));
                }
                self.open_combo(
                    items,
                    "Import notes or paste a path…",
                    |text| {
                        (!text.is_empty()).then(|| item(text, "Import", Read(text.into(), false)))
                    },
                    window,
                    cx,
                );
            }
            Choose { folder, run } => {
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: !folder,
                    directories: folder,
                    multiple: false,
                    prompt: Some("Import notes".into()),
                });
                cx.spawn(async move |this, cx| {
                    let result = picker.await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(Ok(Some(paths))) => this.read_note_drop(&paths, run, cx),
                            Ok(Ok(None)) => {}
                            _ => this.set_status("Could not open the file picker".into(), true),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Read(path, run) => self.read_note_drop(&[path], run, cx),
            Paste => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .unwrap_or_default();
                if text.trim().starts_with('{') {
                    self.preview_notes(move || files::clipboard(&text), cx);
                } else {
                    self.read_note_drop(&[PathBuf::from(text.trim())], false, cx);
                }
            }
            Export(scope) => {
                #[cfg(feature = "inspector")]
                self.ensure_notes(cx);
                self.open_picker(self.note_scopes(scope), "Export notes…", window, cx);
            }
            Format(scope) => {
                let mut items = vec![item("Markdown", ".md", Save(scope.clone(), "md"))];
                if !matches!(scope, Selection::Template) {
                    items.push(item(
                        "Markdown with images",
                        ".veynote",
                        Save(scope.clone(), "veynote"),
                    ));
                }
                self.open_combo(
                    items,
                    "Save as or paste a path…",
                    move |text| {
                        (text.ends_with(".md") || text.ends_with(".veynote"))
                            .then(|| item(text, "Export", Write(scope.clone(), text.into())))
                    },
                    window,
                    cx,
                );
            }
            Save(scope, ext) => {
                let dir = dirs::document_dir()
                    .or_else(dirs::home_dir)
                    .unwrap_or_default();
                let picker = cx.prompt_for_new_path(&dir, Some(&format!("Notes.{ext}")));
                cx.spawn(async move |this, cx| {
                    let result = picker.await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(Ok(Some(mut path))) => {
                                if path.extension().is_none() {
                                    path.set_extension(ext);
                                }
                                this.write_notes_file(scope, path, cx);
                            }
                            Ok(Ok(None)) => {}
                            _ => this.set_status("Could not open the file picker".into(), true),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Write(scope, path) => self.write_notes_file(scope, path, cx),
            Resolve(choice) => {
                if let Some((_, resolution)) = &mut self.notes.files.preview {
                    *resolution = choice;
                }
            }
            Apply | Undo => {
                if !self.notes_writable() {
                    return;
                }
                let undo = matches!(action, Undo);
                let preview = self.notes.files.preview.take();
                self.notes.files.busy = true;
                let task = cx.background_spawn(async move {
                    let db = veyveytool_storage::global()?;
                    if undo {
                        return Notes::from_rows(db.undo_note_import()?);
                    }
                    let (plan, choice) = preview.context("No import preview")?;
                    plan.apply(
                        choice,
                        db,
                        &veyveytool_storage::data_dir()?.join("notes-media"),
                    )
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    let _ = this.update(cx, |this, cx| {
                        this.notes.files = Dialog::default();
                        match result {
                            Ok(lib) => {
                                this.install_notes(lib);
                                if undo {
                                    this.set_status("Undid note import".into(), false);
                                } else {
                                    this.notes.files.report =
                                        Some(("Notes imported".into(), vec![], true));
                                }
                            }
                            Err(e) => this.set_status(format!("{e:#}"), true),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Close => self.notes.files = Dialog::default(),
        }
        cx.notify();
    }

    fn install_notes(&mut self, mut lib: Notes) {
        #[cfg(feature = "inspector")]
        self.install_strategy_notes(lib.notes, lib.labels);
        self.notes.pictures = Default::default();
        self.workspaces.notes.clear();
        self.workspaces.store.entries = lib.workspaces;
        veyveytool_core::custom::written::add(&mut self.workspaces.store, &Default::default());
        self.workspaces.open = self
            .workspaces
            .open
            .filter(|id| self.workspaces.store.get(*id).is_some());
        self.maps.notes.clear();
        self.maps.instances.entries = lib.maps;
        veyveytool_core::ready::rename_old(&mut lib.runs);
        for run in &lib.runs {
            if let Some(old) = self.saves.runs.get(&run.key)
                && old != run
            {
                self.hits.board.edited(old, run);
            }
        }
        self.saves.runs.entries = lib.runs;
        self.saves.run = self
            .saves
            .run
            .take()
            .filter(|key| self.saves.runs.get(key).is_some());
        self.reload_note_search();
    }

    pub(in crate::app) fn read_note_drop(
        &mut self,
        paths: &[PathBuf],
        run: bool,
        cx: &mut Context<Self>,
    ) {
        let [path] = paths else {
            self.set_status("Choose one file or folder".into(), true);
            return;
        };
        let path = path.clone();
        let game = veyveytool_core::route::game_id(self.context().game);
        self.preview_notes(move || files::read(&path, Some(game), run), cx);
    }

    fn preview_notes(
        &mut self,
        read: impl FnOnce() -> anyhow::Result<files::Document> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.notes.files.busy {
            return;
        }
        self.notes.files.busy = true;
        let task = cx.background_spawn(async move {
            Plan::new(veyveytool_storage::global()?.note_rows()?, read()?)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.notes.files.busy = false;
                match result {
                    Ok(plan) => this.notes.files.preview = Some((Arc::new(plan), Resolution::Mine)),
                    Err(e) => this.set_status(format!("Import notes: {e:#}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn write_notes_file(&mut self, scope: Selection, path: PathBuf, cx: &mut Context<Self>) {
        if !self.notes_writable() {
            return;
        }
        let saves = self.saves.every_note().to_vec();
        let task = cx.background_spawn(async move {
            let warnings = crate::note_files::export(&path, scope, Some(saves))?;
            anyhow::Ok((path, warnings))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((path, warnings)) => {
                        let done = format!("Exported {}", path.display());
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            path.display().to_string(),
                        ));
                        if warnings.is_empty() {
                            this.set_status(done, false);
                        } else {
                            this.notes.files.report = Some((done, warnings, false));
                        }
                    }
                    Err(e) => this.set_status(format!("Export notes: {e:#}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::app) fn note_dialog_open(&self) -> bool {
        let d = &self.notes.files;
        d.busy || d.preview.is_some() || d.report.is_some()
    }

    pub(in crate::app) fn note_dialog(&self, cx: &Context<Self>) -> Option<AnyElement> {
        use FileAction::*;
        let d = &self.notes.files;
        if !self.note_dialog_open() {
            return None;
        }
        let button = |id: &'static str, title: &'static str, action, enabled| {
            self.button(id, title, Action::NoteFile(action), enabled, cx)
                .small()
        };
        let mut panel = column()
            .w(dp(560.))
            .max_w_full()
            .max_h_full()
            .p_4()
            .gap_3()
            .bg(BG.rgb())
            .rounded_lg()
            .shadow_lg();
        let mut footer = row().gap_2();
        let mut list = column()
            .id("note-changes")
            .max_h(dp(340.))
            .overflow_y_scroll();
        let warnings = if d.busy {
            panel = panel.child(widgets::page_title("Working…"));
            &[][..]
        } else if let Some((plan, choice)) = &d.preview {
            panel = panel
                .child(widgets::page_title("Import notes"))
                .child(label(plan.summary()));
            for (state, name) in &plan.rows {
                let color = match state {
                    State::New => ACCENT.get(),
                    State::Same => MUTED.get(),
                    State::Changed | State::Conflict => WARNING.get(),
                };
                list = list.child(
                    row()
                        .h(dp(29.))
                        .flex_shrink_0()
                        .child(
                            label(format!("{state:?}"))
                                .text_color(rgb(color))
                                .w(dp(88.)),
                        )
                        .child(label(name.clone()).flex_1().truncate()),
                );
            }
            let can_apply = plan.rows.iter().any(|(s, _)| {
                *s == State::New || (*s != State::Same && *choice != Resolution::Mine)
            });
            if plan
                .rows
                .iter()
                .any(|(s, _)| matches!(s, State::Changed | State::Conflict))
            {
                for (id, title, r) in [
                    ("mine", "Keep mine", Resolution::Mine),
                    ("theirs", "Take theirs", Resolution::Theirs),
                    ("both", "Keep both", Resolution::Both),
                ] {
                    footer = footer.child(
                        button(id, title, Resolve(r), true)
                            .ghost()
                            .selected(*choice == r),
                    );
                }
            }
            footer = footer
                .child(div().flex_1())
                .child(button("cancel-import", "Cancel", Close, true).ghost())
                .child(button("apply-import", "Import", Apply, can_apply).primary());
            plan.warnings()
        } else {
            let (title, warnings, can_undo) = d.report.as_ref()?;
            panel = panel.child(widgets::page_title(title.clone()));
            footer = footer.child(div().flex_1());
            if *can_undo {
                footer = footer.child(button("undo-notes", "Undo", Undo, true));
            }
            footer = footer.child(button("close-notes", "Done", Close, true).primary());
            warnings.as_slice()
        };
        list = list.children(
            warnings
                .iter()
                .map(|w| label(w.clone()).text_color(WARNING.rgb()).flex_shrink_0()),
        );
        panel = panel.child(list).child(footer);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x000000aa))
                .child(panel)
                .into_any_element(),
        )
    }
}
