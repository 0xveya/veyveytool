use iced::{
    Element, Event, Length, Rectangle, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Renderer, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};
use std::time::{Duration, Instant};

pub fn flash<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    started: Option<Instant>,
) -> Element<'a, M> {
    Element::new(Beacon {
        content: content.into(),
        started,
    })
}
pub fn heading<'a, M: 'a>(label: &'a str, size: u32, started: Option<Instant>) -> Element<'a, M> {
    flash(
        iced::widget::container(iced::widget::text(label).size(size)).padding([6, 10]),
        started,
    )
}

struct Beacon<'a, M> {
    content: Element<'a, M>,
    started: Option<Instant>,
}
impl<M> Widget<M, Theme, iced::Renderer> for Beacon<'_, M> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if self
            .started
            .is_some_and(|start| start.elapsed() < Duration::from_millis(1400))
        {
            shell.request_redraw_at(Instant::now() + Duration::from_millis(16));
        }
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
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
            layout,
            cursor,
            viewport,
        );
        if let Some(start) = self.started {
            let t = start.elapsed().as_secs_f32() / 1.4;
            if t < 1.0
                && let Some(clip) = layout.bounds().intersection(viewport)
            {
                let alpha = (1.0 - t) * (0.4 + 0.6 * (t * std::f32::consts::TAU).cos().powi(2));
                renderer.with_layer(clip, |renderer| {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: layout.bounds(),
                            border: iced::Border {
                                color: iced::Color {
                                    a: alpha,
                                    ..theme.palette().primary
                                },
                                width: 2.0,
                                radius: 8.0.into(),
                            },
                            ..Default::default()
                        },
                        iced::Color::TRANSPARENT,
                    )
                });
            }
        }
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
