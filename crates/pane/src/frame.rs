//! From the elements of a frame to its shapes: resolves animations, lays
//! everything out, finds what the mouse is on and then paints.
use crate::app::{App, FocusHandle, Window};
use crate::element::{
    AnyView, ClickEvent, Div, ElementId, Handler, KeyDownEvent, Kind, Node, ScrollHandle,
    SharedString,
};
use crate::layout::{BOTTOM, TOP, Tree};
use crate::style::Overflow;
use crate::text::{Block, GOLDEN};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use veyveytool_pane_canvas::{
    Background, Blurred, Item, Path, Pixels, Point, Rect, Rgba, Shape, px, snap,
};
use veyveytool_pane_system::{Description, Desktop as _, Role, Widget};

type Tooltip = Rc<dyn Fn(&mut Window, &mut App) -> AnyView>;

/// An element that reacts to the mouse or the keyboard.
pub(crate) struct Target {
    pub key: u64,
    /// The part of it that shows, in pixels of the display.
    area: Rect,
    pub on_click: Option<Handler<ClickEvent>>,
    on_key_down: Option<Handler<KeyDownEvent>>,
    pub focus: Option<u64>,
    pub scroll: Option<ScrollHandle>,
    tooltip: Option<Tooltip>,
    has_pointer: bool,
    occludes: bool,
}

/// What a screen reader tells about.
#[derive(Default)]
struct Told {
    widgets: Vec<Widget>,
    /// How many of them are plain text.
    texts: usize,
}

impl Told {
    /// Returns its place in the list.
    fn add(&mut self, key: u64, role: Role, label: Option<Arc<str>>, area: Rect) -> usize {
        self.widgets.push(Widget {
            key,
            role,
            label,
            area,
            is_focused: false,
        });
        self.widgets.len() - 1
    }

    /// Adds a text on its own, unless the button or checkbox at `inside` is
    /// named after it.
    fn read(&mut self, text: &Arc<str>, inside: Option<usize>, area: Rect) {
        if let Some(widget) = inside.map(|index| &mut self.widgets[index]) {
            let label = widget.label.get_or_insert_with(|| text.clone());
            if label == text {
                return;
            }
        }
        self.texts += 1;
        let key = ElementId::from(("text", self.texts));
        self.add(key.0, Role::Text, Some(text.clone()), area);
    }
}

/// What the last frame had, for what happens next.
#[derive(Default)]
pub(crate) struct Frame {
    targets: Vec<Target>,
    told: Told,
    /// Those the mouse is on, the uppermost first.
    pointed_at: Vec<usize>,
    /// When each animation began, and whether it still runs.
    animations: Vec<(u64, Instant, bool)>,
    /// Lists that nobody else keeps the place of.
    lists: Vec<(u64, ScrollHandle)>,
}

impl Frame {
    pub fn target(&self, key: u64) -> Option<&Target> {
        self.targets.iter().find(|target| target.key == key)
    }

    pub fn pointed_at(&self) -> impl Iterator<Item = &Target> {
        self.pointed_at.iter().map(|index| &self.targets[*index])
    }

    /// What Tab goes through.
    pub fn stops(&self) -> impl Iterator<Item = u64> {
        self.targets.iter().filter_map(|target| target.focus)
    }

    pub fn focus_of(&self, key: u64) -> Option<u64> {
        self.target(key)?.focus
    }

    pub fn key_of(&self, focus: u64) -> Option<u64> {
        let mut targets = self.targets.iter();
        let focused = targets.find(|target| target.focus == Some(focus));
        focused.map(|target| target.key)
    }

    pub fn key_handlers(&self) -> Vec<Handler<KeyDownEvent>> {
        let targets = self.targets.iter();
        targets
            .filter_map(|target| target.on_key_down.clone())
            .collect()
    }

    pub fn tooltip(&self) -> Option<u64> {
        let mut targets = self.pointed_at();
        let target = targets.find(|target| target.tooltip.is_some());
        target.map(|target| target.key)
    }

    /// Returns whether the mouse is on something else than before.
    pub fn point_at(&mut self, mouse: Option<Point<Pixels>>, scale: f32) -> bool {
        let mut on = Vec::new();
        if let Some(mouse) = mouse {
            let at = (mouse.x.0 * scale, mouse.y.0 * scale);
            for (index, target) in self.targets.iter().enumerate().rev() {
                if target.area.contains(at) {
                    on.push(index);
                    if target.occludes {
                        break;
                    }
                }
            }
        }
        let changed = on != self.pointed_at;
        self.pointed_at = on;
        changed
    }

    /// What a screen reader tells about.
    pub fn describe(&self, title: SharedString, focus: Option<u64>) -> Description {
        let widgets = self.told.widgets.iter().map(|widget| Widget {
            is_focused: focus.is_some() && self.focus_of(widget.key) == focus,
            ..widget.clone()
        });
        Description {
            title: title.0,
            widgets: widgets.collect(),
        }
    }
}

/// A tooltip that shows once the mouse stayed long enough.
pub(crate) struct Tip {
    /// The element it is about.
    pub key: u64,
    since: Instant,
    /// Where the mouse was when it appeared.
    shown: Option<(AnyView, Point<Pixels>)>,
}

impl Tip {
    const DELAY: Duration = Duration::from_millis(500);

    pub fn new(key: u64) -> Self {
        Self {
            key,
            since: Instant::now(),
            shown: None,
        }
    }

    pub fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// When it has to appear, if it didn't yet.
    pub fn due(&self) -> Option<Instant> {
        self.shown.is_none().then(|| self.since + Self::DELAY)
    }

    pub fn is_due(&self, now: Instant) -> bool {
        self.due().is_some_and(|due| due <= now)
    }
}

/// What elements get from the ones around them.
#[derive(Clone, Copy)]
struct Around {
    /// Of the nearest one with an id.
    key: u64,
    size: f32,
    weight: f32,
    line_height: f32,
}

/// The same for where they are.
#[derive(Clone, Copy)]
struct Inside {
    left: f32,
    top: f32,
    /// How much further down it is than the layout says.
    down: f32,
    /// What shows at all.
    mask: Rect,
    opacity: f32,
    /// The button or checkbox that it is a part of, as [`Told`] counts.
    widget: Option<usize>,
}

impl Inside {
    fn new((left, top): (f32, f32), mask: Rect) -> Self {
        Self {
            left,
            top,
            down: 0.,
            mask,
            opacity: 1.,
            widget: None,
        }
    }
}

/// The same for painting.
#[derive(Clone, Copy)]
struct Look {
    color: Rgba,
    is_centered: bool,
    opacity: f32,
    /// What shows at all.
    mask: Rect,
}

/// Lays out one frame.
struct Layout {
    tree: Tree,
    blocks: Vec<Block>,
    scale: f32,
}

/// Paints one.
struct Painter {
    look: Look,
    items: Vec<Item>,
}

thread_local! {
    /// The painter while an element draws shapes of its own.
    static PAINTER: std::cell::RefCell<Option<Painter>> = const { std::cell::RefCell::new(None) };
}

impl Window {
    pub(crate) fn paint_shape(&mut self, path: &Path, color: Background) {
        let Background::Solid(color) = color else {
            return;
        };
        let scale = self.native.scale();
        PAINTER.with_borrow_mut(|painter| {
            if let Some(painter) = painter {
                let color = color.opacity(painter.look.opacity);
                painter.add(Shape::Path(path.edges(scale), color));
            }
        });
    }

    /// Draws a frame and notes where it differs from the last one.
    pub(crate) fn draw(&mut self, cx: &mut App) {
        let ((width, height), scale) = (self.native.size(), self.native.scale());
        self.canvas.fit((width, height), self.native.is_bgr());
        self.text.next_frame();
        self.frame.targets.clear();
        self.frame.told = Told::default();
        for animation in &mut self.frame.animations {
            animation.2 = false;
        }
        let all = Rect::new(0., 0., width as f32, height as f32);
        let mut painter = Painter {
            look: Look {
                color: Rgba {
                    a: 1.,
                    ..Rgba::default()
                },
                is_centered: false,
                opacity: 1.,
                mask: all,
            },
            items: Vec::new(),
        };
        if let Some(root) = self.root.clone() {
            let mut root = root.0.draw(self, cx);
            let space = [Some(all.right), Some(all.bottom)];
            let layout = self.lay_out(&mut root, space, scale, cx);
            self.locate(&mut root, &layout, Inside::new((0., 0.), all));
            let mouse = self.is_pointed_at.then_some(self.mouse);
            self.frame.point_at(mouse, scale);
            self.show_tip(cx);
            painter = self.paint(root, &layout, painter, cx);
        }
        painter = self.paint_tip(painter, all, cx);
        self.has_pointer = !self.by_keyboard && {
            let mut targets = self.frame.pointed_at();
            targets.next().is_some_and(|target| target.has_pointer)
        };
        self.frame.animations.retain(|(_, _, runs)| *runs);
        let targets = &self.frame.targets;
        (self.frame.lists).retain(|(key, _)| targets.iter().any(|target| target.key == *key));
        self.changed = self.canvas.draw(painter.items);
    }

    /// Has the tooltip appear or go with what the mouse is on now.
    fn show_tip(&mut self, cx: &mut App) {
        let key = self.frame.tooltip();
        if self.tip.as_ref().is_some_and(|tip| Some(tip.key) != key) {
            self.tip = None;
        }
        let Some(key) = self.tip.as_ref().filter(|tip| tip.is_due(Instant::now())) else {
            return;
        };
        let target = self.frame.target(key.key);
        let Some(view) = target.and_then(|target| target.tooltip.clone()) else {
            return;
        };
        let view = view(self, cx);
        let mouse = self.mouse;
        if let Some(tip) = &mut self.tip {
            tip.shown = Some((view, mouse));
        }
    }

    fn paint_tip(&mut self, painter: Painter, all: Rect, cx: &mut App) -> Painter {
        let scale = self.native.scale();
        let shown = self.tip.as_ref().and_then(|tip| tip.shown.clone());
        let Some((view, mouse)) = shown else {
            return painter;
        };
        let mut root = view.0.draw(self, cx);
        let layout = self.lay_out(&mut root, [None; 2], scale, cx);
        let (_, [width, height]) = layout.tree.place(root.0.layout);
        // Beside the mouse, on its other side where there is no room.
        let beside = |mouse: Pixels, length: f32, room: f32| {
            let (after, before) = ((mouse.0 + 1.) * scale, (mouse.0 - 1.) * scale - length);
            if after + length <= room {
                after
            } else {
                before.max(0.)
            }
        };
        let at = (
            beside(mouse.x, width, all.right),
            beside(mouse.y, height, all.bottom),
        );
        self.locate(&mut root, &layout, Inside::new(at, all));
        self.paint(root, &layout, painter, cx)
    }

    fn lay_out(&mut self, root: &mut Div, space: [Option<f32>; 2], scale: f32, cx: &App) -> Layout {
        let mut layout = Layout {
            tree: Tree::default(),
            blocks: Vec::new(),
            scale,
        };
        let around = Around {
            key: 0,
            size: 16.,
            weight: 400.,
            line_height: GOLDEN,
        };
        let root = self.add(root, around, &mut layout, cx);
        let Layout { tree, blocks, .. } = &mut layout;
        tree.lay_out(root, space, &mut |block, width| {
            let width = width.map(|width| width / scale);
            let (width, height) = self.text.fit(&mut blocks[block], width);
            // Never less than the text needs.
            [width, height].map(|length| (length * scale - 1e-3).ceil())
        });
        layout
    }

    /// Adds an element and all in it to the layout.
    fn add(&mut self, div: &mut Div, around: Around, layout: &mut Layout, cx: &App) -> usize {
        let mut around = around;
        while let Kind::Animated { .. } = div.0.kind {
            let animated = std::mem::replace(div, crate::element::div());
            around.key = animated.0.id.map_or(0, |id| id.within(around.key).0);
            if let Kind::Animated { animation, at } = animated.0.kind {
                let done = self.animate(around.key, animation, cx);
                *div = at(done);
            }
        }
        let node: &mut Node = &mut div.0;
        if let Some(id) = node.id {
            around.key = id.within(around.key).0;
            node.id = Some(ElementId(around.key));
        }
        let text = node.style.text;
        around.size = text.size.unwrap_or(around.size);
        around.weight = text.weight.unwrap_or(around.weight);
        around.line_height = text.line_height.unwrap_or(around.line_height);
        let flow = node.style.flow.scaled(layout.scale);
        node.layout = if let Kind::Text(text) = &node.kind {
            let line_height = snap(around.size * around.line_height * layout.scale) / layout.scale;
            let block = Block::new(text.clone(), around.size, around.weight, line_height);
            node.text = layout.blocks.len();
            layout.blocks.push(block);
            layout.tree.add(flow, Vec::new(), Some(node.text))
        } else {
            let children = node.children.iter_mut();
            let children = children.map(|child| self.add(child, around, layout, cx));
            let children = children.collect();
            layout.tree.add(flow, children, None)
        };
        node.layout
    }

    /// How far an animation is, from 0 to 1.
    fn animate(&mut self, key: u64, animation: crate::Animation, cx: &App) -> f32 {
        if cx.reduce_motion() {
            return if animation.repeats { 0. } else { 1. };
        }
        let known = &mut self.frame.animations;
        let place = known.iter().position(|(known, ..)| *known == key);
        let place = place.unwrap_or_else(|| {
            known.push((key, Instant::now(), true));
            known.len() - 1
        });
        known[place].2 = true;
        let done = known[place].1.elapsed().as_secs_f32() / animation.time.as_secs_f32();
        let done = if animation.repeats { done % 1. } else { done };
        self.wants_frame.set(self.wants_frame.get() || done < 1.);
        done.min(1.)
    }

    /// Works out where an element is, and notes it if it reacts to anything or
    /// can be read.
    fn locate(&mut self, div: &mut Div, layout: &Layout, inside: Inside) {
        /// Text that comes or goes is there while more of it shows than not.
        const READABLE: f32 = 0.5;
        let node: &mut Node = &mut div.0;
        let ([x, y], [width, height]) = layout.tree.place(node.layout);
        let (left, top) = (inside.left + x, inside.top + y);
        let (right, bottom) = (left + width, top + height);
        // Edges are where the pixels of the window are.
        node.rect = Rect::new(left, top, right, bottom)
            .snapped()
            .moved(0., inside.down);
        let area = node.rect.within(inside.mask);
        let mut inside = Inside {
            left,
            top,
            opacity: inside.opacity * node.style.opacity,
            ..inside
        };
        let key = node.id.map_or(0, |id| id.0);
        if node.style.overflow == Overflow::Scroll && node.scroll.is_none() {
            node.scroll = Some(self.list(key));
        }
        let focus = node.focus.map(|FocusHandle(focus)| focus);
        let reacts = node.on_click.is_some()
            || node.on_key_down.is_some()
            || node.scroll.is_some()
            || node.occludes
            || node.hover.is_some();
        if reacts {
            node.target = Some(self.frame.targets.len());
            self.frame.targets.push(Target {
                key,
                area,
                on_click: node.on_click.take(),
                on_key_down: node.on_key_down.take(),
                focus: focus.or_else(|| node.role.map(|_| key)),
                scroll: node.scroll.clone(),
                tooltip: node.tooltip.take(),
                has_pointer: node.style.has_pointer,
                occludes: node.occludes,
            });
        }
        if let Some(role) = node.role {
            let label = node.label.take().map(|label| label.0);
            inside.widget = Some(self.frame.told.add(key, role, label, area));
        }
        if let Kind::Text(text) = &node.kind
            && inside.opacity >= READABLE
        {
            self.frame.told.read(&text.0, inside.widget, area);
        }
        if node.style.overflow != Overflow::Visible {
            inside.mask = area;
        }
        if let Some(list) = &node.scroll {
            let edges = node.children.iter().map(|child| {
                let ([_, y], [_, height]) = layout.tree.place(child.0.layout);
                (snap(top + y), snap(top + y + height))
            });
            let edges = edges.fold((f32::MAX, f32::MIN), |(above, below), child| {
                (above.min(child.0), below.max(child.1))
            });
            let content = (edges.1 - edges.0).max(0.) / layout.scale;
            inside.down += scroll_to(list, node, content, layout.scale) * layout.scale;
        }
        for child in &mut node.children {
            self.locate(child, layout, inside);
        }
    }

    fn list(&mut self, key: u64) -> ScrollHandle {
        let lists = &mut self.frame.lists;
        if let Some((_, list)) = lists.iter().find(|(known, _)| *known == key) {
            return list.clone();
        }
        let list = ScrollHandle::new();
        lists.push((key, list.clone()));
        list
    }

    /// Paints an element and all in it.
    fn paint(&mut self, div: Div, layout: &Layout, painter: Painter, cx: &mut App) -> Painter {
        let mut painter = painter;
        let mut node = *div.0;
        self.adjust(&mut node);
        let before = painter.look;
        let style = &node.style;
        painter.look.opacity *= style.opacity;
        painter.look.color = style.text.color.unwrap_or(before.color);
        painter.look.is_centered = style.text.is_centered.unwrap_or(before.is_centered);
        let (rect, scale, opacity) = (node.rect, layout.scale, painter.look.opacity);
        let radius = (style.radius * scale).min(rect.width().min(rect.height()).max(0.) / 2.);
        for shadow in &style.shadows {
            let shape = rect.moved(shadow.x * scale, shadow.y * scale);
            let shape = shape.grown(shadow.spread * scale).covered();
            if !shape.is_empty() {
                let blurred = Blurred::new(shape, radius, shadow.blur * scale);
                painter.add(Shape::Shadow(blurred, shadow.color.opacity(opacity)));
            }
        }
        if let Some(background) = style.background {
            painter.add(Shape::Quad {
                rect,
                radius,
                background: background.opacity(opacity),
            });
        }
        if style.overflow != Overflow::Visible {
            painter.look.mask = rect.within(before.mask);
        }
        match node.kind {
            Kind::Text(_) => self.write(&layout.blocks[node.text], rect, scale, &mut painter),
            Kind::Image { image, is_gray } => painter.add(Shape::Image {
                rect,
                radius,
                image,
                is_gray,
                opacity,
            }),
            Kind::Canvas(paint) => {
                if let Some(paint) = paint {
                    PAINTER.set(Some(painter));
                    paint(rect.bounds(scale), self, cx);
                    let Some(back) = PAINTER.take() else {
                        unreachable!("nothing else takes the painter");
                    };
                    painter = back;
                }
            }
            Kind::Box | Kind::Animated { .. } => {}
        }
        for child in node.children {
            painter = self.paint(child, layout, painter, cx);
        }
        painter.look.mask = before.mask;
        let width = node.style.flow.border_width(scale);
        if let Some(color) = node.style.border_color
            && width > 0.
        {
            painter.add(Shape::Border {
                rect,
                radius,
                width,
                color: color.opacity(opacity),
            });
        }
        painter.look = before;
        painter
    }

    /// Changes the style with how the element is being used.
    fn adjust(&self, node: &mut Node) {
        let Some(place) = node.target else { return };
        let target = &self.frame.targets[place];
        let is_focused = target.focus.is_some() && target.focus == self.focus;
        let states = [
            (is_focused && self.by_keyboard, &node.focus_visible),
            (
                !self.by_keyboard && self.frame.pointed_at.contains(&place),
                &node.hover,
            ),
            (self.pressed == Some(target.key), &node.active),
        ];
        for (_, style) in states.iter().filter(|(is_on, _)| *is_on) {
            if let Some(style) = style {
                node.style.refine(style);
            }
        }
    }

    fn write(&mut self, block: &Block, rect: Rect, scale: f32, painter: &mut Painter) {
        let at = (rect.left / scale, rect.top / scale);
        let width = painter.look.is_centered.then(|| rect.width() / scale);
        let color = painter.look.color.opacity(painter.look.opacity);
        self.text.place(block, at, width, scale, |glyph| {
            painter.add(Shape::Glyph {
                mask: glyph.mask,
                at: glyph.at,
                color,
            });
        });
    }
}

/// Moves a list to where it should be and as far as it can, and returns how far
/// down its content is.
fn scroll_to(list: &ScrollHandle, node: &Node, content: f32, scale: f32) -> f32 {
    let padding = [
        node.style.flow.padding[TOP],
        node.style.flow.padding[BOTTOM],
    ];
    let padding: f32 = padding.map(|side| snap(side * scale) / scale).iter().sum();
    let longest = content + padding - node.rect.height() / scale;
    // Less than that comes from rounding.
    let longest = ((longest * 100.).round() / 100.).max(0.);
    let mut list = list.0.borrow_mut();
    list.bounds = node.rect.bounds(scale);
    list.longest = px(longest);
    let offset = if std::mem::take(&mut list.goes_to_bottom) {
        -longest
    } else {
        list.offset.0.clamp(-longest, 0.)
    };
    list.offset = px(offset);
    offset
}

impl Painter {
    fn add(&mut self, shape: Shape) {
        self.items.extend(Item::new(shape, self.look.mask));
    }
}

#[cfg(test)]
mod tests {
    use super::Told;
    use veyveytool_pane_canvas::Rect;
    use veyveytool_pane_system::Role;

    #[test]
    fn buttons_are_named_after_their_text() {
        let area = Rect::new(0., 0., 10., 10.);
        let mut told = Told::default();
        told.read(&"Ready".into(), None, area);
        let open = told.add(1, Role::Button, None, area);
        told.read(&"Open".into(), Some(open), area);
        let is_checked = true;
        let label = Some("Elden Ring".into());
        let save = told.add(2, Role::Checkbox { is_checked }, label, area);
        told.read(&"Elden Ring".into(), Some(save), area);
        told.read(&"1 save".into(), Some(save), area);
        let read = told.widgets.iter();
        let read: Vec<_> = read.map(|it| (it.role, it.label.as_deref())).collect();
        assert_eq!(
            read,
            [
                (Role::Text, Some("Ready")),
                (Role::Button, Some("Open")),
                (Role::Checkbox { is_checked }, Some("Elden Ring")),
                (Role::Text, Some("1 save")),
            ]
        );
        assert_ne!(told.widgets[0].key, told.widgets[3].key);
    }
}
