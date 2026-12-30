//! What a window shows: a tree of boxes that is built anew for every frame.
//!
//! GPUI has a type for each kind of element, and so tells apart what an element
//! can do. Here all of them are a [`Div`]: whoever draws with this crate also
//! builds against GPUI or came from there.
use crate::app::{App, Context, FocusHandle, Window};
use crate::style::{Style, StyleRefinement, Styled as _, relative};
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use veyveytool_pane_canvas::{Background, Bounds, Image, Path, Pixels, Point, Rect, px};
use veyveytool_pane_system::{Keystroke, Role};

/// Text that is cheap to copy.
#[derive(Clone, Eq, PartialEq)]
pub struct SharedString(pub(crate) Arc<str>);

impl Default for SharedString {
    fn default() -> Self {
        Self("".into())
    }
}

impl std::ops::Deref for SharedString {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<&str> for SharedString {
    fn from(text: &str) -> Self {
        Self(text.into())
    }
}

impl From<String> for SharedString {
    fn from(text: String) -> Self {
        Self(text.into())
    }
}

impl fmt::Debug for SharedString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl fmt::Display for SharedString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// Says which element of the last frame one of this frame is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ElementId(pub(crate) u64);

impl From<&'static str> for ElementId {
    fn from(name: &'static str) -> Self {
        Self(hash(0xcbf2_9ce4_8422_2325, name.as_bytes()))
    }
}

impl From<(&'static str, usize)> for ElementId {
    fn from((name, index): (&'static str, usize)) -> Self {
        Self::from(name).within(index as u64 + 1)
    }
}

impl ElementId {
    pub(crate) fn within(self, parent: u64) -> Self {
        Self(hash(self.0, &parent.to_le_bytes()))
    }
}

/// FNV-1a.
fn hash(from: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(from, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ClickEvent;

#[derive(Clone, Copy, Debug)]
pub struct KeyDownEvent {
    pub keystroke: Keystroke,
}

pub(crate) type Handler<E> = Rc<dyn Fn(&E, &mut Window, &mut App)>;
type Paint = Box<dyn FnOnce(Bounds<Pixels>, &mut Window, &mut App)>;
type Tooltip = Rc<dyn Fn(&mut Window, &mut App) -> AnyView>;

pub(crate) enum Kind {
    Box,
    Text(SharedString),
    /// Taken when it paints.
    Canvas(Option<Paint>),
    Image {
        image: Arc<Image>,
        is_gray: bool,
    },
    /// Becomes the element it returns for how far the animation is.
    Animated {
        animation: Animation,
        at: Box<dyn FnOnce(f32) -> Div>,
    },
}

pub(crate) struct Node {
    pub kind: Kind,
    pub style: Style,
    pub id: Option<ElementId>,
    pub children: Vec<Div>,
    pub hover: Option<StyleRefinement>,
    pub active: Option<StyleRefinement>,
    pub focus_visible: Option<StyleRefinement>,
    pub on_click: Option<Handler<ClickEvent>>,
    pub on_key_down: Option<Handler<KeyDownEvent>>,
    pub tooltip: Option<Tooltip>,
    /// Buttons and checkboxes get one of their own without this.
    pub focus: Option<FocusHandle>,
    pub scroll: Option<ScrollHandle>,
    pub role: Option<Role>,
    pub label: Option<SharedString>,
    /// Keeps the mouse from what is below.
    pub occludes: bool,
    /// Where the layout has it.
    pub layout: Option<taffy::NodeId>,
    /// The text of a [`Kind::Text`] in the layout.
    pub text: usize,
    /// Its place among what reacts to the mouse or keyboard.
    pub target: Option<usize>,
    pub rect: Rect,
}

pub struct Div(pub(crate) Box<Node>);

pub type AnyElement = Div;

pub fn div() -> Div {
    Div::of(Kind::Box)
}

/// Draws what `paint` does with what `prepaint` returned.
pub fn canvas<T: 'static>(
    prepaint: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> T + 'static,
    paint: impl FnOnce(Bounds<Pixels>, T, &mut Window, &mut App) + 'static,
) -> Div {
    let paint: Paint = Box::new(move |bounds, window, cx| {
        let prepared = prepaint(bounds, window, cx);
        paint(bounds, prepared, window, cx);
    });
    Div::of(Kind::Canvas(Some(paint)))
}

pub fn img(image: Arc<Image>) -> Div {
    let is_gray = false;
    Div::of(Kind::Image { image, is_gray })
}

/// How an image fits in its element.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectFit {
    Fill,
}

impl Div {
    pub(crate) fn of(kind: Kind) -> Self {
        Self(Box::new(Node {
            kind,
            style: Style::default(),
            id: None,
            children: Vec::new(),
            hover: None,
            active: None,
            focus_visible: None,
            on_click: None,
            on_key_down: None,
            tooltip: None,
            focus: None,
            scroll: None,
            role: None,
            label: None,
            occludes: false,
            layout: None,
            text: 0,
            target: None,
            rect: Rect::default(),
        }))
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.0.id = Some(id.into());
        self
    }

    pub fn object_fit(self, fit: ObjectFit) -> Self {
        match fit {
            ObjectFit::Fill => self,
        }
    }

    pub fn grayscale(mut self, gray: bool) -> Self {
        if let Kind::Image { is_gray, .. } = &mut self.0.kind {
            *is_gray = gray;
        }
        self
    }

    pub fn hover(mut self, style: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.0.hover = Some(style(StyleRefinement::default()));
        self
    }

    pub fn active(mut self, style: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.0.active = Some(style(StyleRefinement::default()));
        self
    }

    pub fn focus_visible(mut self, style: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.0.focus_visible = Some(style(StyleRefinement::default()));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.0.on_click = Some(Rc::new(handler));
        self
    }

    pub fn on_key_down(
        mut self,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.0.on_key_down = Some(Rc::new(handler));
        self
    }

    pub fn tooltip(mut self, view: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self {
        self.0.tooltip = Some(Rc::new(view));
        self
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.0.focus = Some(*focus);
        self
    }

    /// Tab goes around in the window as a whole, which is the only group.
    pub fn tab_group(self) -> Self {
        self
    }

    pub fn track_scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.0.scroll = Some(scroll.clone());
        self
    }

    pub fn occlude(mut self) -> Self {
        self.0.occludes = true;
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.0.label = Some(label.into());
        self
    }

    pub fn checked(mut self, is_checked: bool) -> Self {
        self.0.role = Some(Role::Checkbox { is_checked });
        self
    }

    pub fn on_change(
        self,
        handler: impl Fn(CheckboxState, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let next = match self.0.role {
            Some(Role::Checkbox { is_checked: true }) => CheckboxState::Unchecked,
            _ => CheckboxState::Checked,
        };
        self.on_click(move |event, window, cx| handler(next, event, window, cx))
    }

    pub fn with_animation(
        self,
        id: impl Into<ElementId>,
        animation: Animation,
        at: impl Fn(Self, f32) -> Self + 'static,
    ) -> Self {
        let at = Box::new(move |done| at(self, done));
        Self::of(Kind::Animated { animation, at }).id(id)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Animation {
    pub(crate) time: Duration,
    pub(crate) repeats: bool,
}

impl Animation {
    pub fn new(time: Duration) -> Self {
        let repeats = false;
        Self { time, repeats }
    }

    pub fn repeat(self) -> Self {
        let repeats = true;
        Self { repeats, ..self }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckboxState {
    Unchecked,
    Checked,
}

pub type Button = Div;

impl Button {
    /// Its label is in the middle, in a line as high as the letters.
    pub fn new(id: impl Into<ElementId>) -> Self {
        let mut button = div().id(id).flex().items_center().justify_center();
        button.0.role = Some(Role::Button);
        button.line_height(relative(1.))
    }
}

pub struct Checkbox;

impl Checkbox {
    #[expect(clippy::new_ret_no_self, reason = "every element is a `Div`")]
    pub fn new(id: impl Into<ElementId>) -> Div {
        div().id(id).checked(false)
    }
}

/// How far a list is scrolled, for whoever draws a scrollbar.
#[derive(Clone, Default)]
pub struct ScrollHandle(pub(crate) Rc<RefCell<Scrolled>>);

#[derive(Default)]
pub(crate) struct Scrolled {
    /// Never above 0.
    pub offset: Pixels,
    pub longest: Pixels,
    pub bounds: Bounds<Pixels>,
    pub goes_to_bottom: bool,
}

impl ScrollHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn offset(&self) -> Point<Pixels> {
        let y = self.0.borrow().offset;
        Point { x: px(0.), y }
    }

    pub fn max_offset(&self) -> Point<Pixels> {
        let y = self.0.borrow().longest;
        Point { x: px(0.), y }
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        self.0.borrow().bounds
    }

    /// When it is drawn next.
    pub fn scroll_to_bottom(&self) {
        self.0.borrow_mut().goes_to_bottom = true;
    }
}

pub trait IntoElement: Sized {
    fn into_any_element(self) -> AnyElement;
}

impl IntoElement for Div {
    fn into_any_element(self) -> AnyElement {
        self
    }
}

impl IntoElement for SharedString {
    fn into_any_element(self) -> AnyElement {
        Div::of(Kind::Text(self))
    }
}

impl IntoElement for &'static str {
    fn into_any_element(self) -> AnyElement {
        SharedString::from(self).into_any_element()
    }
}

pub trait ParentElement: Sized {
    fn child(self, child: impl IntoElement) -> Self;

    fn children(self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        children.into_iter().fold(self, Self::child)
    }
}

impl ParentElement for Div {
    fn child(mut self, child: impl IntoElement) -> Self {
        self.0.children.push(child.into_any_element());
        self
    }
}

pub trait FluentBuilder: Sized {
    fn when(self, condition: bool, then: impl FnOnce(Self) -> Self) -> Self {
        if condition { then(self) } else { self }
    }

    fn when_some<T>(self, value: Option<T>, then: impl FnOnce(Self, T) -> Self) -> Self {
        match value {
            Some(value) => then(self, value),
            None => self,
        }
    }
}

impl FluentBuilder for Div {}

/// Something with a state that can be drawn.
pub trait Render: 'static + Sized {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement;
}

/// A [`Render`] of any type.
#[derive(Clone)]
pub struct AnyView(pub(crate) Rc<dyn View>);

pub(crate) trait View {
    fn draw(&self, window: &mut Window, cx: &mut App) -> Div;
}

impl Window {
    pub fn paint_path(&mut self, path: Path, color: impl Into<Background>) {
        self.paint_shape(&path, color.into());
    }
}

#[cfg(test)]
mod tests {
    use super::ElementId;

    #[test]
    fn ids_differ_by_name_index_and_parent() {
        let ids = [
            ElementId::from("offer"),
            ElementId::from(("offer", 0)),
            ElementId::from(("offer", 1)),
            ElementId::from(("offer-more", 1)),
            ElementId::from("offer").within(7),
            ElementId::from("offer").within(8),
        ];
        for (index, id) in ids.iter().enumerate() {
            assert!(!ids[..index].contains(id), "{index}");
        }
    }
}
