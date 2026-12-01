//! Shortcut fields you set by pressing the keys, and the in-app global
//! hotkey hook on Windows.
use super::*;
use veyveytool_core::desktop_hotkeys::{combination, from_keystroke};

/// Which shortcut a capture field is recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Capture {
    /// A global hotkey row in Settings.
    Global(usize),
    /// A DS1 practice shortcut.
    Ds1(usize),
}

impl Desktop {
    /// A field that shows the shortcut and records a new one when clicked.
    pub(super) fn capture_field(
        &self,
        id: impl Into<SharedString>,
        current: &str,
        target: Capture,
        cx: &Context<Self>,
    ) -> AnyElement {
        let recording = self.capture == Some(target);
        let accent = self.appearance.accent();
        let text = if recording {
            "Press keys… Esc cancels".to_string()
        } else if current.is_empty() {
            "Click to set".to_string()
        } else {
            current.to_string()
        };
        div()
            .id(id.into())
            .w(px(170.))
            .h(px(30.))
            .px_2()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .border_1()
            .border_color(rgb(if recording { accent } else { BORDER }))
            .bg(rgb(if recording { HOVER } else { BG }))
            .hover(|s| s.border_color(rgb(BORDER_STRONG)))
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(rgb(if current.is_empty() || recording {
                MUTED
            } else {
                TEXT
            }))
            .font_family(if current.is_empty() || recording {
                "Inter"
            } else {
                "monospace"
            })
            .child(text)
            .tooltip(|window, cx| {
                gpui::component::tooltip::Tooltip::new(
                    "Click, then press the shortcut. Backspace clears it.",
                )
                .build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.capture = if this.capture == Some(target) {
                    None
                } else {
                    Some(target)
                };
                window.focus(&this.focus, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// Handle a key press while a capture field is recording. Returns true
    /// when the key was consumed.
    pub(super) fn capture_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = self.capture else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        let plain = !(held.control || held.alt || held.shift || held.platform);
        cx.stop_propagation();
        if key == "escape" && plain {
            self.capture = None;
            cx.notify();
            return true;
        }
        let combo = if plain && matches!(key, "backspace" | "delete") {
            Some(String::new())
        } else {
            match from_keystroke(key, held.control, held.alt, held.shift, held.platform)
                .map(|text| combination(&text))
            {
                // A lone modifier: keep waiting for the real key.
                None => return true,
                Some(Ok(combo)) => Some(combo.unwrap_or_default()),
                Some(Err(error)) => {
                    self.status = format!("{error:#}");
                    cx.notify();
                    return true;
                }
            }
        };
        let Some(combo) = combo else { return true };
        self.capture = None;
        match target {
            Capture::Global(index) => {
                let duplicate = !combo.is_empty()
                    && self
                        .hotkeys
                        .entries
                        .iter()
                        .enumerate()
                        .any(|(i, h)| i != index && h.combo == combo);
                if let Some(hotkey) = self.hotkeys.entries.get_mut(index) {
                    hotkey.combo = combo.clone();
                }
                self.status = if duplicate {
                    format!("{combo} is also used by another hotkey; only one will fire")
                } else if combo.is_empty() {
                    "Cleared the shortcut".into()
                } else if self.desktop_kind.in_process() {
                    format!("{combo} is active")
                } else {
                    format!(
                        "Set {combo}; press Apply to register it with {}",
                        self.desktop_kind.label()
                    )
                };
                if let Err(error) = self.hotkeys.save() {
                    self.status = format!("Save hotkeys: {error:#}");
                }
                self.restart_hotkey_listener(cx);
            }
            Capture::Ds1(index) => {
                self.hotkey_edit = Some((index, combo, false));
                self.action(Action::ConfirmHotkey(false), window, cx);
            }
        }
        cx.notify();
        true
    }

    /// Run a global hotkey in this window's attached game.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn fire_hotkey(&mut self, index: usize) {
        let Some(hotkey) = self.hotkeys.entries.get(index).cloned() else {
            return;
        };
        let attached = self
            .snapshot
            .game
            .filter(|_| self.snapshot.connection.is_some())
            .map(veyveytool_core::route::game_id);
        let Some(game) = attached.filter(|g| hotkey.targets().iter().any(|t| t == g)) else {
            self.status = format!("{}: attach one of its games first", hotkey.command);
            return;
        };
        let (reply, _) = std::sync::mpsc::sync_channel(1);
        if let Err(error) = self.client.send(Request::External {
            command: veyveytool_core::ipc::Command {
                game: game.into(),
                pid: None,
                name: hotkey.command.clone(),
                value: hotkey.value.clone(),
            },
            reply,
            cancelled: Default::default(),
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(2),
        }) {
            self.status = format!("{}: {error:#}", hotkey.command);
        }
    }

    /// (Re)register the global hotkeys with the in-process hook (Windows).
    pub(super) fn restart_hotkey_listener(&mut self, cx: &mut Context<Self>) {
        #[cfg(windows)]
        {
            self.hotkey_listener = None;
            self.hotkey_generation += 1;
            let generation = self.hotkey_generation;
            if !self.hotkeys_active {
                return;
            }
            let rows: Vec<(usize, String)> = self
                .hotkeys
                .entries
                .iter()
                .enumerate()
                .filter(|(_, h)| !h.combo.trim().is_empty())
                .map(|(i, h)| (i, h.combo.clone()))
                .collect();
            if rows.is_empty() {
                return;
            }
            let combos: Vec<String> = rows.iter().map(|(_, c)| c.clone()).collect();
            match veyveytool_core::desktop_hotkeys::listen(&combos) {
                Ok((listener, fired)) => {
                    self.hotkey_listener = Some(listener);
                    cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(15))
                                .await;
                            let mut events = Vec::new();
                            loop {
                                match fired.try_recv() {
                                    Ok(index) => events.push(index),
                                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                                    // The listener was replaced or dropped.
                                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                                }
                            }
                            if events.is_empty() {
                                continue;
                            }
                            let rows = rows.clone();
                            if this
                                .update(cx, |this, cx| {
                                    if this.hotkey_generation != generation {
                                        return;
                                    }
                                    for index in events {
                                        if let Some((row, _)) = rows.get(index) {
                                            this.fire_hotkey(*row);
                                        }
                                    }
                                    cx.notify();
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                    })
                    .detach();
                }
                Err(error) => self.status = format!("Register hotkeys: {error:#}"),
            }
        }
        #[cfg(not(windows))]
        let _ = cx;
    }
}
