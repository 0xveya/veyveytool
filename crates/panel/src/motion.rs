//! How the windows look and come in when the panel is opened, and leave again.
use crate::arrange::Area;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Entrance {
    /// From the left and right edge of the game.
    #[default]
    Slide,
    /// From above, a bit too far, and back.
    Drop,
    /// Each grows where it is.
    Pop,
    /// All of them grow from the middle of the game.
    Zoom,
    /// The titles, then the rows from top to bottom.
    Unfold,
    Fade,
    Off,
}

impl Entrance {
    pub const ALL: [Self; 7] = [
        Self::Slide,
        Self::Drop,
        Self::Pop,
        Self::Zoom,
        Self::Unfold,
        Self::Fade,
        Self::Off,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Slide => "Slide in",
            Self::Drop => "Drop",
            Self::Pop => "Pop",
            Self::Zoom => "Zoom",
            Self::Unfold => "Unfold",
            Self::Fade => "Fade",
            Self::Off => "Off",
        }
    }

    /// Seconds for one window, and between the start of two.
    fn seconds(self) -> [f32; 2] {
        match self {
            Self::Slide => [0.34, 0.035],
            Self::Drop => [0.36, 0.045],
            Self::Pop => [0.24, 0.035],
            Self::Zoom => [0.22, 0.],
            Self::Unfold => [0.32, 0.03],
            Self::Fade => [0.18, 0.],
            Self::Off => [0., 0.],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Speed {
    Slow,
    #[default]
    Normal,
    Fast,
}

impl Speed {
    pub const ALL: [Self; 3] = [Self::Slow, Self::Normal, Self::Fast];

    pub fn label(self) -> &'static str {
        match self {
            Self::Slow => "Slow",
            Self::Normal => "Normal",
            Self::Fast => "Fast",
        }
    }

    fn times(self) -> f32 {
        match self {
            Self::Slow => 1.8,
            Self::Normal => 1.,
            Self::Fast => 0.6,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Motion {
    pub entrance: Entrance,
    pub speed: Speed,
    /// Darken the game behind the windows.
    pub dims: bool,
    /// Outlines that go through all colors.
    pub rainbow: bool,
}

/// More windows than this don't take longer.
const LAST: usize = 7;
/// Nobody waits for a panel to go away.
const LEAVES: f32 = 1.6;

impl Motion {
    /// Seconds until so many windows are there.
    fn length(self, windows: usize) -> f32 {
        let [one, between] = self.entrance.seconds();
        one + between * windows.saturating_sub(1).min(LAST) as f32
    }

    /// How much of the panel is there, from 0 to 1, after `seconds` more. It
    /// can turn around at any time.
    pub fn go(self, shown: f32, is_open: bool, seconds: f32, windows: usize) -> f32 {
        let length = self.length(windows) * self.speed.times();
        let to = if is_open { 1. } else { 0. };
        if length <= 0. {
            return to;
        }
        let step = seconds / length;
        let shown = if is_open {
            shown + step
        } else {
            shown - step * LEAVES
        };
        shown.clamp(0., 1.)
    }

    /// How a window looks then. It's the `at`th from the left.
    pub(crate) fn look(
        self,
        shown: f32,
        at: usize,
        windows: usize,
        whole: Area,
        display: [f32; 2],
    ) -> Look {
        let [one, between] = self.entrance.seconds();
        if shown >= 1. || one <= 0. {
            return Look::default();
        }
        let since = shown * self.length(windows) - between * at.min(LAST) as f32;
        let part = (since / one).clamp(0., 1.);
        let eased = slows_down(part);
        let there = Look::default();
        match self.entrance {
            Entrance::Slide => {
                let is_left = whole.middle()[0] < display[0] / 2.;
                let outside = if is_left {
                    -whole.max[0]
                } else {
                    display[0] - whole.min[0]
                };
                Look {
                    by: [outside * (1. - eased), 0.],
                    ..there
                }
            }
            Entrance::Drop => Look {
                by: [0., -whole.max[1] * (1. - swings(part))],
                ..there
            },
            Entrance::Pop => Look {
                around: whole.middle(),
                scale: 0.75 + 0.25 * swings(part),
                alpha: eased,
                ..there
            },
            Entrance::Zoom => Look {
                around: display.map(|size| size / 2.),
                scale: 0.8 + 0.2 * eased,
                alpha: eased,
                ..there
            },
            Entrance::Unfold => Look {
                alpha: (part * 4.).min(1.),
                unfolded: slows_down(((part - 0.15) / 0.85).max(0.)),
                ..there
            },
            Entrance::Fade => Look {
                alpha: part,
                ..there
            },
            Entrance::Off => there,
        }
    }
}

fn slows_down(part: f32) -> f32 {
    1. - (1. - part).powi(4)
}

/// Goes a bit too far before it gets there.
fn swings(part: f32) -> f32 {
    const FAR: f32 = 1.1;
    let left = part - 1.;
    1. + (FAR + 1.) * left.powi(3) + FAR * left.powi(2)
}

/// A window on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub around: [f32; 2],
    pub scale: f32,
    pub by: [f32; 2],
    pub alpha: f32,
    /// How much of what's below the title.
    pub unfolded: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            around: [0.; 2],
            scale: 1.,
            by: [0.; 2],
            alpha: 1.,
            unfolded: 1.,
        }
    }
}

impl Look {
    pub fn area(&self, area: Area) -> Area {
        let to = |at: [f32; 2]| {
            [0, 1].map(|axis| {
                let around = self.around[axis];
                around + (at[axis] - around) * self.scale + self.by[axis]
            })
        };
        Area {
            min: to(area.min),
            max: to(area.max),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: [f32; 2] = [1920., 1080.];

    #[test]
    fn it_gets_there_and_turns_around_wherever_it_is() {
        for entrance in Entrance::ALL {
            for speed in Speed::ALL {
                let motion = Motion {
                    entrance,
                    speed,
                    dims: true,
                    rainbow: false,
                };
                let half = motion.go(0., true, motion.length(6) * speed.times() / 2., 6);
                let is_off = entrance == Entrance::Off;
                assert_eq!(half, if is_off { 1. } else { 0.5 }, "{entrance:?}");
                assert_eq!(motion.go(half, true, 1., 6), 1.);
                assert!(motion.go(half, false, 0.01, 6) < half);
                assert_eq!(motion.go(half, false, 1., 6), 0.);
                // However many there are, nobody waits for long.
                assert_eq!(motion.go(0., true, 1.3, 500), 1.);
            }
        }
    }

    #[test]
    fn every_window_ends_where_it_belongs() {
        let left = Area::new(24., 40., 300., 700.);
        let right = Area::new(1500., 40., 300., 700.);
        for entrance in Entrance::ALL {
            let motion = Motion {
                entrance,
                ..Default::default()
            };
            for (at, whole) in [(0, left), (5, right)] {
                let look = |shown| motion.look(shown, at, 6, whole, HD);
                assert_eq!(look(1.), Look::default());
                if entrance == Entrance::Off {
                    continue;
                }
                // It comes from outside or from nothing, without a jump at the end.
                let start = look(0.);
                let area = start.area(whole);
                let is_outside =
                    area.max[0] < 0.1 || area.min[0] > HD[0] - 0.1 || area.max[1] < 0.1;
                assert!(start.alpha == 0. || is_outside, "{entrance:?}: {start:?}");
                let last = look(0.999).area(whole);
                assert!((last.min[0] - whole.min[0]).abs() < 1., "{entrance:?}");
                assert!((last.min[1] - whole.min[1]).abs() < 1., "{entrance:?}");
            }
        }
    }

    #[test]
    fn one_after_another() {
        let motion = Motion::default();
        let whole = Area::new(24., 40., 300., 700.);
        let by = |at| motion.look(0.2, at, 6, whole, HD).by[0];
        assert!(by(0) > by(2) && by(2) > by(5));
    }
}
