use super::*;
use veyveytool_camera::{Marker, Mode, State, Style, Vec3};

impl Desktop {
    pub(super) fn photo_paths(
        &mut self,
        context: FeatureContext,
        v: &View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut paths = bar()
            .child(
                self.button(
                    "path-new",
                    "New path",
                    command(C::Edit(A::AddPath)),
                    true,
                    cx,
                )
                .small()
                .icon(icon("add")),
            )
            .child(
                self.button(
                    "path-import",
                    "Import",
                    Action::Camera(Edit::ImportFile),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .icon(icon("open"))
                .tooltip("Import a camera path from a .json file"),
            )
            .child(
                self.button(
                    "path-paste",
                    "Paste",
                    Action::Camera(Edit::PasteShareCode),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .icon(icon("paste"))
                .tooltip("Import a camera path from a share code or JSON in the clipboard"),
            );
        for (i, name) in v.paths.iter().enumerate() {
            paths = paths.child(
                self.button(
                    format!("path-{i}"),
                    name.clone(),
                    command(C::SelectPath(name.clone())),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .selected(v.path.as_ref().is_some_and(|p| p.name == *name)),
            );
        }
        let mut body = column().child(paths);
        let Some(p) = &v.path else {
            return body.child(muted("No saved paths."));
        };
        let on = v.enabled;
        let has_nodes = p.active().is_some();
        let playable = on && p.duration() > 0.;
        let playing = v.playback.state == State::Playing;
        let relative = p.mode() == Mode::PlayerRelative;
        body = body
            .child(
                bar()
                    .child(self.photo_field(context, Draft::Path, "New name", window, cx))
                    .child(
                        self.button(
                            "path-rename",
                            "Rename",
                            Action::Camera(Edit::Submit(Draft::Path)),
                            true,
                            cx,
                        )
                        .small(),
                    )
                    .child(
                        self.button(
                            "path-copy-code",
                            "Copy code",
                            Action::Camera(Edit::CopyShareCode),
                            true,
                            cx,
                        )
                        .small()
                        .ghost()
                        .icon(icon("copy"))
                        .tooltip("Copy a compact share code to the clipboard"),
                    )
                    .child(
                        self.button(
                            "path-export",
                            "Export",
                            Action::Camera(Edit::ExportFile),
                            true,
                            cx,
                        )
                        .small()
                        .ghost()
                        .icon(icon("saves"))
                        .tooltip("Export this camera path to a .json file"),
                    )
                    .child(
                        self.icon_button(
                            "path-delete",
                            "delete",
                            "Delete path",
                            command(C::Edit(A::DeletePath)),
                            true,
                            cx,
                        )
                        .small(),
                    ),
            )
            .child(
                bar()
                    .child(
                        self.button(
                            "mode-world",
                            "World",
                            command(C::Mode(Mode::World)),
                            true,
                            cx,
                        )
                        .small()
                        .selected(!relative),
                    )
                    .child(
                        self.button(
                            "mode-relative",
                            "Player relative",
                            command(C::Mode(Mode::PlayerRelative)),
                            true,
                            cx,
                        )
                        .small()
                        .selected(relative),
                    ),
            )
            .child(
                section("Playback")
                    .child(
                        bar()
                            .child(
                                self.button(
                                    "path-play",
                                    if playing { "Pause" } else { "Play" },
                                    command(C::Edit(A::PlayPause)),
                                    playable,
                                    cx,
                                )
                                .small()
                                .primary(),
                            )
                            .child(
                                self.button(
                                    "path-stop",
                                    "Stop",
                                    command(C::Edit(A::Stop)),
                                    on && v.playback.state != State::Stopped,
                                    cx,
                                )
                                .small(),
                            )
                            .child(
                                self.button("path-loop", "Loop", command(C::Loop), true, cx)
                                    .small()
                                    .selected(p.looping),
                            )
                            .child(
                                self.button(
                                    "path-constant",
                                    "Constant speed",
                                    command(C::Constant),
                                    true,
                                    cx,
                                )
                                .small()
                                .selected(p.constant_speed),
                            ),
                    )
                    .child(
                        bar()
                            .child(muted(format!("Duration  {:.2} s", p.duration())))
                            .child(self.photo_field(
                                context,
                                Draft::Duration,
                                "Seconds",
                                window,
                                cx,
                            ))
                            .child(
                                self.button(
                                    "duration",
                                    "Set duration",
                                    Action::Camera(Edit::Submit(Draft::Duration)),
                                    p.duration() > 0.,
                                    cx,
                                )
                                .small(),
                            ),
                    ),
            );
        if playable {
            body = body.child(self.photo_slider(
                Track::Timeline,
                v.playback.time() / p.duration(),
                window,
                cx,
            ));
        }
        if !v.markers.is_empty() {
            body = body.child(preview(v.markers.clone(), self.appearance.accent()));
        }
        let mut nodes = section("Keyframes").child(
            bar()
                .child(
                    self.button("node-add", "Add", command(C::Edit(A::AddNode)), on, cx)
                        .small()
                        .icon(icon("add"))
                        .tooltip("Append the current camera"),
                )
                .child(
                    self.button(
                        "node-before",
                        "Insert before",
                        command(C::Edit(A::InsertBefore)),
                        on && has_nodes,
                        cx,
                    )
                    .small(),
                )
                .child(
                    self.button(
                        "node-after",
                        "Insert after",
                        command(C::Edit(A::InsertAfter)),
                        on && has_nodes,
                        cx,
                    )
                    .small(),
                )
                .child(
                    self.button(
                        "node-replace",
                        "Replace",
                        command(C::Edit(A::ReplaceNode)),
                        on && has_nodes,
                        cx,
                    )
                    .small()
                    .tooltip("Replace the selected keyframe with the current camera"),
                )
                .child(
                    self.icon_button(
                        "node-delete",
                        "delete",
                        "Delete keyframe",
                        command(C::Edit(A::DeleteNode)),
                        on && has_nodes,
                        cx,
                    )
                    .small(),
                ),
        );
        if let Some(i) = p.active() {
            let node = p.nodes()[i];
            let mut selected = column().gap_1().child(
                bar()
                    .child(muted(format!("Keyframe {}   {:.2} s", i + 1, node.time)))
                    .child(self.photo_field(context, Draft::Time, "Seconds", window, cx))
                    .child(
                        self.button(
                            "node-time",
                            "Retime",
                            Action::Camera(Edit::Submit(Draft::Time)),
                            i > 0,
                            cx,
                        )
                        .small(),
                    ),
            );
            for (name, value) in [(Track::Ease, node.ease), (Track::Tension, node.tension)] {
                selected = selected.child(self.photo_slider(name, value, window, cx));
            }
            nodes = nodes.child(selected);
        }
        for (i, node) in p.nodes().iter().enumerate() {
            let pose = node.frame.pose;
            let xyz = pose.position;
            let time = p.node_time(i).unwrap_or(node.time);
            nodes = nodes.child(
                self.button(format!("node-{i}"), "", command(C::SelectNode(i)), on, cx)
                    .ghost()
                    .selected(p.active() == Some(i))
                    .w_full()
                    .child(
                        row()
                            .w_full()
                            .gap_2()
                            .child(label(format!("{:02}", i + 1)))
                            .child(muted(format!("{time:.2} s")))
                            .child(
                                muted(format!("({:.1}, {:.1}, {:.1})", xyz.x, xyz.y, xyz.z))
                                    .flex_1()
                                    .truncate(),
                            )
                            .when_some(node.frame.game_speed, |row, speed| {
                                row.child(muted(format!("{speed:.2}×")))
                            })
                            .child(label(format!("{:.1}°", pose.fov.to_degrees()))),
                    ),
            );
        }
        body.child(nodes)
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
            window.paint_quad(fill(bounds, rgb(BG)));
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
                                        MUTED
                                    }),
                                );
                            }
                        }
                        Marker::Point { position, style } => {
                            let at = project(position);
                            let color = match style {
                                Style::Active => accent,
                                Style::Playhead => 0x5cc98a,
                                _ => TEXT,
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
    .h(px(124.))
    .flex_shrink_0()
}
