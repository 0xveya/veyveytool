//! Shortcut fields you set by pressing the keys, and the in-app global
//! hotkey hook on Windows.
use super::*;
use veyveytool_core::desktop_hotkeys::{combination, from_keystroke, is_alone};

/// Which shortcut a capture field is recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Capture {
    /// A global hotkey row in Settings.
    Global(usize),
    /// A DS1 practice shortcut.
    Ds1(usize),
    /// The controller gesture of a global hotkey row.
    Pad(usize),
    /// The keys, or the controller gesture, for one form of a command of the
    /// app's own, which only gets a row once it has any.
    Own(&'static str, &'static str, bool),
    /// Another key for something in the Saves tab, and in bawa.
    Saves(veyveytool_saves::keys::Bound),
}

impl Desktop {
    pub(super) fn set_capture(&mut self, target: Option<Capture>, cx: &mut Context<Self>) {
        self.hotkeys.capture = target;
        #[cfg(windows)]
        {
            self.hotkeys.record_generation += 1;
            let raw_capture = matches!(
                target,
                Some(Capture::Global(_) | Capture::Ds1(_) | Capture::Own(.., false))
            );
            if raw_capture {
                let generation = self.hotkeys.record_generation;
                let (send, recv) = std::sync::mpsc::channel::<String>();
                if veyveytool_core::desktop_hotkeys::start_recording(send).is_ok() {
                    let window_handle = self.ui.main_window;
                    cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(15))
                                .await;
                            match recv.try_recv() {
                                Ok(raw) => {
                                    let _ = window_handle.update(cx, |_, window, cx| {
                                        let _ = this.update(cx, |this, cx| {
                                            if this.hotkeys.record_generation != generation {
                                                return;
                                            }
                                            if let Some(target) = this.hotkeys.capture {
                                                this.apply_captured_combo(
                                                    target,
                                                    Some(&raw),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        });
                                    });
                                    return;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                            }
                            let still_active = this
                                .read_with(cx, |this, _| {
                                    this.hotkeys.record_generation == generation
                                        && this.hotkeys.capture.is_some()
                                })
                                .unwrap_or(false);
                            if !still_active {
                                return;
                            }
                        }
                    })
                    .detach();
                } else {
                    veyveytool_core::desktop_hotkeys::set_recording(true);
                }
            } else {
                veyveytool_core::desktop_hotkeys::set_recording(matches!(
                    target,
                    Some(Capture::Saves(_))
                ));
            }
        }
        #[cfg(not(windows))]
        let _ = cx;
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
        let accent = ACCENT.get();
        let pad = matches!(target, Capture::Pad(_) | Capture::Own(.., true));
        let text = if recording && pad {
            "Press buttons…".to_string()
        } else if recording {
            "Press keys…".to_string()
        } else if current.is_empty() {
            "Click to set".to_string()
        } else {
            current.to_string()
        };
        let is_hotkey = matches!(target, Capture::Global(_) | Capture::Own(.., false));
        let taken = (is_hotkey && !recording && error.is_none())
            .then(|| {
                self.hotkeys
                    .taken
                    .get(current)
                    .map(|by| format!("Used by {by}"))
            })
            .flatten();
        let id: SharedString = id.into();
        let field = Button::new(id)
            .track_focus(&focus)
            .accessibility_label(format!("Shortcut: {text}"))
            .w(dp(190.))
            .h(dp(30.))
            .px_2()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .border_1()
            .border_color(rgb(if recording { accent } else { BORDER.get() }))
            .bg(rgb(if recording { HOVER.get() } else { BG.get() }))
            .cursor_pointer()
            .text_size(dp(13.))
            .text_color(rgb(if current.is_empty() || recording {
                MUTED.get()
            } else {
                TEXT.get()
            }))
            .font_family(if current.is_empty() || recording {
                "Inter"
            } else {
                "monospace"
            })
            .icon(icon(if pad { "gamepad" } else { "keyboard" }).size(dp(14.)))
            .label(text)
            .tooltip(if pad {
                "Click, then press the buttons on your controller: together for a chord (R1+R2), one after another for a sequence (R1, R1). Works while veyveytool is open. Backspace clears it, Esc cancels."
            } else {
                "Click or press Enter/Space, then press the shortcut. Backspace clears it, Esc cancels."
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_capture(
                    if this.hotkeys.capture == Some(target) {
                        None
                    } else {
                        Some(target)
                    },
                    cx,
                );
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
            .w(dp(190.))
            .gap_1()
            .child(field)
            .children(error.map(|text| {
                label(text)
                    .text_size(dp(11.))
                    .text_color(Theme::global(cx).danger)
            }))
            .children(taken.map(|text| label(text).text_size(dp(11.)).text_color(WARNING.rgb())))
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
        self.hotkeys.held_alone = None;
        let key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        let plain = !(held.control || held.alt || held.shift || held.platform);
        cx.stop_propagation();
        if key == "escape" && plain {
            self.set_capture(None, cx);
            self.hotkeys.capture_error = None;
            self.hotkeys.pad_recorder = None;
            window.focus(&self.ui.focus, cx);
            cx.notify();
            return true;
        }
        if matches!(target, Capture::Pad(_) | Capture::Own(.., true)) {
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
            self.set_capture(None, cx);
            self.hotkeys.capture_error = None;
            let change = saves::SavesAction::Setting(Change::Bind(to, chord));
            self.action(Action::Saves(change), window, cx);
            window.focus(&self.ui.focus, cx);
            cx.notify();
            return true;
        }
        if plain && matches!(key, "backspace" | "delete") {
            self.apply_captured_combo(target, None, window, cx);
            return true;
        }
        let Some(text) = from_keystroke(key, held.control, held.alt, held.shift, held.platform)
        else {
            // A lone modifier: keep waiting for the real key.
            return true;
        };
        self.apply_captured_combo(target, Some(&text), window, cx);
        true
    }

    /// Shift or Ctrl pressed and let go of without another key is a shortcut of
    /// its own. Windows' hook tells which of the two it was; elsewhere it's
    /// always taken for the right one, as only that can be a shortcut.
    pub(super) fn capture_alone(
        &mut self,
        held: gpui_kit::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cfg!(windows) {
            return;
        }
        let Some(target @ (Capture::Global(_) | Capture::Own(.., false))) = self.hotkeys.capture
        else {
            self.hotkeys.held_alone = None;
            return;
        };
        let was_held = self.hotkeys.held_alone.take();
        if held == gpui_kit::Modifiers::none() {
            if let Some(key) = was_held.filter(|key| !key.is_empty()) {
                self.apply_captured_combo(target, Some(key), window, cx);
            }
            return;
        }
        let key = match was_held {
            None if held == gpui_kit::Modifiers::shift() => "RShift",
            None if held == gpui_kit::Modifiers::control() => "RCtrl",
            // Several were held.
            _ => "",
        };
        self.hotkeys.held_alone = Some(key);
    }

    /// Validate and store a captured shortcut (`None` clears the binding).
    fn apply_captured_combo(
        &mut self,
        target: Capture,
        raw: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let combo = match raw {
            None => String::new(),
            Some(text) => match combination(text) {
                Ok(combo) => combo.unwrap_or_default(),
                Err(error) => {
                    self.hotkeys.capture_error = Some((target, format!("{error:#}")));
                    cx.notify();
                    return;
                }
            },
        };
        match target {
            Capture::Global(_) | Capture::Own(..) => {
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
                    return;
                }
                self.set_capture(None, cx);
                self.hotkeys.capture_error = None;
                self.edit_hotkey(target, |hotkey| hotkey.combo.clone_from(&combo));
                self.save_now(saver::SaveTarget::Hotkeys, cx);
                self.restart_hotkey_listener(cx);
                if matches!(target, Capture::Own(..))
                    && self.hotkeys.desktop_kind != veyveytool_core::desktop_hotkeys::Desktop::Other
                    && (!self.hotkeys.desktop_kind.in_process() || !combo.is_empty())
                    // Those aren't handed to the desktop.
                    && (cfg!(windows) || !is_alone(&combo))
                {
                    // Nothing else to press: it works from here on.
                    let none = (self.hotkeys.config.entries.iter())
                        .all(|hotkey| hotkey.combo.is_empty() || is_alone(&hotkey.combo));
                    self.action(Action::ApplyHotkeys(none), window, cx);
                    if let Some(focus) = self.hotkeys.capture_fields.get(&target) {
                        window.focus(focus, cx);
                    }
                    cx.notify();
                    return;
                }
                // No desktop has to be told about those.
                let is_own = !cfg!(windows) && is_alone(&combo);
                #[cfg(windows)]
                let listening = self.hotkeys.active && self.hotkeys.listener.is_some();
                #[cfg(not(windows))]
                let listening = self.hotkeys.active && is_own;
                if !combo.is_empty()
                    && self.hotkeys.desktop_kind.in_process()
                    && self.hotkeys.active
                    && !listening
                {
                    // The listener registration error already supplies the status.
                } else {
                    self.set_status(
                        if combo.is_empty() {
                            "Cleared the shortcut".into()
                        } else if listening {
                            format!("{combo} is active")
                        } else if is_own || self.hotkeys.desktop_kind.in_process() {
                            format!("Set {combo}; hotkeys are paused")
                        } else if self.hotkeys.desktop_kind
                            == veyveytool_core::desktop_hotkeys::Desktop::Other
                        {
                            format!("Set {combo}; copy the commands into your desktop's shortcuts")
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
                self.set_capture(None, cx);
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
    }

    /// The row of the hotkey a field is for, if it has one yet.
    fn hotkey_index(&self, target: Capture) -> Option<usize> {
        match target {
            Capture::Global(index) | Capture::Pad(index) => Some(index),
            Capture::Own(name, form, _) => self.own_hotkey_index(name, form),
            Capture::Ds1(_) | Capture::Saves(_) => None,
        }
    }

    pub(super) fn own_hotkey_index(&self, name: &str, form: &str) -> Option<usize> {
        (self.hotkeys.config.entries.iter()).position(|hotkey| {
            hotkey.command == name && hotkey.value.as_deref().map(str::trim) == Some(form)
        })
    }

    /// Change the hotkey a field is for. One of our own gets its row now, for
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
            (None, Capture::Own(command, form, _)) => {
                entries.push(veyveytool_core::desktop_hotkeys::Hotkey {
                    game,
                    games: veyveytool_core::desktop_hotkeys::games_with(command),
                    command: command.into(),
                    value: Some(form.into()),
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
        if matches!(target, Capture::Own(..)) && hotkey.combo.is_empty() && hotkey.pad.is_empty() {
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
        self.set_capture(None, cx);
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
        self.save_now(saver::SaveTarget::Hotkeys, cx);
        // Clearing a gesture can remove an empty row and shift indices for the
        // keyboard listener too, so restart both.
        self.restart_hotkey_listener(cx);
        match gesture {
            Some(gesture) => self.set_status(format!("{gesture} runs {command}"), false),
            None => self.set_status("Cleared the controller gesture".into(), false),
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
            Some(target @ (Capture::Pad(_) | Capture::Own(.., true)))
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
                Signal::Disconnected(device) => {
                    if let Some(recorder) = &mut self.hotkeys.pad_recorder {
                        recorder.disconnect(device);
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
        if hotkey.command != veyveytool_core::own::PANEL.name
            && self.is_typed_in_game(&hotkey.combo)
        {
            return;
        }
        self.run_hotkey(&hotkey, cx);
    }

    pub(super) fn run_hotkey(
        &mut self,
        hotkey: &veyveytool_core::desktop_hotkeys::Hotkey,
        cx: &mut Context<Self>,
    ) {
        if let Some(own) = veyveytool_core::own::get(&hotkey.command) {
            return self.own_hotkey(own, &hotkey.targets(), hotkey.value.as_deref(), cx);
        }
        if hotkey.command == veyveytool_core::startup_spawn::COMMAND {
            let targets: Vec<Game> = hotkey
                .targets()
                .iter()
                .filter_map(|id| {
                    veyveytool_core::custom::GAMES
                        .into_iter()
                        .find(|game| veyveytool_core::route::game_id(*game) == id)
                })
                .collect();
            let value = hotkey.argument();
            if let Err(error) =
                veyveytool_core::hotkey::run_any(&targets, None, &hotkey.command, value)
            {
                self.set_status(format!("{}: {error:#}", hotkey.command), true);
            } else {
                self.set_status(format!("Updated {}", hotkey.label()), false);
            }
            return;
        }
        if self.mock.is_some() {
            self.fire_mock_hotkey(hotkey);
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
                value: hotkey.argument(),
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
            input: hotkey.argument().unwrap_or_default(),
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

    /// Run a Dark Souls Remastered foreground shortcut caught by the Windows
    /// in-process hook.
    #[cfg(windows)]
    fn fire_ds1_shortcut(&mut self, name: &str) {
        if !self.snapshot.ds1_settings.global_hotkeys {
            return;
        }
        let value = veyveytool_core::game::commands(Game::DarkSouls1)
            .get_command(name)
            .and_then(veyveytool_core::action::template_value)
            .map(str::to_owned);
        if self.mock.is_some() {
            if self.context().game == Game::DarkSouls1 {
                self.fire_mock_hotkey(&veyveytool_core::desktop_hotkeys::Hotkey {
                    game: "dark-souls-1".into(),
                    games: vec!["dark-souls-1".into()],
                    command: name.into(),
                    value,
                    combo: String::new(),
                    pad: String::new(),
                });
            }
            return;
        }
        if !veyveytool_core::ds1_hotkeys::foreground_game().unwrap_or(false) {
            return;
        }
        if self.snapshot.game != Some(Game::DarkSouls1) || self.snapshot.connection.is_none() {
            return;
        }
        let (reply, _) = std::sync::mpsc::sync_channel(1);
        if let Err(error) = self.client.send(Request::External {
            command: veyveytool_core::ipc::Command {
                game: "dark-souls-1".into(),
                pid: None,
                name: name.into(),
                value,
            },
            reply,
            cancelled: Default::default(),
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(2),
        }) {
            self.set_status(format!("{name}: {error:#}"), true);
        }
    }

    /// Once a game is attached its X server runs, which may not have been so
    /// when the app started, or it's another one since.
    #[cfg(target_os = "linux")]
    pub(super) fn revive_hotkey_listener(&mut self, cx: &mut Context<Self>) {
        let is_heard = (self.hotkeys.listener.as_ref()).is_some_and(|listener| !listener.is_over());
        let is_wanted =
            (self.hotkeys.config.entries.iter()).any(|hotkey| is_alone(hotkey.combo.trim()));
        if self.hotkeys.active && is_wanted && !is_heard {
            self.restart_hotkey_listener(cx);
        }
    }

    /// (Re)register the global hotkeys and DS1 shortcuts with the in-process
    /// hook on Windows, and elsewhere what no desktop takes.
    pub(super) fn restart_hotkey_listener(&mut self, cx: &mut Context<Self>) {
        // Controller gestures follow the same rows (indices shift on edits).
        self.restart_pad_listener(cx);
        // And what else uses their keys is another question now.
        self.find_taken_hotkeys(cx);
        #[cfg(any(windows, target_os = "linux"))]
        {
            #[derive(Clone)]
            #[cfg_attr(not(windows), allow(dead_code))]
            enum Trigger {
                Global(usize),
                Ds1(String),
            }
            self.hotkeys.listener = None;
            self.hotkeys.generation += 1;
            let generation = self.hotkeys.generation;
            let mut triggers: Vec<(Trigger, String)> = Vec::new();
            if self.hotkeys.active {
                for (i, h) in self.hotkeys.config.entries.iter().enumerate() {
                    if !h.combo.trim().is_empty() && (cfg!(windows) || is_alone(h.combo.trim())) {
                        triggers.push((Trigger::Global(i), h.combo.clone()));
                    }
                }
            }
            #[cfg(windows)]
            if self.snapshot.ds1_settings.global_hotkeys {
                for (name, _) in veyveytool_core::hotkey::SHORTCUTS {
                    if let Some(combo) = self.snapshot.ds1_settings.hotkeys.get(*name)
                        && !combo.trim().is_empty()
                    {
                        triggers.push((Trigger::Ds1((*name).to_owned()), combo.clone()));
                    }
                }
            }
            if triggers.is_empty() {
                return;
            }
            let combos: Vec<String> = triggers.iter().map(|(_, c)| c.clone()).collect();
            #[cfg(windows)]
            let listening =
                veyveytool_core::desktop_hotkeys::listen(&combos, self.hotkeys.config.rules());
            #[cfg(target_os = "linux")]
            let listening = veyveytool_core::desktop_hotkeys::listen_alone(&combos);
            match listening {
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
                            let triggers = triggers.clone();
                            if this
                                .update(cx, |this, cx| {
                                    if this.hotkeys.generation != generation {
                                        return;
                                    }
                                    for index in events {
                                        match triggers.get(index) {
                                            Some((Trigger::Global(row), _)) => {
                                                this.fire_hotkey(*row, cx);
                                            }
                                            #[cfg(windows)]
                                            Some((Trigger::Ds1(name), _)) => {
                                                this.fire_ds1_shortcut(name);
                                            }
                                            #[cfg(not(windows))]
                                            Some((Trigger::Ds1(_), _)) => {}
                                            None => {}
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
                // Without an X server there are no games to press them in.
                Err(error) if cfg!(target_os = "linux") => {
                    eprintln!("Listen for keys pressed alone: {error:#}");
                }
                Err(error) => self.set_status(format!("Register hotkeys: {error:#}"), true),
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = cx;
    }
}
