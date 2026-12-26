//! Timeline pane: transport, one track per animated value, and a graph
//! editor where keys and Bézier handles are dragged directly.
mod graph;
mod input;

use super::*;
use graph::{Axis, Graph, format_value, grid_step, key_times, tick_step, ticks, track_has};
use std::{cell::Cell, rc::Rc};
use veyveytool_camera::{Channel, Curve, CurvePreset, Handle, Interpolation, State};

/// Width of the label column shared by the tracks and the graph, so both
/// use the same time axis.
const GUTTER: f32 = 92.;
const PAD: f32 = 12.;
const RULER: f32 = 22.;
const TRACK: f32 = 22.;
const HIT: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Playhead,
    /// A key dragged on the tracks (time only) or the graph (time and value).
    Key {
        index: usize,
        graph: bool,
        from: Point<Pixels>,
        moved: bool,
    },
    Handle {
        index: usize,
        outgoing: bool,
    },
}

/// The tracks this game can animate.
fn channels(caps: veyveytool_core::camera::Capabilities) -> Vec<Channel> {
    Channel::ALL
        .iter()
        .copied()
        .filter(|c| match c {
            Channel::TimeOfDay => caps.time_of_day,
            Channel::GameSpeed => caps.speed,
            _ => true,
        })
        .collect()
}

pub(super) struct Timeline {
    pub channel: Channel,
    drag: Option<Drag>,
    /// The path as edited by the drag in progress; sent when it ends.
    preview: Option<CameraPath>,
    tracks: Rc<Cell<Bounds<Pixels>>>,
    graph: Rc<Cell<Bounds<Pixels>>>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            channel: Channel::Motion,
            drag: None,
            preview: None,
            tracks: Rc::default(),
            graph: Rc::default(),
        }
    }
}

fn shape_text(window: &mut Window, text: &str, size_px: f32, color: u32) -> gpui::ShapedLine {
    let style = window.text_style();
    let run = TextRun {
        len: text.len(),
        font: style.font(),
        color: rgb(color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().shape_line(
        SharedString::from(text.to_owned()),
        px(size_px),
        &[run],
        None,
    )
}

fn paint_text(window: &mut Window, cx: &mut App, text: &str, at: Point<Pixels>, color: u32) {
    let line = shape_text(window, text, 11., color);
    let _ = line.paint(at, px(14.), TextAlign::Left, None, window, cx);
}

fn stroke(window: &mut Window, points: &[Point<Pixels>], width: f32, color: impl Into<Hsla>) {
    if points.len() < 2 {
        return;
    }
    let mut line = PathBuilder::stroke(px(width));
    line.move_to(points[0]);
    for p in &points[1..] {
        line.line_to(*p);
    }
    if let Ok(path) = line.build() {
        window.paint_path(path, color.into());
    }
}

fn dot(window: &mut Window, at: Point<Pixels>, radius: f32, color: impl Into<Hsla>) {
    window.paint_quad(
        fill(
            Bounds::new(
                point(at.x - px(radius), at.y - px(radius)),
                size(px(radius * 2.), px(radius * 2.)),
            ),
            color.into(),
        )
        .corner_radii(px(radius)),
    );
}

/// Key glyph: diamond for Auto/Linear, circle for Bézier, square for Hold.
fn key_glyph(window: &mut Window, at: Point<Pixels>, kind: Interpolation, color: Hsla) {
    let r = 5.;
    match kind {
        Interpolation::Bezier => dot(window, at, r, color),
        Interpolation::Hold => window.paint_quad(fill(
            Bounds::new(
                point(at.x - px(r - 1.), at.y - px(r - 1.)),
                size(px(2. * r - 2.), px(2. * r - 2.)),
            ),
            color,
        )),
        Interpolation::Auto | Interpolation::Linear => {
            let mut path = PathBuilder::fill();
            path.move_to(point(at.x, at.y - px(r + 1.)));
            path.line_to(point(at.x + px(r + 1.), at.y));
            path.line_to(point(at.x, at.y + px(r + 1.)));
            path.line_to(point(at.x - px(r + 1.), at.y));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
    }
}

impl Desktop {
    fn timeline_path(&self, v: &View) -> Option<CameraPath> {
        self.camera
            .timeline
            .preview
            .clone()
            .or_else(|| v.path.clone())
    }

    pub(super) fn photo_timeline(
        &mut self,
        v: &View,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(path) = self.timeline_path(v).filter(|p| !p.nodes().is_empty()) else {
            let (name, start) = match v.path {
                Some(_) => ("Add key", A::AddNode),
                None => ("New path", A::AddPath),
            };
            return column().p_3().items_start().child(self.button(
                "timeline-start",
                name,
                command(C::Edit(start)),
                // A key is where the free camera is.
                v.path.is_none() || v.enabled,
                cx,
            ));
        };
        let on = v.enabled;
        let playing = v.playback.state == State::Playing;
        let playable = on && path.duration() > 0.;
        let channel = self.camera.timeline.channel;
        let accent = ACCENT.get();
        let active = path.active();
        let transport = row()
            .gap_1()
            .px_3()
            .h(px(ROW_HEIGHT))
            .flex_shrink_0()
            .border_b_1()
            .border_color(DIVIDER.rgb())
            .child(
                self.button(
                    "tl-play",
                    "",
                    command(C::Edit(A::PlayPause)),
                    playable,
                    cx,
                )
                .small()
                .primary()
                .icon(icon(if playing { "pause" } else { "play" }))
                .accessibility_label(if playing { "Pause" } else { "Play" })
                .tooltip(if playing { "Pause" } else { "Play" }),
            )
            .child(
                self.icon_button(
                    "tl-stop",
                    "stop",
                    "Stop and return to the start",
                    command(C::Edit(A::Stop)),
                    on && v.playback.state != State::Stopped,
                    cx,
                )
                .small(),
            )
            .child(
                self.icon_button("tl-loop", "repeat", "Loop", command(C::Loop), true, cx)
                    .small()
                    .selected(path.looping),
            )
            .child(
                label(format!(
                    "{:.2} / {:.2} s",
                    v.playback.time().min(path.duration()),
                    path.duration()
                ))
                .px_2()
                .text_size(px(13.)),
            )
            .child(div().flex_1())
            .child(
                self.button(
                    "tl-constant",
                    "Even speed",
                    command(C::Constant),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .selected(path.constant_speed)
                .tooltip("Move at a constant speed along the path, ignoring key times and motion curves"),
            )
            .child(
                self.button(
                    "tl-add",
                    "Key",
                    command(C::Edit(A::AddNode)),
                    on,
                    cx,
                )
                .small()
                .icon(icon("add"))
                .tooltip("Add the current camera as a keyframe at the end"),
            );

        // Presets for the selected key on the graph's channel.
        let mut presets = row().gap_1();
        let current = active.and_then(|i| path.curve(i, channel));
        let eased_in = active.is_some_and(|i| {
            i > 0
                && path.curve(i - 1, channel).map(|c| c.interpolation)
                    == Some(Interpolation::Bezier)
                && current.is_some_and(|c| c.incoming == Handle::EASE)
        });
        let eased_out = current.is_some_and(|c| {
            c.interpolation == Interpolation::Bezier && c.outgoing == Handle::EASE
        });
        for preset in CurvePreset::ALL {
            let selected = current.is_some_and(|c| match preset {
                CurvePreset::Auto => c.interpolation == Interpolation::Auto,
                CurvePreset::Linear => c.interpolation == Interpolation::Linear,
                CurvePreset::Hold => c.interpolation == Interpolation::Hold,
                CurvePreset::Smooth => eased_in && eased_out,
                CurvePreset::EaseIn => eased_in && !eased_out,
                CurvePreset::EaseOut => eased_out && !eased_in,
            });
            let enabled = active.is_some()
                && path.nodes().len() > 1
                && active.is_some_and(|i| track_has(&path, channel, i));
            presets = presets.child(
                self.button(
                    SharedString::from(format!("tl-preset-{preset:?}")),
                    preset.label(),
                    command(C::NodePreset(active.unwrap_or(0), channel, preset)),
                    enabled,
                    cx,
                )
                .small()
                .ghost()
                .selected(selected),
            );
        }
        let graph_header = row()
            .gap_2()
            .px_3()
            .h(px(36.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(DIVIDER.rgb())
            .child(
                label(match active {
                    Some(i) => format!("{} · key {}", channel.label(), i + 1),
                    None => channel.label().to_owned(),
                })
                .text_size(px(13.))
                .w(px(GUTTER + PAD - 12.)),
            )
            .child(presets);

        let tracks = self.timeline_tracks(&path, v, accent, cx);
        let graph = self.timeline_graph(&path, v, accent, cx);
        column()
            .size_full()
            .min_h_0()
            .child(transport)
            .child(tracks)
            .child(graph_header)
            .child(graph)
    }

    fn timeline_tracks(
        &mut self,
        path: &CameraPath,
        v: &View,
        accent: u32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let bounds_cell = self.camera.timeline.tracks.clone();
        let path_paint = path.clone();
        let channel = self.camera.timeline.channel;
        let time = (v.playback.state != State::Stopped).then_some(v.playback.time());
        let rows = channels(v.capabilities);
        let height = RULER + TRACK * rows.len() as f32 + 6.;
        let paint = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                bounds_cell.set(bounds);
                let path = &path_paint;
                let axis = Axis::new(bounds, path.duration());
                let top = f32::from(bounds.origin.y);
                let left = f32::from(bounds.origin.x);
                let right = left + f32::from(bounds.size.width);
                window.paint_quad(fill(bounds, BG.rgb()));
                // Ruler.
                let step = tick_step(axis);
                for t in ticks(axis, step) {
                    let x = axis.x(t);
                    stroke(
                        window,
                        &[
                            point(px(x), px(top + RULER - 6.)),
                            point(px(x), px(top + height)),
                        ],
                        1.,
                        DIVIDER.rgb(),
                    );
                    let text = if step < 1. {
                        format!("{t:.2}s")
                    } else {
                        format!("{t:.0}s")
                    };
                    if x + 36. < right {
                        paint_text(
                            window,
                            cx,
                            &text,
                            point(px(x + 3.), px(top + 3.)),
                            MUTED.get(),
                        );
                    }
                }
                // Tracks.
                let times = key_times(path);
                for (row, &ch) in rows.iter().enumerate() {
                    let y0 = top + RULER + row as f32 * TRACK;
                    let mid = y0 + TRACK * 0.5;
                    if ch == channel {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(left), px(y0)),
                                size(bounds.size.width, px(TRACK)),
                            ),
                            HOVER.rgb(),
                        ));
                        window.paint_quad(fill(
                            Bounds::new(point(px(left), px(y0)), size(px(2.), px(TRACK))),
                            rgb(accent),
                        ));
                    }
                    stroke(
                        window,
                        &[
                            point(px(left), px(y0 + TRACK)),
                            point(px(right), px(y0 + TRACK)),
                        ],
                        1.,
                        DIVIDER.rgb(),
                    );
                    paint_text(
                        window,
                        cx,
                        ch.label(),
                        point(px(left + 10.), px(mid - 7.)),
                        if ch == channel {
                            TEXT.get()
                        } else {
                            MUTED.get()
                        },
                    );
                    let keyed: Vec<usize> = (0..path.nodes().len())
                        .filter(|&i| track_has(path, ch, i))
                        .collect();
                    for pair in keyed.windows(2) {
                        if pair[1] == pair[0] + 1 {
                            stroke(
                                window,
                                &[
                                    point(px(axis.x(times[pair[0]])), px(mid)),
                                    point(px(axis.x(times[pair[1]])), px(mid)),
                                ],
                                2.,
                                BORDER_STRONG.rgb(),
                            );
                        }
                    }
                    for &i in &keyed {
                        let kind = path.curve(i, ch).unwrap_or_default().interpolation;
                        let color = if path.active() == Some(i) {
                            rgb(accent)
                        } else {
                            TEXT.rgb()
                        };
                        key_glyph(
                            window,
                            point(px(axis.x(times[i])), px(mid)),
                            kind,
                            color.into(),
                        );
                    }
                }
                if let Some(t) = time {
                    let x = axis.x(t.min(path.duration()));
                    stroke(
                        window,
                        &[point(px(x), px(top)), point(px(x), px(top + height))],
                        1.5,
                        GOOD.rgb(),
                    );
                    let mut head = PathBuilder::fill();
                    head.move_to(point(px(x - 5.), px(top)));
                    head.line_to(point(px(x + 5.), px(top)));
                    head.line_to(point(px(x), px(top + 7.)));
                    head.close();
                    if let Ok(head) = head.build() {
                        window.paint_path(head, GOOD.rgb());
                    }
                }
            },
        )
        .size_full();
        div()
            .id("camera-timeline-tracks")
            .w_full()
            .h(px(height))
            .flex_shrink_0()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.timeline_press(e.position, false, e.click_count, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                this.timeline_move(e.position, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.timeline_release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.timeline_release(cx)),
            )
            .child(paint)
    }

    fn timeline_graph(
        &mut self,
        path: &CameraPath,
        v: &View,
        accent: u32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let bounds_cell = self.camera.timeline.graph.clone();
        let path_paint = path.clone();
        let channel = self.camera.timeline.channel;
        let time = (v.playback.state != State::Stopped).then_some(v.playback.time());
        let paint = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                bounds_cell.set(bounds);
                let path = &path_paint;
                let axis = Axis::new(bounds, path.duration());
                let graph = Graph::new(path, channel, axis.width as usize / 2);
                let top = f32::from(bounds.origin.y) + 10.;
                let h = (f32::from(bounds.size.height) - 20.).max(1.);
                let left = f32::from(bounds.origin.x);
                let right = left + f32::from(bounds.size.width);
                let y = |v: f32| top + (graph.hi - v) / graph.range() * h;
                let at = |t: f32, v: f32| point(px(axis.x(t)), px(y(v)));
                window.paint_quad(fill(bounds, BG.rgb()));
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    // Value grid and labels.
                    // Motion is measured in keys; only whole keys get a line.
                    let step = match channel {
                        Channel::Motion => grid_step(graph.hi - graph.lo).max(1.),
                        _ => grid_step(graph.hi - graph.lo),
                    };
                    let mut g = (graph.lo / step).ceil() * step;
                    while g <= graph.hi {
                        let gy = y(g);
                        stroke(
                            window,
                            &[point(px(left + GUTTER), px(gy)), point(px(right), px(gy))],
                            1.,
                            DIVIDER.rgb(),
                        );
                        paint_text(
                            window,
                            cx,
                            &format_value(channel, g),
                            point(px(left + 10.), px(gy - 7.)),
                            MUTED.get(),
                        );
                        g += step;
                    }
                    let tstep = tick_step(axis);
                    for t in ticks(axis, tstep) {
                        let x = axis.x(t);
                        stroke(
                            window,
                            &[point(px(x), px(top - 10.)), point(px(x), px(top + h + 10.))],
                            1.,
                            DIVIDER.rgb(),
                        );
                    }
                    if graph.samples.is_empty() && graph.values.iter().all(Option::is_none) {
                        paint_text(
                            window,
                            cx,
                            "Not keyed on this path",
                            point(px(axis.left), px(top + h * 0.5 - 7.)),
                            MUTED.get(),
                        );
                    }
                    for run in &graph.samples {
                        let points: Vec<_> = run.iter().map(|&(t, v)| at(t, v)).collect();
                        stroke(window, &points, 2., rgb(accent));
                    }
                    // Handles of the selected key.
                    if let Some(i) = graph.active
                        && let Some(v) = graph.values.get(i).copied().flatten()
                    {
                        let key = at(graph.times[i], v);
                        for handle in [graph.incoming, graph.outgoing].into_iter().flatten() {
                            let p = at(handle.0, handle.1);
                            stroke(window, &[key, p], 1., MUTED.rgb());
                            dot(window, p, 4.5, TEXT.rgb());
                            dot(window, p, 2.5, BG.rgb());
                        }
                    }
                    for (i, value) in graph.values.iter().enumerate() {
                        let Some(v) = value else {
                            continue;
                        };
                        let p = at(graph.times[i], *v);
                        let kind = path.curve(i, channel).unwrap_or_default().interpolation;
                        let color = if graph.active == Some(i) {
                            rgb(accent)
                        } else {
                            TEXT.rgb()
                        };
                        key_glyph(window, p, kind, color.into());
                    }
                    if let Some(t) = time {
                        let x = axis.x(t.min(path.duration()));
                        stroke(
                            window,
                            &[point(px(x), px(top - 10.)), point(px(x), px(top + h + 10.))],
                            1.5,
                            GOOD.rgb(),
                        );
                    }
                });
            },
        )
        .size_full();
        div()
            .id("camera-timeline-graph")
            .w_full()
            .flex_1()
            .min_h(px(120.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.timeline_press(e.position, true, e.click_count, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                this.timeline_move(e.position, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.timeline_release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.timeline_release(cx)),
            )
            .child(paint)
    }
}
