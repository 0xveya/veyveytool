//! Photo mode panes share the service snapshot, including in detached windows.
mod bindings;
mod paths;
mod share;
mod timeline;
use super::*;
use bindings::BindingEdit;
pub(super) use bindings::Choice;
use gpui::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use panes::{TILE, Tile};
use veyveytool_camera::{Action as A, Bindings as CameraBindings, CameraPath, Channel, Feel, Slot};
use veyveytool_core::{
    camera::{Capabilities, Command as C, Snapshot as View},
    workspace::CameraPane,
};
use widgets::card_title;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Draft {
    Spot,
    Path,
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
    Flying,
    Turning,
    Smoothness,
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
    column().gap_2().child(section_title(title))
}
fn section_title(title: &'static str) -> Div {
    row()
        .h(dp(20.))
        .child(card_title(title).text_size(dp(13.)))
        .child(div().flex_1())
}
/// Choices beside each other, of which one is picked.
fn choices() -> Div {
    row().gap_1().p_1().rounded(dp(8.)).bg(rgb(TILE))
}
/// Tiles beside each other, all of one width.
fn tiles() -> Div {
    div().grid().grid_cols(2).gap_2()
}

/// Save the camera as a new spot, or give `renaming` its new name.
fn spot_command(name: &str, spots: &[String], renaming: Option<&str>) -> Result<C, &'static str> {
    if name.is_empty() || spots.iter().any(|s| s == name) {
        return Err("Choose a unique spot name");
    }
    Ok(match renaming {
        Some(old) => C::RenameSpot(old.into(), name.into()),
        None => C::Save(name.into()),
    })
}

fn rename_path_command(name: &str, paths: &[String], current: &str) -> Result<C, &'static str> {
    if name.is_empty() || paths.iter().any(|s| s == name) {
        return Err("Choose a unique path name");
    }
    Ok(C::RenamePath(current.into(), name.into()))
}

fn parse_seconds(text: &str) -> Result<f32, &'static str> {
    text.parse::<f32>()
        .ok()
        .filter(|s| s.is_finite() && *s > 0.)
        .ok_or("Enter a positive time in seconds")
}

impl Desktop {
    pub(super) fn camera_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let request = match edit {
            Edit::Open => {
                self.camera.opening = true;
                Request::OpenCamera {
                    preview: self.mock.is_some(),
                }
            }
            Edit::Send(cmd) => Request::Camera(cmd),
            Edit::CopyShareCode => return self.copy_camera_path(cx),
            Edit::PasteShareCode => return self.paste_camera_path(cx),
            Edit::ExportFile => return self.export_camera_path(cx),
            Edit::ImportFile => return self.import_camera_file(cx),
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
                let Some(cmd) = self.submit_camera_draft(field) else {
                    return;
                };
                Request::Camera(cmd)
            }
        };
        if let Err(error) = self.client.send(request) {
            self.set_status(error.to_string(), true);
        }
    }

    /// The command for a typed value, which leaves the draft once valid.
    fn submit_camera_draft(&mut self, field: Draft) -> Option<C> {
        let view = self.snapshot.camera.as_ref()?;
        let value = self.camera.drafts.get(&field).map_or("", |s| s.trim());
        let command = match field {
            Draft::Spot => spot_command(value, &view.spots, self.camera.rename.as_deref()),
            Draft::Path => {
                let current = &view.path.as_ref()?.name;
                rename_path_command(value, &view.paths, current)
            }
            Draft::Time => parse_seconds(value).map(C::Retime),
        };
        match command {
            Ok(command) => {
                if field == Draft::Spot {
                    self.camera.rename = None;
                }
                self.camera.drafts.remove(&field);
                Some(command)
            }
            Err(message) => {
                self.set_status(message.into(), true);
                None
            }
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
                    .when(kind == CameraPane::Paths, |body| body.gap_3()),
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
        div().flex_1().min_w(dp(76.)).child(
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
            Track::Speed => {
                let [min, max] = veyveytool_camera::GAME_SPEED;
                ("Speed", min, max, 0.01)
            }
            Track::Fov => ("FoV", 1., 179., 0.1),
            Track::Sun => ("Time", 0., 23.99, 0.01),
            Track::Tension => ("Tension", 0., 1., 0.01),
            Track::KeyFov => ("FoV", 1., 179., 0.1),
            Track::Flying => ("Speed", Feel::SPEED[0], Feel::SPEED[1], 0.1),
            Track::Turning => ("Turning", Feel::TURNING[0], Feel::TURNING[1], 0.1),
            Track::Smoothness => {
                let [min, max] = Feel::SMOOTHNESS;
                ("Smooth", min, max, 0.01)
            }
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
                    Track::Flying => C::Feel(Feel {
                        speed: *v,
                        ..view.feel
                    }),
                    Track::Turning => C::Feel(Feel {
                        turning: *v,
                        ..view.feel
                    }),
                    Track::Smoothness => C::Feel(Feel {
                        smoothness: *v,
                        ..view.feel
                    }),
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
            Track::Flying | Track::Turning => format!("{value:.1}×"),
            Track::Smoothness => format!("{value:.2} s"),
        };
        row()
            .gap_3()
            .h(dp(30.))
            .child(muted(name).w(dp(64.)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(Slider::new(state).accessibility_label(name)),
            )
            .child(label(display).w(dp(62.)).text_right())
    }

    fn photo_controls(
        &mut self,
        context: FeatureContext,
        v: &View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = v.controls;
        let caps: Capabilities = v.capabilities;
        let on = |on| (Tile::Switch(on), true);
        let when = |ready| (Tile::Button, ready);
        let mut shown = Vec::new();
        if caps.pause {
            let tip = "Stop the game world; the free camera keeps moving";
            shown.push(("photo-pause", "Freeze", on(c.paused), C::Pause, tip));
            let tip = "Advance one frame while frozen";
            shown.push(("photo-step", "Next frame", when(c.paused), C::Advance, tip));
        }
        if caps.hud {
            let tip = "Take the game's interface out of the shot";
            shown.push(("photo-hud", "Hide HUD", on(!c.hud), C::Hud, tip));
        }
        if caps.stealth {
            let tip = "Enemies can't see or hear you";
            shown.push(("photo-stealth", "Stealth", on(c.stealth), C::Stealth, tip));
        }
        if caps.move_player {
            let (id, name) = ("photo-player-here", "Player to camera");
            let tip = "Move your character to where the camera is";
            shown.push((id, name, when(true), C::PlayerToCamera, tip));
            let (id, name) = ("photo-player-back", "Player back");
            let tip = "Return your character to where it stood";
            shown.push((id, name, when(c.player_moved), C::PlayerBack, tip));
        }
        if caps.noclip {
            let look = (Tile::Switch(c.noclip), v.enabled);
            let tip = "Your character follows the camera through walls";
            shown.push(("photo-noclip", "Noclip", look, C::NoClip, tip));
        }
        if caps.hide_model && c.model_available {
            let look = on(c.model_hidden);
            let tip = "Fade your character out of the shot";
            shown.push(("photo-model", "Hide model", look, C::HideModel, tip));
        }
        let free = self
            .tile_button(
                "camera-enable",
                "Free camera",
                Tile::Switch(v.enabled),
                command(C::Enable(!v.enabled)),
                true,
                cx,
            )
            .tooltip(if v.enabled {
                "Give the camera back to the game"
            } else {
                "Take over the game camera"
            });
        let tiles = tiles().children(shown.into_iter().map(
            |(id, name, (look, ready), change, tip)| {
                self.tile_button(id, name, look, command(change), ready, cx)
                    .tooltip(tip)
            },
        ));
        let mut body = column()
            .gap_5()
            .child(column().gap_2().child(free).child(tiles));
        if v.enabled {
            let p = v.pose.position;
            let position = muted(format!("{:.1}  {:.1}  {:.1}", p.x, p.y, -p.z));
            let fov = self.photo_slider(Track::Fov, v.pose.fov.to_degrees(), window, cx);
            body = body.child(section("View").child(fov).child(position));
        }
        body = body.child(self.photo_feel(v.feel, window, cx));

        if caps.speed {
            body = self.photo_speed(body, c, window, cx);
        }
        if caps.time_of_day {
            body = self.photo_time(body, c, caps.simulated_lighting, window, cx);
        }
        self.photo_library(context, v, body, window, cx)
    }

    fn photo_feel(&mut self, feel: Feel, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let invert = Feel {
            invert_y: !feel.invert_y,
            ..feel
        };
        section("Flying")
            .child(self.photo_slider(Track::Flying, feel.speed, window, cx))
            .child(self.photo_slider(Track::Turning, feel.turning, window, cx))
            .child(self.photo_slider(Track::Smoothness, feel.smoothness, window, cx))
            .child(
                self.tile_button(
                    "camera-invert",
                    "Invert up and down",
                    Tile::Switch(feel.invert_y),
                    command(C::Feel(invert)),
                    true,
                    cx,
                )
                .tooltip("Looking up and down is the other way round"),
            )
    }

    fn photo_speed(
        &mut self,
        mut body: Div,
        c: veyveytool_core::camera::Controls,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut speed_presets = choices();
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
                .flex_1()
                .selected(c.speed_enabled && (c.speed - preset).abs() < 0.001),
            );
        }
        body = body.child(
            column()
                .gap_2()
                .child(
                    section_title("Game speed").child(
                        scale::switch("photo-speed")
                            .accessibility_label("Override the game's speed")
                            .tooltip("Override the game's speed")
                            .checked(c.speed_enabled)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.action(command(C::ToggleSpeed), window, cx);
                            })),
                    ),
                )
                .child(speed_presets)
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
        let mut time_presets = choices();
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
                .flex_1()
                .selected(c.sun.is_some_and(|h| (h - preset).abs() < 0.01))
                .tooltip(clock_text(*preset)),
            );
        }
        let overriding = c.sun.is_some();
        if simulated {
            // No sun or clock to change: grade or tint the picture instead.
            return body.child(
                section("Time of day")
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
                    )
                    .child(self.photo_slider(Track::Sun, hour, window, cx)),
            );
        }
        let clock = c
            .clock
            .map_or("--:--".into(), |(h, m)| format!("{h:02}:{m:02}"));
        body = body.child(
            section("Time of day")
                .child(time_presets)
                .child(self.photo_slider(Track::Sun, hour, window, cx))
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

#[cfg(test)]
mod tests {
    use super::{C, parse_seconds, rename_path_command, spot_command};

    #[test]
    fn spots_need_a_name_nobody_else_has() {
        let spots = ["Gate".to_owned(), "Roof".to_owned()];
        assert!(spot_command("", &spots, None).is_err());
        assert!(spot_command("Gate", &spots, None).is_err());
        assert!(spot_command("Roof", &spots, Some("Gate")).is_err());
        assert!(matches!(
            spot_command("Bridge", &spots, None),
            Ok(C::Save(name)) if name == "Bridge"
        ));
        assert!(matches!(
            spot_command("Bridge", &spots, Some("Gate")),
            Ok(C::RenameSpot(old, new)) if old == "Gate" && new == "Bridge"
        ));
    }

    #[test]
    fn renaming_a_path_keeps_names_unique() {
        let paths = ["Intro".to_owned(), "Outro".to_owned()];
        assert!(rename_path_command("", &paths, "Intro").is_err());
        assert!(rename_path_command("Outro", &paths, "Intro").is_err());
        assert!(matches!(
            rename_path_command("Opening", &paths, "Intro"),
            Ok(C::RenamePath(old, new)) if old == "Intro" && new == "Opening"
        ));
    }

    #[test]
    fn typed_times_must_be_positive_and_finite() {
        assert_eq!(parse_seconds("2.5"), Ok(2.5));
        for bad in ["", "abc", "0", "-1", "NaN", "inf", "1,5"] {
            assert!(parse_seconds(bad).is_err(), "{bad:?} was accepted");
        }
    }
}
