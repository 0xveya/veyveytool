use iced::{
    Element, Length, Rectangle, Size, Theme,
    advanced::{Layout, Renderer, Widget, layout, mouse, renderer, widget::Tree},
};

pub fn decorative<'a, M: 'a, R: Renderer + 'a>(
    content: Element<'a, M, Theme, R>,
) -> Element<'a, M, Theme, R> {
    Element::new(DragLabel { content })
}

struct DragLabel<'a, M, R> {
    content: Element<'a, M, Theme, R>,
}

impl<M, R: Renderer> Widget<M, Theme, R> for DragLabel<'_, M, R> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        let content = self.content.as_widget_mut().layout(
            &mut tree.children[0],
            renderer,
            &limits.shrink(Size::new(40.0, 0.0)),
        );
        // Iced excludes title-content bounds from dragging. Paint this static
        // label without reserving an interactive region; controls keep theirs.
        layout::Node::with_children(Size::new(0.0, content.size().height), vec![content])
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout.children().next().expect("drag label content"),
            cursor,
            viewport,
        );
    }
}

// Iced provides its null renderer only in debug builds.
#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use iced::{
        Event, Point,
        advanced::{Shell, clipboard},
        widget::{Space, button, pane_grid, text},
    };

    #[derive(Clone, Debug)]
    enum Message {
        Drag(pane_grid::DragEvent),
        PopOut,
    }

    fn events(points: &[(Event, Point)]) -> Vec<Message> {
        let (mut panes, first) = pane_grid::State::new(());
        panes.split(pane_grid::Axis::Vertical, first, ());
        let mut grid: Element<'_, Message, Theme, ()> =
            pane_grid::PaneGrid::new(&panes, |_, _, _| {
                pane_grid::Content::new(Space::new()).title_bar(
                    super::super::workspace::title("Poise tracker")
                        .controls(Element::from(
                            button(text("↗"))
                                .width(32)
                                .height(32)
                                .on_press(Message::PopOut),
                        ))
                        .always_show_controls(),
                )
            })
            .on_drag(Message::Drag)
            .into();
        let mut tree = Tree::new(grid.as_widget());
        let size = Size::new(600.0, 300.0);
        let node =
            grid.as_widget_mut()
                .layout(&mut tree, &(), &layout::Limits::new(Size::ZERO, size));
        let mut messages = Vec::new();
        for (event, point) in points {
            grid.as_widget_mut().update(
                &mut tree,
                event,
                Layout::new(&node),
                mouse::Cursor::Available(*point),
                &(),
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
                &Rectangle::with_size(size),
            );
        }
        messages
    }

    #[test]
    fn grip_and_title_start_real_pane_drag_but_button_stays_clickable() {
        for x in [22.0, 60.0, 140.0] {
            let messages = events(&[(
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Point::new(x, 24.0),
            )]);
            assert!(
                messages
                    .iter()
                    .any(|m| matches!(m, Message::Drag(pane_grid::DragEvent::Picked { .. }))),
                "header x={x}"
            );
        }
        let messages = events(&[
            (
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Point::new(268.0, 24.0),
            ),
            (
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                Point::new(268.0, 24.0),
            ),
        ]);
        assert!(messages.iter().any(|m| matches!(m, Message::PopOut)));
        assert!(!messages.iter().any(|m| matches!(m, Message::Drag(_))));
    }

    #[test]
    fn dragging_from_grip_to_another_column_emits_drop() {
        let messages = events(&[
            (
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Point::new(22.0, 24.0),
            ),
            (
                Event::Mouse(mouse::Event::CursorMoved {
                    position: Point::new(450.0, 150.0),
                }),
                Point::new(450.0, 150.0),
            ),
            (
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                Point::new(450.0, 150.0),
            ),
        ]);
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Message::Drag(pane_grid::DragEvent::Dropped { .. })))
        );
    }
}
