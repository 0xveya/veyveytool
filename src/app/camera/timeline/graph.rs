//! The timeline's geometry: the shared time axis, the value curve of one
//! channel, and the steps of its ruler and grid.
use super::*;

/// Maps time to x over the area right of the gutter.
#[derive(Clone, Copy)]
pub(super) struct Axis {
    pub(super) left: f32,
    pub(super) width: f32,
    pub(super) span: f32,
}

impl Axis {
    pub(super) fn new(bounds: Bounds<Pixels>, duration: f32) -> Self {
        let left = f32::from(bounds.origin.x) + GUTTER + PAD;
        Self {
            left,
            width: (f32::from(bounds.size.width) - GUTTER - 2. * PAD).max(1.),
            span: duration.max(0.5),
        }
    }
    pub(super) fn x(self, time: f32) -> f32 {
        self.left + time / self.span * self.width
    }
    pub(super) fn time(self, x: f32) -> f32 {
        ((x - self.left) / self.width * self.span).clamp(0., self.span)
    }
}

/// Display units: degrees, hours, a multiplier, or keys reached.
pub(super) fn display(channel: Channel, value: f32) -> f32 {
    if channel == Channel::Fov {
        value.to_degrees()
    } else {
        value
    }
}
pub(super) fn stored(channel: Channel, value: f32) -> Option<f32> {
    Some(match channel {
        Channel::Motion => return None,
        Channel::Fov => value.clamp(1., 179.).to_radians(),
        Channel::TimeOfDay => value.rem_euclid(24.),
        Channel::GameSpeed => veyveytool_camera::clamp_game_speed(value),
    })
}
pub(super) fn format_value(channel: Channel, value: f32) -> String {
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
pub(super) fn key_values(path: &CameraPath, channel: Channel) -> Vec<Option<f32>> {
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
pub(super) fn segment_delta(values: &[Option<f32>], i: usize, range: f32) -> Option<f32> {
    let delta = values.get(i + 1).copied()?? - values.get(i).copied()??;
    Some(if delta.abs() < range * 1e-3 {
        range * 0.25
    } else {
        delta
    })
}

/// Everything the graph needs, computed once per frame from the path.
#[derive(Clone)]
pub(super) struct Graph {
    pub(super) channel: Channel,
    pub(super) times: Vec<f32>,
    pub(super) values: Vec<Option<f32>>,
    pub(super) samples: Vec<Vec<(f32, f32)>>,
    pub(super) lo: f32,
    pub(super) hi: f32,
    pub(super) active: Option<usize>,
    pub(super) incoming: Option<(f32, f32)>,
    pub(super) outgoing: Option<(f32, f32)>,
}

impl Graph {
    pub(super) fn new(path: &CameraPath, channel: Channel, columns: usize) -> Self {
        let times = key_times(path);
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

    pub(super) fn range(&self) -> f32 {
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

/// Ruler steps that keep labels at least ~56 px apart.
pub(super) fn tick_step(axis: Axis) -> f32 {
    let seconds = [0.1, 0.25, 0.5, 1., 2., 5., 10., 15., 30.];
    let minutes = [1., 2., 5., 10., 30., 60., 120., 360.].map(|m| m * 60.);
    seconds
        .into_iter()
        .chain(minutes)
        .find(|s| s / axis.span * axis.width >= 56.)
        .unwrap_or(24. * 60. * 60.)
}

/// The moments the ruler marks, `step` apart.
pub(super) fn ticks(axis: Axis, step: f32) -> impl Iterator<Item = f32> {
    // Counted, as adding a step to a very large time can change nothing.
    let last = ((axis.span + 1e-4) / step).min(1000.) as usize;
    (0..=last).map(move |i| i as f32 * step)
}

pub(super) fn grid_step(range: f32) -> f32 {
    let raw = range / 4.;
    let magnitude = 10f32.powf(raw.log10().floor());
    [1., 2., 2.5, 5., 10.]
        .into_iter()
        .map(|m| m * magnitude)
        .find(|s| *s >= raw)
        .unwrap_or(raw)
}

/// When playback reaches each key.
pub(super) fn key_times(path: &CameraPath) -> Vec<f32> {
    (0..path.nodes().len())
        .filter_map(|i| path.node_time(i))
        .collect()
}

pub(super) fn track_has(path: &CameraPath, channel: Channel, i: usize) -> bool {
    path.key_value(i, channel).is_some()
}

#[cfg(test)]
mod tests {
    use super::{Axis, Channel, format_value, grid_step, segment_delta, stored, tick_step, ticks};

    fn axis(width: f32, span: f32) -> Axis {
        Axis {
            left: 100.,
            width,
            span,
        }
    }

    #[test]
    fn axis_round_trips_and_stays_inside_the_path() {
        let axis = axis(400., 8.);
        assert_eq!(axis.x(2.), 200.);
        assert_eq!(axis.time(200.), 2.);
        assert_eq!(axis.time(0.), 0.);
        assert_eq!(axis.time(9_999.), 8.);
    }

    #[test]
    fn ruler_labels_spread_out_as_the_path_gets_longer() {
        assert_eq!(tick_step(axis(560., 1.)), 0.1);
        assert_eq!(tick_step(axis(560., 60.)), 10.);
        assert_eq!(tick_step(axis(56., 6000.)), 7200.);
        let marks = |axis| ticks(axis, tick_step(axis)).count();
        assert_eq!(marks(axis(560., 60.)), 7);
        assert!(marks(axis(560., 86_400.)) <= 11);
        assert!(marks(axis(560., f32::MAX)) <= 1001);
    }

    #[test]
    fn grid_steps_are_round_and_leave_at_most_four_lines() {
        for range in [0.03, 0.5, 1., 7., 24., 178., 5000.] {
            let step = grid_step(range);
            assert!(range / step <= 4.01, "{range} / {step}");
        }
        assert_eq!(grid_step(24.), 10.);
        assert_eq!(grid_step(8.), 2.);
    }

    #[test]
    fn handles_need_both_ends_keyed_and_stay_grabbable_on_flat_segments() {
        let values = [Some(1.), Some(3.), None, Some(5.), Some(5.)];
        assert_eq!(segment_delta(&values, 0, 10.), Some(2.));
        assert_eq!(segment_delta(&values, 1, 10.), None);
        assert_eq!(segment_delta(&values, 2, 10.), None);
        assert_eq!(segment_delta(&values, 3, 10.), Some(2.5));
        assert_eq!(segment_delta(&values, 4, 10.), None);
    }

    #[test]
    fn dragged_values_are_stored_in_game_units_and_limits() {
        assert_eq!(stored(Channel::Motion, 1.), None);
        assert_eq!(stored(Channel::Fov, 400.), Some(179f32.to_radians()));
        assert_eq!(stored(Channel::TimeOfDay, 25.5), Some(1.5));
        assert_eq!(stored(Channel::TimeOfDay, -1.), Some(23.));
        assert_eq!(stored(Channel::GameSpeed, 0.), Some(0.01));
        assert_eq!(stored(Channel::GameSpeed, 9.), Some(5.));
        // Unwrapped hours read as a clock again.
        assert_eq!(format_value(Channel::TimeOfDay, 25.5), "01:30");
        assert_eq!(format_value(Channel::TimeOfDay, -0.5), "23:30");
    }
}
