use super::*;

impl Desktop {
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.capture_key(event, window, cx) {
            return;
        }
        if self.saves_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        let raw_key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        // GPUI folds Shift into punctuation when it normalizes keystrokes.
        let shifted = match raw_key {
            "!" => Some("1"),
            "@" => Some("2"),
            "#" => Some("3"),
            "$" => Some("4"),
            "%" => Some("5"),
            "^" => Some("6"),
            "&" => Some("7"),
            "*" => Some("8"),
            "(" => Some("9"),
            ")" => Some("0"),
            "<" => Some(","),
            _ => None,
        };
        let key = if held.control || held.alt || held.platform {
            shifted.unwrap_or(raw_key)
        } else {
            raw_key
        };
        let mut modifiers = Modifiers::empty();
        modifiers.set(Modifiers::CTRL, held.control);
        modifiers.set(Modifiers::ALT, held.alt);
        modifiers.set(Modifiers::SHIFT, held.shift || shifted.is_some());
        modifiers.set(Modifiers::LOGO, held.platform);
        if self.ui.palette.is_none() && self.canvas_key(key, modifiers, window, cx) {
            cx.stop_propagation();
            return;
        }
        let action = if modifiers == Modifiers::CTRL && key == "space" {
            // Zoom the pane under the pointer (else the focused one); again
            // to restore the layout.
            Some(Action::ZoomPane(if self.panes.zoomed.is_some() {
                None
            } else {
                self.panes.hovered_pane.get().or_else(|| {
                    let context = self.workspace.location.context;
                    self.workspace.ensure(context).focused.map(|pane| {
                        (
                            panes::Scope::Feature(context),
                            veyveytool_core::custom::Slot::pane(context, pane),
                        )
                    })
                })
            }))
        } else if modifiers == Modifiers::CTRL && key == "b" {
            Some(Action::Pin(PinEdit::ToggleRail))
        } else if modifiers == Modifiers::CTRL && key == "k" {
            Some(if self.ui.palette.is_some() {
                Action::ClosePalette
            } else {
                Action::Palette(String::new())
            })
        } else if modifiers == (Modifiers::CTRL | Modifiers::SHIFT) && key == "k" {
            self.open_palette("", true, window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        } else if let Some(palette) = &self.ui.palette
            && let Some(amount) = match key {
                // The keys of bawa's fuzzy finder, and pages.
                "n" if modifiers == Modifiers::CTRL => Some(1),
                "p" if modifiers == Modifiers::CTRL => Some(-1),
                "tab" if modifiers == Modifiers::SHIFT => Some(-1),
                "down" | "tab" if modifiers.is_empty() => Some(1),
                "up" if modifiers.is_empty() => Some(-1),
                "pagedown" if modifiers.is_empty() => Some(7),
                "pageup" if modifiers.is_empty() => Some(-7),
                _ => None,
            }
            && palette.rows() > 0
        {
            Some(Action::PaletteMove(amount))
        } else if let Some(tab) = self.ui.bindings.find(key, modifiers) {
            Some(Action::Go(Destination::Tab(tab)))
        } else if modifiers == Modifiers::CTRL && matches!(key, "o" | "i") {
            self.ui.palette = None;
            let next = if key == "o" {
                self.workspace.cursor.checked_sub(1)
            } else {
                self.workspace
                    .cursor
                    .checked_add(1)
                    .filter(|i| *i < self.workspace.history.len())
            };
            if let Some(index) = next {
                self.open_history(index);
            }
            if let Some(index) = self.workspace.feature().focused_field {
                self.focus_field(Field::Control(index), window, cx);
            } else {
                window.focus(&self.ui.focus, cx);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        } else if modifiers == Modifiers::CTRL && key == "f" {
            if self.has_local_search() {
                self.focus_field(Field::Filter, window, cx);
                cx.stop_propagation();
                return;
            }
            Some(Action::Palette(String::new()))
        } else if let Some(palette) = &self.ui.palette {
            match key {
                "escape" if palette.window.is_some() && !self.ui.focus.is_focused(window) => {
                    // Return from `/` search to list navigation in Games/Profiles/Runs.
                    window.focus(&self.ui.focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "escape" => Some(Action::ClosePalette),
                "enter" => Some(Action::PaletteRun(palette.selected)),
                _ => None,
            }
        } else if key == "escape" {
            if self.panes.drag.take().is_some() || self.panes.resize.take().is_some() {
                cx.notify();
                cx.stop_propagation();
                return;
            }
            if self.workspace.location.tab == Tab::Settings {
                if self.hotkeys.ds1_edit.take().is_some()
                    || self
                        .hotkeys
                        .capture_fields
                        .values()
                        .any(|focus| focus.is_focused(window))
                {
                    self.hotkeys.capture_error = None;
                    window.focus(&self.ui.focus, cx);
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                let location = self.workspace.settings_return.take().unwrap_or(Location {
                    tab: Tab::Home,
                    context: self.context(),
                });
                self.go(location);
                cx.notify();
                cx.stop_propagation();
                return;
            }
            None
        } else if modifiers == (Modifiers::ALT | Modifiers::SHIFT) {
            Section::ALL
                .into_iter()
                .find(|s| {
                    s.available(self.context().game)
                        && veyveytool_core::keybind::feature(*s).matches(key, modifiers)
                })
                .map(|s| Action::Go(Destination::Feature(s)))
        } else if modifiers == Modifiers::CTRL && key == "p" {
            Some(Action::WorkspacePicker)
        } else if modifiers == Modifiers::CTRL && key.len() == 1 {
            self.ui
                .pins
                .pins()
                .iter()
                .copied()
                .enumerate()
                .find(|(i, s)| {
                    s.available(self.context().game)
                        && self
                            .ui
                            .bindings
                            .pin(*i)
                            .is_some_and(|binding| binding.matches(key, modifiers))
                })
                .map(|(_, s)| Action::Go(Destination::Feature(s)))
        } else if self.workspace.location.tab == Tab::Practice
            && modifiers == Modifiers::CTRL
            && matches!(key, "pageup" | "pagedown")
        {
            let sections: Vec<_> = Section::ALL
                .into_iter()
                .filter(|s| s.available(self.context().game))
                .collect();
            let current = sections
                .iter()
                .position(|s| *s == self.context().section)
                .unwrap_or(0);
            let next = if key == "pageup" {
                (current + sections.len() - 1) % sections.len()
            } else {
                (current + 1) % sections.len()
            };
            Some(Action::Go(Destination::Feature(sections[next])))
        } else if self.workspace.location.tab == Tab::Practice
            && (modifiers == Modifiers::CTRL || modifiers == (Modifiers::CTRL | Modifiers::SHIFT))
            && key == "tab"
        {
            let context = self.context();
            match context.section {
                Section::Events => Some(Action::ShowLog(!self.workspace.feature().show_event_log)),
                Section::Travel | Section::Items => {
                    let next = match self.workspace.feature().library {
                        Library::Checkpoints => Library::Bosses,
                        Library::Bosses => Library::Checkpoints,
                        Library::Items => Library::Categories,
                        Library::Categories => Library::Items,
                    };
                    Some(Action::Library(context, next))
                }
                _ => None,
            }
        } else if key == "f6"
            && (held.control || matches!(self.context().section, Section::Travel | Section::Items))
        {
            let panes = self
                .workspace
                .feature()
                .layout
                .as_ref()
                .map(|l| l.values())
                .unwrap_or_default();
            if !panes.is_empty() {
                let feature = self.workspace.feature_mut();
                let current = feature
                    .focused
                    .and_then(|p| panes.iter().position(|v| *v == p))
                    .unwrap_or(0);
                let next = if held.shift {
                    (current + panes.len() - 1) % panes.len()
                } else {
                    (current + 1) % panes.len()
                };
                feature.focused = Some(panes[next]);
                window.focus(&self.ui.focus, cx);
                cx.notify();
                cx.stop_propagation();
                return;
            }
            None
        } else if modifiers == (Modifiers::CTRL | Modifiers::SHIFT) && key == "o" {
            // Pop the focused pane out, or dock it again from its own window.
            if let Some((context, pane)) = self.detached_in(window) {
                Some(Action::Dock(context, pane))
            } else if self.workspace.location.tab == Tab::Practice {
                let feature = self.workspace.feature();
                feature
                    .focused
                    .filter(|p| {
                        feature
                            .layout
                            .as_ref()
                            .is_some_and(|l| l.values().contains(p))
                    })
                    .or_else(|| {
                        feature
                            .layout
                            .as_ref()
                            .and_then(|l| l.values().first().copied())
                    })
                    .map(|pane| Action::PopOut(self.context(), pane))
            } else {
                None
            }
        } else if key == "f1" {
            Some(Action::Go(Destination::Feature(Section::Help)))
        } else if key == "f12" {
            Some(Action::Palette("theme".into()))
        } else {
            None
        };
        if let Some(action) = action {
            self.action(action, window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn local_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers != gpui::Modifiers::default() || self.typing(window, cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "/" {
            if self.has_local_search() {
                self.focus_field(Field::Filter, window, cx);
            } else {
                self.open_palette("", false, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        let amount = match key {
            "up" => -1,
            "down" => 1,
            "pageup" => -6,
            "pagedown" => 6,
            _ => return,
        };
        if self.workspace.location.tab != Tab::Practice {
            return;
        }
        let context = self.context();
        let feature = self.workspace.feature_mut();
        if matches!(
            feature.focused,
            Some(Pane::Browser(veyveytool_core::workspace::BrowserPane::List))
        ) {
            if !feature.matched.is_empty() {
                let current = feature
                    .selected
                    .and_then(|i| feature.matched.iter().position(|v| *v == i))
                    .unwrap_or(0);
                let next = current
                    .saturating_add_signed(amount)
                    .min(feature.matched.len() - 1);
                feature.selected = Some(feature.matched[next]);
                if let Some(scroll) = self.ui.lists.get(&format!("{context:?}")) {
                    scroll.scroll_to_item(next, ScrollStrategy::Center);
                }
            }
        } else if feature.focused
            == Some(Pane::Browser(
                veyveytool_core::workspace::BrowserPane::Detail,
            ))
        {
            if let Some(scroll) = self.ui.scrolls.get(&format!("details-{context:?}")) {
                let offset = scroll.offset();
                scroll.set_offset(point(
                    offset.x,
                    (offset.y - px(amount as f32 * 40.)).min(px(0.)),
                ));
            }
        } else if let Some(Pane::Control(pane)) = feature.focused
            && let Some(scroll) = self
                .ui
                .scrolls
                .get(&format!("controls-{context:?}-{pane:?}"))
        {
            let offset = scroll.offset();
            scroll.set_offset(point(
                offset.x,
                (offset.y - px(amount as f32 * 40.)).min(px(0.)),
            ));
        }
        cx.stop_propagation();
        cx.notify();
    }
}
