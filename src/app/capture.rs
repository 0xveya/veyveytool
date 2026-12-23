//! Shortcut fields you set by pressing the keys, and the in-app global
//! hotkey hook on Windows.
use super::*;
use veyveytool_core::desktop_hotkeys::{combination, from_keystroke};

/// Which shortcut a capture field is recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Capture {
    /// A global hotkey row in Settings.
    Global(usize),
    /// A DS1 practice shortcut.
    Ds1(usize),
    /// The controller gesture of a global hotkey row.
    Pad(usize),
    /// The keys, or the controller gesture, for one of the save hotkeys, which
    /// only gets a row once it has any.
    Quick(usize, bool),
    /// Another key for something in the Saves tab, and in bawa.
    Saves(veyveytool_saves::keys::Bound),
}

impl Desktop {
    pub(super) fn set_capture(&mut self, target: Option<Capture>) {
        self.hotkeys.capture = target;
        #[cfg(windows)]
        veyveytool_core::desktop_hotkeys::set_recording(matches!(
            target,
            Some(Capture::Global(_) | Capture::Ds1(_) | Capture::Quick(_, false))
        ));
    }

    /// A field that shows the shortcut and records a new one when clicked.
    pub(super) fn capture_field(
        &mut self,
        id: impl Into<SharedString>,
        current: &str,
        target: Capture,
        cx: &Context<Self>,
    ) -> AnyElement {
        let focus = self
            .hotkeys
            .capture_fields
            .entry(target)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        let error = self
            .hotkeys
            .capture_error
            .as_ref()
            .filter(|(field, _)| *field == target)
            .map(|(_, text)| text.clone());
        let recording = self.hotkeys.capture == Some(target);
        let accent = self.ui.appearance.accent();
        let pad = matches!(target, Capture::Pad(_) | Capture::Quick(_, true));
        let text = if recording && pad {
            "Press buttons…".to_string()
        } else if recording {
            "Press keys…".to_string()
        } else if current.is_empty() {
            "Click to set".to_string()
        } else {
            current.to_string()
        };
        let id: SharedString = id.into();
        let field = Button::new(id)
            .track_focus(&focus)
            .accessibility_label(format!("Shortcut: {text}"))
            .w(px(190.))
            .h(px(30.))
            .px_2()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .border_1()
            .border_color(rgb(if recording { accent } else { BORDER }))
            .bg(rgb(if recording { HOVER } else { BG }))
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
            .icon(icon(if pad { "gamepad" } else { "keyboard" }).size(px(14.)))
            .label(text)
            .tooltip(if pad {
                "Click, then press the buttons on your controller: together for a chord (R1+R2), one after another for a sequence (R1, R1). Works while veyveytool is open. Backspace clears it, Esc cancels."
            } else {
                "Click or press Enter/Space, then press the shortcut. Backspace clears it, Esc cancels."
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_capture(if this.hotkeys.capture == Some(target) {
                    None
                } else {
                    Some(target)
                });
                this.hotkeys.capture_error = None;
                this.hotkeys.pad_recorder = (this.hotkeys.capture == Some(target) && pad).then(|| {
                    veyveytool_controller::Recorder::new(veyveytool_controller::Timing::default())
                });
                if pad {
                    this.restart_pad_listener(cx);
                }
                window.focus(&focus, cx);
                cx.notify();
            }));
        column()
            .w(px(190.))
            .gap_1()
            .child(field)
            .children(error.map(|text| {
                label(text)
                    .text_size(px(11.))
                    .text_color(Theme::global(cx).danger)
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
        let Some(target) = self.hotkeys.capture else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        let plain = !(held.control || held.alt || held.shift || held.platform);
        cx.stop_propagation();
        if key == "escape" && plain {
            self.set_capture(None);
            self.hotkeys.capture_error = None;
            self.hotkeys.pad_recorder = None;
            window.focus(&self.ui.focus, cx);
            cx.notify();
            return true;
        }
        if matches!(target, Capture::Pad(_) | Capture::Quick(_, true)) {
            // Keys don't record a controller gesture; Backspace clears it.
            if plain && matches!(key, "backspace" | "delete") {
                self.set_pad(target, None, cx);
            }
            return true;
        }
        if let Capture::Saves(to) = target {
            use veyveytool_saves::{keys::Chord, settings::Change};
            // A lone modifier: keep waiting for the real key.
            if matches!(key, "control" | "alt" | "shift" | "platform" | "function") {
                return true;
            }
            let chord = Chord::new(key, held.control, held.alt, held.shift);
            let refused = if held.platform || !chord.is_for_bawa() {
                Some("bawa can't use this key")
            } else if saves::is_app_key(&event.keystroke) {
                Some("veyveytool uses this")
            } else {
                None
            };
            if let Some(reason) = refused {
                self.hotkeys.capture_error = Some((target, reason.into()));
                cx.notify();
                return true;
            }
            self.set_capture(None);
            self.hotkeys.capture_error = None;
            let change = saves::SavesAction::Setting(Change::Bind(to, chord));
            self.action(Action::Saves(change), window, cx);
            window.focus(&self.ui.focus, cx);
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
                    self.hotkeys.capture_error = Some((target, format!("{error:#}")));
                    cx.notify();
                    return true;
                }
            }
        };
        let Some(combo) = combo else { return true };
        match target {
            Capture::Global(_) | Capture::Quick(..) => {
                let index = self.hotkey_index(target);
                if !combo.is_empty()
                    && let Some(hotkey) = self
                        .hotkeys
                        .config
                        .entries
                        .iter()
                        .enumerate()
                        .find(|(i, h)| {
                            Some(*i) != index
                                && combination(&h.combo).ok().flatten().as_deref()
                                    == Some(combo.as_str())
                        })
                        .map(|(_, hotkey)| hotkey)
                {
                    self.hotkeys.capture_error =
                        Some((target, format!("Taken: {}", hotkey.label())));
                    cx.notify();
                    return true;
                }
                self.set_capture(None);
                self.hotkeys.capture_error = None;
                self.edit_hotkey(target, |hotkey| hotkey.combo.clone_from(&combo));
                let saved = self.hotkeys.config.save();
                self.restart_hotkey_listener(cx);
                if matches!(target, Capture::Quick(..))
                    && saved.is_ok()
                    && self.hotkeys.desktop_kind != veyveytool_core::desktop_hotkeys::Desktop::Other
                {
                    // Nothing else to press: it works from here on.
                    let none =
                        (self.hotkeys.config.entries.iter()).all(|hotkey| hotkey.combo.is_empty());
                    self.action(Action::ApplyHotkeys(none), window, cx);
                    if let Some(focus) = self.hotkeys.capture_fields.get(&target) {
                        window.focus(focus, cx);
                    }
                    cx.notify();
                    return true;
                }
                #[cfg(windows)]
                let listening = self.hotkeys.active && self.hotkeys.listener.is_some();
                #[cfg(not(windows))]
                let listening = false;
                if let Err(error) = saved {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                } else if !combo.is_empty()
                    && self.hotkeys.desktop_kind.in_process()
                    && self.hotkeys.active
                    && !listening
                {
                    // The listener registration error already supplies the status.
                } else {
                    self.set_status(
                        if combo.is_empty() {
                            "Cleared the shortcut".into()
                        } else if self.hotkeys.desktop_kind
                            == veyveytool_core::desktop_hotkeys::Desktop::Other
                        {
                            format!("Set {combo}; copy the commands into your desktop's shortcuts")
                        } else if listening {
                            format!("{combo} is active")
                        } else if self.hotkeys.desktop_kind.in_process() {
                            format!("Set {combo}; hotkeys are paused")
                        } else {
                            format!(
                                "Set {combo}; press Apply to register it with {}",
                                self.hotkeys.desktop_kind.label()
                            )
                        },
                        false,
                    );
                }
            }
            Capture::Ds1(index) => {
                self.set_capture(None);
                self.hotkeys.capture_error = None;
                self.hotkeys.ds1_edit = Some((index, combo, false));
                self.action(Action::ConfirmHotkey(false), window, cx);
            }
            Capture::Pad(_) | Capture::Saves(_) => {}
        }
        if let Some(focus) = self.hotkeys.capture_fields.get(&target) {
            window.focus(focus, cx);
        }
        cx.notify();
        true
    }

    /// The row of the hotkey a field is for, if it has one yet.
    fn hotkey_index(&self, target: Capture) -> Option<usize> {
        match target {
            Capture::Global(index) | Capture::Pad(index) => Some(index),
            Capture::Quick(quick, _) => self.save_hotkey_index(quick),
            Capture::Ds1(_) | Capture::Saves(_) => None,
        }
    }

    pub(super) fn save_hotkey_index(&self, quick: usize) -> Option<usize> {
        let (value, _) = veyveytool_saves::quick::Quick::ALL.get(quick)?;
        (self.hotkeys.config.entries.iter()).position(|hotkey| {
            hotkey.command == veyveytool_core::saves::COMMAND
                && hotkey.value.as_deref().map(str::trim) == Some(*value)
        })
    }

    /// Change the hotkey a field is for. A save hotkey gets its row now, for
    /// every game, and has none without a way to run it.
    fn edit_hotkey(
        &mut self,
        target: Capture,
        change: impl FnOnce(&mut veyveytool_core::desktop_hotkeys::Hotkey),
    ) {
        let index = self.hotkey_index(target);
        let game = veyveytool_core::route::game_id(self.context().game).to_owned();
        let entries = &mut self.hotkeys.config.entries;
        let index = match (index, target) {
            (Some(index), _) => index,
            (None, Capture::Quick(quick, _)) => {
                let command = veyveytool_core::saves::COMMAND;
                entries.push(veyveytool_core::desktop_hotkeys::Hotkey {
                    game,
                    games: veyveytool_core::desktop_hotkeys::games_with(command),
                    command: command.into(),
                    value: Some(veyveytool_saves::quick::Quick::ALL[quick].0.into()),
                    combo: String::new(),
                    pad: String::new(),
                });
                entries.len() - 1
            }
            _ => return,
        };
        let Some(hotkey) = entries.get_mut(index) else {
            return;
        };
        change(hotkey);
        if matches!(target, Capture::Quick(..)) && hotkey.combo.is_empty() && hotkey.pad.is_empty()
        {
            entries.remove(index);
            // Field states are keyed by row; rebuild them.
            self.ui.inputs.retain(|key, _| !key.contains("Hotkey"));
        }
    }

    /// Store a recorded controller gesture (or clear it) on a hotkey.
    fn set_pad(
        &mut self,
        target: Capture,
        gesture: Option<veyveytool_core::desktop_hotkeys::Gesture>,
        cx: &mut Context<Self>,
    ) {
        let index = self.hotkey_index(target);
        if let Some(gesture) = &gesture
            && let Some(other) = self
                .hotkeys
                .config
                .entries
                .iter()
                .enumerate()
                .find(|(i, h)| {
                    Some(*i) != index
                        && h.pad
                            .parse::<veyveytool_core::desktop_hotkeys::Gesture>()
                            .ok()
                            .as_ref()
                            == Some(gesture)
                })
        {
            self.hotkeys.capture_error = Some((
                target,
                format!("{gesture} already runs {}", other.1.label()),
            ));
            // Record again.
            self.hotkeys.pad_recorder = Some(veyveytool_controller::Recorder::new(
                veyveytool_controller::Timing::default(),
            ));
            cx.notify();
            return;
        }
        self.set_capture(None);
        self.hotkeys.capture_error = None;
        self.hotkeys.pad_recorder = None;
        let mut command = String::new();
        self.edit_hotkey(target, |hotkey| {
            hotkey.pad = gesture
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default();
            command = hotkey.label();
        });
        let saved = self.hotkeys.config.save();
        // Clearing a gesture can remove an empty row and shift indices for the
        // keyboard listener too, so restart both.
        self.restart_hotkey_listener(cx);
        match (saved, gesture) {
            (Err(error), _) => self.set_status(format!("Save hotkeys: {error:#}"), true),
            (Ok(()), Some(gesture)) => self.set_status(format!("{gesture} runs {command}"), false),
            (Ok(()), None) => self.set_status("Cleared the controller gesture".into(), false),
        }
        cx.notify();
    }

    /// (Re)start reading controllers for the hotkeys' gestures (and for a
    /// gesture being recorded). Runs on every platform while the window is open.
    pub(super) fn restart_pad_listener(&mut self, cx: &mut Context<Self>) {
        self.hotkeys.pad_listener = None;
        self.hotkeys.pad_generation += 1;
        let generation = self.hotkeys.pad_generation;
        let (bindings, problems) = self.hotkeys.config.pad_bindings();
        if !problems.is_empty() {
            self.set_status(format!("Controller hotkeys: {}", problems.join("; ")), true);
        }
        if bindings.is_empty() && self.hotkeys.pad_recorder.is_none() {
            return;
        }
        let (send, signals) = std::sync::mpsc::channel();
        let listener = match veyveytool_controller::listen(
            bindings,
            veyveytool_controller::Timing::default(),
            send,
        ) {
            Ok(listener) => listener,
            Err(error) => {
                self.set_status(format!("Controller hotkeys: {error}"), true);
                return;
            }
        };
        self.hotkeys.pad_listener = Some(listener);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(15))
                    .await;
                let mut batch = Vec::new();
                let mut closed = false;
                loop {
                    match signals.try_recv() {
                        Ok(signal) => batch.push(signal),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            closed = true;
                            break;
                        }
                    }
                }
                let keep = this
                    .update(cx, |this, cx| {
                        if this.hotkeys.pad_generation != generation {
                            return false;
                        }
                        this.pad_signals(batch, cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep || closed {
                    return;
                }
            }
        })
        .detach();
    }

    fn pad_signals(
        &mut self,
        signals: Vec<veyveytool_controller::Signal<usize>>,
        cx: &mut Context<Self>,
    ) {
        use veyveytool_controller::Signal;
        let recording = match self.hotkeys.capture {
            Some(target @ (Capture::Pad(_) | Capture::Quick(_, true)))
                if self.hotkeys.pad_recorder.is_some() =>
            {
                Some(target)
            }
            _ => None,
        };
        for signal in signals {
            match signal {
                // Recording a gesture shouldn't run what it's bound to.
                Signal::Fired(row) if recording.is_none() => {
                    self.fire_hotkey(row, cx);
                    cx.notify();
                }
                Signal::Fired(_) => {}
                Signal::Event(event) => {
                    if let Some(recorder) = &mut self.hotkeys.pad_recorder {
                        recorder.event(event);
                    }
                }
                Signal::Failed(error) => {
                    self.set_status(error, true);
                    cx.notify();
                }
            }
        }
        if let (Some(target), Some(recorder), Some(listener)) = (
            recording,
            &self.hotkeys.pad_recorder,
            &self.hotkeys.pad_listener,
        ) && let Some(gesture) = recorder.finish(listener.now())
        {
            self.set_pad(target, Some(gesture), cx);
        }
    }

    /// Run a global hotkey in this window's attached game.
    pub(super) fn fire_hotkey(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(hotkey) = self.hotkeys.config.entries.get(index).cloned() else {
            return;
        };
        if hotkey.command == veyveytool_core::saves::COMMAND {
            return self.saves_hotkey(&hotkey.targets(), hotkey.value.as_deref(), cx);
        }
        if self.mock.is_some() {
            self.fire_mock_hotkey(&hotkey);
            return;
        }
        let attached = self
            .snapshot
            .game
            .filter(|_| self.snapshot.connection.is_some())
            .map(veyveytool_core::route::game_id);
        let Some(game) = attached.filter(|g| hotkey.targets().iter().any(|t| t == g)) else {
            self.set_status(
                format!("{}: attach one of its games first", hotkey.command),
                true,
            );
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
            self.set_status(format!("{}: {error:#}", hotkey.command), true);
        }
    }

    /// Mock mode: run the hotkey's control through the simulated game and
    /// flash it, as a real hotkey would.
    fn fire_mock_hotkey(&mut self, hotkey: &veyveytool_core::desktop_hotkeys::Hotkey) {
        let game = self.context().game;
        let found = Section::ALL.into_iter().find_map(|section| {
            catalog::controls(game, section)
                .iter()
                .position(|command| command.key() == Some(hotkey.command.as_str()))
                .map(|index| (section, index))
        });
        let Some((section, index)) = found else {
            self.set_status(format!("{}: not in {game}", hotkey.command), true);
            return;
        };
        self.request(Request::Control {
            section,
            index,
            input: hotkey.value.clone().unwrap_or_default(),
            clear: false,
        });
        if self.hotkeys.config.flash {
            self.feedback.landing = Some((
                FeatureContext { game, section },
                Some(index),
                std::time::Instant::now(),
            ));
        }
    }

    /// (Re)register the global hotkeys with the in-process hook (Windows).
    pub(super) fn restart_hotkey_listener(&mut self, cx: &mut Context<Self>) {
        // Controller gestures follow the same rows (indices shift on edits).
        self.restart_pad_listener(cx);
        #[cfg(windows)]
        {
            self.hotkeys.listener = None;
            self.hotkeys.generation += 1;
            let generation = self.hotkeys.generation;
            if !self.hotkeys.active {
                return;
            }
            let rows: Vec<(usize, String)> = self
                .hotkeys
                .config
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
                    self.hotkeys.listener = Some(listener);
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
                                    if this.hotkeys.generation != generation {
                                        return;
                                    }
                                    for index in events {
                                        if let Some((row, _)) = rows.get(index) {
                                            this.fire_hotkey(*row, cx);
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
                Err(error) => self.set_status(format!("Register hotkeys: {error:#}"), true),
            }
        }
        #[cfg(not(windows))]
        let _ = cx;
    }
}
