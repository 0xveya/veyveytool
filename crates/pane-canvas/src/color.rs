//! Colors and gradients.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// The same with another name: GPUI keeps some colors by their hue.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hsla(Rgba);

impl Hsla {
    pub fn opacity(self, by: f32) -> Self {
        Self(self.0.opacity(by))
    }
}

impl From<Rgba> for Hsla {
    fn from(color: Rgba) -> Self {
        Self(color)
    }
}

impl From<Hsla> for Rgba {
    fn from(color: Hsla) -> Self {
        color.0
    }
}

impl Rgba {
    /// As visible as before times `by`.
    pub fn opacity(self, by: f32) -> Self {
        let a = self.a * by.clamp(0., 1.);
        Self { a, ..self }
    }
}

pub fn rgb(hex: u32) -> Rgba {
    let part = |shift: u32| ((hex >> shift) & 0xff) as f32 / 255.;
    Rgba {
        r: part(16),
        g: part(8),
        b: part(0),
        a: 1.,
    }
}

pub fn transparent_black() -> Rgba {
    Rgba::default()
}

/// Every part goes from 0 to 1, also the `hue`.
pub fn hsla(hue: f32, saturation: f32, lightness: f32, alpha: f32) -> Hsla {
    let reach = saturation * lightness.min(1. - lightness);
    let part = |at: f32| {
        let k = (at + hue * 12.) % 12.;
        lightness - reach * (k - 3.).min(9. - k).clamp(-1., 1.)
    };
    Hsla(Rgba {
        r: part(0.),
        g: part(8.),
        b: part(4.),
        a: alpha,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearColorStop {
    pub color: Rgba,
    pub at: f32,
}

pub fn linear_color_stop(color: impl Into<Rgba>, at: f32) -> LinearColorStop {
    let color = color.into();
    LinearColorStop { color, at }
}

/// What an area is filled with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Background {
    Solid(Rgba),
    /// The angle is in degrees, 0 goes up and 90 to the right.
    Gradient(f32, LinearColorStop, LinearColorStop),
}

pub fn linear_gradient(angle: f32, from: LinearColorStop, to: LinearColorStop) -> Background {
    Background::Gradient(angle, from, to)
}

impl From<Rgba> for Background {
    fn from(color: Rgba) -> Self {
        Self::Solid(color)
    }
}

impl Background {
    pub fn opacity(self, by: f32) -> Self {
        let faded = |stop: LinearColorStop| LinearColorStop {
            color: stop.color.opacity(by),
            ..stop
        };
        match self {
            Self::Solid(color) => Self::Solid(color.opacity(by)),
            Self::Gradient(angle, from, to) => Self::Gradient(angle, faded(from), faded(to)),
        }
    }

    pub fn is_visible(self) -> bool {
        match self {
            Self::Solid(color) => color.a > 0.,
            Self::Gradient(_, from, to) => from.color.a > 0. || to.color.a > 0.,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{hsla, rgb};

    #[test]
    fn hues_are_the_same_colors() {
        let near = |a: super::Hsla, b: super::Rgba| {
            let a = a.0;
            let parts = [a.r - b.r, a.g - b.g, a.b - b.b, a.a - b.a];
            parts.iter().all(|part| part.abs() < 0.003)
        };
        assert!(near(hsla(0., 0., 1., 1.), rgb(0xffffff)));
        assert!(near(hsla(0., 1., 0.5, 1.), rgb(0xff0000)));
        assert!(near(hsla(1. / 3., 1., 0.25, 1.), rgb(0x008000)));
    }
}
