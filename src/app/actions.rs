mod hotkeys;
mod workspaces;

#[cfg(feature = "emotes")]
pub(super) use workspaces::expand_user_path;

use super::*;

/// Maps a game library to the Practice section that displays it.
fn resource_section(library: Library) -> Section {
    if matches!(library, Library::Items | Library::Categories) {
        Section::Items
    } else {
        Section::Travel
    }
}

/// The page `destination` is on, coming from `from`, or none if it isn't a page.
fn location_of(destination: &Destination, from: Location) -> Option<Location> {
    let practice = |section| Location {
        tab: Tab::Practice,
        context: FeatureContext {
            section,
            ..from.context
        },
    };
    Some(match destination {
        Destination::Tab(tab) => Location { tab: *tab, ..from },
        Destination::Settings(_) => Location {
            tab: Tab::Settings,
            ..from
        },
        Destination::Game(game) => Location {
            context: FeatureContext {
                game: *game,
                ..from.context
            },
            ..from
        },
        Destination::Feature(section) | Destination::Control(section, _) => practice(*section),
        Destination::Resource(library, _) => practice(resource_section(*library)),
        Destination::EventLog => practice(Section::Events),
        Destination::Scan
        | Destination::Detach
        | Destination::Theme(_)
        | Destination::Copy(_)
        | Destination::Import
        | Destination::Notes { .. } => return None,
    })
}

impl Desktop {
    pub(super) fn action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(action, Action::RunLibrary(_, library::Operation::UnlockAll)) {
            self.practice.confirm_progression = None;
        }
        self.icons.wake();
        match action {
            Action::Camera(edit) => self.camera_edit(edit, cx),
            Action::Fights(edit) => self.edit_fights(edit, window, cx),
            Action::Go(destination) => self.navigate_destination(destination, window, cx),
            Action::Pin(edit) => {
                let game = self.context().game;
                self.ui.pins.edit(edit, game);
                self.save_now(saver::SaveTarget::Sidebar, cx);
            }
            Action::ZoomPane(target) => self.zoom_pane_action(target),
            Action::ClearSearch(context, field) => {
                if matches!(field, Field::Filter) {
                    self.workspace.ensure(context).category = None;
                }
                self.edit(context, field, String::new(), cx);
                self.focus_field(field, window, cx);
            }
            Action::GamePicker => self.open_palette("@", false, window, cx),
            Action::Palette(query) => self.open_palette(&query, false, window, cx),
            Action::ClosePalette => {
                self.ui.palette = None;
                self.saves.clear_count();
                self.close_icon_picker(cx);
                window.focus(&self.ui.focus, cx);
            }
            Action::ChangeIcon(things) => self.pick_icon(things, window, cx),
            Action::SetIcon(things, choice) => self.choose_icon(&things, choice, window, cx),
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
            Action::AttachRunning => {
                self.request(Request::Scan);
                self.practice.attach_found = self.practice.pending.is_some();
            }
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
            Action::EditAct(_, _, _)
            | Action::CancelAct
            | Action::ConfirmAct
            | Action::ExportActs(_)
            | Action::ImportActs => self.act_action(action, window, cx),
            Action::CancelHotkey => self.hotkeys.ds1_edit = None,
            Action::ConfirmHotkey(replace) => self.confirm_ds1_hotkey(replace),
            Action::Tool(tool, index) => self.request(Request::Utility(tool, index)),
            Action::ErFlask(action) => self.request(Request::ErFlask(action)),
            Action::Covenant(index) => self.request(Request::Covenant(index)),
            #[cfg(feature = "inspector")]
            Action::RepeatAct(act) => {
                use veyveytool_core::ds1_practice::Action as Practice;
                self.request(match self.context().game {
                    Game::DarkSouls1 => Request::Ds1Practice(Practice::RepeatAct(act)),
                    _ => Request::RepeatAct(act),
                });
            }
            Action::Arrange(action) => self.arrange_action(action, cx),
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
            Action::NoteVim(is_on) => self.set_vim(is_on, cx),
            #[cfg(feature = "lua")]
            Action::EditNoteKeys => self.edit_note_keys(cx),
            Action::OpenNote(note, place) => self.open_note_at(note, place, window, cx),
            Action::FindNote { in_text } => self.find_note(in_text, window, cx),
            Action::OpenRun(run) => {
                self.go(Location {
                    tab: Tab::Hits,
                    context: self.context(),
                });
                self.count_run(&run, cx);
            }
            Action::OpenCustom(_)
            | Action::RenameCustom(_)
            | Action::NewCustom
            | Action::DeleteCustom(_)
            | Action::AddSlot(_, _)
            | Action::SendSlot(..)
            | Action::AddBeside(..)
            | Action::RemoveSlot(_, _)
            | Action::ExportCustom(_)
            | Action::ImportCustom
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
            | Action::ToggleHotkeyFlash
            | Action::ToggleHotkeyOnScreen => {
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
                self.set_capture(None, cx);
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
            Action::Hits(action) => self.hits_action(action, window, cx),
            Action::PopOut(context, pane) => self.pop_out(context, pane, cx),
            Action::Dock(context, pane) => self.dock(context, pane, window, cx),
            #[cfg(feature = "viewer3d")]
            Action::ShowHere(place) => self.show_here(place, cx),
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
        let location = location_of(&destination, self.workspace.location);
        let focus_control = matches!(destination, Destination::Control(..));
        self.ui.palette = None;
        if let Some(location) = location {
            self.go(location);
        }
        match destination {
            Destination::Tab(_) | Destination::Feature(_) | Destination::Game(_) => {}
            Destination::Control(section, index) => {
                self.reveal_control(section, index, window, cx);
            }
            Destination::Resource(library, index) => self.reveal_resource(library, index),
            Destination::Scan => self.request(Request::Scan),
            Destination::Detach => self.request(Request::Detach),
            Destination::Import => self.open_wizard(cx),
            Destination::Notes { in_text } => return self.find_note(in_text, window, cx),
            Destination::Theme(appearance) => match appearance.save() {
                Ok(()) => {
                    self.ui.appearance = appearance;
                    colors::apply(&appearance.theme(), cx);
                }
                Err(error) => self.set_status(error.to_string(), true),
            },
            Destination::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.set_status("Copied CLI command".into(), false);
            }
            Destination::Settings(section) => {
                self.settings.page = views::SettingsPage::with(section);
                self.save_settings_shown();
                self.settings.target = Some(section);
            }
            Destination::EventLog => {
                self.workspace.feature_mut().focused =
                    Some(Pane::Control(veyveytool_core::workspace::ControlPane::Log));
            }
        }
        // From the window of a detached pane, a page opens in the main one.
        if location.is_some()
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

    /// Search for the control alone, and put the cursor in its field.
    fn reveal_control(
        &mut self,
        section: Section,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let feature = self.workspace.feature_mut();
        feature.filter = catalog::controls(feature.context.game, section)[index].to_string();
        feature.focused_field = Some(index);
        self.workspace.history[self.workspace.cursor].focused_field = Some(index);
        if window.window_handle().window_id() == self.ui.main_window.window_id() {
            self.focus_field(Field::Control(index), window, cx);
        } else {
            self.ui.focus_request = Some(Field::Control(index));
        }
    }

    fn reveal_resource(&mut self, library: Library, index: usize) {
        self.workspace.feature_mut().reveal(library, index);
        if resource_section(library) == Section::Travel {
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

    /// Runs a selected palette entry. Returns `true` when it already delegated
    /// through `self.action(...)` and the caller should return early.
    fn run_palette_entry(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match (self.ui.palette.as_ref()).and_then(|palette| palette.chosen(index)) {
            Some(Chosen::Item(action)) => {
                self.ui.palette = None;
                self.saves.clear_count();
                window.focus(&self.ui.focus, cx);
                self.action(action, window, cx);
                true
            }
            Some(Chosen::Result(action)) => {
                self.action(action, window, cx);
                false
            }
            None => false,
        }
    }

    /// Once the scan of the Attach button is done: there's nothing to choose
    /// when the game runs once.
    pub(super) fn attach_found(&mut self, cx: &mut Context<Self>) {
        if self.practice.pending.is_some() || !std::mem::take(&mut self.practice.attach_found) {
            return;
        }
        let game = self.context().game;
        match views::processes_of(&self.snapshot.processes, game)[..] {
            [process] => self.attach_game(process.pid, cx),
            [] => self.set_status(format!("{game} isn't running"), true),
            _ => {}
        }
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
        feature.select(Some(index));
        feature.focused = Some(Pane::Browser(veyveytool_core::workspace::BrowserPane::List));
        window.focus(&self.ui.focus, cx);
        let destination = (feature.context.game, feature.library, index);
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
            Action::EditAct(_, _, _) if !self.acts.loaded => {
                self.set_status(self.acts_not_ready().into(), true);
            }
            Action::EditAct(game, enemy, act) => {
                let name = self
                    .act_name(game, &enemy, act)
                    .unwrap_or_default()
                    .to_owned();
                let enemy = self.act_identity(game, &enemy);
                self.acts.edit = Some((game, enemy, act, name));
                self.focus_field(Field::ActName, window, cx);
            }
            Action::CancelAct => self.acts.edit = None,
            Action::ConfirmAct => {
                if !self.acts.loaded {
                    self.set_status(self.acts_not_ready().into(), true);
                } else if let Some((game, enemy, act, name)) = self.acts.edit.clone() {
                    match self.acts.book.set(game, &enemy, act, &name) {
                        Ok(()) => {
                            self.acts.changes += 1;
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
                            self.acts.changes += 1;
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
                let (message, error) = match (self.arranged_page(context))
                    .ok_or_else(|| anyhow::anyhow!("Dock popped-out panes before saving"))
                    .and_then(|page| self.presets.store.store(context, &name, page))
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
                let result = match self.arranged_page(context) {
                    Some(current) => self.presets.store.resolve(context, &name, &current),
                    None => Err(anyhow::anyhow!("Dock popped-out panes first")),
                };
                let (message, error) = match result {
                    Ok((layout, page)) => {
                        self.workspace.ensure(context).layout = Some(layout);
                        self.panes.pages.set(context, page);
                        self.ui.measure += 1;
                        (format!("Applied layout “{name}”"), false)
                    }
                    Err(error) => (format!("{error:#}"), true),
                };
                self.set_status(message, error);
                if !error {
                    self.store_layout(context, cx);
                    self.save_now(saver::SaveTarget::Pages, cx);
                }
            }
            Action::DeletePreset(context, name) => {
                self.presets.store.remove(context, &name);
                self.set_status(format!("Deleted layout “{name}”"), false);
                self.save_now(saver::SaveTarget::Presets, cx);
            }
            Action::ExportLayout(context) => {
                let (message, error) = match self.arranged_page(context).map(|page| {
                    veyveytool_core::presets::Presets::export(
                        context,
                        &format!("{} layout", context.section.label()),
                        &page,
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
                let (message, error) = match (self.arranged_page(context))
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
                self.panes.pages.set(context, Default::default());
                let absent = self.absent_panes(context);
                let feature = self.workspace.ensure(context);
                feature.layout = feature.default_without(&absent);
                self.ui.measure += 1;
                self.store_layout(context, cx);
                self.save_now(saver::SaveTarget::Pages, cx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Appearance, Destination, FeatureContext, Game, Library, Location, Section, Tab, location_of,
    };

    #[test]
    fn destinations_open_the_page_they_are_on() {
        let from = Location {
            tab: Tab::Home,
            context: FeatureContext {
                game: Game::EldenRing,
                section: Section::Player,
            },
        };
        let go = |destination| {
            location_of(&destination, from).map(|to| (to.tab, to.context.game, to.context.section))
        };
        let practice = |section| Some((Tab::Practice, Game::EldenRing, section));
        assert_eq!(
            go(Destination::Tab(Tab::Saves)),
            Some((Tab::Saves, Game::EldenRing, Section::Player))
        );
        // Another game keeps the page; everything else keeps the game.
        assert_eq!(
            go(Destination::Game(Game::DarkSouls1)),
            Some((Tab::Home, Game::DarkSouls1, Section::Player))
        );
        assert_eq!(
            go(Destination::Settings("Updates")),
            Some((Tab::Settings, Game::EldenRing, Section::Player))
        );
        assert_eq!(
            go(Destination::Feature(Section::Target)),
            practice(Section::Target)
        );
        assert_eq!(
            go(Destination::Control(Section::Target, 2)),
            practice(Section::Target)
        );
        assert_eq!(go(Destination::EventLog), practice(Section::Events));
        for (library, section) in [
            (Library::Items, Section::Items),
            (Library::Categories, Section::Items),
            (Library::Bosses, Section::Travel),
            (Library::Checkpoints, Section::Travel),
        ] {
            assert_eq!(go(Destination::Resource(library, 0)), practice(section));
        }
    }

    #[test]
    fn commands_stay_on_the_page() {
        let from = Location {
            tab: Tab::Home,
            context: FeatureContext {
                game: Game::EldenRing,
                section: Section::Player,
            },
        };
        for destination in [
            Destination::Scan,
            Destination::Detach,
            Destination::Import,
            Destination::Copy("cmd".into()),
            Destination::Theme(Appearance::default()),
        ] {
            assert!(location_of(&destination, from).is_none(), "{destination:?}");
        }
    }
}
