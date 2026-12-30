//! Lengths, points and rectangles, in pixels before the display's scale.
use std::ops::{Add, AddAssign, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Pixels(pub f32);

pub const fn px(pixels: f32) -> Pixels {
    Pixels(pixels)
}

impl From<Pixels> for f32 {
    fn from(pixels: Pixels) -> Self {
        pixels.0
    }
}

impl Neg for Pixels {
    type Output = Self;

    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl Add for Pixels {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }
}

impl AddAssign for Pixels {
    fn add_assign(&mut self, other: Self) {
        self.0 += other.0;
    }
}

impl Sub for Pixels {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self(self.0 - other.0)
    }
}

impl Mul<f32> for Pixels {
    type Output = Self;

    fn mul(self, by: f32) -> Self {
        Self(self.0 * by)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point<T> {
    pub x: T,
    pub y: T,
}

pub const fn point<T>(x: T, y: T) -> Point<T> {
    Point { x, y }
}

impl Add for Point<Pixels> {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        point(self.x + other.x, self.y + other.y)
    }
}

impl Sub for Point<Pixels> {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        point(self.x - other.x, self.y - other.y)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size<T> {
    pub width: T,
    pub height: T,
}

pub const fn size<T>(width: T, height: T) -> Size<T> {
    Size { width, height }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds<T> {
    pub origin: Point<T>,
    pub size: Size<T>,
}

/// One of several displays, which nothing here can tell apart.
#[derive(Clone, Copy, Debug)]
pub enum Display {}

impl Bounds<Pixels> {
    /// In the middle of the display, which the desktop sees to itself.
    /// Every desktop puts new windows where it wants them, so this only says how
    /// large it should be. GPUI wants to know the display and the app.
    pub fn centered<C>(_display: Option<Display>, size: Size<Pixels>, _cx: &C) -> Self {
        let origin = Point::default();
        Self { origin, size }
    }

    pub fn device(self, scale: f32) -> Rect {
        let (x, y) = (self.origin.x.0, self.origin.y.0);
        let (right, bottom) = (x + self.size.width.0, y + self.size.height.0);
        Rect::new(x * scale, y * scale, right * scale, bottom * scale)
    }
}

/// Half goes toward zero, so that two edges at one place stay together.
pub fn snap(value: f32) -> f32 {
    let whole = value.trunc();
    if (value - whole).abs() > 0.5 {
        whole + value.signum()
    } else {
        whole
    }
}

/// A rectangle of the picture, in its own pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(self) -> f32 {
        self.right - self.left
    }

    pub fn height(self) -> f32 {
        self.bottom - self.top
    }

    pub fn is_empty(self) -> bool {
        !(self.left < self.right && self.top < self.bottom)
    }

    pub fn within(self, other: Self) -> Self {
        Self::new(
            self.left.max(other.left),
            self.top.max(other.top),
            self.right.min(other.right),
            self.bottom.min(other.bottom),
        )
    }

    pub fn moved(self, x: f32, y: f32) -> Self {
        Self::new(self.left + x, self.top + y, self.right + x, self.bottom + y)
    }

    /// Larger by `by` on every side.
    pub fn grown(self, by: f32) -> Self {
        Self::new(
            self.left - by,
            self.top - by,
            self.right + by,
            self.bottom + by,
        )
    }

    pub fn scaled(self, by: f32) -> Self {
        let at = |value| value * by;
        Self::new(at(self.left), at(self.top), at(self.right), at(self.bottom))
    }

    /// With every edge between two pixels.
    pub fn snapped(self) -> Self {
        let (left, top) = (snap(self.left), snap(self.top));
        Self::new(left, top, snap(self.right), snap(self.bottom))
    }

    /// All pixels it touches.
    pub fn covered(self) -> Self {
        let (left, top) = (self.left.floor(), self.top.floor());
        Self::new(left, top, self.right.ceil(), self.bottom.ceil())
    }

    pub fn contains(self, (x, y): (f32, f32)) -> bool {
        self.left <= x && x < self.right && self.top <= y && y < self.bottom
    }

    pub fn bounds(self, scale: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(self.left / scale), px(self.top / scale)),
            size: size(px(self.width() / scale), px(self.height() / scale)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Rect, snap};

    #[test]
    fn half_a_pixel_goes_toward_zero() {
        assert_eq!(
            [0.5, 1.5, 1.6, -0.5, -1.6].map(snap),
            [0., 1., 2., -0., -2.]
        );
    }

    #[test]
    fn rectangles_that_do_not_meet_share_nothing() {
        let (a, b) = (Rect::new(0., 0., 4., 4.), Rect::new(6., 0., 9., 4.));
        assert!(a.within(b).is_empty());
        assert_eq!(a.within(Rect::new(1., 2., 9., 3.)).height(), 1.);
    }
}
