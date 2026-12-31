//! Rename editing, serialized persistence and portable label exchange.
use super::*;
use gpui::component::menu::PopupMenu;
use std::sync::Weak;
use veyveytool_labels::{Book, Key, Kind, Scope};

gpui::actions!(symbol_names, [RenameSelected, ResetSelected]);

#[derive(Default)]
pub(super) struct State {
    pub book: Book,
    loaded: bool,
    loading: bool,
    writable: bool,
    saving: bool,
    save_again: bool,
    pub edit: Option<Editing>,
}

/// The name that is being typed.
pub(super) struct Editing {
    /// What gets the name, which can be the same thing in several scripts.
    pub keys: Vec<Key>,
    input: Entity<InputState>,
    /// The row it is typed in, else the bar above the page. One of them only:
    /// an input can't be in two places.
    row: Option<String>,
}

#[derive(Clone, Debug)]
pub(in crate::app) enum Edit {
    Rename(Key),
    /// In the row with this name.
    RenameIn(Vec<Key>, String),
    Reset(Key),
    Save,
    Cancel,
    Export,
    Import,
    /// Names for the special effects of a game, from a file.
    ImportList(Title),
    RemoveList(Title),
}

pub(super) fn scope(
    title: Title,
    data: &Arc<EnemyData>,
    script: usize,
    function: Option<usize>,
) -> Scope {
    let source = &data.scripts[script];
    let mut scope = Scope {
        game: title.short().into(),
        script: format!("{}:{}", source.battle_id, source.file),
        function: function
            .filter(|i| source.functions[*i].depth > 0)
            .map(|i| source.functions[i].name.clone()),
        functions: source
            .functions
            .iter()
            .map(|function| function.name.clone())
            .collect(),
        locals: function
            .map(|i| source.functions[i].params.iter().cloned().collect())
            .unwrap_or_default(),
    };
    if let Some(i) = function {
        // Parsing a whole function is slow and views ask on every frame:
        // remember each function's locals. The weak reference keeps the
        // enemy's address from being used again while it's a key.
        type Locals = HashMap<(usize, usize, usize), (Weak<EnemyData>, Vec<String>)>;
        thread_local! {
            static LOCALS: std::cell::RefCell<Locals> = std::cell::RefCell::default();
        }
        let key = (Arc::as_ptr(data) as usize, script, i);
        let locals = LOCALS.with(|cache| {
            if let Some((_, locals)) = cache.borrow().get(&key) {
                return locals.clone();
            }
            let written = source.lua.as_ref().and_then(|lua| lua.functions.get(i));
            let written = written.into_iter().flat_map(|function| {
                let locals = function.locals.iter().map(|local| &local.name);
                locals
                    .chain(&function.upvalues)
                    .map(|name| name.to_string())
            });
            let text = match &source.code {
                Some(code) => code.text(i).text,
                None => source.functions[i].source(),
            };
            let locals: Vec<String> = veyveytool_labels::symbols(&scope, &text)
                .into_iter()
                .filter(|s| s.key.kind == Kind::Local)
                .map(|s| s.key.raw)
                .chain(written)
                .collect();
            let mut cache = cache.borrow_mut();
            if cache.len() > 512 {
                cache.clear();
            }
            cache.insert(key, (Arc::downgrade(data), locals.clone()));
            locals
        });
        scope.locals.extend(locals);
    }
    scope
}

type MenuBuilder = Box<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

impl Desktop {
    pub(super) fn labels_ready_for_import(&self) -> bool {
        let state = &self.inspector.labels;
        !state.loading && !state.saving && (!state.loaded || state.writable)
    }

    pub(in crate::app) fn ensure_labels(&mut self, cx: &mut Context<Self>) {
        if self.inspector.labels.loaded || self.inspector.labels.loading {
            return;
        }
        self.inspector.labels.loading = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut book = veyveytool_storage::global()?.labels()?;
                    let (lists, problem) = effects::load()?;
                    book.effects = lists.into();
                    anyhow::Ok((book, problem))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.inspector.labels;
                state.loaded = true;
                state.loading = false;
                match result {
                    Ok((book, problem)) => {
                        state.book = book;
                        state.writable = true;
                        if let Some(error) = problem {
                            this.set_status(format!("Load special effect names: {error:#}"), true);
                        }
                    }
                    Err(error) => this.set_status(format!("Load symbol names: {error:#}"), true),
                }
                this.labels_changed();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn labels_changed(&mut self) {
        self.acts.changes += 1;
        self.inspector.lua.clear();
    }

    pub(super) fn save_labels(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.inspector.labels;
        if !state.writable {
            return;
        }
        if state.saving {
            state.save_again = true;
            return;
        }
        state.saving = true;
        let book = state.book.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { veyveytool_storage::global()?.save_labels(&book) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.inspector.labels.saving = false;
                if let Err(error) = result {
                    this.set_status(format!("Save symbol names: {error:#}"), true);
                }
                if std::mem::take(&mut this.inspector.labels.save_again) {
                    this.save_labels(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn label_edit(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        match edit {
            Edit::Rename(_) | Edit::RenameIn(..) => {
                let (keys, row) = match edit {
                    Edit::RenameIn(keys, row) => (keys, Some(row)),
                    Edit::Rename(key) => (vec![key], None),
                    _ => return,
                };
                if !self.inspector.labels.writable {
                    self.set_status(
                        "Symbol names are unavailable; check the configuration file and restart"
                            .into(),
                        true,
                    );
                    return;
                }
                let book = &self.inspector.labels.book;
                let value = keys.iter().find_map(|key| book.name(key));
                let value = value.unwrap_or_default().to_owned();
                let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
                input.update(cx, |input, cx| {
                    input.focus(window, cx);
                    input.select_all(window, cx);
                });
                cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.label_edit(Edit::Save, window, cx);
                    }
                })
                .detach();
                self.inspector.labels.edit = Some(Editing { keys, input, row });
            }
            Edit::Save => {
                let Some(Editing { keys, input, .. }) = &self.inspector.labels.edit else {
                    return;
                };
                let name = input.read(cx).value();
                let book = &mut self.inspector.labels.book;
                match keys.iter().try_for_each(|key| book.set(key.clone(), &name)) {
                    Ok(()) => {
                        self.inspector.labels.edit = None;
                        self.labels_changed();
                        self.save_labels(cx);
                        self.set_status("Saved name".into(), false);
                    }
                    Err(error) => self.set_status(format!("Rename: {error:#}"), true),
                }
            }
            Edit::Reset(key) => {
                if self.inspector.labels.writable {
                    match self.inspector.labels.book.set(key, "") {
                        Ok(()) => {
                            self.inspector.labels.edit = None;
                            self.labels_changed();
                            self.save_labels(cx);
                            self.set_status("Reset symbol name".into(), false);
                        }
                        Err(error) => self.set_status(format!("Reset: {error:#}"), true),
                    }
                }
            }
            Edit::Cancel => self.inspector.labels.edit = None,
            Edit::ImportList(title) => self.import_effects(title, cx),
            Edit::RemoveList(title) => self.remove_effects(title, cx),
            Edit::Export => {
                let book = self.inspector.labels.book.clone();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let path = config::dir()?.join("exports/symbol-labels.json");
                            book.save(&path)?;
                            Ok::<_, anyhow::Error>(path)
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(path) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    path.display().to_string(),
                                ));
                                this.set_status(
                                    format!(
                                        "Exported symbol names to {} (path copied)",
                                        path.display()
                                    ),
                                    false,
                                );
                            }
                            Err(error) => {
                                this.set_status(format!("Export symbol names: {error:#}"), true)
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Edit::Import => {
                if !self.inspector.labels.writable {
                    return;
                }
                let text = cx
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .unwrap_or_default();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            if text.trim_start().starts_with('{') {
                                Book::from_json(&text)
                            } else {
                                Book::from_json(&std::fs::read_to_string(text.trim())?)
                            }
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        match result
                            .and_then(|incoming| this.inspector.labels.book.merge(&incoming))
                        {
                            Ok(report) => {
                                this.labels_changed();
                                this.save_labels(cx);
                                this.set_status(
                                    format!(
                                        "Imported {} symbol names · {} conflicts kept local",
                                        report.added,
                                        report.conflicts.len()
                                    ),
                                    false,
                                );
                            }
                            Err(error) => {
                                this.set_status(format!("Import symbol names: {error:#}"), true)
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    pub(super) fn label_editor(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let edit = self.inspector.labels.edit.as_ref();
        let Editing { keys, input, .. } = edit.filter(|edit| edit.row.is_none())?;
        let key = keys.first()?;
        Some(
            row()
                .gap_2()
                .px_2()
                .py_1()
                .items_center()
                .child(label(format!("Rename {}", key.describe())).text_size(dp(12.)))
                .child(div().flex_1().min_w_0().child(Input::new(input).small()))
                .child(
                    self.chip(
                        "label-save",
                        "Save",
                        InspectorAction::Label(Edit::Save),
                        false,
                        cx,
                    )
                    .xsmall(),
                )
                .child(
                    self.chip(
                        "label-reset",
                        "Reset name",
                        InspectorAction::Label(Edit::Reset(key.clone())),
                        false,
                        cx,
                    )
                    .xsmall(),
                )
                .child(
                    self.chip(
                        "label-cancel",
                        "Cancel",
                        InspectorAction::Label(Edit::Cancel),
                        false,
                        cx,
                    )
                    .xsmall(),
                )
                .into_any_element(),
        )
    }

    /// Where a name is typed, when that is in the row with this name.
    pub(in crate::app) fn label_input(&self, row_id: &str, cx: &Context<Self>) -> Option<Div> {
        let edit = self.inspector.labels.edit.as_ref();
        let Editing { input, .. } = edit.filter(|edit| edit.row.as_deref() == Some(row_id))?;
        let save = InspectorAction::Label(Edit::Save);
        let save = self.chip(format!("save-{row_id}"), "Save", save, false, cx);
        Some(
            row()
                .flex_1()
                .gap_1()
                .child(div().flex_1().min_w_0().child(Input::new(input).small()))
                .child(save.xsmall()),
        )
    }

    /// Stops typing a name in a row. Says whether one was typed.
    pub(in crate::app) fn cancel_name(&mut self) -> bool {
        let edit = &mut self.inspector.labels.edit;
        edit.take_if(|edit| edit.row.is_some()).is_some()
    }

    /// A special effect of a character by its name, which can be changed
    /// right there, or its number.
    pub(in crate::app) fn effect_name(
        &self,
        game: Game,
        id: i64,
        row_id: String,
        cx: &Context<Self>,
    ) -> Div {
        let number = id.to_string();
        let Some(title) = title_of(game) else {
            return row().child(label(number));
        };
        let key = Key::effect(title.short(), id);
        if let Some(input) = self.label_input(&row_id, cx) {
            return input;
        }
        let name = self.inspector.labels.book.name(&key).map(str::to_owned);
        row()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(label(number).flex_shrink_0())
            .children(name.map(|name| label(name).flex_1().min_w_0().truncate()))
            .child(
                self.icon_button(
                    format!("name-{row_id}"),
                    "edit",
                    "Rename",
                    Action::Inspector(InspectorAction::Label(Edit::RenameIn(vec![key], row_id))),
                    true,
                    cx,
                )
                .xsmall(),
            )
    }

    pub(super) fn symbol_menu(
        &self,
        scope: Scope,
        text: String,
        cx: &Context<Self>,
    ) -> MenuBuilder {
        /// So many names have an entry each, more a menu of their own.
        const DIRECT: usize = 4;
        let desktop = cx.entity();
        // Parsed when the menu opens: rows build menus on every frame.
        Box::new(move |mut menu, window, cx| {
            let mut keys: Vec<_> = veyveytool_labels::symbols(&scope, &text)
                .into_iter()
                .map(|s| s.key)
                .filter(|key| {
                    key.kind != Kind::Global
                        || key.raw.contains('_')
                        // Not the word a sentence begins with, nor one that
                        // joins two of them.
                        || (key.raw.bytes().skip(1).any(|b| b.is_ascii_uppercase())
                            && !matches!(key.raw.as_str(), "OR" | "AND" | "NOT"))
                })
                .collect();
            if let Some(raw) = text
                .strip_prefix("State ")
                .map(str::trim)
                .filter(|s| s.parse::<i64>().is_ok())
            {
                keys.push(scope.key(Kind::State, raw));
            }
            keys.sort();
            keys.dedup();
            let named: Vec<_> = {
                let book = &desktop.read(cx).inspector.labels.book;
                keys.iter()
                    .filter(|key| book.own_name(key).is_some())
                    .cloned()
                    .collect()
            };
            if keys.len() <= DIRECT {
                for key in &keys {
                    menu = menu.item(Self::menu_action(
                        &desktop,
                        format!("Rename {}", key.describe()),
                        Action::Inspector(InspectorAction::Label(Edit::Rename(key.clone()))),
                    ));
                }
            } else {
                let desktop = desktop.clone();
                let keys = keys.clone();
                menu = menu.submenu("Rename", window, cx, move |mut menu, _, _| {
                    for key in &keys {
                        menu = menu.item(Self::menu_action(
                            &desktop,
                            key.describe(),
                            Action::Inspector(InspectorAction::Label(Edit::Rename(key.clone()))),
                        ));
                    }
                    menu
                });
            }
            for key in &named {
                menu = menu.item(Self::menu_action(
                    &desktop,
                    format!("Reset name of {}", key.describe()),
                    Action::Inspector(InspectorAction::Label(Edit::Reset(key.clone()))),
                ));
            }
            menu
        })
    }

    pub(super) fn named_text(&self, scope: &Scope, text: &str) -> String {
        if let Some(raw) = text.strip_prefix("State ")
            && let Some(name) = self
                .inspector
                .labels
                .book
                .name(&scope.key(Kind::State, raw.trim()))
        {
            return name.into();
        }
        self.inspector.labels.book.render(scope, text).text
    }
}
