//! Item loadouts (Items) and grace or bonfire presets (Travel).
use super::*;
use gpui::component::menu::DropdownMenu as _;
use veyveytool_core::library::presets::{Command, Edit, Kind, Presets, Shelf};

/// A preset pane action; edits go to the service, which owns the files.
#[derive(Clone, Debug)]
pub(in crate::app) enum PresetAction {
    New(Shelf),
    Confirm(Shelf),
    Cancel,
    Add(FeatureContext, Shelf),
    Remove(Shelf, usize),
    Run(Shelf),
    Delete(Shelf),
    ImportFile(Shelf),
    Paste(Shelf),
    ExportFile(Shelf),
    Copy(Shelf),
}

fn file_name(shelf: Shelf) -> &'static str {
    match (shelf.game, shelf.kind) {
        // What TarnishedTool calls them.
        (Game::EldenRing, Kind::Loadout) => "CustomLoadouts.json",
        (Game::EldenRing, Kind::Graces) => "GracePresets.json",
        (_, Kind::Loadout) => "Loadouts.json",
        (_, Kind::Graces) => "BonfirePresets.json",
    }
}

impl Desktop {
    fn stored(&self, shelf: Shelf) -> &Presets {
        self.snapshot.presets.of(shelf.game)
    }

    pub(in crate::app) fn preset_names(&self, shelf: Shelf) -> Vec<String> {
        self.stored(shelf).names(shelf.kind)
    }

    /// The preset shown of `shelf`: the one just imported, the last one chosen,
    /// else the first.
    fn current_preset(&self, shelf: Shelf) -> Option<String> {
        let names = self.preset_names(shelf);
        if let Some((_, before)) = (self.presets.importing.as_ref()).filter(|(s, _)| *s == shelf)
            && let Some(new) = names.iter().find(|name| !before.contains(name))
        {
            return Some(new.clone());
        }
        self.presets
            .chosen
            .get(&shelf)
            .filter(|name| names.contains(name))
            .cloned()
            .or_else(|| names.into_iter().next())
    }

    pub(in crate::app) fn choose_preset(&mut self, shelf: Shelf, name: String) {
        self.presets.importing = None;
        self.presets.chosen.insert(shelf, name);
    }

    fn import_presets(&mut self, shelf: Shelf, text: String) {
        self.presets.importing = Some((shelf, self.preset_names(shelf)));
        self.preset_edit(shelf.game, Edit::Import(shelf.kind, text));
    }

    fn preset_edit(&mut self, game: Game, edit: Edit) {
        self.request(Request::Preset(game, Command::Edit(edit)));
    }

    pub(in crate::app) fn preset_action(
        &mut self,
        action: PresetAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = |this: &mut Self, shelf: Shelf| {
            let name = this.current_preset(shelf);
            if name.is_none() {
                this.set_status(format!("Create a {} first", shelf.noun()), true);
            }
            name
        };
        match action {
            PresetAction::New(shelf) => {
                self.presets.draft = Some((shelf, String::new()));
                self.focus_after_menu(Field::ItemPresetName(shelf), window, cx);
            }
            PresetAction::Cancel => self.presets.draft = None,
            PresetAction::Confirm(shelf) => {
                let name = self
                    .presets
                    .draft
                    .take()
                    .map(|(_, name)| name.trim().to_owned())
                    .unwrap_or_default();
                self.choose_preset(shelf, name.clone());
                self.preset_edit(shelf.game, Edit::Create(shelf.kind, name));
            }
            PresetAction::Add(context, shelf) => {
                let Some(name) = current(self, shelf) else {
                    return;
                };
                let feature = self.workspace.ensure(context);
                let Some(index) = feature.selected else {
                    return;
                };
                let edit = match shelf.kind {
                    Kind::Loadout => Edit::AddItem(
                        name,
                        Box::new(library::Action {
                            game: context.game,
                            library: feature.library,
                            index,
                            operation: library::Operation::Spawn,
                            quantity: feature.quantity.clone(),
                            upgrade: feature.upgrade.clone(),
                            modifier: feature.modifier,
                            affinity: feature.affinity,
                        }),
                    ),
                    Kind::Graces => Edit::AddGrace(name, index),
                };
                self.preset_edit(shelf.game, edit);
            }
            PresetAction::Remove(shelf, index) => {
                if let Some(name) = current(self, shelf) {
                    self.preset_edit(shelf.game, Edit::Remove(shelf.kind, name, index));
                }
            }
            PresetAction::Run(shelf) => {
                if let Some(name) = current(self, shelf) {
                    self.request(Request::Preset(shelf.game, Command::Run(shelf.kind, name)));
                }
            }
            PresetAction::Delete(shelf) => {
                let Some(name) = current(self, shelf) else {
                    return;
                };
                if self.presets.deleting.as_ref() != Some(&(shelf, name.clone())) {
                    self.presets.deleting = Some((shelf, name));
                    cx.notify();
                    return;
                }
                self.presets.deleting = None;
                self.presets.chosen.remove(&shelf);
                self.presets.importing = None;
                self.preset_edit(shelf.game, Edit::Delete(shelf.kind, name));
            }
            PresetAction::Paste(shelf) => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                if text.trim().is_empty() {
                    self.set_status("Clipboard is empty".into(), true);
                } else {
                    self.import_presets(shelf, text);
                }
            }
            PresetAction::Copy(shelf) => match self.stored(shelf).export(shelf.kind) {
                Ok(json) => {
                    let count = self.preset_names(shelf).len();
                    cx.write_to_clipboard(ClipboardItem::new_string(json));
                    self.set_status(format!("Copied {count} as JSON"), false);
                }
                Err(error) => self.set_status(format!("{error:#}"), true),
            },
            PresetAction::ImportFile(shelf) => {
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(format!("Import {}s", shelf.noun()).into()),
                });
                cx.spawn(async move |this, cx| {
                    let result = picker.await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(Ok(Some(paths))) => {
                                if let Some(file) = paths.into_iter().next() {
                                    match std::fs::read_to_string(&file) {
                                        Ok(text) => this.import_presets(shelf, text),
                                        Err(error) => this.set_status(
                                            format!("Read {}: {error}", file.display()),
                                            true,
                                        ),
                                    }
                                }
                            }
                            Ok(Ok(None)) => {}
                            _ => this.set_status(
                                "File dialog unavailable; paste the JSON instead".into(),
                                true,
                            ),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            PresetAction::ExportFile(shelf) => {
                let json = match self.stored(shelf).export(shelf.kind) {
                    Ok(json) => json,
                    Err(error) => {
                        self.set_status(format!("{error:#}"), true);
                        return;
                    }
                };
                let dir = veyveytool_storage::data_dir()
                    .map(|d| d.join("exports"))
                    .ok()
                    .filter(|d| std::fs::create_dir_all(d).is_ok())
                    .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
                let picker = cx.prompt_for_new_path(&dir, Some(file_name(shelf)));
                cx.spawn(async move |this, cx| {
                    let result = picker.await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(Ok(Some(file))) => match std::fs::write(&file, &json) {
                                Ok(()) => this
                                    .set_status(format!("Exported to {}", file.display()), false),
                                Err(error) => this
                                    .set_status(format!("Write {}: {error}", file.display()), true),
                            },
                            Ok(Ok(None)) => {}
                            _ => this.set_status(
                                "File dialog unavailable; copy the JSON instead".into(),
                                true,
                            ),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    pub(super) fn presets_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(shelf) = Shelf::of(context) else {
            return div().into_any_element();
        };
        let current = self.current_preset(shelf);
        let labels = current
            .as_deref()
            .and_then(|name| self.stored(shelf).labels(shelf.kind, name))
            .unwrap_or_default();
        let header = self.preset_header(context, shelf, current.as_deref(), window, cx);
        let draft = self
            .presets
            .draft
            .clone()
            .filter(|(of, _)| *of == shelf)
            .map(|(_, draft)| self.preset_draft_row(context, shelf, draft, window, cx));
        column()
            .size_full()
            .gap_2()
            .px_3()
            .py_1()
            .child(header)
            .children(draft)
            .when(current.is_some(), |view| {
                view.child(self.preset_buttons(context, shelf, !labels.is_empty(), cx))
            })
            .child(self.preset_entries(shelf, current.is_some(), &labels, cx))
            .into_any_element()
    }

    /// The choice of preset, with the buttons to make, delete and share one.
    fn preset_header(
        &mut self,
        context: FeatureContext,
        shelf: Shelf,
        current: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let noun = shelf.noun();
        let names = self.preset_names(shelf);
        let mut header = row().gap_1();
        if names.is_empty() {
            header = header.child(muted(format!("No {noun}s yet.")).flex_1());
        } else {
            let selected = current.and_then(|name| names.iter().position(|n| n == name));
            header = header.child(div().flex_1().min_w_0().child(self.select(
                (context, Selection::Preset(shelf)),
                names,
                selected,
                match shelf.kind {
                    Kind::Loadout => "Choose a loadout",
                    Kind::Graces => "Choose a preset",
                },
                window,
                cx,
            )));
        }
        header
            .child(self.icon_button(
                format!("preset-new-{shelf:?}"),
                "add",
                format!("New {noun}"),
                Action::Preset(PresetAction::New(shelf)),
                true,
                cx,
            ))
            .when_some(current, |header, name| {
                let confirming = (self.presets.deleting.as_ref())
                    .is_some_and(|(of, asked)| *of == shelf && asked == name);
                header.child(self.icon_button(
                    format!("preset-delete-{shelf:?}"),
                    if confirming { "check" } else { "delete" },
                    if confirming {
                        format!("Click again to delete {name}")
                    } else {
                        format!("Delete {noun}")
                    },
                    Action::Preset(PresetAction::Delete(shelf)),
                    true,
                    cx,
                ))
            })
            .child(preset_menu(shelf, cx))
    }

    fn preset_draft_row(
        &mut self,
        context: FeatureContext,
        shelf: Shelf,
        draft: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        row()
            .gap_2()
            .child(
                div().flex_1().child(
                    self.input(
                        context,
                        Field::ItemPresetName(shelf),
                        draft,
                        "Name",
                        window,
                        cx,
                    )
                    .small(),
                ),
            )
            .child(
                self.button(
                    format!("preset-save-{shelf:?}"),
                    "Create",
                    Action::Preset(PresetAction::Confirm(shelf)),
                    true,
                    cx,
                )
                .small()
                .primary(),
            )
            .child(
                self.button(
                    format!("preset-cancel-{shelf:?}"),
                    "Cancel",
                    Action::Preset(PresetAction::Cancel),
                    true,
                    cx,
                )
                .small()
                .ghost(),
            )
    }

    fn preset_entries(
        &mut self,
        shelf: Shelf,
        has_preset: bool,
        labels: &[String],
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut list = column();
        if has_preset && labels.is_empty() {
            list = list.child(muted(format!("No {}s yet.", shelf.entry())));
        }
        for (i, text) in labels.iter().enumerate() {
            list = list.child(
                row()
                    .min_h(dp(ROW_HEIGHT))
                    .gap_2()
                    .child(label(text.clone()).truncate().flex_1().min_w_0())
                    .child(
                        self.icon_button(
                            format!("preset-remove-{shelf:?}-{i}"),
                            "close",
                            format!("Remove {text}"),
                            Action::Preset(PresetAction::Remove(shelf, i)),
                            !self.is_working(),
                            cx,
                        )
                        .xsmall(),
                    ),
            );
        }
        let scroll = self
            .ui
            .scrolls
            .entry(format!("presets-{shelf:?}"))
            .or_default()
            .clone();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id(SharedString::from(format!("presets-{shelf:?}")))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(list),
            )
            .vertical_scrollbar(&scroll)
    }

    /// Buttons to add the entry selected in the browser and to run the preset.
    fn preset_buttons(
        &mut self,
        context: FeatureContext,
        shelf: Shelf,
        has_entries: bool,
        cx: &Context<Self>,
    ) -> Div {
        let feature = self.workspace.ensure(context);
        let addable = feature.selected.is_some()
            && match shelf.kind {
                Kind::Loadout => feature.library == Library::Items,
                Kind::Graces => feature.library == Library::Checkpoints,
            };
        let attached = self.snapshot.connection.is_some() && self.snapshot.game == Some(shelf.game);
        let idle = !self.is_working();
        row()
            .gap_2()
            .child(
                self.button(
                    format!("preset-add-{shelf:?}"),
                    format!("Add to {}", shelf.noun()),
                    Action::Preset(PresetAction::Add(context, shelf)),
                    addable && idle,
                    cx,
                )
                .small()
                .tooltip(match shelf.kind {
                    Kind::Loadout => "Add the selected item with its options".into(),
                    Kind::Graces => format!("Add the selected {}", shelf.entry()),
                }),
            )
            .child(div().flex_1())
            .child(
                self.button(
                    format!("preset-run-{shelf:?}"),
                    match shelf.kind {
                        Kind::Loadout => "Spawn",
                        Kind::Graces if shelf.game == Game::DarkSouls2 => "Light",
                        Kind::Graces => "Unlock",
                    },
                    Action::Preset(PresetAction::Run(shelf)),
                    attached && idle && has_entries,
                    cx,
                )
                .small()
                .primary()
                .when(!attached, |s| {
                    s.tooltip(format!("Attach to {} first", shelf.game))
                }),
            )
    }
}

fn preset_menu(shelf: Shelf, cx: &Context<Desktop>) -> impl IntoElement + use<> {
    let desktop = cx.entity();
    Button::new(SharedString::from(format!("presets-menu-{shelf:?}")))
        .ghost()
        .icon(icon("more"))
        .tooltip("Import and export")
        .accessibility_label("Import and export")
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            menu.item(Desktop::menu_action(
                &desktop,
                match (shelf.game, shelf.kind) {
                    (Game::EldenRing, _) => "Import TarnishedTool or ERTool file",
                    (Game::DarkSouls2 | Game::DarkSouls3, Kind::Loadout) => {
                        "Import SilkySouls file"
                    }
                    _ => "Import from file",
                },
                Action::Preset(PresetAction::ImportFile(shelf)),
            ))
            .item(Desktop::menu_action(
                &desktop,
                "Paste from clipboard",
                Action::Preset(PresetAction::Paste(shelf)),
            ))
            .separator()
            .item(Desktop::menu_action(
                &desktop,
                "Export to file",
                Action::Preset(PresetAction::ExportFile(shelf)),
            ))
            .item(Desktop::menu_action(
                &desktop,
                "Copy as JSON",
                Action::Preset(PresetAction::Copy(shelf)),
            ))
        })
}
