//! Pointer input on the timeline: scrubbing, and dragging keys and handles.
use super::graph::{key_times, segment_delta, stored};
use super::*;

impl Desktop {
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

    pub(super) fn timeline_press(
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
        let times = key_times(&path);
        let hit = (0..times.len())
            .filter(|&i| track_has(&path, channel, i))
            .min_by(|&a, &b| {
                let da = (axis.x(times[a]) - x).abs();
                let db = (axis.x(times[b]) - x).abs();
                da.total_cmp(&db)
            })
            .filter(|&i| (axis.x(times[i]) - x).abs() <= HIT);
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

    pub(super) fn timeline_move(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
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
                if path.sets_time(index) {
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

    pub(super) fn timeline_release(&mut self, cx: &mut Context<Self>) {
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
