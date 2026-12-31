use super::*;

impl Desktop {
    pub(super) fn field_key(
        &self,
        context: FeatureContext,
        field: Field,
        window: &Window,
    ) -> String {
        format!(
            "{:?}-{:?}-{:?}-{:?}",
            context.game,
            context.section,
            field,
            window.window_handle().window_id()
        )
    }

    pub(super) fn input(
        &mut self,
        context: FeatureContext,
        field: Field,
        value: String,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Input {
        let key = self.field_key(context, field, window);
        if !self.ui.inputs.contains_key(&key) {
            let state = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                state.set_value(value.clone(), window, cx);
                state
            });
            let subscription =
                cx.subscribe_in(&state, window, move |this, state, event, window, cx| {
                    match event {
                        InputEvent::Change => {
                            let value = state.read(cx).value().to_string();
                            this.edit(context, field, value, cx);
                            if matches!(field, Field::WorkspaceName(_)) {
                                this.schedule_custom_save(cx);
                            }
                        }
                        InputEvent::PressEnter { .. } => match field {
                            Field::Camera(draft) => {
                                this.camera_edit(camera::Edit::Submit(draft), cx)
                            }
                            // Its keys are the window's, which get this one
                            // too: a second run would pick in what opened.
                            Field::Palette => {}
                            Field::Filter if context.section == Section::Map => {
                                this.select_first_map_match(context.game, window, cx);
                            }
                            Field::Control(index) => {
                                this.action(Action::Control(context, index, false), window, cx)
                            }
                            Field::Hotkey => this.action(Action::ConfirmHotkey(false), window, cx),
                            Field::ActName => this.action(Action::ConfirmAct, window, cx),
                            Field::CategoryName => {
                                let change = fights::Change::Save;
                                let action = Action::Fights(fights::Edit::Category(change));
                                this.action(action, window, cx)
                            }
                            #[cfg(feature = "inspector")]
                            Field::StratName => {
                                let change = fights::StratChange::Save;
                                let action = Action::Fights(fights::Edit::Strat(change));
                                this.action(action, window, cx)
                            }
                            Field::PresetName => {
                                this.action(Action::ConfirmPreset(context), window, cx)
                            }
                            Field::ItemPresetName(shelf) => this.action(
                                Action::Preset(panes::presets::PresetAction::Confirm(shelf)),
                                window,
                                cx,
                            ),
                            Field::Saves => {
                                this.action(Action::Saves(saves::SavesAction::Confirm), window, cx)
                            }
                            Field::PartName => {
                                this.cancel_edit(window, cx);
                            }
                            Field::SavesFilter => window.focus(&this.ui.focus, cx),
                            Field::ImagePath(id) => {
                                this.action(Action::ConfirmImage(id), window, cx)
                            }
                            _ => {}
                        },
                        InputEvent::Focus => {
                            if matches!(
                                field,
                                Field::Control(_)
                                    | Field::Quantity
                                    | Field::Upgrade
                                    | Field::EventId
                                    | Field::HotkeyValue(_)
                            ) && state.read(cx).value().parse::<f64>().is_ok()
                            {
                                let state = state.clone();
                                cx.defer_in(window, move |_, window, cx| {
                                    state.update(cx, |state, cx| state.select_all(window, cx));
                                });
                            }
                            if let Field::Control(index) = field {
                                this.workspace.ensure(context).focused_field = Some(index);
                                if this.context() == context {
                                    this.workspace.history[this.workspace.cursor].focused_field =
                                        Some(index);
                                }
                            }
                        }
                        _ => {}
                    }
                    cx.notify();
                });
            self.ui.inputs.insert(
                key.clone(),
                InputEntry {
                    state,
                    placeholder: placeholder.into(),
                    _subscription: subscription,
                },
            );
        }
        let state = &self.ui.inputs[&key].state;
        if state.read(cx).value().as_ref() != value {
            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        Input::new(state)
    }

    pub(super) fn focus_field(
        &mut self,
        field: Field,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let context = self.context();
        let value = match field {
            Field::ActName => self
                .acts
                .edit
                .as_ref()
                .map(|(_, _, _, value)| value.clone())
                .unwrap_or_default(),
            Field::Hotkey => self
                .hotkeys
                .ds1_edit
                .as_ref()
                .map(|(_, value, _)| value.clone())
                .unwrap_or_default(),
            Field::Palette => self
                .ui
                .palette
                .as_ref()
                .map(|p| p.query.clone())
                .unwrap_or_default(),
            Field::Control(index) => self
                .workspace
                .feature()
                .inputs
                .get(index)
                .cloned()
                .unwrap_or_default(),
            Field::PresetName => self.presets.name.clone().unwrap_or_default(),
            Field::ItemPresetName(_) => self
                .presets
                .draft
                .as_ref()
                .map(|(_, name)| name.clone())
                .unwrap_or_default(),
            Field::ImagePath(_) => self
                .workspaces
                .image_edit
                .as_ref()
                .map(|(_, path)| path.clone())
                .unwrap_or_default(),
            Field::CategoryName => self.category_draft_name(),
            Field::PartName => self.part_name(),
            #[cfg(feature = "inspector")]
            Field::StratName => self.fights.strats.suggested_name(),
            Field::Saves => self.saves.text.clone(),
            Field::SavesFilter => self.saves.filter.clone(),
            Field::HitRuns => (self.hits.picker.as_ref())
                .map(|picker| picker.query.clone())
                .unwrap_or_default(),
            Field::HomeBosses => self.home.boss_filter.clone(),
            Field::Settings => self.settings.query.clone(),
            Field::Launcher => self.home.launcher.query.clone(),
            Field::WorkspaceName(id) => self
                .workspaces
                .store
                .get(id)
                .map(|w| w.name.clone())
                .unwrap_or_default(),
            Field::HotkeyValue(index) => self
                .hotkeys
                .config
                .entries
                .get(index)
                .and_then(|h| h.value.clone())
                .unwrap_or_default(),
            _ => self.workspace.feature().filter.clone(),
        };
        let placeholder = match field {
            Field::ActName => "Act name (empty to reset)",
            Field::PresetName => "Layout name",
            Field::CategoryName | Field::PartName => "Name",
            #[cfg(feature = "inspector")]
            Field::StratName => "Name",
            Field::ItemPresetName(_) => "Name",
            Field::ImagePath(_) => "Path to a PNG, JPG, GIF or SVG",
            Field::WorkspaceName(_) => "Workspace name",
            Field::Saves => "",
            Field::SavesFilter => "Filter",
            Field::HitRuns => "Search runs",
            Field::HomeBosses => "Find a boss",
            Field::Launcher => "Search everything",
            Field::HotkeyValue(_) => "Value",
            Field::Hotkey => "Ctrl+Alt+F1 (empty to unbind)",
            Field::Palette => "Search features, games, commands…",
            Field::Control(_) => "Value",
            _ => "Search",
        };
        let _ = self.input(context, field, value, placeholder, window, cx);
        let key = self.field_key(context, field, window);
        let name = matches!(field, Field::Saves).then(|| self.save_name_range());
        self.ui.inputs[&key].state.update(cx, |state, cx| {
            state.focus(window, cx);
            match &name {
                Some(name) => state.set_selected_range(name.clone(), cx),
                None => state.select_all(window, cx),
            }
        });
    }

    pub(super) fn edit(
        &mut self,
        context: FeatureContext,
        field: Field,
        value: String,
        cx: &mut Context<Self>,
    ) {
        if matches!(field, Field::ActName) {
            if let Some((_, _, _, draft)) = &mut self.acts.edit {
                *draft = value;
            }
            return;
        }
        if matches!(field, Field::Hotkey) {
            if let Some((_, draft, conflict)) = &mut self.hotkeys.ds1_edit {
                *draft = value;
                *conflict = false;
            }
            return;
        }
        match field {
            Field::Saves => return self.save_text_changed(value),
            Field::CategoryName => return self.category_typed(&value),
            Field::SavesFilter => return self.filter_saves(value),
            Field::HitRuns => {
                if let Some(picker) = &mut self.hits.picker {
                    picker.search(value);
                }
                return;
            }
            Field::Settings => {
                self.settings.query = value;
                self.save_settings_shown();
                return;
            }
            Field::HomeBosses => {
                self.home.boss_filter = value;
                return;
            }
            Field::Launcher => return self.home.launcher.search(value),
            #[cfg(feature = "launch")]
            Field::LaunchArgs(_) | Field::LaunchEnv(_) => {
                return self.launch_text_edit(field, value);
            }
            #[cfg(all(feature = "launch", target_os = "linux"))]
            Field::LaunchGamescopeArgs(_) => {
                return self.launch_text_edit(field, value);
            }
            Field::Camera(draft) => {
                self.camera.drafts.insert(draft, value);
                return;
            }
            Field::PresetName => {
                if let Some(draft) = &mut self.presets.name {
                    *draft = value;
                }
                return;
            }
            Field::ItemPresetName(_) => {
                if let Some((_, draft)) = &mut self.presets.draft {
                    *draft = value;
                }
                return;
            }
            Field::ImagePath(_) => {
                if let Some((_, draft)) = &mut self.workspaces.image_edit {
                    *draft = value;
                }
                return;
            }
            Field::ThemeName => return self.rename_theme(value, cx),
            Field::LookName => return self.rename_look(value, cx),
            Field::PartName => return self.name_part(value, cx),
            Field::Drawer => return self.search_drawer(value),
            Field::WorkspaceName(id) => {
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    workspace.name = value.chars().take(60).collect();
                }
                return;
            }
            Field::ScopeName | Field::ScopeRun | Field::ScopeCategory | Field::ScopeTags => {
                if let Some(edit) = &mut self.practice.scope_edit {
                    match field {
                        Field::ScopeName => edit.name = value,
                        Field::ScopeRun => edit.run = value,
                        Field::ScopeCategory => edit.category = value,
                        _ => edit.tags = value,
                    }
                }
                return;
            }
            Field::HotkeyValue(index) => {
                if let Some(hotkey) = self.hotkeys.config.entries.get_mut(index) {
                    hotkey.value = Some(value);
                }
                self.schedule_save(saver::SaveTarget::Hotkeys, cx);
                return;
            }
            _ => {}
        }
        if matches!(field, Field::Palette) {
            if self
                .ui
                .palette
                .as_ref()
                .is_some_and(|palette| palette.icons)
            {
                self.search_icons(value, cx);
                return self.show_picked(ScrollStrategy::Top);
            }
            if (self.ui.palette.as_ref()).is_some_and(|palette| palette.notes.is_some()) {
                return self.search_notes(value);
            }
            if let Some(palette) = &mut self.ui.palette {
                palette.query = value;
                palette.selected = 0;
                palette.pick();
                palette.matched = if palette.only_items {
                    Vec::new()
                } else if palette.history {
                    let mut matches = search::label_filter(&palette.query);
                    self.workspace
                        .history
                        .iter()
                        .enumerate()
                        .filter(|(_, l)| matches(&l.label()))
                        .map(|(i, _)| i)
                        .rev()
                        .collect()
                } else {
                    palette.index.search(&palette.query)
                };
            }
            self.show_picked(ScrollStrategy::Top);
            return;
        }
        let feature = self.workspace.ensure(context);
        match field {
            Field::Filter => {
                feature.filter = value;
                feature.refilter();
                if let Some(scroll) = self.ui.lists.get(&format!("{context:?}")) {
                    scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
            }
            Field::Control(index) => {
                if let Some(input) = feature.inputs.get_mut(index) {
                    *input = value;
                }
            }
            Field::EventId => feature.event_id = value,
            Field::Quantity => feature.quantity = value,
            Field::Upgrade => feature.upgrade = value,
            _ => {}
        }
    }

    pub(super) fn event_action(&mut self, context: FeatureContext, value: Option<bool>) {
        match self
            .workspace
            .ensure(context)
            .event_id
            .trim()
            .parse::<u32>()
        {
            Ok(id) => self.request(Request::Ds1Practice(match value {
                Some(state) => veyveytool_core::ds1_practice::Action::WriteEvent(id, state),
                None => veyveytool_core::ds1_practice::Action::ReadEvent(id),
            })),
            Err(error) => self.set_status(format!("Invalid event flag ID: {error}"), true),
        }
    }
}
