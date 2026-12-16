//! Per-key animation curves: how each animated value travels from one
//! keyframe to the next. Handles follow the usual graph-editor model
//! (Blender, After Effects): a segment's timing is a cubic Bézier from
//! (0, 0) to (1, 1), where x is the fraction of the segment's duration and
//! y the fraction of the value change. Interpolation belongs to the key on
//! the left of a segment; its outgoing handle and the next key's incoming
//! handle shape the segment.
use super::*;

/// The values a keyframe animates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Channel {
    /// Progress along the path (position and rotation together).
    Motion,
    Fov,
    TimeOfDay,
    GameSpeed,
}

impl Channel {
    pub const ALL: [Channel; 4] = [
        Channel::Motion,
        Channel::Fov,
        Channel::TimeOfDay,
        Channel::GameSpeed,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Channel::Motion => "Motion",
            Channel::Fov => "FoV",
            Channel::TimeOfDay => "Time of day",
            Channel::GameSpeed => "Game speed",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interpolation {
    /// The original behaviour: eased motion via the key's ease amount and
    /// smoothstep for the other values.
    #[default]
    Auto,
    Linear,
    Bezier,
    /// Keep this key's value until the next key.
    Hold,
}

impl Interpolation {
    pub const ALL: [Interpolation; 4] = [
        Interpolation::Auto,
        Interpolation::Linear,
        Interpolation::Bezier,
        Interpolation::Hold,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Interpolation::Auto => "Auto",
            Interpolation::Linear => "Linear",
            Interpolation::Bezier => "Bézier",
            Interpolation::Hold => "Hold",
        }
    }
}

/// A handle as fractions of the neighbouring segment: `x` of its duration
/// (0 to 1) and `y` of its value change (may overshoot).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Handle {
    pub x: f32,
    pub y: f32,
}

impl Handle {
    pub const LINEAR: Handle = Handle {
        x: 1. / 3.,
        y: 1. / 3.,
    };
    pub const EASE: Handle = Handle { x: 1. / 3., y: 0. };
    pub const MAX_Y: f32 = 3.;
    fn valid(self) -> bool {
        (0.0..=1.).contains(&self.x) && self.y.is_finite() && self.y.abs() <= Self::MAX_Y
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    /// How the value leaves this key towards the next one.
    pub interpolation: Interpolation,
    /// Towards the next key, measured from this key.
    #[serde(rename = "out")]
    pub outgoing: Handle,
    /// From the previous key, measured backwards from this key.
    #[serde(rename = "in")]
    pub incoming: Handle,
}

impl Default for Curve {
    fn default() -> Self {
        Self {
            interpolation: Interpolation::Auto,
            outgoing: Handle::LINEAR,
            incoming: Handle::LINEAR,
        }
    }
}

impl Curve {
    pub fn valid(&self) -> bool {
        self.outgoing.valid() && self.incoming.valid()
    }
}

/// Common curve shapes for one key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurvePreset {
    Auto,
    Linear,
    /// Ease into and out of the key.
    Smooth,
    /// Slow down into the key.
    EaseIn,
    /// Start slowly out of the key.
    EaseOut,
    Hold,
}

impl CurvePreset {
    pub const ALL: [CurvePreset; 6] = [
        CurvePreset::Auto,
        CurvePreset::Linear,
        CurvePreset::Smooth,
        CurvePreset::EaseIn,
        CurvePreset::EaseOut,
        CurvePreset::Hold,
    ];
    pub fn label(self) -> &'static str {
        match self {
            CurvePreset::Auto => "Auto",
            CurvePreset::Linear => "Linear",
            CurvePreset::Smooth => "Smooth",
            CurvePreset::EaseIn => "Ease in",
            CurvePreset::EaseOut => "Ease out",
            CurvePreset::Hold => "Hold",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Curves {
    #[serde(default)]
    pub motion: Curve,
    #[serde(default)]
    pub fov: Curve,
    #[serde(default)]
    pub time_of_day: Curve,
    #[serde(default)]
    pub game_speed: Curve,
}

impl Curves {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn get(&self, channel: Channel) -> Curve {
        match channel {
            Channel::Motion => self.motion,
            Channel::Fov => self.fov,
            Channel::TimeOfDay => self.time_of_day,
            Channel::GameSpeed => self.game_speed,
        }
    }
    pub fn get_mut(&mut self, channel: Channel) -> &mut Curve {
        match channel {
            Channel::Motion => &mut self.motion,
            Channel::Fov => &mut self.fov,
            Channel::TimeOfDay => &mut self.time_of_day,
            Channel::GameSpeed => &mut self.game_speed,
        }
    }
    pub fn valid(&self) -> bool {
        Channel::ALL.iter().all(|&c| self.get(c).valid())
    }
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

/// Cubic Bézier through (0,0), p1, p2, (1,1): the y for a given x.
pub fn bezier(p1: Handle, p2: Handle, x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    let (x1, x2) = (p1.x.clamp(0., 1.), p2.x.clamp(0., 1.));
    let coord = |a: f32, b: f32, u: f32| {
        let v = 1. - u;
        3. * v * v * u * a + 3. * v * u * u * b + u * u * u
    };
    let slope = |a: f32, b: f32, u: f32| {
        let v = 1. - u;
        3. * v * v * a + 6. * v * u * (b - a) + 3. * u * u * (1. - b)
    };
    // Newton from a linear guess, then bisection if it misbehaves. x(u) is
    // monotonic because both control x values lie in [0, 1].
    let mut u = x;
    for _ in 0..8 {
        let error = coord(x1, x2, u) - x;
        if error.abs() < 1e-6 {
            return coord(p1.y, p2.y, u);
        }
        let d = slope(x1, x2, u);
        if d.abs() < 1e-6 {
            break;
        }
        u = (u - error / d).clamp(0., 1.);
    }
    let (mut lo, mut hi) = (0f32, 1f32);
    for _ in 0..40 {
        u = lo.midpoint(hi);
        if coord(x1, x2, u) < x {
            lo = u;
        } else {
            hi = u;
        }
    }
    coord(p1.y, p2.y, u)
}

/// Fraction of the value change at raw segment fraction `t` between keys
/// `a` and `b` for a channel. `legacy` is the original easing for Auto.
pub(crate) fn shape(a: &Node, b: &Node, channel: Channel, t: f32, legacy: f32) -> f32 {
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    let left = a.curves.get(channel);
    match left.interpolation {
        Interpolation::Auto => legacy,
        Interpolation::Linear => t,
        Interpolation::Hold => 0.,
        Interpolation::Bezier => {
            let incoming = b.curves.get(channel).incoming;
            bezier(
                left.outgoing,
                Handle {
                    x: 1. - incoming.x,
                    y: 1. - incoming.y,
                },
                t,
            )
        }
    }
}

/// Legacy motion easing from the per-key ease amounts.
pub(crate) fn ease(a: &Node, b: &Node, t: f32) -> f32 {
    t + t * (1. - t) * (b.ease * t - a.ease * (1. - t))
}

pub(crate) fn legacy_scalar(motion: f32) -> f32 {
    smoothstep(motion)
}
