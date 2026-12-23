//! Photo mode panes share the service snapshot, including in detached windows.
mod bindings;
mod paths;
mod timeline;
use super::*;
use bindings::BindingEdit;
pub(super) use bindings::Choice;
use gpui::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use veyveytool_camera::{
    Action as A, Bindings as CameraBindings, CameraPath, Channel, SharedPath, Slot,
    share_size_note, unique_path_name,
};
use veyveytool_core::{
    camera::{Capabilities, Command as C, Snapshot as View, key as camera_key},
    workspace::CameraPane,
};
use widgets::card_title;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Draft {
    Spot,
    Path,
    Duration,
    Time,
}

#[derive(Clone)]
pub(super) enum Edit {
    Send(C),
    Open,
    Rename(Option<String>),
    Submit(Draft),
    Binding(Option<BindingEdit>),
    ApplyBinding,
    CopyShareCode,
    PasteShareCode,
    ExportFile,
    ImportFile,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Track {
    Speed,
    Fov,
    Sun,
    Tension,
    KeyFov,
}

/// Lighting presets for the time-of-day slider.
const TIME_PRESETS: [(&str, f32); 6] = [
    ("Dawn", 5.5),
    ("Morning", 8.),
    ("Noon", 12.),
    ("Golden", 17.5),
    ("Dusk", 19.),
    ("Night", 23.),
];

fn clock_text(hour: f32) -> String {
    let minutes = (hour * 60.).round() as u32 % 1440;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

#[derive(Default)]
pub(super) struct Editor {
    pub drafts: HashMap<Draft, String>,
    opening: bool,
    rename: Option<String>,
    binding: Option<BindingEdit>,
    sliders: HashMap<Track, (Entity<SliderState>, Subscription)>,
    timeline: timeline::Timeline,
}

fn command(cmd: C) -> Action {
    Action::Camera(Edit::Send(cmd))
}
fn bar() -> Div {
    row().flex_wrap().gap_2()
}
fn section(title: &'static str) -> Div {
    column()
        .gap_2()
        .pt_3()
        .border_t_1()
        .border_color(rgb(DIVIDER))
        .child(card_title(title))
}

fn safe_filename(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "camera-path".into()
    } else {
        trimmed.to_owned()
    }
}

impl Desktop {
    fn import_camera_path(&mut self, path: CameraPath) {
        let name = self.snapshot.camera.as_ref().map_or_else(
            || unique_path_name(&[] as &[&str], &path.name),
            |view| unique_path_name(&view.paths, &path.name),
        );
        match self.client.send(Request::Camera(C::ImportPath(path))) {
            Ok(()) => self.set_status(format!("Imported camera path \"{name}\""), false),
            Err(error) => self.set_status(error.to_string(), true),
        }
    }

    pub(super) fn camera_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let share_key = camera_key(
            self.snapshot
                .camera
                .as_ref()
                .map_or(self.snapshot.game.unwrap_or(Game::EldenRing), |view| {
                    view.game
                }),
        );
        let request = match edit {
            Edit::Open => {
                self.camera.opening = true;
                Request::OpenCamera {
                    preview: self.mock.is_some(),
                }
            }
            Edit::Send(cmd) => Request::Camera(cmd),
            Edit::CopyShareCode => {
                let Some(path) = self
                    .snapshot
                    .camera
                    .as_ref()
                    .and_then(|view| view.path.as_ref())
                else {
                    self.set_status("Select a path to export".into(), true);
                    return;
                };
                match SharedPath::new(share_key, path.clone(), None).to_code() {
                    Ok(code) => {
                        let note = share_size_note(&code);
                        cx.write_to_clipboard(ClipboardItem::new_string(code));
                        self.set_status(
                            format!("Copied share code for \"{}\" · {note}", path.name),
                            false,
                        );
                    }
                    Err(error) => self.set_status(format!("Copy share code: {error:#}"), true),
                }
                return;
            }
            Edit::PasteShareCode => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                if text.trim().is_empty() {
                    self.set_status("Clipboard is empty".into(), true);
                    return;
                }
                match SharedPath::from_text(&text, share_key) {
                    Ok(shared) => self.import_camera_path(shared.path),
                    Err(error) => {
                        self.set_status(format!("Import camera path: {error:#}"), true);
                    }
                }
                return;
            }
            Edit::ExportFile => {
                let Some(path) = self
                    .snapshot
                    .camera
                    .as_ref()
                    .and_then(|view| view.path.as_ref())
                    .cloned()
                else {
                    self.set_status("Select a path to export".into(), true);
                    return;
                };
                let json = match SharedPath::new(share_key, path.clone(), None).to_json() {
                    Ok(json) => json,
                    Err(error) => {
                        self.set_status(format!("Export camera path: {error:#}"), true);
                        return;
                    }
                };
                let dir = veyveytool_storage::data_dir()
                    .map(|d| d.join("exports"))
                    .ok()
                    .filter(|d| std::fs::create_dir_all(d).is_ok())
                    .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
                let suggested = format!("{}.json", safe_filename(&path.name));
                let picker = cx.prompt_for_new_path(&dir, Some(&suggested));
                cx.spawn(async move |this, cx| {
                    let result = picker.await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(Ok(Some(file))) => match std::fs::write(&file, &json) {
                                Ok(()) => this.set_status(
                                    format!("Exported camera path to {}", file.display()),
                                    false,
                                ),
                                Err(error) => {
                                    this.set_status(format!("Export camera path: {error}"), true);
                                }
                            },
                            Ok(Ok(None)) => {}
                            Ok(Err(error)) => this.set_status(
                                format!(
                                    "File dialog unavailable ({error:#}); use Copy code instead"
                                ),
                                true,
                            ),
                            Err(_) => this.set_status(
                                "File dialog unavailable; use Copy code instead".into(),
                                true,
                            ),
                        }
                        cx.notify();
                    });
                })
                .detach();
                return;
            }
            Edit::ImportFile => {
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Import camera path (.json)".into()),
                });
                cx.spawn(async move |this, cx| {
                    let result = picker.await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(Ok(Some(paths))) => {
                                if let Some(file) = paths.into_iter().next() {
                                    let parsed = std::fs::read_to_string(&file)
                                        .map_err(anyhow::Error::from)
                                        .and_then(|text| SharedPath::from_text(&text, share_key));
                                    match parsed {
                                        Ok(shared) => this.import_camera_path(shared.path),
                                        Err(error) => this.set_status(
                                            format!("Import camera path: {error:#}"),
                                            true,
                                        ),
                                    }
                                }
                            }
                            Ok(Ok(None)) => {}
                            Ok(Err(error)) => this.set_status(
                                format!("File picker unavailable ({error:#}); use Paste instead"),
                                true,
                            ),
                            Err(_) => this.set_status(
                                "File picker unavailable; use Paste instead".into(),
                                true,
                            ),
                        }
                        cx.notify();
                    });
                })
                .detach();
                return;
            }
            Edit::Rename(name) => {
                self.camera
                    .drafts
                    .insert(Draft::Spot, name.clone().unwrap_or_default());
                self.camera.rename = name;
                return;
            }
            Edit::Binding(binding) => {
                self.camera.binding = binding;
                return;
            }
            Edit::ApplyBinding => {
                let Some(view) = self.snapshot.camera.as_ref() else {
                    return;
                };
                let Some(binding) = self.camera.binding.take() else {
                    return;
                };
                Request::Camera(C::Bindings(binding.apply(view.bindings.clone())))
            }
            Edit::Submit(field) => {
                let Some(view) = self.snapshot.camera.as_ref() else {
                    return;
                };
                let value = self.camera.drafts.get(&field).map_or("", |s| s.trim());
                let cmd = match field {
                    Draft::Spot => {
                        if value.is_empty() || view.spots.iter().any(|s| s == value) {
                            self.set_status("Choose a unique spot name".into(), true);
                            return;
                        }
                        if let Some(old) = self.camera.rename.take() {
                            C::RenameSpot(old, value.into())
                        } else {
                            C::Save(value.into())
                        }
                    }
                    Draft::Path => {
                        let Some(path) = &view.path else {
                            return;
                        };
                        if value.is_empty() || view.paths.iter().any(|s| s == value) {
                            self.set_status("Choose a unique path name".into(), true);
                            return;
                        }
                        C::RenamePath(path.name.clone(), value.into())
                    }
                    Draft::Duration | Draft::Time => {
                        let Some(seconds) = value
                            .parse::<f32>()
                            .ok()
                            .filter(|s| s.is_finite() && *s > 0.)
                        else {
                            self.set_status("Enter a positive time in seconds".into(), true);
                            return;
                        };
                        if field == Draft::Duration {
                            C::Duration(seconds)
                        } else {
                            C::Retime(seconds)
                        }
                    }
                };
                self.camera.drafts.remove(&field);
                Request::Camera(cmd)
            }
        };
        if let Err(error) = self.client.send(request) {
            self.set_status(error.to_string(), true);
        }
    }

    pub(super) fn camera_pane(
        &mut self,
        context: FeatureContext,
        kind: CameraPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !veyveytool_core::camera::supported(context.game)
            || self.snapshot.game != Some(context.game)
            || self.snapshot.connection.is_none()
        {
            self.camera.opening = false;
            return muted(format!("{} is not attached.", context.game))
                .p_3()
                .into_any_element();
        }
        let Some(view) = self.snapshot.camera.clone() else {
            if !self.camera.opening && self.practice.pending.is_none() {
                self.camera_edit(Edit::Open, cx);
            }
            return self
                .button(
                    "camera-reload",
                    "Load camera",
                    Action::Camera(Edit::Open),
                    true,
                    cx,
                )
                .small()
                .into_any_element();
        };
        self.camera.opening = false;
        let body = match kind {
            CameraPane::Controls => self.photo_controls(context, &view, window, cx),
            CameraPane::Paths => self.photo_paths(context, &view, window, cx),
            CameraPane::Bindings => self.photo_bindings(context, &view, window, cx),
            CameraPane::Timeline => {
                return self
                    .photo_timeline(&view, window, cx)
                    .flex_1()
                    .into_any_element();
            }
        };
        div()
            .id(SharedString::from(format!("camera-{kind:?}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(
                body.p_3()
                    .when(kind != CameraPane::Bindings, |body| body.gap_3()),
            )
            .into_any_element()
    }

    fn photo_field(
        &mut self,
        context: FeatureContext,
        draft: Draft,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let value = self.camera.drafts.get(&draft).cloned().unwrap_or_default();
        div().flex_1().min_w(px(76.)).child(
            self.input(
                context,
                Field::Camera(draft),
                value,
                placeholder,
                window,
                cx,
            )
            .small(),
        )
    }

    fn photo_slider(
        &mut self,
        track: Track,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (name, min, max, step) = match track {
            Track::Speed => ("Speed", 0.01, 5., 0.01),
            Track::Fov => ("FoV", 1., 179., 0.1),
            Track::Sun => ("Time", 0., 23.99, 0.01),
            Track::Tension => ("Tension", 0., 1., 0.01),
            Track::KeyFov => ("FoV", 1., 179., 0.1),
        };
        let (state, _) = self.camera.sliders.entry(track).or_insert_with(|| {
            let state = cx.new(|_| {
                SliderState::new()
                    .min(min)
                    .max(max)
                    .step(step)
                    .default_value(value)
            });
            let subscription = cx.subscribe(&state, move |this, _, event, cx| {
                let SliderEvent::Change(SliderValue::Single(v)) = event else {
                    return;
                };
                let Some(view) = this.snapshot.camera.as_ref() else {
                    return;
                };
                let cmd = match track {
                    Track::Speed => C::Speed(*v),
                    Track::Fov => C::Fov(*v),
                    Track::Sun => C::TimeOfDay(Some(*v)),
                    Track::Tension | Track::KeyFov => {
                        let Some(path) = &view.path else {
                            return;
                        };
                        let Some(i) = path.active() else {
                            return;
                        };
                        let node = path.nodes()[i];
                        if track == Track::Tension {
                            C::Shape(*v, node.ease)
                        } else {
                            C::NodeValue(i, Channel::Fov, Some(v.to_radians()))
                        }
                    }
                };
                this.camera_edit(Edit::Send(cmd), cx);
            });
            (state, subscription)
        });
        if state.read(cx).value() != SliderValue::Single(value) {
            state.update(cx, |s, cx| s.set_value(value, window, cx));
        }
        let display = match track {
            Track::Speed => format!("{value:.2}×"),
            Track::Fov | Track::KeyFov => format!("{value:.1}°"),
            Track::Sun => clock_text(value),
            Track::Tension => format!("{value:.2}"),
        };
        row()
            .gap_3()
            .h(px(30.))
            .child(muted(name).w(px(64.)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(Slider::new(state).accessibility_label(name)),
            )
            .child(label(display).w(px(62.)).text_right())
    }

    fn photo_controls(
        &mut self,
        context: FeatureContext,
        v: &View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = v.controls;
        let mut head = row()
            .gap_2()
            .child(
                self.button(
                    "camera-enable",
                    if v.enabled {
                        "Free camera on"
                    } else {
                        "Free camera"
                    },
                    command(C::Enable(!v.enabled)),
                    true,
                    cx,
                )
                .icon(icon("videocam"))
                .when(v.enabled, |b| b.primary())
                .tooltip(if v.enabled {
                    "Give the camera back to the game"
                } else {
                    "Take over the game camera"
                }),
            )
            .child(div().flex_1());
        if v.enabled {
            let p = v.pose.position;
            head = head.child(muted(format!("{:.1}  {:.1}  {:.1}", p.x, p.y, -p.z)));
        }
        let caps: Capabilities = v.capabilities;
        let mut toggles = bar();
        if caps.pause {
            toggles = toggles
                .child(
                    self.button("photo-pause", "Freeze", command(C::Pause), true, cx)
                        .small()
                        .icon(icon("pause"))
                        .selected(c.paused)
                        .when(c.paused, |b| b.primary())
                        .tooltip("Stop the game world; the free camera keeps moving"),
                )
                .child(
                    self.icon_button(
                        "photo-step",
                        "skip-next",
                        "Advance one frame",
                        command(C::Advance),
                        c.paused,
                        cx,
                    )
                    .small(),
                );
        }
        if caps.hud {
            toggles = toggles.child(
                self.button("photo-hud", "Hide HUD", command(C::Hud), true, cx)
                    .small()
                    .selected(!c.hud)
                    .when(!c.hud, |b| b.primary()),
            );
        }
        if caps.hide_model && c.model_available {
            toggles = toggles.child(
                self.button("photo-model", "Hide model", command(C::HideModel), true, cx)
                    .small()
                    .selected(c.model_hidden)
                    .when(c.model_hidden, |b| b.primary())
                    .tooltip("Fade your character out of the shot"),
            );
        }
        if caps.stealth {
            toggles = toggles.child(
                self.button("photo-stealth", "Stealth", command(C::Stealth), true, cx)
                    .small()
                    .selected(c.stealth)
                    .when(c.stealth, |b| b.primary())
                    .tooltip("Enemies can't see or hear you"),
            );
        }
        if caps.noclip {
            toggles = toggles.child(
                self.button("photo-noclip", "Noclip", command(C::NoClip), v.enabled, cx)
                    .small()
                    .selected(c.noclip)
                    .when(c.noclip, |b| b.primary())
                    .tooltip("Your character follows the camera through walls"),
            );
        }
        if caps.move_player {
            toggles = toggles
                .child(
                    self.button(
                        "photo-player-here",
                        "Player to camera",
                        command(C::PlayerToCamera),
                        true,
                        cx,
                    )
                    .small()
                    .tooltip("Move your character to where the camera is"),
                )
                .child(
                    self.button(
                        "photo-player-back",
                        "Player back",
                        command(C::PlayerBack),
                        c.player_moved,
                        cx,
                    )
                    .small()
                    .tooltip("Return your character to where it stood"),
                );
        }
        let mut body = column().gap_3().child(head).child(toggles);
        if v.enabled {
            body = body.child(self.photo_slider(Track::Fov, v.pose.fov.to_degrees(), window, cx));
        }

        if caps.speed {
            body = self.photo_speed(body, c, window, cx);
        }
        if caps.time_of_day {
            body = self.photo_time(body, c, caps.simulated_lighting, window, cx);
        }
        self.photo_library(context, v, body, window, cx)
    }

    fn photo_speed(
        &mut self,
        mut body: Div,
        c: veyveytool_core::camera::Controls,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut speed_presets = bar();
        for (i, preset) in [0.1f32, 0.25, 0.5, 1.].into_iter().enumerate() {
            speed_presets = speed_presets.child(
                self.button(
                    format!("speed-preset-{i}"),
                    format!("{preset}×"),
                    command(C::Speed(preset)),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .selected(c.speed_enabled && (c.speed - preset).abs() < 0.001),
            );
        }
        body = body.child(
            section("Game speed")
                .child(
                    row().gap_2().child(speed_presets.flex_1()).child(
                        self.button(
                            "photo-speed",
                            if c.speed_enabled {
                                "Override"
                            } else {
                                "Normal"
                            },
                            command(C::ToggleSpeed),
                            true,
                            cx,
                        )
                        .small()
                        .selected(c.speed_enabled)
                        .tooltip("Toggle the speed override"),
                    ),
                )
                .child(self.photo_slider(Track::Speed, c.speed, window, cx)),
        );
        body
    }

    fn photo_time(
        &mut self,
        mut body: Div,
        c: veyveytool_core::camera::Controls,
        simulated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let clock_hour = c.clock.map(|(h, m)| h as f32 + m as f32 / 60.);
        let hour = c.sun.or(clock_hour).unwrap_or(12.);
        let mut time_presets = bar();
        for (i, (name, preset)) in TIME_PRESETS.iter().enumerate() {
            time_presets = time_presets.child(
                self.button(
                    format!("time-preset-{i}"),
                    *name,
                    command(C::TimeOfDay(Some(*preset))),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .selected(c.sun.is_some_and(|h| (h - preset).abs() < 0.01))
                .tooltip(clock_text(*preset)),
            );
        }
        let overriding = c.sun.is_some();
        if simulated {
            // No sun or clock to change: grade or tint the picture instead.
            return body.child(
                section("Time of day")
                    .child(self.photo_slider(Track::Sun, hour, window, cx))
                    .child(
                        row().gap_2().child(time_presets.flex_1()).child(
                            self.button(
                                "photo-sun",
                                "Off",
                                command(C::TimeOfDay(None)),
                                overriding,
                                cx,
                            )
                            .small()
                            .ghost()
                            .selected(!overriding)
                            .tooltip("Give the area its own light back"),
                        ),
                    ),
            );
        }
        let clock = c
            .clock
            .map_or("--:--".into(), |(h, m)| format!("{h:02}:{m:02}"));
        body = body.child(
            section("Time of day")
                .child(self.photo_slider(Track::Sun, hour, window, cx))
                .child(time_presets)
                .child(
                    row()
                        .gap_2()
                        .child(muted(format!("Game clock {clock}")).flex_1())
                        .child(
                            self.button(
                                "photo-sun",
                                "Follow clock",
                                command(C::TimeOfDay(None)),
                                overriding,
                                cx,
                            )
                            .small()
                            .ghost()
                            .selected(!overriding)
                            .tooltip("Light the world by the game clock again"),
                        )
                        .child(
                            self.button(
                                "photo-clock",
                                "Set clock",
                                command(C::Clock(
                                    (hour.floor() as u8).min(23),
                                    ((hour.fract() * 60.).floor() as u8).min(59),
                                )),
                                overriding,
                                cx,
                            )
                            .small()
                            .ghost()
                            .tooltip(format!(
                                "Change the game clock to {}, including NPC schedules and night events",
                                clock_text(hour)
                            )),
                        ),
                ),
        );
        body
    }

    fn photo_library(
        &mut self,
        context: FeatureContext,
        v: &View,
        body: Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut slots = section("Quick slots");
        for (i, slot) in [Slot::One, Slot::Two, Slot::Three].into_iter().enumerate() {
            let saved = v.slots.contains(&slot);
            slots = slots.child(
                row()
                    .gap_2()
                    .child(muted(format!("Slot {}", i + 1)).flex_1())
                    .child(
                        self.button(
                            format!("save-{i}"),
                            if saved { "Replace" } else { "Save" },
                            command(C::Edit(A::Save(slot))),
                            v.enabled,
                            cx,
                        )
                        .small(),
                    )
                    .child(
                        self.button(
                            format!("recall-{i}"),
                            "Recall",
                            command(C::Edit(A::Recall(slot))),
                            saved && v.enabled,
                            cx,
                        )
                        .small(),
                    ),
            );
        }
        let renaming = self.camera.rename.is_some();
        let mut spots = section("Saved spots").child(
            bar()
                .child(self.photo_field(context, Draft::Spot, "Spot name", window, cx))
                .child(
                    self.button(
                        "spot-save",
                        if renaming { "Rename" } else { "Save current" },
                        Action::Camera(Edit::Submit(Draft::Spot)),
                        true,
                        cx,
                    )
                    .small(),
                )
                .when(renaming, |r| {
                    r.child(
                        self.icon_button(
                            "spot-cancel",
                            "close",
                            "Cancel",
                            Action::Camera(Edit::Rename(None)),
                            true,
                            cx,
                        )
                        .small(),
                    )
                }),
        );
        for (i, name) in v.spots.iter().enumerate() {
            spots = spots.child(
                row()
                    .gap_1()
                    .child(
                        self.button(
                            format!("spot-{i}"),
                            name.clone(),
                            command(C::Recall(name.clone())),
                            true,
                            cx,
                        )
                        .ghost()
                        .small()
                        .tooltip("Recall camera")
                        .flex_1()
                        .justify_start(),
                    )
                    .child(
                        self.button(
                            format!("rename-{i}"),
                            "Rename",
                            Action::Camera(Edit::Rename(Some(name.clone()))),
                            true,
                            cx,
                        )
                        .ghost()
                        .small(),
                    )
                    .child(
                        self.icon_button(
                            format!("delete-{i}"),
                            "delete",
                            "Delete spot",
                            command(C::DeleteSpot(name.clone())),
                            !renaming,
                            cx,
                        )
                        .small(),
                    ),
            );
        }
        body.child(slots).child(spots)
    }
}
