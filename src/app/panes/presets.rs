//! Elden Ring loadouts (Items) and grace presets (Travel).
use super::*;
use gpui::component::menu::DropdownMenu as _;
use veyveytool_core::library::presets::{Command, Edit, Kind};

/// A preset pane action; edits go to the service, which owns the file.
#[derive(Clone, Debug)]
pub(in crate::app) enum PresetAction {
    New(Kind),
    Confirm(Kind),
    Cancel,
    Add(FeatureContext, Kind),
    Remove(Kind, usize),
    Run(Kind),
    Delete(Kind),
    ImportFile(Kind),
    Paste(Kind),
    ExportFile(Kind),
    Copy(Kind),
}

pub(in crate::app) fn kind(context: FeatureContext) -> Kind {
    if context.section == Section::Items {
        Kind::Loadout
    } else {
        Kind::Graces
    }
}

fn file_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Loadout => "CustomLoadouts.json",
        Kind::Graces => "GracePresets.json",
    }
}

impl Desktop {
    /// The preset shown for `kind`: the last one chosen, else the first.
    fn current_preset(&self, kind: Kind) -> Option<String> {
        let names = self.snapshot.er_presets.names(kind);
        self.presets
            .er_preset
            .get(&kind)
            .filter(|name| names.contains(name))
            .cloned()
            .or_else(|| names.into_iter().next())
    }

    fn preset_edit(&mut self, edit: Edit) {
        self.request(Request::ErPreset(Command::Edit(edit)));
    }

    pub(in crate::app) fn preset_action(
        &mut self,
        action: PresetAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = |this: &mut Self, kind: Kind| {
            let name = this.current_preset(kind);
            if name.is_none() {
                this.set_status(format!("Create a {} first", kind.noun()), true);
            }
            name
        };
        match action {
            PresetAction::New(kind) => {
                self.presets.er_preset_draft = Some((kind, String::new()));
                self.focus_after_menu(Field::ErPresetName(kind), window, cx);
            }
            PresetAction::Cancel => self.presets.er_preset_draft = None,
            PresetAction::Confirm(kind) => {
                let name = self
                    .presets
                    .er_preset_draft
                    .take()
                    .map(|(_, name)| name.trim().to_owned())
                    .unwrap_or_default();
                self.presets.er_preset.insert(kind, name.clone());
                self.preset_edit(Edit::Create(kind, name));
            }
            PresetAction::Add(context, kind) => {
                let Some(name) = current(self, kind) else {
                    return;
                };
                let feature = self.workspace.ensure(context);
                let Some(index) = feature.selected else {
                    return;
                };
                let edit = match kind {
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
                self.preset_edit(edit);
            }
            PresetAction::Remove(kind, index) => {
                if let Some(name) = current(self, kind) {
                    self.preset_edit(Edit::Remove(kind, name, index));
                }
            }
            PresetAction::Run(kind) => {
                if let Some(name) = current(self, kind) {
                    self.request(Request::ErPreset(Command::Run(kind, name)));
                }
            }
            PresetAction::Delete(kind) => {
                let Some(name) = current(self, kind) else {
                    return;
                };
                if self.presets.er_preset_delete.as_ref() != Some(&(kind, name.clone())) {
                    self.presets.er_preset_delete = Some((kind, name));
                    cx.notify();
                    return;
                }
                self.presets.er_preset_delete = None;
                self.presets.er_preset.remove(&kind);
                self.preset_edit(Edit::Delete(kind, name));
            }
            PresetAction::Paste(kind) => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                if text.trim().is_empty() {
                    self.set_status("Clipboard is empty".into(), true);
                } else {
                    self.preset_edit(Edit::Import(kind, text));
                }
            }
            PresetAction::Copy(kind) => match self.snapshot.er_presets.export(kind) {
                Ok(json) => {
                    let count = self.snapshot.er_presets.names(kind).len();
                    cx.write_to_clipboard(ClipboardItem::new_string(json));
                    self.set_status(format!("Copied {count} as TarnishedTool JSON"), false);
                }
                Err(error) => self.set_status(format!("{error:#}"), true),
            },
            PresetAction::ImportFile(kind) => {
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(format!("Import {}s (.json)", kind.noun()).into()),
                });
                cx.spawn(async move |this, cx| {
                    let result = picker.await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(Ok(Some(paths))) => {
                                if let Some(file) = paths.into_iter().next() {
                                    match std::fs::read_to_string(&file) {
                                        Ok(text) => this.preset_edit(Edit::Import(kind, text)),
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
            PresetAction::ExportFile(kind) => {
                let json = match self.snapshot.er_presets.export(kind) {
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
                let picker = cx.prompt_for_new_path(&dir, Some(file_name(kind)));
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
        if context.game != Game::EldenRing {
            return column()
                .p_3()
                .child(muted("Presets are Elden Ring only."))
                .into_any_element();
        }
        let kind = kind(context);
        let current = self.current_preset(kind);
        let labels = current
            .as_deref()
            .and_then(|name| self.snapshot.er_presets.labels(kind, name))
            .unwrap_or_default();
        let header = self.preset_header(context, current.as_deref(), window, cx);
        let draft = self
            .presets
            .er_preset_draft
            .clone()
            .filter(|(k, _)| *k == kind)
            .map(|(_, draft)| self.preset_draft_row(context, draft, window, cx));
        column()
            .size_full()
            .gap_2()
            .p_2()
            .child(header)
            .children(draft)
            .child(self.preset_entries(context, current.is_some(), &labels, cx))
            .when(current.is_some(), |view| {
                view.child(self.preset_footer(context, !labels.is_empty(), cx))
            })
            .into_any_element()
    }

    /// The choice of preset, with the buttons to make, delete and share one.
    fn preset_header(
        &mut self,
        context: FeatureContext,
        current: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let kind = kind(context);
        let noun = kind.noun();
        let names = self.snapshot.er_presets.names(kind);
        let mut header = row().gap_1();
        if names.is_empty() {
            header = header.child(muted(format!("No {noun}s yet.")).flex_1());
        } else {
            let selected = current.and_then(|name| names.iter().position(|n| n == name));
            header = header.child(div().flex_1().min_w_0().child(self.select(
                (context, Selection::Preset(kind)),
                names,
                selected,
                match kind {
                    Kind::Loadout => "Choose a loadout",
                    Kind::Graces => "Choose a preset",
                },
                window,
                cx,
            )));
        }
        header
            .child(self.icon_button(
                format!("preset-new-{kind:?}"),
                "add",
                format!("New {noun}"),
                Action::Preset(PresetAction::New(kind)),
                true,
                cx,
            ))
            .when_some(current, |header, name| {
                let confirming = (self.presets.er_preset_delete.as_ref())
                    .is_some_and(|(k, asked)| *k == kind && asked == name);
                header.child(self.icon_button(
                    format!("preset-delete-{kind:?}"),
                    if confirming { "check" } else { "delete" },
                    if confirming {
                        format!("Click again to delete {name}")
                    } else {
                        format!("Delete {noun}")
                    },
                    Action::Preset(PresetAction::Delete(kind)),
                    true,
                    cx,
                ))
            })
            .child(preset_menu(kind, cx))
    }

    fn preset_draft_row(
        &mut self,
        context: FeatureContext,
        draft: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let kind = kind(context);
        row()
            .gap_2()
            .child(
                div().flex_1().child(
                    self.input(
                        context,
                        Field::ErPresetName(kind),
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
                    format!("preset-save-{kind:?}"),
                    "Create",
                    Action::Preset(PresetAction::Confirm(kind)),
                    true,
                    cx,
                )
                .small()
                .primary(),
            )
            .child(
                self.button(
                    format!("preset-cancel-{kind:?}"),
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
        context: FeatureContext,
        has_preset: bool,
        labels: &[String],
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let kind = kind(context);
        let mut list = column();
        if has_preset && labels.is_empty() {
            let entries = match kind {
                Kind::Loadout => "items",
                Kind::Graces => "graces",
            };
            list = list.child(muted(format!("No {entries} yet.")).px_1());
        }
        for (i, text) in labels.iter().enumerate() {
            list = list.child(
                row()
                    .min_h(px(ROW_HEIGHT))
                    .gap_2()
                    .px_1()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(label(text.clone()).truncate().flex_1().min_w_0())
                    .child(
                        self.icon_button(
                            format!("preset-remove-{kind:?}-{i}"),
                            "close",
                            format!("Remove {text}"),
                            Action::Preset(PresetAction::Remove(kind, i)),
                            self.practice.pending.is_none(),
                            cx,
                        )
                        .xsmall(),
                    ),
            );
        }
        let scroll = self
            .ui
            .scrolls
            .entry(format!("presets-{context:?}"))
            .or_default()
            .clone();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id(SharedString::from(format!("presets-{context:?}")))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(list),
            )
            .vertical_scrollbar(&scroll)
    }

    /// Buttons to add the entry selected in the browser and to run the preset.
    fn preset_footer(
        &mut self,
        context: FeatureContext,
        has_entries: bool,
        cx: &Context<Self>,
    ) -> Div {
        let kind = kind(context);
        let feature = self.workspace.ensure(context);
        let addable = feature.selected.is_some()
            && match kind {
                Kind::Loadout => feature.library == Library::Items,
                Kind::Graces => feature.library == Library::Checkpoints,
            };
        let attached =
            self.snapshot.connection.is_some() && self.snapshot.game == Some(Game::EldenRing);
        let idle = self.practice.pending.is_none();
        row()
            .gap_2()
            .child(
                self.button(
                    format!("preset-add-{kind:?}"),
                    format!("Add to {}", kind.noun()),
                    Action::Preset(PresetAction::Add(context, kind)),
                    addable && idle,
                    cx,
                )
                .small()
                .tooltip(match kind {
                    Kind::Loadout => "Add the selected item with its options",
                    Kind::Graces => "Add the selected grace",
                }),
            )
            .child(div().flex_1())
            .child(
                self.button(
                    format!("preset-run-{kind:?}"),
                    match kind {
                        Kind::Loadout => "Spawn",
                        Kind::Graces => "Unlock",
                    },
                    Action::Preset(PresetAction::Run(kind)),
                    attached && idle && has_entries,
                    cx,
                )
                .small()
                .primary()
                .when(!attached, |s| s.tooltip("Attach to Elden Ring first")),
            )
    }
}

fn preset_menu(kind: Kind, cx: &Context<Desktop>) -> impl IntoElement + use<> {
    let desktop = cx.entity();
    Button::new(SharedString::from(format!("presets-menu-{kind:?}")))
        .ghost()
        .icon(icon("more"))
        .tooltip("Import and export")
        .accessibility_label("Import and export")
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            menu.item(Desktop::menu_action(
                &desktop,
                "Import TarnishedTool file…",
                Action::Preset(PresetAction::ImportFile(kind)),
            ))
            .item(Desktop::menu_action(
                &desktop,
                "Paste from clipboard",
                Action::Preset(PresetAction::Paste(kind)),
            ))
            .separator()
            .item(Desktop::menu_action(
                &desktop,
                "Export to file…",
                Action::Preset(PresetAction::ExportFile(kind)),
            ))
            .item(Desktop::menu_action(
                &desktop,
                "Copy as JSON",
                Action::Preset(PresetAction::Copy(kind)),
            ))
        })
}
