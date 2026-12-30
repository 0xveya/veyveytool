//! How elements are laid out and look.
use crate::element::Div;
use taffy::prelude::{Dimension, LengthPercentage, LengthPercentageAuto, TaffyAuto};
use veyveytool_pane_canvas::{Background, Hsla, Pixels, Rgba, snap};

/// How long something is: in pixels, a share of its parent, or as its content
/// needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    #[default]
    Auto,
    Pixels(f32),
    Relative(f32),
}

pub const fn relative(share: f32) -> Length {
    Length::Relative(share)
}

impl From<Pixels> for Length {
    fn from(pixels: Pixels) -> Self {
        Self::Pixels(pixels.0)
    }
}

/// The shadow or glow of an element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxShadow {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) blur: f32,
    pub(crate) spread: f32,
    pub(crate) color: Rgba,
}

impl BoxShadow {
    pub fn new(x: Pixels, y: Pixels, color: Hsla) -> Self {
        Self {
            x: x.0,
            y: y.0,
            blur: 0.,
            spread: 0.,
            color: color.into(),
        }
    }

    pub fn blur_radius(self, blur: Pixels) -> Self {
        let blur = blur.0;
        Self { blur, ..self }
    }

    pub fn spread_radius(self, spread: Pixels) -> Self {
        let spread = spread.0;
        Self { spread, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontWeight(pub(crate) f32);

impl FontWeight {
    pub const NORMAL: Self = Self(400.);
    pub const SEMIBOLD: Self = Self(600.);
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Overflow {
    #[default]
    Visible,
    Hidden,
    Scroll,
}

/// Values of the four sides, in this order.
const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

#[derive(Clone, Debug)]
pub struct Style {
    is_flex: bool,
    is_column: bool,
    is_absolute: bool,
    centers_items: bool,
    centers_content: bool,
    grow: f32,
    shrink: f32,
    basis: Length,
    inset: [Length; 4],
    /// Width and height.
    size: [Length; 2],
    min: [Length; 2],
    max: [Length; 2],
    margin: [f32; 4],
    pub padding: [f32; 4],
    gap: f32,
    pub border: f32,
    pub overflow: Overflow,
    pub background: Option<Background>,
    pub border_color: Option<Rgba>,
    pub radius: f32,
    pub shadows: Vec<BoxShadow>,
    pub opacity: f32,
    pub has_pointer: bool,
    pub text: TextStyle,
}

/// What an element says about its text and that of its children.
#[derive(Clone, Copy, Debug, Default)]
pub struct TextStyle {
    pub color: Option<Rgba>,
    pub size: Option<f32>,
    pub weight: Option<f32>,
    /// A share of the size.
    pub line_height: Option<f32>,
    pub is_centered: Option<bool>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            is_flex: false,
            is_column: false,
            is_absolute: false,
            centers_items: false,
            centers_content: false,
            grow: 0.,
            shrink: 1.,
            basis: Length::Auto,
            inset: [Length::Auto; 4],
            size: [Length::Auto; 2],
            min: [Length::Auto; 2],
            max: [Length::Auto; 2],
            margin: [0.; 4],
            padding: [0.; 4],
            gap: 0.,
            border: 0.,
            overflow: Overflow::Visible,
            background: None,
            border_color: None,
            radius: 0.,
            shadows: Vec::new(),
            opacity: 1.,
            has_pointer: false,
            text: TextStyle::default(),
        }
    }
}

impl Style {
    /// A border is at least one pixel of the display wide.
    pub fn border_width(&self, scale: f32) -> f32 {
        if self.border == 0. {
            0.
        } else {
            snap(self.border * scale).max(1.)
        }
    }

    /// For the layout, in pixels of the display.
    pub fn for_layout(&self, scale: f32) -> taffy::Style {
        let whole = |value: f32| snap(value * scale);
        let dimension = |length: Length| match length {
            Length::Auto => Dimension::AUTO,
            Length::Pixels(pixels) => Dimension::length(whole(pixels)),
            Length::Relative(share) => Dimension::percent(share),
        };
        let or_auto = |length: Length| match length {
            Length::Auto => LengthPercentageAuto::AUTO,
            Length::Pixels(pixels) => LengthPercentageAuto::length(whole(pixels)),
            Length::Relative(share) => LengthPercentageAuto::percent(share),
        };
        let pixels = |pixels: f32| LengthPercentage::length(whole(pixels));
        let or_auto_size = |[width, height]: [Length; 2]| taffy::Size {
            width: or_auto(width),
            height: or_auto(height),
        };
        let overflow = match self.overflow {
            Overflow::Visible => taffy::Overflow::Visible,
            Overflow::Hidden => taffy::Overflow::Hidden,
            Overflow::Scroll => taffy::Overflow::Scroll,
        };
        let border = LengthPercentage::length(self.border_width(scale));
        let mut style = taffy::Style {
            display: if self.is_flex {
                taffy::Display::Flex
            } else {
                taffy::Display::Block
            },
            overflow: taffy::Point {
                x: match overflow {
                    // Lists only scroll up and down.
                    taffy::Overflow::Scroll => taffy::Overflow::Visible,
                    overflow => overflow,
                },
                y: overflow,
            },
            scrollbar_width: 0.,
            position: if self.is_absolute {
                taffy::Position::Absolute
            } else {
                taffy::Position::Relative
            },
            inset: sides(self.inset.map(or_auto)),
            size: taffy::Size {
                width: dimension(self.size[0]),
                height: dimension(self.size[1]),
            },
            min_size: or_auto_size(self.min),
            max_size: or_auto_size(self.max),
            margin: sides(self.margin.map(|side| or_auto(Length::Pixels(side)))),
            padding: sides(self.padding.map(pixels)),
            border: sides([border; 4]),
            gap: taffy::Size {
                width: pixels(self.gap),
                height: pixels(self.gap),
            },
            flex_direction: if self.is_column {
                taffy::FlexDirection::Column
            } else {
                taffy::FlexDirection::Row
            },
            flex_basis: dimension(self.basis),
            flex_grow: self.grow,
            flex_shrink: self.shrink,
            ..taffy::Style::DEFAULT
        };
        if self.centers_items {
            style.align_items = taffy::AlignItems::CENTER;
        }
        if self.centers_content {
            style.justify_content = taffy::JustifyContent::CENTER;
        }
        style
    }

    pub fn refine(&mut self, by: &StyleRefinement) {
        self.background = by.background.or(self.background);
        self.border_color = by.border_color.or(self.border_color);
        self.text.color = by.text_color.or(self.text.color);
    }
}

fn sides<T>([top, right, bottom, left]: [T; 4]) -> taffy::Rect<T> {
    taffy::Rect {
        left,
        right,
        top,
        bottom,
    }
}

/// What looks different while an element is pointed at, pressed or focused.
#[derive(Clone, Debug, Default)]
pub struct StyleRefinement {
    background: Option<Background>,
    border_color: Option<Rgba>,
    text_color: Option<Rgba>,
}

impl StyleRefinement {
    pub fn bg(mut self, background: impl Into<Background>) -> Self {
        self.background = Some(background.into());
        self
    }

    pub fn border_color(mut self, color: Rgba) -> Self {
        self.border_color = Some(color);
        self
    }

    pub fn text_color(mut self, color: Rgba) -> Self {
        self.text_color = Some(color);
        self
    }
}

/// Setters named like the classes of Tailwind CSS, as GPUI has them.
macro_rules! setters {
    ($($name:ident($($value:ident: $kind:ty)?) $style:ident $set:block)*) => {
        /// What has a style, and all that it can say.
        pub trait Styled: Sized {
            fn style(&mut self) -> &mut Style;

            $(fn $name(mut self $(, $value: $kind)?) -> Self {
                let $style = self.style();
                $set;
                self
            })*

            fn shadow_md(self) -> Self {
                let shadow = |y: f32, blur: f32, spread: f32| BoxShadow {
                    x: 0.,
                    y,
                    blur,
                    spread,
                    color: Rgba { a: 0.1, ..Rgba::default() },
                };
                self.shadow(vec![shadow(4., 6., -1.), shadow(2., 4., -2.)])
            }
        }
    };
}

const FULL: Length = Length::Relative(1.);
const ZERO: Length = Length::Pixels(0.);

setters! {
    flex() style { style.is_flex = true }
    flex_col() style { style.is_column = true }
    flex_1() style { (style.grow, style.shrink, style.basis) = (1., 1., Length::Relative(0.)) }
    flex_none() style { (style.grow, style.shrink) = (0., 0.) }
    items_center() style { style.centers_items = true }
    justify_center() style { style.centers_content = true }
    relative() style { style.is_absolute = false }
    absolute() style { style.is_absolute = true }
    inset_0() style { style.inset = [ZERO; 4] }
    top(length: Pixels) style { style.inset[TOP] = length.into() }
    left(length: Pixels) style { style.inset[LEFT] = length.into() }
    right(length: Pixels) style { style.inset[RIGHT] = length.into() }
    top_0() style { style.inset[TOP] = ZERO }
    left_0() style { style.inset[LEFT] = ZERO }
    right_0() style { style.inset[RIGHT] = ZERO }
    bottom_0() style { style.inset[BOTTOM] = ZERO }
    size(length: Pixels) style { style.size = [length.into(); 2] }
    size_full() style { style.size = [FULL; 2] }
    w(length: impl Into<Length>) style { style.size[0] = length.into() }
    w_full() style { style.size[0] = FULL }
    h(length: Pixels) style { style.size[1] = length.into() }
    h_full() style { style.size[1] = FULL }
    min_w_0() style { style.min[0] = ZERO }
    min_h_0() style { style.min[1] = ZERO }
    max_h_full() style { style.max[1] = FULL }
    mt(length: Pixels) style { style.margin[TOP] = length.0 }
    mb(length: Pixels) style { style.margin[BOTTOM] = length.0 }
    pt(length: Pixels) style { style.padding[TOP] = length.0 }
    pb(length: Pixels) style { style.padding[BOTTOM] = length.0 }
    pl(length: Pixels) style { style.padding[LEFT] = length.0 }
    pr(length: Pixels) style { style.padding[RIGHT] = length.0 }
    px(length: Pixels) style { style.padding[LEFT] = length.0; style.padding[RIGHT] = length.0 }
    py(length: Pixels) style { style.padding[TOP] = length.0; style.padding[BOTTOM] = length.0 }
    gap(length: Pixels) style { style.gap = length.0 }
    border_1() style { style.border = 1. }
    border_2() style { style.border = 2. }
    overflow_hidden() style { style.overflow = Overflow::Hidden }
    overflow_y_scroll() style { style.overflow = Overflow::Scroll }
    bg(background: impl Into<Background>) style { style.background = Some(background.into()) }
    border_color(color: Rgba) style { style.border_color = Some(color) }
    rounded(radius: Pixels) style { style.radius = radius.0 }
    rounded_full() style { style.radius = 9999. }
    shadow(shadows: Vec<BoxShadow>) style { style.shadows = shadows }
    opacity(opacity: f32) style { style.opacity = opacity }
    cursor_pointer() style { style.has_pointer = true }
    text_color(color: Rgba) style { style.text.color = Some(color) }
    text_size(size: Pixels) style { style.text.size = Some(size.0) }
    font_weight(weight: FontWeight) style { style.text.weight = Some(weight.0) }
    line_height(line_height: Length) style {
        if let Length::Relative(share) = line_height {
            style.text.line_height = Some(share);
        }
    }
    text_center() style { style.text.is_centered = Some(true) }
}

impl Styled for Div {
    fn style(&mut self) -> &mut Style {
        &mut self.0.style
    }
}
