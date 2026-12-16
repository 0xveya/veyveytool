//! Photo mode panes share the service snapshot, including in detached windows.
mod bindings;
mod paths;
use super::*;
use bindings::BindingEdit;
pub(super) use bindings::Choice;
use gpui::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use veyveytool_camera::{Action as A, Bindings as CameraBindings, Slot};
use veyveytool_core::{
    camera::{Command as C, Snapshot as View},
    workspace::CameraPane,
};
use widgets::card_title;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Draft {
    Spot,
    Path,
    Clock,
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
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Track {
    Speed,
    Fov,
    Sun,
    Timeline,
    Ease,
    Tension,
}

#[derive(Default)]
pub(super) struct Editor {
    pub drafts: HashMap<Draft, String>,
    opening: bool,
    rename: Option<String>,
    binding: Option<BindingEdit>,
    sliders: HashMap<Track, (Entity<SliderState>, Subscription)>,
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

impl Desktop {
    pub(super) fn camera_edit(&mut self, edit: Edit) {
        let request = match edit {
            Edit::Open => {
                self.camera.opening = true;
                Request::OpenCamera {
                    preview: self.mock.is_some(),
                }
            }
            Edit::Send(cmd) => Request::Camera(cmd),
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
                    Draft::Clock => {
                        let parsed = value.split_once(':').and_then(|(h, m)| {
                            Some((h.parse::<u8>().ok()?, m.parse::<u8>().ok()?))
                        });
                        let Some((h, m)) = parsed.filter(|(h, m)| *h < 24 && *m < 60) else {
                            self.set_status("Use a time from 00:00 to 23:59".into(), true);
                            return;
                        };
                        C::Clock(h, m)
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
        if context.game != Game::EldenRing
            || self.snapshot.game != Some(Game::EldenRing)
            || self.snapshot.connection.is_none()
        {
            self.camera.opening = false;
            return muted("Elden Ring is not attached.")
                .p_3()
                .into_any_element();
        }
        let Some(view) = self.snapshot.camera.clone() else {
            if !self.camera.opening && self.pending.is_none() {
                self.camera_edit(Edit::Open);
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
            Track::Speed => ("Game speed", 0.01, 5., 0.01),
            Track::Fov => ("FoV", 1., 179., 0.1),
            Track::Sun => ("Lighting", 0., 23.99, 0.01),
            Track::Timeline => ("Timeline", 0., 1., 0.001),
            Track::Ease => ("Ease", 0., 1., 0.01),
            Track::Tension => ("Tension", 0., 1., 0.01),
        };
        let (state, _) = self.camera.sliders.entry(track).or_insert_with(|| {
            let state = cx.new(|_| {
                SliderState::new()
                    .min(min)
                    .max(max)
                    .step(step)
                    .default_value(value)
            });
            let subscription = cx.subscribe(&state, move |this, _, event, _| {
                let SliderEvent::Change(SliderValue::Single(v)) = event else {
                    return;
                };
                let Some(view) = this.snapshot.camera.as_ref() else {
                    return;
                };
                let cmd = match track {
                    Track::Speed => C::Speed(*v),
                    Track::Fov => C::Fov(*v),
                    Track::Sun => C::Sun(*v),
                    Track::Timeline => {
                        C::Seek(*v * view.path.as_ref().map_or(0., |p| p.duration()))
                    }
                    Track::Ease | Track::Tension => {
                        let Some(path) = &view.path else {
                            return;
                        };
                        let Some(i) = path.active() else {
                            return;
                        };
                        let node = path.nodes()[i];
                        if track == Track::Ease {
                            C::Shape(node.tension, *v)
                        } else {
                            C::Shape(*v, node.ease)
                        }
                    }
                };
                this.camera_edit(Edit::Send(cmd));
            });
            (state, subscription)
        });
        if state.read(cx).value() != SliderValue::Single(value) {
            state.update(cx, |s, cx| s.set_value(value, window, cx));
        }
        let display = match track {
            Track::Speed => format!("{value:.2}×"),
            Track::Fov => format!("{value:.1}°"),
            Track::Sun => {
                let minutes = (value * 60.).round() as u32 % 1440;
                format!("{:02}:{:02}", minutes / 60, minutes % 60)
            }
            Track::Timeline => format!(
                "{:.2} s",
                self.snapshot
                    .camera
                    .as_ref()
                    .map_or(0., |s| s.playback.time())
            ),
            _ => format!("{value:.2}"),
        };
        row()
            .gap_3()
            .h(px(30.))
            .child(muted(name).w(px(80.)))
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
        let mut body = column()
            .child(
                bar()
                    .child(
                        self.button(
                            "camera-enable",
                            if v.enabled {
                                "Disable camera"
                            } else {
                                "Enable camera"
                            },
                            command(C::Enable(!v.enabled)),
                            true,
                            cx,
                        )
                        .primary(),
                    )
                    .child(
                        self.button(
                            "photo-pause",
                            if c.paused {
                                "Resume game"
                            } else {
                                "Pause game"
                            },
                            command(C::Pause),
                            true,
                            cx,
                        )
                        .selected(c.paused),
                    )
                    .child(
                        self.button("photo-step", "Step", command(C::Advance), c.paused, cx)
                            .tooltip("Resume for approximately one frame at 60 fps"),
                    ),
            )
            .child(
                bar()
                    .child(
                        self.button("photo-hud", "Hide HUD", command(C::Hud), true, cx)
                            .small()
                            .selected(!c.hud),
                    )
                    .child(
                        self.button("photo-hidden", "Invisible", command(C::Invisible), true, cx)
                            .small()
                            .selected(c.invisible)
                            .tooltip("Toggle Hidden and Silent together"),
                    )
                    .child(
                        self.button(
                            "photo-speed",
                            "Speed override",
                            command(C::ToggleSpeed),
                            true,
                            cx,
                        )
                        .small()
                        .selected(c.speed_enabled),
                    ),
            )
            .child(self.photo_slider(Track::Speed, c.speed, window, cx));
        if v.enabled {
            let p = v.pose.position;
            body = body
                .child(self.photo_slider(Track::Fov, v.pose.fov.to_degrees(), window, cx))
                .child(muted(format!(
                    "X  {:.2}    Y  {:.2}    Z  {:.2}",
                    p.x, p.y, p.z
                )));
        }
        let clock = c
            .clock
            .map_or("--:--".into(), |(h, m)| format!("{h:02}:{m:02}"));
        let hour = c
            .sun
            .or_else(|| c.clock.map(|(h, m)| h as f32 + m as f32 / 60.))
            .unwrap_or(12.);
        body = body.child(
            section("Time")
                .child(
                    bar().child(
                        self.button(
                            "photo-sun",
                            "Override lighting",
                            command(C::ToggleSun),
                            true,
                            cx,
                        )
                        .small()
                        .selected(c.sun.is_some())
                        .tooltip("Adjust the sun without changing the game clock"),
                    ),
                )
                .child(self.photo_slider(Track::Sun, hour, window, cx))
                .child(
                    bar()
                        .child(muted(format!("Clock  {clock}")))
                        .child(self.photo_field(context, Draft::Clock, "HH:MM", window, cx))
                        .child(
                            self.button(
                                "photo-clock",
                                "Set clock",
                                Action::Camera(Edit::Submit(Draft::Clock)),
                                true,
                                cx,
                            )
                            .small()
                            .tooltip(
                                "Changes the game clock, including NPC schedules and night events",
                            ),
                        ),
                ),
        );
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
