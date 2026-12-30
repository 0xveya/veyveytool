//! How elements are laid out and look.
use crate::element::Div;
use crate::layout::{BOTTOM, Flow, LEFT, RIGHT, TOP};
use veyveytool_pane_canvas::{Background, Hsla, Pixels, Rgba};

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

#[derive(Clone, Debug)]
pub struct Style {
    pub flow: Flow,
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
            flow: Flow::default(),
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
    pub fn refine(&mut self, by: &StyleRefinement) {
        self.background = by.background.or(self.background);
        self.border_color = by.border_color.or(self.border_color);
        self.text.color = by.text_color.or(self.text.color);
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
    flex() style { style.flow.is_flex = true }
    flex_col() style { style.flow.is_column = true }
    flex_1() style { (style.flow.grow, style.flow.basis) = (1., Length::Relative(0.)) }
    flex_none() style { (style.flow.grow, style.flow.is_rigid) = (0., true) }
    items_center() style { style.flow.centers_items = true }
    justify_center() style { style.flow.centers_content = true }
    relative() style { style.flow.is_absolute = false }
    absolute() style { style.flow.is_absolute = true }
    inset_0() style { style.flow.inset = [ZERO; 4] }
    top(length: Pixels) style { style.flow.inset[TOP] = length.into() }
    left(length: Pixels) style { style.flow.inset[LEFT] = length.into() }
    right(length: Pixels) style { style.flow.inset[RIGHT] = length.into() }
    top_0() style { style.flow.inset[TOP] = ZERO }
    left_0() style { style.flow.inset[LEFT] = ZERO }
    right_0() style { style.flow.inset[RIGHT] = ZERO }
    bottom_0() style { style.flow.inset[BOTTOM] = ZERO }
    size(length: Pixels) style { style.flow.size = [length.into(); 2] }
    size_full() style { style.flow.size = [FULL; 2] }
    w(length: impl Into<Length>) style { style.flow.size[0] = length.into() }
    w_full() style { style.flow.size[0] = FULL }
    h(length: Pixels) style { style.flow.size[1] = length.into() }
    h_full() style { style.flow.size[1] = FULL }
    min_w_0() style { style.flow.min[0] = ZERO }
    min_h_0() style { style.flow.min[1] = ZERO }
    max_h_full() style { style.flow.max[1] = FULL }
    mt(length: Pixels) style { style.flow.margin[TOP] = length.0 }
    mb(length: Pixels) style { style.flow.margin[BOTTOM] = length.0 }
    pt(length: Pixels) style { style.flow.padding[TOP] = length.0 }
    pb(length: Pixels) style { style.flow.padding[BOTTOM] = length.0 }
    pl(length: Pixels) style { style.flow.padding[LEFT] = length.0 }
    pr(length: Pixels) style { style.flow.padding[RIGHT] = length.0 }
    px(length: Pixels) style { style.flow.padding[LEFT] = length.0; style.flow.padding[RIGHT] = length.0 }
    py(length: Pixels) style { style.flow.padding[TOP] = length.0; style.flow.padding[BOTTOM] = length.0 }
    gap(length: Pixels) style { style.flow.gap = length.0 }
    border_1() style { style.flow.border = 1. }
    border_2() style { style.flow.border = 2. }
    overflow_hidden() style { style.overflow = Overflow::Hidden; style.flow.clips = [true; 2] }
    overflow_y_scroll() style { style.overflow = Overflow::Scroll; style.flow.clips = [false, true] }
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
