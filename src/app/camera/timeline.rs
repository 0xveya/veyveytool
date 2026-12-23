//! Timeline pane: transport, one track per animated value, and a graph
//! editor where keys and Bézier handles are dragged directly.
use super::*;
use std::{cell::Cell, rc::Rc};
use veyveytool_camera::{Channel, Curve, CurvePreset, Handle, Interpolation, State};

/// Width of the label column shared by the tracks and the graph, so both
/// use the same time axis.
const GUTTER: f32 = 92.;
const PAD: f32 = 12.;
const RULER: f32 = 22.;
const TRACK: f32 = 22.;
const HIT: f32 = 8.;
const PLAYHEAD: u32 = 0x5cc98a;
const GRID: u32 = 0x1d1c22;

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

/// Maps time to x over the area right of the gutter.
#[derive(Clone, Copy)]
struct Axis {
    left: f32,
    width: f32,
    span: f32,
}

impl Axis {
    fn new(bounds: Bounds<Pixels>, duration: f32) -> Self {
        let left = f32::from(bounds.origin.x) + GUTTER + PAD;
        Self {
            left,
            width: (f32::from(bounds.size.width) - GUTTER - 2. * PAD).max(1.),
            span: duration.max(0.5),
        }
    }
    fn x(self, time: f32) -> f32 {
        self.left + time / self.span * self.width
    }
    fn time(self, x: f32) -> f32 {
        ((x - self.left) / self.width * self.span).clamp(0., self.span)
    }
}

/// Display units: degrees, hours, a multiplier, or keys reached.
fn display(channel: Channel, value: f32) -> f32 {
    if channel == Channel::Fov {
        value.to_degrees()
    } else {
        value
    }
}
fn stored(channel: Channel, value: f32) -> Option<f32> {
    Some(match channel {
        Channel::Motion => return None,
        Channel::Fov => value.clamp(1., 179.).to_radians(),
        Channel::TimeOfDay => value.rem_euclid(24.),
        Channel::GameSpeed => value.clamp(0.01, 10.),
    })
}
fn format_value(channel: Channel, value: f32) -> String {
    match channel {
        Channel::Motion => format!("{:.0}", value + 1.),
        Channel::Fov => format!("{value:.0}°"),
        Channel::TimeOfDay => {
            let minutes = (value.rem_euclid(24.) * 60.).round() as u32 % 1440;
            format!("{:02}:{:02}", minutes / 60, minutes % 60)
        }
        Channel::GameSpeed => format!("{value:.2}×"),
    }
}

/// Key values in display units. Time of day is unwrapped along the path so
/// 23:00 → 01:00 reads as a short step forward, the way playback moves.
fn key_values(path: &CameraPath, channel: Channel) -> Vec<Option<f32>> {
    let mut previous: Option<f32> = None;
    (0..path.nodes().len())
        .map(|i| {
            let mut v = display(channel, path.key_value(i, channel)?);
            if channel == Channel::TimeOfDay
                && let Some(p) = previous
            {
                v = p + ((v - p + 12.).rem_euclid(24.) - 12.);
            }
            previous = Some(v);
            Some(v)
        })
        .collect()
}

/// Value change used to place handles on a segment; flat segments get a
/// nominal height so their handles stay grabbable.
fn segment_delta(values: &[Option<f32>], i: usize, range: f32) -> Option<f32> {
    let delta = values.get(i + 1).copied()?? - values.get(i).copied()??;
    Some(if delta.abs() < range * 1e-3 {
        range * 0.25
    } else {
        delta
    })
}

/// Everything the graph needs, computed once per frame from the path.
#[derive(Clone)]
struct Graph {
    channel: Channel,
    times: Vec<f32>,
    values: Vec<Option<f32>>,
    samples: Vec<Vec<(f32, f32)>>,
    lo: f32,
    hi: f32,
    active: Option<usize>,
    incoming: Option<(f32, f32)>,
    outgoing: Option<(f32, f32)>,
}

impl Graph {
    fn new(path: &CameraPath, channel: Channel, columns: usize) -> Self {
        let times: Vec<f32> = path.nodes().iter().map(|n| n.time).collect();
        let values = key_values(path, channel);
        let duration = path.duration();
        // Sample per segment so Hold steps and unkeyed gaps stay visible.
        let mut samples = Vec::new();
        let mut run: Vec<(f32, f32)> = Vec::new();
        let steps = columns.clamp(16, 2048);
        let mut previous: Option<f32> = None;
        for s in 0..=steps {
            let t = duration * s as f32 / steps as f32;
            match path.value_at(t, channel) {
                Some(v) => {
                    let mut v = display(channel, v);
                    if channel == Channel::TimeOfDay
                        && let Some(p) = previous
                    {
                        v = p + ((v - p + 12.).rem_euclid(24.) - 12.);
                    }
                    previous = Some(v);
                    run.push((t, v));
                }
                None => {
                    previous = None;
                    if run.len() > 1 {
                        samples.push(std::mem::take(&mut run));
                    }
                    run.clear();
                }
            }
        }
        if run.len() > 1 {
            samples.push(run);
        }
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for v in samples
            .iter()
            .flatten()
            .map(|s| s.1)
            .chain(values.iter().flatten().copied())
        {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let nominal = match channel {
            Channel::Motion => 1.,
            Channel::Fov => 10.,
            Channel::TimeOfDay => 2.,
            Channel::GameSpeed => 0.5,
        };
        if !lo.is_finite() {
            (lo, hi) = (0., nominal);
        }
        if hi - lo < nominal {
            let mid = (hi + lo) * 0.5;
            (lo, hi) = (mid - nominal * 0.5, mid + nominal * 0.5);
        }
        let mut graph = Self {
            channel,
            times,
            values,
            samples,
            lo,
            hi,
            active: path.active(),
            incoming: None,
            outgoing: None,
        };
        graph.place_handles(path);
        // Keep handles inside the view.
        for (_, v) in graph.incoming.iter().chain(graph.outgoing.iter()) {
            graph.lo = graph.lo.min(*v);
            graph.hi = graph.hi.max(*v);
        }
        let pad = (graph.hi - graph.lo) * 0.12;
        graph.lo -= pad;
        graph.hi += pad;
        graph
    }

    fn range(&self) -> f32 {
        (self.hi - self.lo).max(1e-3)
    }

    fn place_handles(&mut self, path: &CameraPath) {
        let Some(i) = self.active else {
            return;
        };
        let range = self.range();
        let (Some(t), Some(v)) = (
            self.times.get(i).copied(),
            self.values.get(i).copied().flatten(),
        ) else {
            return;
        };
        if i > 0
            && path.curve(i - 1, self.channel).map(|c| c.interpolation)
                == Some(Interpolation::Bezier)
            && let Some(delta) = segment_delta(&self.values, i - 1, range)
        {
            let h = path.curve(i, self.channel).unwrap_or_default().incoming;
            let d = t - self.times[i - 1];
            self.incoming = Some((t - h.x * d, v - h.y * delta));
        }
        if let Some(curve) = path.curve(i, self.channel)
            && curve.interpolation == Interpolation::Bezier
            && let Some(delta) = segment_delta(&self.values, i, range)
        {
            let d = self.times[i + 1] - t;
            self.outgoing = Some((t + curve.outgoing.x * d, v + curve.outgoing.y * delta));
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

/// Ruler steps that keep labels at least ~56 px apart.
fn tick_step(axis: Axis) -> f32 {
    const STEPS: [f32; 10] = [0.1, 0.25, 0.5, 1., 2., 5., 10., 15., 30., 60.];
    STEPS
        .into_iter()
        .find(|s| s / axis.span * axis.width >= 56.)
        .unwrap_or(120.)
}

fn grid_step(range: f32) -> f32 {
    let raw = range / 4.;
    let magnitude = 10f32.powf(raw.log10().floor());
    [1., 2., 2.5, 5., 10.]
        .into_iter()
        .map(|m| m * magnitude)
        .find(|s| *s >= raw)
        .unwrap_or(raw)
}

fn track_has(path: &CameraPath, channel: Channel, i: usize) -> bool {
    path.key_value(i, channel).is_some()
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
            return column().p_3().child(muted(if v.path.is_some() {
                "Add keys to start the timeline."
            } else {
                "Create a path to start a timeline."
            }));
        };
        let on = v.enabled;
        let playing = v.playback.state == State::Playing;
        let playable = on && path.duration() > 0.;
        let channel = self.camera.timeline.channel;
        let accent = self.ui.appearance.accent();
        let active = path.active();
        let transport = row()
            .gap_1()
            .px_3()
            .h(px(ROW_HEIGHT))
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(DIVIDER))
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
            .border_color(rgb(DIVIDER))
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
                window.paint_quad(fill(bounds, rgb(BG)));
                // Ruler.
                let step = tick_step(axis);
                let mut t = 0.;
                while t <= axis.span + 1e-4 {
                    let x = axis.x(t);
                    stroke(
                        window,
                        &[
                            point(px(x), px(top + RULER - 6.)),
                            point(px(x), px(top + height)),
                        ],
                        1.,
                        rgb(GRID),
                    );
                    let text = if step < 1. {
                        format!("{t:.2}s")
                    } else {
                        format!("{t:.0}s")
                    };
                    if x + 36. < right {
                        paint_text(window, cx, &text, point(px(x + 3.), px(top + 3.)), MUTED);
                    }
                    t += step;
                }
                // Tracks.
                for (row, &ch) in rows.iter().enumerate() {
                    let y0 = top + RULER + row as f32 * TRACK;
                    let mid = y0 + TRACK * 0.5;
                    if ch == channel {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(left), px(y0)),
                                size(bounds.size.width, px(TRACK)),
                            ),
                            rgb(HOVER),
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
                        rgb(GRID),
                    );
                    paint_text(
                        window,
                        cx,
                        ch.label(),
                        point(px(left + 10.), px(mid - 7.)),
                        if ch == channel { TEXT } else { MUTED },
                    );
                    let keyed: Vec<usize> = (0..path.nodes().len())
                        .filter(|&i| track_has(path, ch, i))
                        .collect();
                    for pair in keyed.windows(2) {
                        if pair[1] == pair[0] + 1 {
                            stroke(
                                window,
                                &[
                                    point(px(axis.x(path.nodes()[pair[0]].time)), px(mid)),
                                    point(px(axis.x(path.nodes()[pair[1]].time)), px(mid)),
                                ],
                                2.,
                                rgb(BORDER_STRONG),
                            );
                        }
                    }
                    for &i in &keyed {
                        let kind = path.curve(i, ch).unwrap_or_default().interpolation;
                        let color = if path.active() == Some(i) {
                            rgb(accent)
                        } else {
                            rgb(TEXT)
                        };
                        key_glyph(
                            window,
                            point(px(axis.x(path.nodes()[i].time)), px(mid)),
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
                        rgb(PLAYHEAD),
                    );
                    let mut head = PathBuilder::fill();
                    head.move_to(point(px(x - 5.), px(top)));
                    head.line_to(point(px(x + 5.), px(top)));
                    head.line_to(point(px(x), px(top + 7.)));
                    head.close();
                    if let Ok(head) = head.build() {
                        window.paint_path(head, rgb(PLAYHEAD));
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
                window.paint_quad(fill(bounds, rgb(BG)));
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
                            rgb(GRID),
                        );
                        paint_text(
                            window,
                            cx,
                            &format_value(channel, g),
                            point(px(left + 10.), px(gy - 7.)),
                            MUTED,
                        );
                        g += step;
                    }
                    let tstep = tick_step(axis);
                    let mut t = 0.;
                    while t <= axis.span + 1e-4 {
                        let x = axis.x(t);
                        stroke(
                            window,
                            &[point(px(x), px(top - 10.)), point(px(x), px(top + h + 10.))],
                            1.,
                            rgb(GRID),
                        );
                        t += tstep;
                    }
                    if graph.samples.is_empty() && graph.values.iter().all(Option::is_none) {
                        paint_text(
                            window,
                            cx,
                            "Not keyed on this path",
                            point(px(axis.left), px(top + h * 0.5 - 7.)),
                            MUTED,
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
                            stroke(window, &[key, p], 1., rgb(MUTED));
                            dot(window, p, 4.5, rgb(TEXT));
                            dot(window, p, 2.5, rgb(BG));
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
                            rgb(TEXT)
                        };
                        key_glyph(window, p, kind, color.into());
                    }
                    if let Some(t) = time {
                        let x = axis.x(t.min(path.duration()));
                        stroke(
                            window,
                            &[point(px(x), px(top - 10.)), point(px(x), px(top + h + 10.))],
                            1.5,
                            rgb(PLAYHEAD),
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

    fn timeline_view_path(&self) -> Option<CameraPath> {
        let view = self.snapshot.camera.as_ref()?;
        self.camera
            .timeline
            .preview
            .clone()
            .or_else(|| view.path.clone())
    }

    /// The graph's geometry as painted, for hit testing.
    fn timeline_geometry(&self, path: &CameraPath) -> (Axis, Graph, f32, f32) {
        let bounds = self.camera.timeline.graph.get();
        let axis = Axis::new(bounds, path.duration());
        let graph = Graph::new(path, self.camera.timeline.channel, axis.width as usize / 2);
        let top = f32::from(bounds.origin.y) + 10.;
        let h = (f32::from(bounds.size.height) - 20.).max(1.);
        (axis, graph, top, h)
    }

    fn timeline_press(
        &mut self,
        at: Point<Pixels>,
        on_graph: bool,
        clicks: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.timeline_view_path() else {
            return;
        };
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        if on_graph {
            let (axis, graph, top, h) = self.timeline_geometry(&path);
            let sy = |v: f32| top + (graph.hi - v) / graph.range() * h;
            let near = |t: f32, v: f32| (axis.x(t) - x).hypot(sy(v) - y) <= HIT;
            if let Some(i) = graph.active {
                for (outgoing, handle) in [(false, graph.incoming), (true, graph.outgoing)] {
                    if handle.is_some_and(|(t, v)| near(t, v)) {
                        self.timeline_begin(Drag::Handle { index: i, outgoing }, path);
                        return;
                    }
                }
            }
            let hit = graph
                .values
                .iter()
                .enumerate()
                .filter_map(|(i, v)| Some((i, (*v)?)))
                .find(|&(i, v)| near(graph.times[i], v));
            if let Some((i, _)) = hit {
                self.timeline_select(i, &path, cx);
                self.timeline_begin(
                    Drag::Key {
                        index: i,
                        graph: true,
                        from: at,
                        moved: false,
                    },
                    path,
                );
                return;
            }
            self.timeline_scrub(axis.time(x), cx);
            self.camera.timeline.drag = Some(Drag::Playhead);
            return;
        }
        let bounds = self.camera.timeline.tracks.get();
        let axis = Axis::new(bounds, path.duration());
        let top = f32::from(bounds.origin.y);
        let left = f32::from(bounds.origin.x);
        let row = ((y - top - RULER) / TRACK).floor();
        if y < top + RULER {
            self.timeline_scrub(axis.time(x), cx);
            self.camera.timeline.drag = Some(Drag::Playhead);
            return;
        }
        let rows = self
            .snapshot
            .camera
            .as_ref()
            .map_or_else(|| Channel::ALL.to_vec(), |v| channels(v.capabilities));
        let Some(&channel) = rows.get(row.max(0.) as usize) else {
            return;
        };
        if x < left + GUTTER {
            self.camera.timeline.channel = channel;
            cx.notify();
            return;
        }
        let hit = (0..path.nodes().len())
            .filter(|&i| track_has(&path, channel, i))
            .min_by(|&a, &b| {
                let da = (axis.x(path.nodes()[a].time) - x).abs();
                let db = (axis.x(path.nodes()[b].time) - x).abs();
                da.total_cmp(&db)
            })
            .filter(|&i| (axis.x(path.nodes()[i].time) - x).abs() <= HIT);
        self.camera.timeline.channel = channel;
        match hit {
            Some(i) => {
                self.timeline_select(i, &path, cx);
                if clicks < 2 {
                    self.timeline_begin(
                        Drag::Key {
                            index: i,
                            graph: false,
                            from: at,
                            moved: false,
                        },
                        path,
                    );
                }
            }
            None => {
                self.timeline_scrub(axis.time(x), cx);
                self.camera.timeline.drag = Some(Drag::Playhead);
            }
        }
        cx.notify();
    }

    fn timeline_begin(&mut self, drag: Drag, path: CameraPath) {
        self.camera.timeline.drag = Some(drag);
        self.camera.timeline.preview = Some(path);
    }

    fn timeline_select(&mut self, i: usize, path: &CameraPath, cx: &mut Context<Self>) {
        if path.active() != Some(i) {
            self.camera_edit(Edit::Send(C::SelectNode(i)), cx);
        }
    }

    fn timeline_scrub(&mut self, time: f32, cx: &mut Context<Self>) {
        let enabled = self.snapshot.camera.as_ref().is_some_and(|v| v.enabled);
        if enabled {
            self.camera_edit(Edit::Send(C::Seek(time)), cx);
        }
    }

    fn timeline_move(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.camera.timeline.drag else {
            return;
        };
        let channel = self.camera.timeline.channel;
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        match drag {
            Drag::Playhead => {
                let Some(path) = self.timeline_view_path() else {
                    return;
                };
                let bounds = self.camera.timeline.tracks.get();
                self.timeline_scrub(Axis::new(bounds, path.duration()).time(x), cx);
            }
            Drag::Key {
                index,
                graph,
                from,
                moved,
            } => {
                let Some(mut path) = self.camera.timeline.preview.clone() else {
                    return;
                };
                let travelled = (at.x - from.x).abs().max((at.y - from.y).abs());
                if !moved && travelled < px(3.) {
                    return;
                }
                self.camera.timeline.drag = Some(Drag::Key {
                    index,
                    graph,
                    from,
                    moved: true,
                });
                let bounds = if graph {
                    self.camera.timeline.graph.get()
                } else {
                    self.camera.timeline.tracks.get()
                };
                // Fix the axis at the drag's start so the key doesn't chase
                // a rescaling ruler while the last key moves.
                let original = self.snapshot.camera.as_ref().and_then(|v| v.path.as_ref());
                let span = original.map_or(path.duration(), |p| p.duration());
                let axis = Axis::new(bounds, span);
                if index > 0 {
                    let nodes = path.nodes();
                    let lo = nodes[index - 1].time + 0.01;
                    let hi = nodes.get(index + 1).map_or(f32::MAX, |n| n.time - 0.01);
                    let t = ((x - axis.left) / axis.width * axis.span).clamp(lo, hi.max(lo));
                    let _ = path.retime_at(index, (t * 100.).round() / 100.);
                }
                if graph && channel != Channel::Motion {
                    let (_, g, top, h) = self.timeline_geometry(
                        self.snapshot
                            .camera
                            .as_ref()
                            .and_then(|v| v.path.as_ref())
                            .unwrap_or(&path),
                    );
                    let v = g.hi - (y - top) / h * g.range();
                    if let Some(value) = stored(channel, v) {
                        let _ = path.set_value(index, channel, Some(value));
                    }
                }
                self.camera.timeline.preview = Some(path);
            }
            Drag::Handle { index, outgoing } => {
                let Some(mut path) = self.camera.timeline.preview.clone() else {
                    return;
                };
                let base = self
                    .snapshot
                    .camera
                    .as_ref()
                    .and_then(|v| v.path.clone())
                    .unwrap_or_else(|| path.clone());
                let (axis, g, top, h) = self.timeline_geometry(&base);
                let t = (x - axis.left) / axis.width * axis.span;
                let v = g.hi - (y - top) / h * g.range();
                let (Some(kt), Some(kv)) = (
                    g.times.get(index).copied(),
                    g.values.get(index).copied().flatten(),
                ) else {
                    return;
                };
                let segment = if outgoing {
                    index
                } else {
                    index.saturating_sub(1)
                };
                let Some(delta) = segment_delta(&g.values, segment, g.range()) else {
                    return;
                };
                let (Some(&t0), Some(&t1)) = (g.times.get(segment), g.times.get(segment + 1))
                else {
                    return;
                };
                let d = (t1 - t0).max(1e-3);
                let handle = if outgoing {
                    Handle {
                        x: ((t - kt) / d).clamp(0., 1.),
                        y: ((v - kv) / delta).clamp(-Handle::MAX_Y, Handle::MAX_Y),
                    }
                } else {
                    Handle {
                        x: ((kt - t) / d).clamp(0., 1.),
                        y: ((kv - v) / delta).clamp(-Handle::MAX_Y, Handle::MAX_Y),
                    }
                };
                let mut curve: Curve = path.curve(index, channel).unwrap_or_default();
                if outgoing {
                    curve.outgoing = handle;
                } else {
                    curve.incoming = handle;
                }
                let _ = path.set_curve(index, channel, curve);
                self.camera.timeline.preview = Some(path);
            }
        }
        cx.notify();
    }

    fn timeline_release(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.camera.timeline.drag.take() else {
            return;
        };
        let preview = self.camera.timeline.preview.take();
        let channel = self.camera.timeline.channel;
        let (Some(edited), Some(original)) = (
            preview,
            self.snapshot.camera.as_ref().and_then(|v| v.path.clone()),
        ) else {
            cx.notify();
            return;
        };
        match drag {
            Drag::Playhead => {}
            Drag::Key { index, moved, .. } => {
                if !moved {
                    cx.notify();
                    return;
                }
                let (Some(new), Some(old)) =
                    (edited.nodes().get(index), original.nodes().get(index))
                else {
                    return;
                };
                if new.time != old.time {
                    self.camera_edit(Edit::Send(C::RetimeNode(index, new.time)), cx);
                }
                let value = edited.key_value(index, channel);
                if channel != Channel::Motion && value != original.key_value(index, channel) {
                    self.camera_edit(Edit::Send(C::NodeValue(index, channel, value)), cx);
                }
            }
            Drag::Handle { index, .. } => {
                if let Some(curve) = edited.curve(index, channel)
                    && Some(curve) != original.curve(index, channel)
                {
                    self.camera_edit(Edit::Send(C::NodeCurve(index, channel, curve)), cx);
                }
            }
        }
        cx.notify();
    }
}
