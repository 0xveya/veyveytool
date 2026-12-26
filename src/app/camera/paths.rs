use super::*;
use veyveytool_camera::{Marker, Mode, Style, Vec3};

impl Desktop {
    pub(super) fn photo_paths(
        &mut self,
        context: FeatureContext,
        v: &View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = column()
            .gap_3()
            .child(self.path_header(context, v, window, cx));
        let Some(p) = &v.path else {
            return body;
        };
        body = body
            .child(self.path_rename(context, window, cx))
            .child(self.path_mode(p, cx))
            .child(self.path_key_actions(v.enabled, p.active().is_some(), cx));
        if let Some(i) = p.active() {
            body = body.child(self.photo_key(context, v, p, i, window, cx));
        }
        if !v.markers.is_empty() {
            body = body.child(preview(v.markers.clone(), ACCENT.get()));
        }
        body.child(self.path_keys(p, cx))
    }

    /// The path picker with new, import, export and delete.
    fn path_header(
        &mut self,
        context: FeatureContext,
        v: &View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let selected = v
            .path
            .as_ref()
            .and_then(|p| v.paths.iter().position(|n| *n == p.name));
        let has_path = v.path.is_some();
        let mut header = row().gap_1();
        if !v.paths.is_empty() {
            header = header.child(div().flex_1().min_w(dp(120.)).child(self.select(
                (context, super::widgets::Selection::Camera(Choice::Path)),
                v.paths.clone(),
                selected,
                "Path",
                window,
                cx,
            )));
        } else {
            header = header.child(muted("No saved paths.").flex_1());
        }
        header
            .child(
                self.icon_button(
                    "path-new",
                    "add",
                    "New path",
                    command(C::Edit(A::AddPath)),
                    true,
                    cx,
                )
                .small(),
            )
            .child(
                self.icon_button(
                    "path-import",
                    "open",
                    "Import a path from a .json file",
                    Action::Camera(Edit::ImportFile),
                    true,
                    cx,
                )
                .small(),
            )
            .child(
                self.icon_button(
                    "path-paste",
                    "paste",
                    "Import a path from a share code or JSON in the clipboard",
                    Action::Camera(Edit::PasteShareCode),
                    true,
                    cx,
                )
                .small(),
            )
            .child(
                self.icon_button(
                    "path-copy-code",
                    "copy",
                    "Copy a share code for this path",
                    Action::Camera(Edit::CopyShareCode),
                    has_path,
                    cx,
                )
                .small(),
            )
            .child(
                self.icon_button(
                    "path-export",
                    "saves",
                    "Export this path to a .json file",
                    Action::Camera(Edit::ExportFile),
                    has_path,
                    cx,
                )
                .small(),
            )
            .child(
                self.icon_button(
                    "path-delete",
                    "delete",
                    "Delete path",
                    command(C::Edit(A::DeletePath)),
                    has_path,
                    cx,
                )
                .small(),
            )
    }

    fn path_rename(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        row()
            .gap_2()
            .child(self.photo_field(context, Draft::Path, "New name", window, cx))
            .child(
                self.button(
                    "path-rename",
                    "Rename",
                    Action::Camera(Edit::Submit(Draft::Path)),
                    true,
                    cx,
                )
                .small()
                .ghost(),
            )
    }

    /// Whether keys stay in the world or follow the player, and the path's length.
    fn path_mode(&self, p: &CameraPath, cx: &Context<Self>) -> Div {
        let relative = p.mode() == Mode::PlayerRelative;
        row()
            .gap_1()
            .child(
                self.button(
                    "mode-world",
                    "World",
                    command(C::Mode(Mode::World)),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .selected(!relative)
                .tooltip("Keys stay where they were placed"),
            )
            .child(
                self.button(
                    "mode-relative",
                    "Follow player",
                    command(C::Mode(Mode::PlayerRelative)),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .selected(relative)
                .tooltip("Keys move and turn with your character"),
            )
            .child(div().flex_1())
            .child(muted(format!(
                "{} keys · {:.2} s",
                p.nodes().len(),
                p.duration()
            )))
    }

    /// Adding needs the free camera (`on`); the rest a selected key as well.
    fn path_key_actions(&self, on: bool, has_nodes: bool, cx: &Context<Self>) -> Div {
        bar()
            .child(
                self.button("node-add", "Add key", command(C::Edit(A::AddNode)), on, cx)
                    .small()
                    .icon(icon("add"))
                    .tooltip("Add the current camera at the end"),
            )
            .child(
                self.button(
                    "node-before",
                    "Before",
                    command(C::Edit(A::InsertBefore)),
                    on && has_nodes,
                    cx,
                )
                .small()
                .ghost()
                .tooltip("Insert the current camera before the selected key"),
            )
            .child(
                self.button(
                    "node-after",
                    "After",
                    command(C::Edit(A::InsertAfter)),
                    on && has_nodes,
                    cx,
                )
                .small()
                .ghost()
                .tooltip("Insert the current camera after the selected key"),
            )
            .child(
                self.button(
                    "node-replace",
                    "Update",
                    command(C::Edit(A::ReplaceNode)),
                    on && has_nodes,
                    cx,
                )
                .small()
                .ghost()
                .tooltip("Replace the selected key with the current camera"),
            )
            .child(
                self.icon_button(
                    "node-delete",
                    "delete",
                    "Delete key",
                    command(C::Edit(A::DeleteNode)),
                    has_nodes,
                    cx,
                )
                .small(),
            )
    }

    fn path_keys(&self, p: &CameraPath, cx: &Context<Self>) -> Div {
        let mut list = column();
        for (i, node) in p.nodes().iter().enumerate() {
            let pose = node.frame.pose;
            let time = p.node_time(i).unwrap_or(node.time);
            list = list.child(
                self.button(format!("node-{i}"), "", command(C::SelectNode(i)), true, cx)
                    .ghost()
                    .small()
                    .selected(p.active() == Some(i))
                    .w_full()
                    .child(
                        row()
                            .w_full()
                            .gap_3()
                            .child(label(format!("{}", i + 1)).w(dp(18.)))
                            .child(muted(format!("{time:.2} s")).w(dp(56.)))
                            .child(muted(format!("{:.0}°", pose.fov.to_degrees())).w(dp(36.)))
                            .child(
                                muted(
                                    node.frame
                                        .time_of_day
                                        .map(super::clock_text)
                                        .unwrap_or_default(),
                                )
                                .w(dp(44.)),
                            )
                            .when_some(node.frame.game_speed, |row, speed| {
                                row.child(muted(format!("{speed:.2}×")))
                            }),
                    ),
            );
        }
        list
    }

    /// The selected key's values. Time of day and game speed are optional
    /// per key; FoV always animates.
    fn photo_key(
        &mut self,
        context: FeatureContext,
        v: &View,
        p: &CameraPath,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let node = p.nodes()[i];
        let c = v.controls;
        let caps = v.capabilities;
        let now_hour = c.sun.or(c.clock.map(|(h, m)| h as f32 + m as f32 / 60.));
        let now_speed = c.speed_enabled.then_some(c.speed);
        let optional = |this: &mut Self,
                        id: &str,
                        name: &str,
                        value: Option<String>,
                        channel: Channel,
                        current: Option<f32>,
                        cx: &mut Context<Self>| {
            row()
                .gap_2()
                .h(dp(30.))
                .child(muted(name.to_owned()).w(dp(64.)))
                .child(label(value.clone().unwrap_or_else(|| "–".into())).flex_1())
                .child(
                    this.button(
                        SharedString::from(format!("{id}-key")),
                        "Key current",
                        command(C::NodeValue(i, channel, current)),
                        current.is_some(),
                        cx,
                    )
                    .small()
                    .ghost()
                    .tooltip("Store the current value on this key"),
                )
                .child(
                    this.icon_button(
                        SharedString::from(format!("{id}-clear")),
                        "close",
                        "Stop animating this on this key",
                        command(C::NodeValue(i, channel, None)),
                        value.is_some(),
                        cx,
                    )
                    .small(),
                )
        };
        column()
            .gap_1()
            .pt_2()
            .border_t_1()
            .border_color(DIVIDER.rgb())
            .child(
                row()
                    .gap_2()
                    .child(label(format!("Key {}", i + 1)).font_weight(FontWeight::SEMIBOLD))
                    .child(div().flex_1())
                    .child(div().w(dp(88.)).child(self.photo_field(
                        context,
                        Draft::Time,
                        "Seconds",
                        window,
                        cx,
                    )))
                    .child(
                        self.button(
                            "node-time",
                            "Set time",
                            Action::Camera(Edit::Submit(Draft::Time)),
                            p.time_range(i).is_some(),
                            cx,
                        )
                        .small()
                        .ghost()
                        .tooltip("Move this key to a time in seconds"),
                    ),
            )
            .child(self.photo_slider(Track::KeyFov, node.frame.pose.fov.to_degrees(), window, cx))
            .when(caps.time_of_day, |d| {
                d.child(optional(
                    self,
                    "key-time",
                    "Time",
                    node.frame.time_of_day.map(super::clock_text),
                    Channel::TimeOfDay,
                    now_hour,
                    cx,
                ))
            })
            .when(caps.speed, |d| {
                d.child(optional(
                    self,
                    "key-speed",
                    "Speed",
                    node.frame.game_speed.map(|s| format!("{s:.2}×")),
                    Channel::GameSpeed,
                    now_speed,
                    cx,
                ))
            })
            .child(
                div()
                    .id("key-tension")
                    .tooltip(|window, cx| {
                        crate::app::widgets::tip(
                            "How tightly the path bends through this key",
                            window,
                            cx,
                        )
                    })
                    .child(self.photo_slider(Track::Tension, node.tension, window, cx)),
            )
    }
}

fn preview(markers: Vec<Marker>, accent: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = Vec3::splat(f32::NEG_INFINITY);
            for marker in &markers {
                if let Marker::Point { position, .. } = marker {
                    lo = lo.min(*position);
                    hi = hi.max(*position);
                }
            }
            let center = (hi + lo) * 0.5;
            let span = hi - lo;
            let scale = ((f32::from(bounds.size.width) - 24.) / span.x.max(1.))
                .min((f32::from(bounds.size.height) - 24.) / span.z.max(1.));
            let project = |v: Vec3| {
                point(
                    bounds.center().x + px((v.x - center.x) * scale),
                    bounds.center().y + px((v.z - center.z) * scale),
                )
            };
            window.paint_quad(fill(bounds, BG.rgb()));
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                for marker in &markers {
                    match *marker {
                        Marker::Line { from, to, style } => {
                            let mut line =
                                PathBuilder::stroke(px(if style == Style::Path { 2. } else { 1. }));
                            line.move_to(project(from));
                            line.line_to(project(to));
                            if let Ok(path) = line.build() {
                                window.paint_path(
                                    path,
                                    rgb(if matches!(style, Style::Path | Style::Active) {
                                        accent
                                    } else {
                                        MUTED.get()
                                    }),
                                );
                            }
                        }
                        Marker::Point { position, style } => {
                            let at = project(position);
                            let color = match style {
                                Style::Active => accent,
                                Style::Playhead => GOOD.get(),
                                _ => TEXT.get(),
                            };
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(at.x - px(4.), at.y - px(4.)),
                                    size(px(8.), px(8.)),
                                ),
                                rgb(color),
                            ));
                        }
                        Marker::Text { .. } => {}
                    }
                }
            });
        },
    )
    .w_full()
    .h(dp(124.))
    .flex_shrink_0()
}
