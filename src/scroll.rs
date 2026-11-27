use iced::{
    Color, Element, Event, Length, Rectangle, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{self, Operation, Tree, tree},
    },
    widget::scrollable::{self, Scrollable},
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const HOLD: Duration = Duration::from_millis(650);
const FADE: Duration = Duration::from_millis(220);

#[derive(Clone, Copy, Default)]
struct Activity {
    last_scroll: Option<Instant>,
}

impl Activity {
    fn opacity(self, now: Instant) -> f32 {
        self.last_scroll.map_or(0.0, |last| {
            let age = now.saturating_duration_since(last);
            1.0 - (age.saturating_sub(HOLD).as_secs_f32() / FADE.as_secs_f32()).clamp(0.0, 1.0)
        })
    }
}

pub struct AutoScroll<'a, M, R = iced::Renderer>
where
    R: iced::advanced::text::Renderer,
{
    inner: Scrollable<'a, M, Theme, R>,
    activity: Rc<RefCell<Activity>>,
}

pub fn scroll<'a, M: 'a, R: iced::advanced::text::Renderer + 'a>(
    content: impl Into<Element<'a, M, Theme, R>>,
) -> AutoScroll<'a, M, R> {
    let activity = Rc::new(RefCell::new(Activity::default()));
    let paint_activity = activity.clone();
    AutoScroll {
        inner: iced::widget::scrollable(content)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new()
                    .width(8)
                    .scroller_width(6)
                    .spacing(10),
            ))
            .style(move |theme, status| {
                let mut style = scrollable::default(theme, status);
                let hovered = matches!(
                    status,
                    scrollable::Status::Dragged { .. }
                        | scrollable::Status::Hovered {
                            is_vertical_scrollbar_hovered: true,
                            ..
                        }
                        | scrollable::Status::Hovered {
                            is_horizontal_scrollbar_hovered: true,
                            ..
                        }
                );
                let opacity = if hovered {
                    1.0
                } else {
                    paint_activity.borrow().opacity(Instant::now())
                };
                for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
                    rail.background = None;
                    rail.border.width = 0.0;
                    rail.scroller.background =
                        Color::from_rgba(0.70, 0.66, 0.76, opacity * 0.7).into();
                    rail.scroller.border = iced::Border {
                        radius: 4.0.into(),
                        ..iced::Border::default()
                    };
                }
                style.gap = None;
                style
            }),
        activity,
    }
}

impl<'a, M, R: iced::advanced::text::Renderer> AutoScroll<'a, M, R> {
    pub fn height(self, height: impl Into<Length>) -> Self {
        Self {
            inner: self.inner.height(height),
            ..self
        }
    }

    pub fn width(self, width: impl Into<Length>) -> Self {
        Self {
            inner: self.inner.width(width),
            ..self
        }
    }

    pub fn id(self, id: impl Into<widget::Id>) -> Self {
        Self {
            inner: self.inner.id(id),
            ..self
        }
    }

    pub fn on_scroll(self, callback: impl Fn(scrollable::Viewport) -> M + 'a) -> Self {
        Self {
            inner: self.inner.on_scroll(callback),
            ..self
        }
    }

    pub fn direction(self, direction: scrollable::Direction) -> Self {
        Self {
            inner: self.inner.direction(direction),
            ..self
        }
    }
}

impl<M, R: iced::advanced::text::Renderer> Widget<M, Theme, R> for AutoScroll<'_, M, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Rc<RefCell<Activity>>>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(self.activity.clone())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.inner as &dyn Widget<M, Theme, R>)]
    }
    fn diff(&self, tree: &mut Tree) {
        let previous = *tree.state.downcast_ref::<Rc<RefCell<Activity>>>().borrow();
        *self.activity.borrow_mut() = previous;
        tree.state = self.state();
        tree.children[0].diff(&self.inner as &dyn Widget<M, Theme, R>);
    }
    fn size(&self) -> Size<Length> {
        self.inner.size()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        let node = self.inner.layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(node.size(), vec![node])
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &R,
        operation: &mut dyn Operation,
    ) {
        self.inner
            .operate(&mut tree.children[0], layout.child(0), renderer, operation);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.inner.update(
            &mut tree.children[0],
            event,
            layout.child(0),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let now = Instant::now();
        if matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. }))
            && cursor.is_over(layout.bounds())
        {
            self.activity.borrow_mut().last_scroll = Some(now);
            shell.request_redraw();
        }
        if let Some(last) = self.activity.borrow().last_scroll {
            let age = now.saturating_duration_since(last);
            if age < HOLD {
                shell.request_redraw_at(last + HOLD);
            } else if age < HOLD + FADE {
                shell.request_redraw_at(now + Duration::from_millis(16));
            }
        }
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut R,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.inner.draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout.child(0),
            cursor,
            viewport,
        );
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &R,
    ) -> mouse::Interaction {
        self.inner.mouse_interaction(
            &tree.children[0],
            layout.child(0),
            cursor,
            viewport,
            renderer,
        )
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &R,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, R>> {
        self.inner.overlay(
            &mut tree.children[0],
            layout.child(0),
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, M: 'a, R: iced::advanced::text::Renderer + 'a> From<AutoScroll<'a, M, R>>
    for Element<'a, M, Theme, R>
{
    fn from(scroll: AutoScroll<'a, M, R>) -> Self {
        Element::new(scroll)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scrollbar_holds_then_fades_to_hidden() {
        let now = Instant::now();
        let activity = Activity {
            last_scroll: Some(now),
        };
        assert_eq!(Activity::default().opacity(now), 0.0);
        assert_eq!(activity.opacity(now + HOLD), 1.0);
        assert!((activity.opacity(now + HOLD + FADE / 2) - 0.5).abs() < 0.01);
        assert_eq!(activity.opacity(now + HOLD + FADE), 0.0);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn scrollbar_gutter_reserves_space_beside_content() {
        let mut scroll: AutoScroll<'_, (), ()> =
            scroll(iced::widget::Space::new().width(iced::Fill).height(1000))
                .width(300)
                .height(200);
        let mut tree = Tree::new(&scroll as &dyn Widget<(), Theme, ()>);
        let node = scroll.layout(
            &mut tree,
            &(),
            &layout::Limits::new(Size::ZERO, Size::new(300.0, 200.0)),
        );
        let content = &node.children()[0].children()[0];
        assert!(content.bounds().width <= 282.0);
    }
}
