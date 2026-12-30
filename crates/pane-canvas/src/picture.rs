//! A frame as a list of shapes, and how they become pixels.
//!
//! Everything is worked out like in GPUI's shaders, so that a window looks the
//! same as with GPUI.
use crate::color::{Background, LinearColorStop, Rgba};
use crate::geometry::Rect;
use crate::image::Image;
use crate::path::{self, Edge};
use std::f32::consts::{PI, SQRT_2};
use std::rc::Rc;
use std::sync::Arc;

/// A glyph as the display shows it.
#[derive(Debug, Default, PartialEq)]
pub struct Mask {
    /// From where it is written to its left and upper edge.
    pub left: i32,
    pub top: i32,
    pub width: usize,
    /// How much of the red, green and blue part of each pixel it covers.
    pub covered: Vec<[u8; 3]>,
    /// A glyph with colors of its own has those instead, the last being alpha.
    pub colors: Vec<[u8; 4]>,
}

impl Mask {
    pub fn height(&self) -> usize {
        self.covered.len().max(self.colors.len()) / self.width.max(1)
    }
}

#[derive(Clone, Debug)]
pub enum Shape {
    Quad {
        rect: Rect,
        radius: f32,
        background: Background,
    },
    Border {
        rect: Rect,
        radius: f32,
        width: f32,
        color: Rgba,
    },
    Shadow(Blurred, Rgba),
    Image {
        rect: Rect,
        radius: f32,
        image: Arc<Image>,
        is_gray: bool,
        opacity: f32,
    },
    Path(Vec<Edge>, Rgba),
    Glyph {
        mask: Rc<Mask>,
        /// Left and top.
        at: (i32, i32),
        color: Rgba,
    },
}

impl PartialEq for Shape {
    /// Two copies of an image don't count as the same.
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Quad {
                    rect: a,
                    radius: b,
                    background: c,
                },
                Self::Quad {
                    rect: x,
                    radius: y,
                    background: z,
                },
            ) => (a, b, c) == (x, y, z),
            (
                Self::Border {
                    rect: a,
                    radius: b,
                    width: c,
                    color: d,
                },
                Self::Border {
                    rect: w,
                    radius: x,
                    width: y,
                    color: z,
                },
            ) => (a, b, c, d) == (w, x, y, z),
            (Self::Shadow(a, b), Self::Shadow(x, y)) => {
                (a.rect, a.radius, a.sigma, b) == (x.rect, x.radius, x.sigma, y)
            }
            (
                Self::Image {
                    rect: a,
                    radius: b,
                    image: c,
                    is_gray: d,
                    opacity: e,
                },
                Self::Image {
                    rect: v,
                    radius: w,
                    image: x,
                    is_gray: y,
                    opacity: z,
                },
            ) => (a, b, d, e) == (v, w, y, z) && Arc::ptr_eq(c, x),
            (Self::Path(a, b), Self::Path(x, y)) => (a, b) == (x, y),
            (
                Self::Glyph {
                    mask: a,
                    at: b,
                    color: c,
                },
                Self::Glyph {
                    mask: x,
                    at: y,
                    color: z,
                },
            ) => (b, c) == (y, z) && Rc::ptr_eq(a, x),
            _ => false,
        }
    }
}

/// A shape and the pixels it may change.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub area: Rect,
    pub shape: Shape,
}

impl Item {
    /// `None` if nothing of it shows inside of `mask`.
    pub fn new(shape: Shape, mask: Rect) -> Option<Self> {
        let area = match &shape {
            Shape::Quad {
                rect, background, ..
            } => {
                if !background.is_visible() {
                    return None;
                }
                *rect
            }
            Shape::Border { rect, color, .. } if color.a > 0. => *rect,
            Shape::Image { rect, opacity, .. } if *opacity > 0. => *rect,
            Shape::Shadow(blurred, color) if color.a > 0. => blurred.visible(color.a),
            Shape::Path(edges, color) if color.a > 0. => path::area(edges),
            Shape::Glyph { mask, at, color } if color.a > 0. => {
                let (left, top) = (at.0 as f32, at.1 as f32);
                Rect::new(
                    left,
                    top,
                    left + mask.width as f32,
                    top + mask.height() as f32,
                )
            }
            _ => return None,
        };
        let area = area.within(mask.covered()).covered();
        (!area.is_empty()).then_some(Self { area, shape })
    }
}

/// A rectangle with round corners after a Gaussian blur, by Raph Levien's
/// approximation: <https://raphlinus.github.io/graphics/2020/04/21/blurred-rounded-rects.html>
#[derive(Clone, Copy, Debug)]
pub struct Blurred {
    rect: Rect,
    radius: f32,
    sigma: f32,
    half: (f32, f32),
    per_blur: f32,
    shortest: f32,
    corner: f32,
    exponent: f32,
    strength: f32,
}

fn erf7(at: f32) -> f32 {
    let x = at.clamp(-10., 10.) * std::f32::consts::FRAC_2_SQRT_PI;
    let xx = x * x;
    let y = x + (0.24295 + (0.03395 + 0.0104 * xx) * xx) * (x * xx);
    y / (1. + y * y).sqrt()
}

impl Blurred {
    pub fn new(rect: Rect, radius: f32, sigma: f32) -> Self {
        let (width, height) = (rect.width(), rect.height());
        let blur = (sigma * SQRT_2).max(1e-6);
        let per_blur = 1. / blur;
        let shortest = width.min(height);
        let at_most = shortest / 2.;
        let r0 = radius.hypot(1.15 * blur).min(at_most);
        let corner = radius.hypot(2. * blur).min(at_most);
        let tail = |length: f32| (-(length * per_blur / 2.).powi(2)).exp();
        let delta = 1.25 * blur * (tail(width) - tail(height));
        let (width, height) = (width + delta.min(0.), height - delta.max(0.));
        let peak = per_blur * 0.5 * (width.max(height) - 0.5 * radius);
        Self {
            rect,
            radius,
            sigma,
            half: (width / 2., height / 2.),
            per_blur,
            shortest,
            corner,
            exponent: 2. * corner / r0,
            strength: 0.5 * erf7(peak),
        }
    }

    /// At this distance from the middle.
    fn at(&self, x: f32, y: f32) -> f32 {
        if self.sigma == 0. {
            let half = (self.rect.width() / 2., self.rect.height() / 2.);
            let corner = (x.abs() - half.0, y.abs() - half.1);
            return (0.5 - distance(corner, self.radius)).clamp(0., 1.);
        }
        let x = x.abs() - (self.half.0 - self.corner);
        let y = y.abs() - (self.half.1 - self.corner);
        let (outside_x, outside_y) = (x.max(0.), y.max(0.));
        let outside = if outside_x > 0. && outside_y > 0. {
            let sum = outside_x.powf(self.exponent) + outside_y.powf(self.exponent);
            sum.powf(1. / self.exponent)
        } else {
            outside_x + outside_y
        };
        let distance = outside + x.max(y).min(0.) - self.corner;
        let far = erf7(self.per_blur * (self.shortest + distance));
        self.strength * (far - erf7(self.per_blur * distance))
    }

    fn middle(&self) -> (f32, f32) {
        let Rect { left, top, .. } = self.rect;
        let (width, height) = (self.rect.width(), self.rect.height());
        (left + width / 2., top + height / 2.)
    }

    /// Where it changes any color by more than rounding, in a color this
    /// opaque. It is strongest on the lines through its middle.
    fn visible(&self, alpha: f32) -> Rect {
        let reach = |length: f32, at: &dyn Fn(f32) -> f32| {
            let mut reach = length / 2. + 3. * self.sigma;
            while reach > 0. && at(reach - 1.) * alpha < FAINTEST {
                reach -= 1.;
            }
            reach
        };
        let x = reach(self.rect.width(), &|x| self.at(x, 0.));
        let y = reach(self.rect.height(), &|y| self.at(0., y));
        let middle = self.middle();
        Rect::new(middle.0 - x, middle.1 - y, middle.0 + x, middle.1 + y).covered()
    }
}

/// Less than this is rounded away.
const FAINTEST: f32 = 0.5 / 255.;

/// How far a point is outside of a rectangle with round corners. `corner` is
/// how far it is from the nearest one, both ways.
fn distance(corner: (f32, f32), radius: f32) -> f32 {
    let (x, y) = (corner.0 + radius, corner.1 + radius);
    x.max(0.).hypot(y.max(0.)) + x.max(y).min(0.) - radius
}

/// Red, green and blue, from 0 to 255.
type Parts = [f32; 3];

fn parts(color: Rgba) -> Parts {
    [color.r * 255., color.g * 255., color.b * 255.]
}

/// The pixels of a window, as `0x00RRGGBB`.
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
    /// Whether the parts of a pixel go from blue to red.
    is_bgr: bool,
    items: Vec<Item>,
}

/// Changes are looked for in squares this large.
const TILE: usize = 32;

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width * height],
            is_bgr: false,
            items: Vec::new(),
        }
    }

    /// Starts over if the display isn't as it was.
    pub fn fit(&mut self, (width, height): (usize, usize), is_bgr: bool) {
        if (width, height, is_bgr) != (self.width, self.height, self.is_bgr) {
            *self = Self {
                is_bgr,
                ..Self::new(width, height)
            };
        }
    }

    /// Draws `items`, the later ones on top, and returns where something may
    /// have changed since the last time.
    pub fn draw(&mut self, items: Vec<Item>) -> Vec<Rect> {
        let changed = self.changed(&items);
        for area in &changed {
            for y in area.top as usize..area.bottom as usize {
                let row = y * self.width;
                self.pixels[row + area.left as usize..row + area.right as usize].fill(0);
            }
            for item in &items {
                let area = item.area.within(*area);
                if !area.is_empty() {
                    self.paint(&item.shape, area);
                }
            }
        }
        self.items = items;
        changed
    }

    fn changed(&self, items: &[Item]) -> Vec<Rect> {
        let columns = self.width.div_ceil(TILE);
        let mut tiles = vec![false; columns * self.height.div_ceil(TILE)];
        let mut mark = |area: Rect| {
            let area = area.within(Rect::new(0., 0., self.width as f32, self.height as f32));
            if area.is_empty() {
                return;
            }
            for y in area.top as usize / TILE..(area.bottom as usize).div_ceil(TILE) {
                for x in area.left as usize / TILE..(area.right as usize).div_ceil(TILE) {
                    tiles[y * columns + x] = true;
                }
            }
        };
        // What comes and goes is mostly at one place in the list.
        let same = |(a, b): &(&Item, &Item)| a == b;
        let start = self.items.iter().zip(items).take_while(same).count();
        let (old, new) = (&self.items[start..], &items[start..]);
        let end = old.iter().rev().zip(new.iter().rev());
        let end = end.take_while(same).count();
        let (old, new) = (&old[..old.len() - end], &new[..new.len() - end]);
        for index in 0..old.len().max(new.len()) {
            let (old, new) = (old.get(index), new.get(index));
            if old != new {
                old.into_iter().chain(new).for_each(|item| mark(item.area));
            }
        }
        if self.items.is_empty() {
            tiles.fill(true);
        }
        let mut areas = Vec::new();
        for (row, tiles) in tiles.chunks(columns.max(1)).enumerate() {
            let mut x = 0;
            while x < columns {
                let run = tiles[x..].iter().take_while(|changed| **changed).count();
                if run > 0 {
                    let (left, top) = (x * TILE, row * TILE);
                    let right = (left + run * TILE).min(self.width);
                    let bottom = (top + TILE).min(self.height);
                    let edges = [left, top, right, bottom].map(|edge| edge as f32);
                    areas.push(Rect::new(edges[0], edges[1], edges[2], edges[3]));
                }
                x += run + 1;
            }
        }
        areas
    }

    fn paint(&mut self, shape: &Shape, area: Rect) {
        let mut line = vec![0f32; area.width() as usize];
        let left = area.left as usize;
        let mut points = Points::default();
        for y in area.top as usize..area.bottom as usize {
            let row = y * self.width + left;
            let pixels = &mut self.pixels[row..row + line.len()];
            // The middle of the first pixel.
            let at = (area.left + 0.5, y as f32 + 0.5);
            match shape {
                Shape::Quad {
                    rect,
                    radius,
                    background: Background::Solid(color),
                } => {
                    corners(&mut line, at, *rect, *radius, color.a);
                    blend(pixels, &line, parts(*color));
                }
                Shape::Quad {
                    rect,
                    radius,
                    background: Background::Gradient(angle, from, to),
                } => {
                    corners(&mut line, at, *rect, *radius, 1.);
                    gradient(pixels, &line, at, *rect, (*angle, from, to));
                }
                Shape::Border {
                    rect,
                    radius,
                    width,
                    color,
                } => {
                    border(&mut line, at, *rect, (*radius, *width), color.a);
                    blend(pixels, &line, parts(*color));
                }
                Shape::Shadow(blurred, color) => {
                    shadow(&mut line, at, blurred, color.a, &mut points);
                    blend(pixels, &line, parts(*color));
                }
                Shape::Image {
                    rect,
                    radius,
                    image,
                    is_gray,
                    opacity,
                } => {
                    corners(&mut line, at, *rect, *radius, *opacity);
                    picture(pixels, &line, at, *rect, (image, *is_gray));
                }
                Shape::Path(edges, color) => {
                    for (x, covered) in line.iter_mut().enumerate() {
                        let at = (at.0 + x as f32, at.1);
                        *covered = path::coverage(edges, at) * color.a;
                    }
                    blend(pixels, &line, parts(*color));
                }
                Shape::Glyph {
                    mask,
                    at: place,
                    color,
                } => {
                    let start = (y as i32 - place.1) as usize * mask.width;
                    let start = start + (left as i32 - place.0) as usize;
                    if mask.colors.is_empty() {
                        glyph(pixels, &mask.covered[start..], self.is_bgr, *color);
                    } else {
                        for (pixel, color_of) in pixels.iter_mut().zip(&mask.colors[start..]) {
                            let [r, g, b, a] = color_of.map(f32::from);
                            mix(pixel, [r, g, b], [a / 255. * color.a; 3]);
                        }
                    }
                }
            }
        }
    }
}

/// Everything that moves is drawn anew for every frame, so this is in whole
/// numbers: 1/256 for colors and 1/32768 for `alpha`.
#[inline]
fn mix(pixel: &mut u32, color: Parts, alpha: [f32; 3]) {
    let mut mixed = 0;
    for ((shift, color), alpha) in [16, 8, 0].into_iter().zip(color).zip(alpha) {
        let below = (*pixel >> shift & 0xff) as i32;
        let more = (color * 256.) as i32 - (below << 8);
        let part = (below << 8) + ((more * (alpha * 32768.) as i32) >> 15);
        mixed |= (((part + 128) >> 8) << shift) as u32;
    }
    *pixel = mixed;
}

fn blend(pixels: &mut [u32], line: &[f32], color: Parts) {
    let mut opaque = 0;
    mix(&mut opaque, color, [1.; 3]);
    for (pixel, alpha) in pixels.iter_mut().zip(line) {
        if *alpha >= 1. {
            *pixel = opaque;
        } else if *alpha > 0. {
            mix(pixel, color, [*alpha; 3]);
        }
    }
}

/// How much of each pixel a filled rectangle covers, times `alpha`. Its edges
/// are between pixels, so that only its corners are soft.
fn corners(line: &mut [f32], (x, y): (f32, f32), rect: Rect, radius: f32, alpha: f32) {
    line.fill(alpha);
    let from_edge = (y - rect.top).min(rect.bottom - y);
    if from_edge >= radius {
        return;
    }
    let soften = |index: usize, value: &mut f32| {
        let x = x + index as f32;
        let from_side = (x - rect.left).min(rect.right - x);
        if from_side < radius {
            let distance = distance((-from_side, -from_edge), radius);
            *value *= (0.5 - distance).clamp(0., 1.);
        }
    };
    for (index, value) in line.iter_mut().enumerate() {
        soften(index, value);
    }
}

fn border(
    line: &mut [f32],
    (x, y): (f32, f32),
    rect: Rect,
    (radius, width): (f32, f32),
    alpha: f32,
) {
    let from_edge = (y - rect.top).min(rect.bottom - y);
    for (index, value) in line.iter_mut().enumerate() {
        let x = x + index as f32;
        let from_side = (x - rect.left).min(rect.right - x);
        let is_in_corner = from_side <= radius && from_edge <= radius;
        let nearest = from_side.min(from_edge);
        if !is_in_corner && nearest > width + 0.5 {
            *value = 0.;
            continue;
        }
        let outer = distance((-from_side, -from_edge), radius);
        let inner = if from_side >= radius || from_edge >= radius {
            nearest - width
        } else if from_side < width || from_edge < width {
            -1.
        } else {
            -(outer + width)
        };
        *value = alpha * (0.5 - inner).clamp(0., 1.) * (0.5 - outer).clamp(0., 1.);
    }
}

/// Points of a blur above and below a line of pixels, kept for the next line.
#[derive(Default)]
struct Points {
    row: Option<i32>,
    above: Vec<f32>,
    below: Vec<f32>,
}

/// A blur is so smooth that a few points of it are enough, with straight lines
/// in between.
fn shadow(
    line: &mut [f32],
    (x, y): (f32, f32),
    blurred: &Blurred,
    alpha: f32,
    points: &mut Points,
) {
    let middle = blurred.middle();
    let step = (blurred.sigma / 8.).floor().max(1.);
    if step == 1. {
        for (index, value) in line.iter_mut().enumerate() {
            *value = alpha * blurred.at(x + index as f32 - middle.0, y - middle.1);
        }
        return;
    }
    let (row, first) = ((y / step).floor() as i32, (x / step).floor() as i32);
    let last = ((x + line.len() as f32) / step).floor() as i32 + 1;
    if points.row != Some(row) {
        let points_of = |row: i32| {
            let y = row as f32 * step - middle.1;
            let across = (first..=last).map(|column| column as f32 * step - middle.0);
            across.map(|x| alpha * blurred.at(x, y)).collect()
        };
        points.above = if points.row == Some(row - 1) {
            std::mem::take(&mut points.below)
        } else {
            points_of(row)
        };
        points.below = points_of(row + 1);
        points.row = Some(row);
    }
    let down = y / step - row as f32;
    let mut across = points.above.iter().zip(&points.below);
    let mut next = || {
        let (above, below) = across.next().expect("one more than there are gaps");
        above + (below - above) * down
    };
    let (mut from, mut to) = (next(), next());
    // Between the two.
    let mut at = x / step - first as f32;
    for value in line {
        if at >= 1. {
            at -= 1.;
            (from, to) = (to, next());
        }
        *value = from + (to - from) * at;
        at += 1. / step;
    }
}

/// GPUI takes colors for linear light when it mixes those of a gradient.
fn to_srgb(linear: f32) -> f32 {
    if linear < 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1. / 2.4) - 0.055
    }
}

fn to_linear(srgb: f32) -> f32 {
    if srgb < 0.04045 {
        srgb / 12.92
    } else {
        ((srgb + 0.055) / 1.055).powf(2.4)
    }
}

/// From -1 to 1, a different one for each of 4 × 4 pixels, so that no steps
/// show in a gradient.
fn dither(x: u32, y: u32) -> f32 {
    let z = x ^ y;
    let threshold = (z & 1) << 3 | (y & 1) << 2 | z & 2 | (y & 2) >> 1;
    (threshold as f32 + 0.5) / 8. - 1.
}

fn gradient(
    pixels: &mut [u32],
    line: &[f32],
    (x, y): (f32, f32),
    rect: Rect,
    (angle, from, to): (f32, &LinearColorStop, &LinearColorStop),
) {
    let (width, height) = (rect.width(), rect.height());
    let (sin, cos) = ((angle % 360. - 90.) * PI / 180.).sin_cos();
    let (dx, dy) = if width > height {
        (cos, sin * height / width)
    } else {
        (cos * width / height, sin)
    };
    let extent = if dx.abs() > dy.abs() { width } else { height };
    let along = 1. / (dx.hypot(dy) * extent * (to.at - from.at));
    let offset = (0.5 - from.at) / (to.at - from.at);
    let middle = ((rect.left + rect.right) / 2., (rect.top + rect.bottom) / 2.);
    let ends = [from.color, to.color].map(|c| [to_srgb(c.r), to_srgb(c.g), to_srgb(c.b), c.a]);
    let is_one_color = ends[0][..3] == ends[1][..3];
    for (index, (pixel, covered)) in pixels.iter_mut().zip(line).enumerate() {
        let x = x + index as f32;
        let at = ((x - middle.0) * dx + (y - middle.1) * dy) * along + offset;
        let at = at.clamp(0., 1.);
        let dither = dither(x as u32, y as u32);
        let part = |index: usize| ends[0][index] + (ends[1][index] - ends[0][index]) * at;
        let color = if is_one_color {
            [from.color.r, from.color.g, from.color.b]
        } else {
            [0, 1, 2].map(|index| to_linear(part(index)))
        };
        let color = color.map(|part| (part * 255. + dither).clamp(0., 255.));
        let alpha = (part(3) + dither * 1.5 / 255.).clamp(0., 1.);
        mix(pixel, color, [alpha * covered; 3]);
    }
}

/// `image` stretched over `rect`.
fn picture(
    pixels: &mut [u32],
    line: &[f32],
    (x, y): (f32, f32),
    rect: Rect,
    (image, is_gray): (&Image, bool),
) {
    let (width, height) = (image.width, image.height);
    if width == 0 {
        return;
    }
    // Two neighbors and how far it is from the first to the second.
    let between = |at: f32, length: usize| {
        let at = (at * length as f32 - 0.5).clamp(0., (length - 1) as f32);
        let first = at as usize;
        (first, (first + 1).min(length - 1), at - at.floor())
    };
    let (top, bottom, down) = between((y - rect.top) / rect.height(), height);
    let row = |y: usize| &image.pixels[y * width..(y + 1) * width];
    let (top, bottom) = (row(top), row(bottom));
    for (index, (pixel, alpha)) in pixels.iter_mut().zip(line).enumerate() {
        let at = (x + index as f32 - rect.left) / rect.width();
        let (left, right, over) = between(at, width);
        let corners = [top[left], top[right], bottom[left], bottom[right]];
        let shares = [
            (1. - over) * (1. - down),
            over * (1. - down),
            (1. - over) * down,
            over * down,
        ];
        let mut color = [0f32; 4];
        for (corner, share) in corners.iter().zip(shares) {
            for (part, value) in color.iter_mut().zip(corner) {
                *part += f32::from(*value) * share;
            }
        }
        let [r, g, b, a] = color;
        let color = if is_gray {
            [0.2126 * r + 0.7152 * g + 0.0722 * b; 3]
        } else {
            [r, g, b]
        };
        mix(pixel, color, [a / 255. * alpha; 3]);
    }
}

/// Makes thin letters stronger, the more the darker they are, as DirectWrite
/// does. The numbers are those for a gamma of 1.8.
fn glyph(pixels: &mut [u32], covered: &[[u8; 3]], is_bgr: bool, color: Rgba) {
    const CONTRAST: f32 = 0.5;
    const NARROW: f32 = 65536. / (255. * 255.);
    const WIDE: f32 = 256. / 255.;
    const RATIOS: [f32; 4] = [
        0.1469 * NARROW,
        -0.8911 * WIDE,
        1.4644 * NARROW,
        -0.3234 * WIDE,
    ];
    let brightness = 0.30 * color.r + 0.59 * color.g + 0.11 * color.b;
    let contrast = CONTRAST * (4. * (0.75 - brightness)).clamp(0., 1.);
    let own = [color.r, color.g, color.b];
    let parts = parts(color);
    for (pixel, covered) in pixels.iter_mut().zip(covered) {
        if *covered == [0; 3] {
            continue;
        }
        let alpha = [0, 1, 2].map(|index| {
            let part = if is_bgr { 2 - index } else { index };
            let a = f32::from(covered[part]) / 255.;
            let a = a * (contrast + 1.) / (a * contrast + 1.);
            let steep = RATIOS[0] * own[index] + RATIOS[1];
            let correction = steep * a + RATIOS[2] * own[index] + RATIOS[3];
            color.a * (a + a * (1. - a) * correction)
        });
        mix(pixel, parts, alpha);
    }
}

#[cfg(test)]
mod tests {
    use super::{Blurred, Canvas, Item, Mask, Points, Shape, shadow};
    use crate::color::{Background, rgb};
    use crate::geometry::Rect;
    use std::rc::Rc;

    const ALL: Rect = Rect::new(0., 0., 100., 80.);

    fn quad(rect: Rect, radius: f32, hex: u32) -> Item {
        let background = Background::Solid(rgb(hex));
        let shape = Shape::Quad {
            rect,
            radius,
            background,
        };
        Item::new(shape, ALL).unwrap()
    }

    fn at(canvas: &Canvas, x: usize, y: usize) -> u32 {
        canvas.pixels[y * canvas.width + x]
    }

    #[test]
    fn later_shapes_cover_earlier_ones_and_round_corners_show_what_is_below() {
        let mut canvas = Canvas::new(100, 80);
        let back = quad(ALL, 0., 0x102030);
        let front = quad(Rect::new(10., 10., 50., 50.), 12., 0xf69ac0);
        canvas.draw(vec![back, front]);
        assert_eq!(at(&canvas, 30, 30), 0xf69ac0);
        assert_eq!(at(&canvas, 10, 10), 0x102030);
        assert_eq!(at(&canvas, 10, 30), 0xf69ac0);
        assert_eq!(at(&canvas, 9, 30), 0x102030);
    }

    #[test]
    fn a_partly_drawn_frame_equals_a_whole_one() {
        let glow = |y: f32| {
            let blurred = Blurred::new(Rect::new(30., y, 60., y + 30.), 8., 20.);
            Item::new(Shape::Shadow(blurred, rgb(0xf69ac0).opacity(0.3)), ALL).unwrap()
        };
        let frame = |y: f32| {
            vec![
                quad(ALL, 0., 0x09090b),
                glow(y),
                quad(
                    Rect::new(30., y.floor(), 60., y.floor() + 30.),
                    8.,
                    0x62d5dc,
                ),
            ]
        };
        let mut moved = Canvas::new(100, 80);
        for step in 0..9 {
            moved.draw(frame(20. + 0.7 * step as f32));
        }
        let mut whole = Canvas::new(100, 80);
        whole.draw(frame(20. + 0.7 * 8.));
        assert!(moved.pixels == whole.pixels);
        assert!(moved.draw(frame(20. + 0.7 * 8.)).is_empty());
    }

    #[test]
    fn a_wide_blur_is_close_to_the_exact_one() {
        let blurred = Blurred::new(Rect::new(150., 100., 282., 232.), 30., 70.);
        let middle = blurred.middle();
        let mut points = Points::default();
        for y in 0..360 {
            let y = y as f32 + 0.5;
            let mut line = [0.; 440];
            shadow(&mut line, (0.5, y), &blurred, 0.28, &mut points);
            for (x, value) in line.iter().enumerate() {
                let exact = 0.28 * blurred.at(x as f32 + 0.5 - middle.0, y - middle.1);
                assert!((value - exact).abs() < 0.4 / 255., "{x} {y}");
            }
        }
    }

    #[test]
    fn a_blur_is_only_cut_where_it_cannot_be_seen() {
        let blurred = Blurred::new(Rect::new(150., 100., 282., 232.), 30., 70.);
        let area = blurred.visible(0.28);
        let middle = blurred.middle();
        assert!(area.width() < 132. + 6. * 70.);
        for x in 0..600 {
            for y in 0..600 {
                let point = (x as f32 - 80.5, y as f32 - 120.5);
                if !area.contains(point) {
                    let value = blurred.at(point.0 - middle.0, point.1 - middle.1);
                    assert!(value * 0.28 < 0.5 / 255., "{point:?}");
                }
            }
        }
    }

    #[test]
    fn glyphs_color_what_they_cover() {
        let mask = Rc::new(Mask {
            width: 3,
            covered: vec![[0; 3], [255; 3], [255, 0, 0]],
            ..Mask::default()
        });
        let shape = Shape::Glyph {
            mask,
            at: (5, 5),
            color: rgb(0xffffff),
        };
        let mut canvas = Canvas::new(100, 80);
        let item = Item::new(shape, ALL).unwrap();
        canvas.draw(vec![item.clone()]);
        let line = [5, 6, 7, 8].map(|x| at(&canvas, x, 5));
        assert_eq!(line, [0, 0xffffff, 0xff0000, 0]);
        canvas.fit((100, 80), true);
        canvas.draw(vec![item]);
        assert_eq!(at(&canvas, 7, 5), 0x0000ff);
    }
}
