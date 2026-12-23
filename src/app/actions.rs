use super::*;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Whether navigating to `destination` should bring the main window forward
/// when invoked from a detached pane window.
fn destination_is_global(destination: &Destination) -> bool {
    matches!(
        destination,
        Destination::Tab(_)
            | Destination::Feature(_)
            | Destination::Game(_)
            | Destination::Control(..)
            | Destination::Resource(..)
            | Destination::Settings(_)
            | Destination::EventLog
    )
}

/// Maps a game library to the Practice section that displays it.
fn resource_section(library: Library) -> Section {
    if matches!(library, Library::Items | Library::Categories) {
        Section::Items
    } else {
        Section::Travel
    }
}

/// Normalizes a user-entered image path (stripping whitespace/quotes and
/// expanding a leading `~/`). Returns `None` when the input is blank.
fn expand_user_path(raw: &str, home: Option<&OsStr>) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let expanded = match trimmed.strip_prefix("~/") {
        Some(rest) => home
            .map(|dir| Path::new(dir).join(rest))
            .unwrap_or_else(|| PathBuf::from(trimmed)),
        None => PathBuf::from(trimmed),
    };
    Some(expanded)
}

/// Toggles `game_id` in a hotkey's target-game list, refusing to remove the
/// last remaining game.
fn toggle_hotkey_game_targets(mut games: Vec<String>, game_id: &str) -> Vec<String> {
    if games.iter().any(|g| g == game_id) {
        if games.len() > 1 {
            games.retain(|g| g != game_id);
        }
    } else {
        games.push(game_id.to_owned());
    }
    games
}

/// Moves the entry at `index` by `by` positions when the target stays in bounds.
fn move_entry_by<T>(entries: &mut Vec<T>, index: usize, by: isize) -> bool {
    let Some(target) = index.checked_add_signed(by) else {
        return false;
    };
    if index >= entries.len() || target >= entries.len() {
        return false;
    }
    let entry = entries.remove(index);
    entries.insert(target, entry);
    true
}

impl Desktop {
    pub(super) fn action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(action, Action::RunLibrary(_, library::Operation::UnlockAll)) {
            self.practice.confirm_progression = None;
        }
        match action {
            Action::Camera(edit) => self.camera_edit(edit, cx),
            Action::Go(destination) => self.navigate_destination(destination, window, cx),
            Action::Pin(edit) => match self.ui.pins.edited(edit) {
                Ok(pins) => self.ui.pins = pins,
                Err(error) => self.set_status(error.to_string(), true),
            },
            Action::EditPins => self.ui.editing_pins = !self.ui.editing_pins,
            Action::ZoomPane(target) => self.zoom_pane_action(target),
            Action::ClearSearch(context, field) => {
                if matches!(field, Field::Filter) {
                    self.workspace.ensure(context).category = None;
                }
                self.edit(context, field, String::new());
                self.focus_field(field, window, cx);
            }
            Action::GamePicker => self.open_palette("@", false, window, cx),
            Action::Palette(query) => self.open_palette(&query, false, window, cx),
            Action::ClosePalette => {
                self.ui.palette = None;
                self.saves.clear_count();
                window.focus(&self.ui.focus, cx);
            }
            Action::PaletteMove(amount) => {
                if let Some(palette) = &mut self.ui.palette {
                    palette.step(amount);
                    self.show_picked(ScrollStrategy::Nearest);
                }
            }
            Action::PaletteRun(index) => {
                if self.run_palette_entry(index, window, cx) {
                    return;
                }
            }
            Action::History(index) => {
                self.open_history(index);
                if let Some(index) = self.workspace.feature().focused_field {
                    self.focus_field(Field::Control(index), window, cx);
                } else {
                    window.focus(&self.ui.focus, cx);
                }
            }
            Action::Scan => self.request(Request::Scan),
            Action::Attach(pid) => self.attach_game(pid, cx),
            Action::Detach => self.request(Request::Detach),
            #[cfg(feature = "inspector")]
            Action::Inspector(action) => self.inspector_action(action, window, cx),
            Action::RemoveEffect(context, id) => self.remove_effect_action(context, id),
            Action::Control(context, index, clear) => self.control_action(context, index, clear),
            Action::Increment(context, index, amount) => {
                if self.snapshot.game == Some(context.game) {
                    self.request(Request::Increment {
                        section: context.section,
                        index,
                        amount,
                    });
                }
            }
            Action::Library(context, library) => {
                self.workspace.ensure(context).set_library(library);
                if let Some(scroll) = self.ui.lists.get(&format!("{context:?}")) {
                    scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
            }
            Action::Select(context, index) => {
                self.select_resource_action(context, index, window, cx)
            }
            Action::CancelSpawn => self.request(Request::CancelSpawn),
            Action::RunLibrary(context, operation) => {
                if !self.run_library_action(context, operation, cx) {
                    return;
                }
            }
            Action::EventRead(context) => self.event_action(context, None),
            Action::EventWrite(context, value) => self.event_action(context, Some(value)),
            Action::Log(action) => self.request(Request::Event(action)),
            Action::Ds1Practice(action) => self.request(Request::Ds1Practice(action)),
            Action::StartupSpawn(game, change) => self.request(Request::StartupSpawn(game, change)),
            Action::Preset(action) => self.preset_action(action, window, cx),
            Action::EditAct(_, _)
            | Action::CancelAct
            | Action::ConfirmAct
            | Action::ExportActs(_)
            | Action::ImportActs => self.act_action(action, window, cx),
            Action::CancelHotkey => self.hotkeys.ds1_edit = None,
            Action::ConfirmHotkey(replace) => self.confirm_ds1_hotkey(replace),
            Action::ShowLog(show) => self.workspace.feature_mut().show_event_log = show,
            Action::Tool(tool, index) => self.request(Request::Utility(tool, index)),
            Action::ErFlask(action) => self.request(Request::ErFlask(action)),
            Action::Covenant(index) => self.request(Request::Covenant(index)),
            Action::SavePreset
            | Action::CancelPreset
            | Action::ConfirmPreset(_)
            | Action::ApplyPreset(_, _)
            | Action::DeletePreset(_, _)
            | Action::ExportLayout(_)
            | Action::ImportLayout(_)
            | Action::ResetLayout(_) => self.layout_preset_action(action, window, cx),
            Action::CheckUpdates => self.check_updates(false, window, cx),
            Action::InstallUpdate(commit) => self.install_update(commit, false, window, cx),
            Action::RestartApp => self.restart(window, cx),
            Action::NoteMode(mode) => self.persistence.note_mode = mode,
            Action::OpenCustom(_)
            | Action::RenameCustom(_)
            | Action::NewCustom
            | Action::DeleteCustom(_)
            | Action::AddSlot(_, _)
            | Action::RemoveSlot(_, _)
            | Action::ExportCustom(_)
            | Action::ImportCustom
            | Action::SetGlyph(_, _)
            | Action::EditImage(_)
            | Action::ConfirmImage(_)
            | Action::PasteImage(_)
            | Action::ClearImage(_)
            | Action::CanvasMode(_, _)
            | Action::CanvasZoom(_, _)
            | Action::MoveWorkspace(_, _)
            | Action::PanePicker(_)
            | Action::WorkspacePicker
            | Action::SetWorkspaceGame(_, _)
            | Action::ResetAppIcon => self.custom_workspace_action(action, window, cx),
            Action::AddHotkey
            | Action::NewHotkey(_, _, _)
            | Action::RemoveHotkey(_)
            | Action::ApplyHotkeys(_)
            | Action::OpenShortcutSettings
            | Action::CopyHotkeyCommands
            | Action::ToggleHotkeyGame(_, _)
            | Action::ToggleHotkeyFlash => {
                if !self.global_hotkey_action(action, window, cx) {
                    return;
                }
            }
            #[cfg(feature = "inspector")]
            Action::GameFolder(action) => self.folder_action(action, window, cx),
            Action::SettingsPage(page) => {
                if self.settings.page == page
                    && let Some(scroll) = self.ui.scrolls.get(&format!("settings-{page:?}"))
                {
                    scroll.set_offset(point(px(0.), px(0.)));
                }
                self.settings.page = page;
                self.save_settings_shown();
                self.set_capture(None);
                self.hotkeys.capture_error = None;
            }
            Action::Map(action) => return self.map_action(action, window, cx),
            #[cfg(feature = "viewer3d")]
            Action::Map3d(action) => return self.map3d_action(action, cx),
            Action::PickLink(target) => self.pick_link(target, window, cx),
            Action::InsertLink(target, text) => self.insert_link(target, text, window, cx),
            Action::EditScope(target) => self.begin_scope_edit(target),
            Action::ScopeGame(game) => self.toggle_scope_game(game),
            Action::SaveScope => self.save_scope_edit(cx),
            Action::CancelScope => self.practice.scope_edit = None,
            Action::Saves(action) => self.saves_action(action, window, cx),
            Action::PopOut(context, pane) => self.pop_out(context, pane, cx),
            Action::Dock(context, pane) => self.dock(context, pane, window, cx),
        }
        self.sync_status();
        cx.notify();
        cx.refresh_windows();
    }

    fn zoom_pane_action(&mut self, target: Option<(panes::Scope, veyveytool_core::custom::Slot)>) {
        if std::env::var_os("VEYVEYTOOL_3D_TIMING").is_some() {
            eprintln!("zoom {target:?}");
            self.panes.zoom_timer.set(Some(std::time::Instant::now()));
        }
        self.panes.zoomed = target;
        if let Some((panes::Scope::Custom(_), slot)) = target {
            self.saves.has_keys = slot == veyveytool_core::custom::Slot::Saves;
            if !self.saves.has_keys {
                self.saves.clear_count();
            }
        }
    }

    fn navigate_destination(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let global_navigation = destination_is_global(&destination);
        let focus_control = matches!(destination, Destination::Control(..));
        self.ui.palette = None;
        match destination {
            Destination::Tab(tab) => self.go(Location {
                tab,
                context: self.context(),
            }),
            Destination::Feature(section) => self.go(Location {
                tab: Tab::Practice,
                context: FeatureContext {
                    section,
                    ..self.context()
                },
            }),
            Destination::Game(game) => self.go(Location {
                context: FeatureContext {
                    game,
                    ..self.context()
                },
                ..self.workspace.location
            }),
            Destination::Control(section, index) => {
                self.go(Location {
                    tab: Tab::Practice,
                    context: FeatureContext {
                        section,
                        ..self.context()
                    },
                });
                let feature = self.workspace.feature_mut();
                feature.filter =
                    catalog::controls(feature.context.game, section)[index].to_string();
                feature.focused_field = Some(index);
                self.workspace.history[self.workspace.cursor].focused_field = Some(index);
                if window.window_handle().window_id() == self.ui.main_window.window_id() {
                    self.focus_field(Field::Control(index), window, cx);
                } else {
                    self.ui.focus_request = Some(Field::Control(index));
                }
            }
            Destination::Resource(library, index) => {
                let section = resource_section(library);
                self.go(Location {
                    tab: Tab::Practice,
                    context: FeatureContext {
                        section,
                        ..self.context()
                    },
                });
                let feature = self.workspace.feature_mut();
                feature.reveal(library, index);
                if section == Section::Travel {
                    self.request(Request::SelectDestination {
                        game: self.context().game,
                        library,
                        index,
                    });
                }
                if let Some(scroll) = self.ui.lists.get(&format!("{:?}", self.context())) {
                    scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
            }
            Destination::Scan => self.request(Request::Scan),
            Destination::Detach => self.request(Request::Detach),
            Destination::Theme(appearance) => match appearance.save() {
                Ok(()) => {
                    self.ui.appearance = appearance;
                    set_theme(appearance, cx);
                }
                Err(error) => self.set_status(error.to_string(), true),
            },
            Destination::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.set_status("Copied CLI command".into(), false);
            }
            Destination::Settings(section) => {
                self.go(Location {
                    tab: Tab::Settings,
                    context: self.context(),
                });
                self.settings.page = views::SettingsPage::with(section);
                self.save_settings_shown();
                self.settings.target = Some(section);
            }
            Destination::EventLog => {
                self.go(Location {
                    tab: Tab::Practice,
                    context: FeatureContext {
                        section: Section::Events,
                        ..self.context()
                    },
                });
                self.workspace.feature_mut().show_event_log = true;
            }
        }
        if global_navigation
            && window.window_handle().window_id() != self.ui.main_window.window_id()
        {
            if let Err(error) = self
                .ui
                .main_window
                .update(cx, |_, window, _| window.activate_window())
            {
                self.set_status(format!("Show workspace: {error:#}"), true);
            }
        } else if !focus_control {
            window.focus(&self.ui.focus, cx);
        }
        // Only flash when jumping to a specific control; plain tab navigation is
        // self-evident and the pulse costs a full re-render every frame while running.
        if focus_control {
            self.feedback.landing = self
                .workspace
                .feature()
                .focused_field
                .map(|field| (self.context(), Some(field), std::time::Instant::now()));
        }
    }

    /// Runs a selected palette entry. Returns `true` when it already delegated
    /// through `self.action(...)` and the caller should return early.
    fn run_palette_entry(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let item = self.ui.palette.as_ref().and_then(|p| {
            p.picked
                .get(index)
                .and_then(|i| p.items.get(*i))
                .map(|i| i.action.clone())
        });
        if let Some(action) = item {
            self.ui.palette = None;
            self.saves.clear_count();
            window.focus(&self.ui.focus, cx);
            self.action(action, window, cx);
            return true;
        }
        let offset = index
            - self
                .ui
                .palette
                .as_ref()
                .map(|p| p.picked.len())
                .unwrap_or_default();
        let selected = self.ui.palette.as_ref().and_then(|p| {
            p.matched.get(offset).map(|i| {
                (
                    p.history,
                    *i,
                    p.index.entries.get(*i).map(|e| e.destination.clone()),
                )
            })
        });
        if let Some((history, index, destination)) = selected {
            if history {
                self.action(Action::History(index), window, cx);
            } else if let Some(destination) = destination {
                self.action(Action::Go(destination), window, cx);
            }
        }
        false
    }

    fn attach_game(&mut self, pid: u32, cx: &mut Context<Self>) {
        if self.mock.is_some() || !cfg!(target_os = "linux") {
            self.request(Request::Attach(pid));
            return;
        }
        // Under Proton the game runs injected bootstrap code only while its
        // window is in front: bring it forward, attach, then come back here.
        let game = self.context().game;
        self.feedback.status = format!("Attaching to {game}…");
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    let _ = veyveytool_core::agent::focus_game(game);
                    std::thread::sleep(std::time::Duration::from_millis(250));
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.request(Request::Attach(pid));
                cx.notify();
            });
            cx.background_executor()
                .timer(std::time::Duration::from_secs(4))
                .await;
            cx.background_executor()
                .spawn(async move {
                    let _ = veyveytool_core::agent::focus_self();
                })
                .await;
        })
        .detach();
    }

    fn remove_effect_action(&mut self, context: FeatureContext, id: u32) {
        let index = veyveytool_core::catalog::controls(context.game, context.section)
            .iter()
            .position(|command| command.key() == Some("remove-effect"));
        match index {
            Some(index) if self.snapshot.game == Some(context.game) => {
                self.request(Request::Control {
                    section: context.section,
                    index,
                    input: id.to_string(),
                    clear: false,
                });
            }
            Some(_) => self.feedback.status = "Attach to this game first".into(),
            None => self.feedback.status = "This game can't remove effects".into(),
        }
    }

    fn control_action(&mut self, context: FeatureContext, index: usize, clear: bool) {
        let input = self
            .workspace
            .ensure(context)
            .inputs
            .get(index)
            .cloned()
            .unwrap_or_default();
        if self.snapshot.game != Some(context.game) {
            self.feedback.status = "Attach to this game first".into();
            return;
        }
        let free = self.practice.pending.is_none();
        self.request(Request::Control {
            section: context.section,
            index,
            input,
            clear,
        });
        if free && self.practice.pending.is_some() {
            self.practice.pending_control = Some((context, index));
        }
    }

    fn select_resource_action(
        &mut self,
        context: FeatureContext,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let feature = self.workspace.ensure(context);
        feature.selected = Some(index);
        feature.focused = Some(Pane::Browser(veyveytool_core::workspace::BrowserPane::List));
        window.focus(&self.ui.focus, cx);
        let destination = (feature.context.game, feature.library, index);
        feature.modifier = None;
        feature.affinity = None;
        if matches!(destination.1, Library::Bosses | Library::Checkpoints) {
            self.request(Request::SelectDestination {
                game: destination.0,
                library: destination.1,
                index: destination.2,
            });
        }
    }

    /// Runs a library operation. Returns `false` if waiting for a second click
    /// to confirm `UnlockAll`.
    fn run_library_action(
        &mut self,
        context: FeatureContext,
        operation: library::Operation,
        cx: &mut Context<Self>,
    ) -> bool {
        let library = self.workspace.ensure(context).library;
        if operation == library::Operation::UnlockAll {
            if self.practice.confirm_progression != Some((context, library)) {
                self.practice.confirm_progression = Some((context, library));
                cx.notify();
                return false;
            }
            self.practice.confirm_progression = None;
        }
        let feature = self.workspace.ensure(context);
        if let Some(index) = feature.selected {
            let action = library::Action {
                game: context.game,
                library: feature.library,
                index,
                operation,
                quantity: feature.quantity.clone(),
                upgrade: feature.upgrade.clone(),
                modifier: feature.modifier,
                affinity: feature.affinity,
            };
            self.request(Request::Library(action));
        }
        true
    }

    fn act_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::EditAct(_, _) if !self.acts.loaded => {
                self.set_status(self.acts_not_ready().into(), true);
            }
            Action::EditAct(enemy, act) => {
                let name = self
                    .act_name(self.context().game, &enemy, act)
                    .unwrap_or_default()
                    .to_owned();
                let enemy = self.act_identity(self.context().game, &enemy);
                self.acts.edit = Some((enemy, act, name));
                self.focus_field(Field::ActName, window, cx);
            }
            Action::CancelAct => self.acts.edit = None,
            Action::ConfirmAct => {
                if !self.acts.loaded {
                    self.set_status(self.acts_not_ready().into(), true);
                } else if let Some((enemy, act, name)) = self.acts.edit.clone() {
                    let game = self.context().game;
                    match self.acts.book.set(game, &enemy, act, &name) {
                        Ok(()) => {
                            self.save_now(saver::SaveTarget::ActNames, cx);
                            self.feedback.status = if name.trim().is_empty() {
                                format!("Cleared the name of act {act}")
                            } else {
                                format!("Named act {act} “{}”", name.trim())
                            };
                            self.acts.edit = None;
                        }
                        Err(error) => self.set_status(format!("{error:#}"), true),
                    }
                }
            }
            Action::ExportActs(game) => match self.acts.book.export(game) {
                Ok(code) => {
                    let count = self.acts.book.count(game);
                    self.feedback.status = format!(
                        "Copied {count} act name{} for {game} · {}",
                        if count == 1 { "" } else { "s" },
                        veyveytool_core::share::size_note(&code)
                    );
                    cx.write_to_clipboard(ClipboardItem::new_string(code));
                }
                Err(error) => self.set_status(format!("Export act names: {error:#}"), true),
            },
            Action::ImportActs => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                let (message, error) = if !self.acts.loaded {
                    (self.acts_not_ready().into(), true)
                } else {
                    match self.acts.book.import(&text) {
                        Ok((game, added)) => {
                            self.save_now(saver::SaveTarget::ActNames, cx);
                            (
                                format!(
                                    "Imported {added} new act name{} for {game}",
                                    if added == 1 { "" } else { "s" }
                                ),
                                false,
                            )
                        }
                        Err(error) => (format!("Import act names: {error:#}"), true),
                    }
                };
                self.set_status(message, error);
            }
            _ => {}
        }
    }

    fn confirm_ds1_hotkey(&mut self, replace: bool) {
        let Some((index, value, _)) = self.hotkeys.ds1_edit.clone() else {
            return;
        };
        let mut bindings = self.snapshot.ds1_settings.hotkeys.clone();
        let duplicate = veyveytool_core::ds1_hotkeys::combination(&value)
            .ok()
            .flatten()
            .is_some_and(|combo| {
                bindings.iter().any(|(name, binding)| {
                    name != veyveytool_core::hotkey::SHORTCUTS[index].0 && *binding == combo
                })
            });
        match veyveytool_core::ds1_hotkeys::set(&mut bindings, index, &value, replace) {
            Ok(()) => {
                self.request(Request::Ds1Practice(
                    veyveytool_core::ds1_practice::Action::SetHotkey {
                        index,
                        combination: value,
                        replace,
                    },
                ));
                self.hotkeys.ds1_edit = None;
            }
            Err(error) => {
                self.set_status(error.to_string(), true);
                if let Some((_, _, conflict)) = &mut self.hotkeys.ds1_edit {
                    *conflict = duplicate;
                }
            }
        }
    }

    fn layout_preset_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Action::SavePreset => {
                self.presets.name = Some(String::new());
                self.focus_after_menu(Field::PresetName, window, cx);
            }
            Action::CancelPreset => self.presets.name = None,
            Action::ConfirmPreset(context) => {
                let name = self.presets.name.clone().unwrap_or_default();
                let layout = self.workspace.ensure(context).layout.clone();
                let (message, error) = match layout
                    .ok_or_else(|| anyhow::anyhow!("Dock popped-out panes before saving"))
                    .and_then(|layout| self.presets.store.store(context, &name, layout))
                {
                    Ok(()) => {
                        self.presets.name = None;
                        (format!("Saved layout “{}”", name.trim()), false)
                    }
                    Err(error) => (format!("{error:#}"), true),
                };
                self.set_status(message, error);
                // After the status, so a blocked save's error stays visible.
                if !error {
                    self.save_now(saver::SaveTarget::Presets, cx);
                }
            }
            Action::ApplyPreset(context, name) => {
                let feature = self.workspace.ensure(context);
                let result = match &feature.layout {
                    Some(current) => self.presets.store.resolve(context, &name, current),
                    None => Err(anyhow::anyhow!("Dock popped-out panes first")),
                };
                let (message, error) = match result {
                    Ok(layout) => {
                        self.workspace.ensure(context).layout = Some(layout);
                        (format!("Applied layout “{name}”"), false)
                    }
                    Err(error) => (format!("{error:#}"), true),
                };
                self.set_status(message, error);
                if !error {
                    self.store_layout(context, cx);
                }
            }
            Action::DeletePreset(context, name) => {
                self.presets.store.remove(context, &name);
                self.set_status(format!("Deleted layout “{name}”"), false);
                self.save_now(saver::SaveTarget::Presets, cx);
            }
            Action::ExportLayout(context) => {
                let layout = self.workspace.ensure(context).layout.clone();
                let (message, error) = match layout.map(|layout| {
                    veyveytool_core::presets::Presets::export(
                        context,
                        &format!("{} layout", context.section.label()),
                        &layout,
                    )
                }) {
                    Some(Ok(code)) => {
                        let note = veyveytool_core::share::size_note(&code);
                        cx.write_to_clipboard(ClipboardItem::new_string(code));
                        (format!("Copied layout share code · {note}"), false)
                    }
                    Some(Err(error)) => (format!("{error:#}"), true),
                    None => ("Dock popped-out panes before sharing".into(), true),
                };
                self.set_status(message, error);
            }
            Action::ImportLayout(context) => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                let current = self.workspace.ensure(context).layout.clone();
                let (message, error) = match current
                    .ok_or_else(|| anyhow::anyhow!("Dock popped-out panes first"))
                    .and_then(|current| self.presets.store.import(context, &text, &current))
                {
                    Ok(name) => (
                        format!("Imported layout “{name}”; pick it from Layouts"),
                        false,
                    ),
                    Err(error) => (format!("Import layout: {error:#}"), true),
                };
                self.set_status(message, error);
                if !error {
                    self.save_now(saver::SaveTarget::Presets, cx);
                }
            }
            Action::ResetLayout(context) => {
                let feature = self.workspace.ensure(context);
                feature.layout = Some(feature.default_layout());
                self.store_layout(context, cx);
            }
            _ => {}
        }
    }

    fn custom_workspace_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Action::OpenCustom(id) => {
                self.ui.palette = None;
                self.workspaces.open = Some(id);
                self.workspaces.confirm_delete = None;
                self.workspaces.image_edit = None;
                if self.has_saves_pane(id) {
                    self.saves.has_keys = true;
                    window.focus(&self.ui.focus, cx);
                }
            }
            Action::RenameCustom(id) => {
                self.action(Action::OpenCustom(id), window, cx);
                self.focus_field(Field::WorkspaceName(id), window, cx);
            }
            Action::NewCustom => {
                let id = self.workspaces.store.create(Some(
                    veyveytool_core::route::game_id(self.context().game).into(),
                ));
                self.workspaces.open = Some(id);
                self.save_now(saver::SaveTarget::Workspaces, cx);
                self.focus_field(Field::WorkspaceName(id), window, cx);
            }
            Action::DeleteCustom(id) => {
                if self.workspaces.open != Some(id) {
                    // From the sidebar menu: show the workspace being deleted first.
                    self.action(Action::OpenCustom(id), window, cx);
                }
                if self.workspaces.confirm_delete == Some(id) {
                    self.workspaces.store.remove(id);
                    self.workspaces.notes.remove(&id);
                    self.workspaces.open = None;
                    self.workspaces.confirm_delete = None;
                    self.save_now(saver::SaveTarget::Workspaces, cx);
                    self.feedback.status = "Deleted workspace".into();
                } else {
                    self.workspaces.confirm_delete = Some(id);
                    self.feedback.status = "Click delete again to remove this workspace".into();
                }
            }
            Action::AddSlot(id, slot) => {
                if self.workspaces.store.add(id, slot) {
                    if self
                        .workspaces
                        .store
                        .get(id)
                        .is_some_and(|w| w.canvas.enabled)
                    {
                        self.place_new_pane(id, slot);
                    }
                    self.save_now(saver::SaveTarget::Workspaces, cx);
                    if slot == veyveytool_core::custom::Slot::Saves {
                        self.saves.has_keys = true;
                        window.focus(&self.ui.focus, cx);
                    }
                } else {
                    self.feedback.status = "That pane is already in this workspace".into();
                }
            }
            Action::RemoveSlot(id, slot) => {
                self.workspaces.store.remove_slot(id, slot);
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::ExportCustom(id) => {
                let (message, error) = match self.workspaces.store.export(id) {
                    Ok(code) => {
                        let note = veyveytool_core::share::size_note(&code);
                        cx.write_to_clipboard(ClipboardItem::new_string(code));
                        (format!("Copied workspace share code · {note}"), false)
                    }
                    Err(error) => (format!("{error:#}"), true),
                };
                self.set_status(message, error);
            }
            Action::ImportCustom => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                match self.workspaces.store.import(&text) {
                    Ok(id) => {
                        self.workspaces.open = Some(id);
                        self.save_now(saver::SaveTarget::Workspaces, cx);
                        self.feedback.status = "Imported workspace".into();
                    }
                    Err(error) => self.set_status(format!("Import workspace: {error:#}"), true),
                }
            }
            Action::SetGlyph(id, glyph) => {
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    workspace.glyph = Some(glyph.into());
                    workspace.image = None;
                }
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::EditImage(id) => {
                let current = self
                    .workspaces
                    .store
                    .get(id)
                    .and_then(|w| w.image.clone())
                    .unwrap_or_default();
                self.workspaces.image_edit = Some((id, current));
                self.focus_after_menu(Field::ImagePath(id), window, cx);
            }
            Action::ConfirmImage(id) => self.confirm_workspace_image(id, cx),
            Action::PasteImage(id) => self.paste_workspace_image(id, cx),
            Action::ClearImage(id) => {
                self.workspaces.image_edit = None;
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    workspace.image = None;
                }
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::CanvasMode(id, on) => {
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    workspace.canvas.enabled = on;
                }
                self.schedule_custom_save(cx);
            }
            Action::CanvasZoom(id, factor) => {
                if factor <= 0. {
                    let zoom = self.workspaces.store.get(id).map_or(1., |w| w.canvas.zoom);
                    self.canvas_zoom(id, 1. / zoom, None);
                } else {
                    self.canvas_zoom(id, factor, None);
                }
                self.schedule_custom_save(cx);
            }
            Action::MoveWorkspace(id, by) => {
                let entries = &mut self.workspaces.store.entries;
                if let Some(index) = entries.iter().position(|w| w.id == id)
                    && move_entry_by(entries, index, by)
                {
                    self.save_now(saver::SaveTarget::Workspaces, cx);
                }
            }
            Action::PanePicker(id) => {
                let items = self.pane_items(id);
                self.open_picker(items, "Add a pane to this workspace…", window, cx);
            }
            Action::WorkspacePicker => {
                let mut items = self.workspace_items();
                items.push(PickItem {
                    title: "New workspace".into(),
                    detail: format!("For {}", self.context().game),
                    action: Action::NewCustom,
                    game: None,
                });
                self.open_picker(items, "Open a workspace…", window, cx);
            }
            Action::SetWorkspaceGame(id, game) => {
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    workspace.game = game.map(|g| veyveytool_core::route::game_id(g).into());
                }
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::ResetAppIcon => self.reset_app_icon(),
            _ => {}
        }
    }

    fn confirm_workspace_image(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some((_, raw)) = self.workspaces.image_edit.take() else {
            return;
        };
        let home = std::env::var_os("HOME");
        let Some(expanded) = expand_user_path(&raw, home.as_deref()) else {
            self.feedback.status = "Enter the path to an image file".into();
            return;
        };
        if !expanded.is_file() {
            self.set_status(format!("No image at {}", expanded.display()), true);
            self.workspaces.image_edit = Some((id, raw.trim().trim_matches('"').to_owned()));
        } else {
            self.use_image(id, expanded, cx);
        }
    }

    fn paste_workspace_image(&mut self, id: u64, cx: &mut Context<Self>) {
        let item = cx.read_from_clipboard();
        let image = item.as_ref().and_then(|item| {
            item.entries().iter().find_map(|entry| match entry {
                ClipboardEntry::Image(image) => Some(image.clone()),
                _ => None,
            })
        });
        let text = item.as_ref().and_then(|item| item.text());
        let saved = match (image, text) {
            (Some(image), _) => veyveytool_core::config::dir().and_then(|dir| {
                let name = if id == APP_ICON {
                    "app-icon".into()
                } else {
                    format!("workspace-{id}")
                };
                let path = dir
                    .join("icons")
                    .join(format!("{name}.{}", image.format().extension()));
                std::fs::create_dir_all(dir.join("icons"))?;
                std::fs::write(&path, image.bytes())?;
                Ok(path)
            }),
            (None, Some(text)) => {
                let path = PathBuf::from(text.trim().trim_matches('"'));
                if path.is_file() {
                    Ok(path)
                } else {
                    Err(anyhow::anyhow!("Copy an image or an image file path first"))
                }
            }
            (None, None) => Err(anyhow::anyhow!("Copy an image or an image file path first")),
        };
        match saved {
            Ok(path) => {
                self.workspaces.image_edit = None;
                self.use_image(id, path, cx);
            }
            Err(error) => self.set_status(format!("{error:#}"), true),
        }
    }

    fn reset_app_icon(&mut self) {
        if let Ok(dir) = veyveytool_core::config::dir() {
            for entry in std::fs::read_dir(dir.join("icons"))
                .into_iter()
                .flatten()
                .flatten()
            {
                if entry.file_name().to_string_lossy().starts_with("app-icon.") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        self.ui.app_icon = default_app_icon();
        self.feedback.status = "Restored the default app icon".into();
    }

    /// Handles global hotkey actions. Returns `false` when an apply request was
    /// queued behind an in-flight apply and the caller should return early.
    fn global_hotkey_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            Action::AddHotkey => {
                let game = self.context().game;
                let items = veyveytool_core::desktop_hotkeys::commands(game)
                    .into_iter()
                    .map(|(name, value, description)| PickItem {
                        title: description,
                        detail: format!("{game} · {name}"),
                        action: Action::NewHotkey(game, name, value),
                        game: Some(game),
                    })
                    .collect();
                self.open_picker(items, "Pick a command to bind…", window, cx);
            }
            Action::NewHotkey(game, command, value) => {
                // Default to every game that has the command; the row's game
                // chips narrow it down.
                let games = veyveytool_core::desktop_hotkeys::games_with(&command);
                self.hotkeys
                    .config
                    .entries
                    .push(veyveytool_core::desktop_hotkeys::Hotkey {
                        game: veyveytool_core::route::game_id(game).into(),
                        games,
                        command,
                        value,
                        combo: String::new(),
                        pad: String::new(),
                    });
                let index = self.hotkeys.config.entries.len() - 1;
                if let Err(error) = self.hotkeys.config.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
                // Start recording right away: the next key press is the shortcut.
                self.hotkeys.capture_error = None;
                self.set_capture(Some(capture::Capture::Global(index)));
                window.focus(&self.ui.focus, cx);
            }
            Action::RemoveHotkey(index) => {
                if index < self.hotkeys.config.entries.len() {
                    self.hotkeys.config.entries.remove(index);
                    // Field states are keyed by row; rebuild them.
                    self.ui.inputs.retain(|key, _| !key.contains("Hotkey"));
                }
                self.set_capture(None);
                if let Err(error) = self.hotkeys.config.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
                self.restart_hotkey_listener(cx);
            }
            Action::ApplyHotkeys(remove) => return self.apply_global_hotkeys(remove, cx),
            Action::OpenShortcutSettings => {
                if let Err(error) =
                    veyveytool_core::desktop_hotkeys::open_settings(self.hotkeys.desktop_kind)
                {
                    self.set_status(format!("{error:#}"), true);
                }
            }
            Action::CopyHotkeyCommands => match std::env::current_exe() {
                Ok(executable) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.hotkeys.config.commands_text(&executable),
                    ));
                    self.feedback.status =
                        "Copied hotkey commands (combination, tab, command)".into();
                }
                Err(error) => self.set_status(format!("{error:#}"), true),
            },
            Action::ToggleHotkeyGame(index, game) => {
                if let Some(hotkey) = self.hotkeys.config.entries.get_mut(index) {
                    let id = veyveytool_core::route::game_id(game);
                    hotkey.games = toggle_hotkey_game_targets(hotkey.targets(), id);
                }
                if let Err(error) = self.hotkeys.config.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
            }
            Action::ToggleHotkeyFlash => {
                self.hotkeys.config.flash = !self.hotkeys.config.flash;
                if let Err(error) = self.hotkeys.config.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
            }
            _ => {}
        }
        true
    }

    fn apply_global_hotkeys(&mut self, remove: bool, cx: &mut Context<Self>) -> bool {
        // Writing desktop configs and running gsettings/KDE tools can take a
        // while: do it in the background, one at a time, and only change the
        // active state when it worked.
        if self.hotkeys.applying {
            self.hotkeys.apply_again = Some(remove);
            return false;
        }
        self.hotkeys.applying = true;
        self.feedback.status = if remove {
            "Removing hotkeys…".into()
        } else {
            "Applying hotkeys…".into()
        };
        let hotkeys = self.hotkeys.config.clone();
        let desktop = self.hotkeys.desktop_kind;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { hotkeys.apply(desktop, remove) })
                .await;
            let window = this.update(cx, |this, _| this.ui.main_window);
            let again = this.update(cx, |this, cx| {
                this.hotkeys.applying = false;
                match result {
                    Ok(message) => {
                        this.hotkeys.active = !remove;
                        this.set_status(message, false);
                    }
                    Err(error) => this.set_status(
                        format!(
                            "{} hotkeys: {error:#}",
                            if remove { "Remove" } else { "Apply" }
                        ),
                        true,
                    ),
                }
                this.restart_hotkey_listener(cx);
                cx.notify();
                this.hotkeys.apply_again.take()
            });
            // Something was set while this was on its way.
            if let (Ok(Some(remove)), Ok(window)) = (again, window) {
                let _ = window.update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.action(Action::ApplyHotkeys(remove), window, cx)
                    })
                });
            }
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Destination, Library, Section, Tab, destination_is_global, expand_user_path, move_entry_by,
        resource_section, toggle_hotkey_game_targets,
    };
    use std::ffi::OsStr;
    use std::path::PathBuf;

    #[test]
    fn destination_classification_distinguishes_navigation_from_commands() {
        assert!(destination_is_global(&Destination::Tab(Tab::Home)));
        assert!(destination_is_global(&Destination::Feature(
            Section::Player
        )));
        assert!(destination_is_global(&Destination::EventLog));
        assert!(!destination_is_global(&Destination::Scan));
        assert!(!destination_is_global(&Destination::Detach));
        assert!(!destination_is_global(&Destination::Copy("cmd".into())));
    }

    #[test]
    fn resource_section_routes_items_vs_travel() {
        assert_eq!(resource_section(Library::Items), Section::Items);
        assert_eq!(resource_section(Library::Categories), Section::Items);
        assert_eq!(resource_section(Library::Bosses), Section::Travel);
        assert_eq!(resource_section(Library::Checkpoints), Section::Travel);
    }

    #[test]
    fn expand_user_path_trims_quotes_and_expands_tilde() {
        let home = OsStr::new("/home/player");
        assert_eq!(expand_user_path("   ", Some(home)), None);
        assert_eq!(expand_user_path(" \"\" ", Some(home)), None);
        assert_eq!(
            expand_user_path("  \"~/pics/icon.png\"  ", Some(home)),
            Some(PathBuf::from("/home/player/pics/icon.png"))
        );
        assert_eq!(
            expand_user_path("~/pics/icon.png", None),
            Some(PathBuf::from("~/pics/icon.png"))
        );
        assert_eq!(
            expand_user_path("/tmp/a.png", Some(home)),
            Some(PathBuf::from("/tmp/a.png"))
        );
    }

    #[test]
    fn toggle_hotkey_game_targets_keeps_at_least_one_game() {
        let one = vec!["dark-souls-1".into()];
        assert_eq!(
            toggle_hotkey_game_targets(one, "dark-souls-1"),
            vec!["dark-souls-1"]
        );

        let two = toggle_hotkey_game_targets(vec!["dark-souls-1".into()], "elden-ring");
        assert_eq!(two, vec!["dark-souls-1", "elden-ring"]);

        let back = toggle_hotkey_game_targets(two, "dark-souls-1");
        assert_eq!(back, vec!["elden-ring"]);
    }

    #[test]
    fn move_entry_by_reorders_within_bounds_only() {
        let mut items = vec!["a", "b", "c"];
        assert!(!move_entry_by(&mut items, 0, -1));
        assert!(!move_entry_by(&mut items, 2, 1));
        assert_eq!(items, vec!["a", "b", "c"]);

        assert!(move_entry_by(&mut items, 0, 2));
        assert_eq!(items, vec!["b", "c", "a"]);

        assert!(move_entry_by(&mut items, 2, -1));
        assert_eq!(items, vec!["b", "a", "c"]);
    }
}
