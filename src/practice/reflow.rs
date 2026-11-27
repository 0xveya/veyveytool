use iced::{
    Element, Event, Length, Point, Rectangle, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Renderer, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree, tree},
    },
    widget::pane_grid::{self, Edge, Pane, Region, Target},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const DURATION: Duration = Duration::from_millis(160);
type Regions = BTreeMap<Pane, Rectangle>;

pub fn animated<'a, T: Clone + 'a, M: 'a, R: Renderer + 'a>(
    panes: &'a pane_grid::State<T>,
    dragging: Option<Pane>,
    grid: Element<'a, M, Theme, R>,
) -> Element<'a, M, Theme, R> {
    Element::new(Reflow {
        panes,
        dragging,
        grid,
    })
}

struct Reflow<'a, T, M, R> {
    panes: &'a pane_grid::State<T>,
    dragging: Option<Pane>,
    grid: Element<'a, M, Theme, R>,
}

#[derive(Default)]
struct Motion {
    base: layout::Node,
    from: Regions,
    to: Regions,
    started: Option<Instant>,
    dragging: Option<Pane>,
    target: Option<(Option<Pane>, u8)>,
    slot: Option<Rectangle>,
}

impl Motion {
    fn regions(&self, now: Instant) -> Regions {
        let t = self.started.map_or(1.0, |started| {
            (now.saturating_duration_since(started).as_secs_f32() / DURATION.as_secs_f32())
                .clamp(0.0, 1.0)
        });
        let eased = 1.0 - (1.0 - t).powi(3);
        self.to
            .iter()
            .map(|(pane, to)| {
                let from = self.from.get(pane).unwrap_or(to);
                (
                    *pane,
                    Rectangle {
                        x: from.x + (to.x - from.x) * eased,
                        y: from.y + (to.y - from.y) * eased,
                        width: from.width + (to.width - from.width) * eased,
                        height: from.height + (to.height - from.height) * eased,
                    },
                )
            })
            .collect()
    }

    fn retarget(&mut self, regions: Regions, now: Instant) {
        self.from = self.regions(now);
        self.to = regions;
        self.started = Some(now);
    }

    fn moving(&self, now: Instant) -> bool {
        self.started
            .is_some_and(|start| now.saturating_duration_since(start) < DURATION)
    }
}

// Match Iced's pane-grid drop regions, using the original geometry so moving
// preview panes cannot change the target underneath a stationary pointer.
fn target_at(regions: &Regions, size: Size, point: Point, dragged: Pane) -> Option<Target> {
    let edge = size.width.min(size.height) / 25.0;
    if point.x > 0.0 && point.x < edge {
        return Some(Target::Edge(Edge::Left));
    }
    if point.x > size.width - edge && point.x < size.width {
        return Some(Target::Edge(Edge::Right));
    }
    if point.y > 0.0 && point.y < edge {
        return Some(Target::Edge(Edge::Top));
    }
    if point.y > size.height - edge && point.y < size.height {
        return Some(Target::Edge(Edge::Bottom));
    }
    let (&pane, bounds) = regions.iter().find(|(_, bounds)| bounds.contains(point))?;
    if pane == dragged {
        return None;
    }
    let region = if point.x < bounds.x + bounds.width / 3.0 {
        Region::Edge(Edge::Left)
    } else if point.x > bounds.x + bounds.width * 2.0 / 3.0 {
        Region::Edge(Edge::Right)
    } else if point.y < bounds.y + bounds.height / 3.0 {
        Region::Edge(Edge::Top)
    } else if point.y > bounds.y + bounds.height * 2.0 / 3.0 {
        Region::Edge(Edge::Bottom)
    } else {
        Region::Center
    };
    Some(Target::Pane(pane, region))
}

fn target_key(target: Option<Target>) -> Option<(Option<Pane>, u8)> {
    fn edge_key(edge: Edge) -> u8 {
        match edge {
            Edge::Top => 0,
            Edge::Left => 1,
            Edge::Right => 2,
            Edge::Bottom => 3,
        }
    }
    target.map(|target| match target {
        Target::Edge(edge) => (None, edge_key(edge)),
        Target::Pane(pane, region) => (
            Some(pane),
            match region {
                Region::Center => 4,
                Region::Edge(edge) => edge_key(edge),
            },
        ),
    })
}

fn scaled(node: &layout::Node, x: f32, y: f32) -> layout::Node {
    let bounds = node.bounds();
    layout::Node::with_children(
        Size::new(bounds.width * x, bounds.height * y),
        node.children()
            .iter()
            .map(|child| scaled(child, x, y))
            .collect(),
    )
    .move_to(Point::new(bounds.x * x, bounds.y * y))
}

fn fit(node: &layout::Node, bounds: Rectangle) -> layout::Node {
    let size = node.size();
    scaled(
        node,
        bounds.width / size.width.max(1.0),
        bounds.height / size.height.max(1.0),
    )
    .move_to(bounds.position())
}

impl<T: Clone, M, R: Renderer> Widget<M, Theme, R> for Reflow<'_, T, M, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Motion>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Motion::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.grid.as_widget())]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.grid.as_widget()]);
    }
    fn size(&self) -> Size<Length> {
        self.grid.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        let node = self
            .grid
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let motion = tree.state.downcast_mut::<Motion>();
        let regions: Regions = self
            .panes
            .panes
            .keys()
            .copied()
            .zip(node.children().iter().map(layout::Node::bounds))
            .collect();
        let changed_drag = motion.dragging != self.dragging;
        if changed_drag || motion.to.is_empty() {
            let now = Instant::now();
            let mut from = motion.regions(now);
            if let Some(dragged) = motion.dragging
                && self.dragging.is_none()
                && let Some(bounds) = regions.get(&dragged)
            {
                from.insert(dragged, *bounds);
            }
            motion.from = if from.is_empty() {
                regions.clone()
            } else {
                from
            };
            motion.to = regions.clone();
            motion.started = (motion.from != motion.to).then_some(now);
            motion.dragging = self.dragging;
            motion.target = None;
            motion.slot = None;
        }
        if self.dragging.is_none() && motion.dragging.is_none() {
            let previous: Regions = self
                .panes
                .panes
                .keys()
                .copied()
                .zip(motion.base.children().iter().map(layout::Node::bounds))
                .collect();
            if !changed_drag && previous != regions {
                motion.from = regions.clone();
                motion.to = regions;
                motion.started = None;
            }
        }
        motion.base = node.clone();
        layout::Node::with_children(node.size(), vec![node])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &R,
        operation: &mut dyn Operation,
    ) {
        self.grid.as_widget_mut().operate(
            &mut tree.children[0],
            layout.child(0),
            renderer,
            operation,
        );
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
        self.grid.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.child(0),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let motion = tree.state.downcast_mut::<Motion>();
        let now = Instant::now();
        if matches!(
            event,
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
        ) && let Some(dragged) = self.dragging
        {
            let original: Regions = self
                .panes
                .panes
                .keys()
                .copied()
                .zip(motion.base.children().iter().map(layout::Node::bounds))
                .collect();
            let target = cursor.position().and_then(|point| {
                target_at(
                    &original,
                    layout.bounds().size(),
                    point - Vector::new(layout.bounds().x, layout.bounds().y),
                    dragged,
                )
            });
            if target_key(target) != motion.target {
                let mut next = self.panes.clone();
                if let Some(target) = target {
                    next.drop(dragged, target);
                }
                let mut regions = next
                    .layout()
                    .pane_regions(10.0, 50.0, layout.bounds().size());
                motion.slot = target.and_then(|_| regions.get(&dragged).copied());
                if let Some(bounds) = original.get(&dragged) {
                    regions.insert(dragged, *bounds);
                }
                motion.retarget(regions, now);
                motion.target = target_key(target);
                shell.request_redraw();
            }
        }
        if motion.moving(now) {
            shell.request_redraw_at(now + Duration::from_millis(16));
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
        let motion = tree.state.downcast_ref::<Motion>();
        let regions = motion.regions(Instant::now());
        let children = self
            .panes
            .panes
            .keys()
            .zip(motion.base.children())
            .map(|(pane, node)| {
                if Some(*pane) == self.dragging {
                    node.clone()
                } else {
                    regions
                        .get(pane)
                        .map_or_else(|| node.clone(), |bounds| fit(node, *bounds))
                }
            })
            .collect();
        let node = layout::Node::with_children(motion.base.size(), children);
        let offset = Vector::new(layout.bounds().x, layout.bounds().y);
        self.grid.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            Layout::with_offset(offset, &node),
            cursor,
            viewport,
        );
        if let Some(slot) = motion.slot {
            let highlight = super::workspace::drop_highlight(theme);
            renderer.fill_quad(
                renderer::Quad {
                    bounds: slot + offset,
                    border: highlight.border,
                    ..renderer::Quad::default()
                },
                highlight.background,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &R,
    ) -> mouse::Interaction {
        self.grid.as_widget().mouse_interaction(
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
        self.grid.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.child(0),
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use iced::{advanced::clipboard, widget::Space};

    #[test]
    fn held_pointer_previews_neighbor_motion_and_release_matches_slot() {
        let (mut panes, first) = pane_grid::State::new(());
        let (second, _) = panes.split(pane_grid::Axis::Vertical, first, ()).unwrap();
        let grid: Element<'_, pane_grid::DragEvent, Theme, ()> =
            pane_grid::PaneGrid::new(&panes, |_, _, _| {
                pane_grid::Content::new(Space::new())
                    .title_bar(super::super::workspace::title("Pane"))
            })
            .spacing(10)
            .on_drag(|event| event)
            .into();
        let mut widget = animated(&panes, Some(first), grid);
        let mut tree = Tree::new(widget.as_widget());
        let size = Size::new(600.0, 300.0);
        let node =
            widget
                .as_widget_mut()
                .layout(&mut tree, &(), &layout::Limits::new(Size::ZERO, size));
        let mut messages = Vec::new();
        for (event, point) in [
            (
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Point::new(22.0, 24.0),
            ),
            (
                Event::Mouse(mouse::Event::CursorMoved {
                    position: Point::new(450.0, 240.0),
                }),
                Point::new(450.0, 240.0),
            ),
        ] {
            widget.as_widget_mut().update(
                &mut tree,
                &event,
                Layout::new(&node),
                mouse::Cursor::Available(point),
                &(),
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
                &Rectangle::with_size(size),
            );
        }
        let motion = tree.state.downcast_ref::<Motion>();
        let started = motion.started.unwrap();
        let midway = motion.regions(started + DURATION / 2);
        assert!(midway[&second].x > motion.to[&second].x);
        assert!(midway[&second].x < motion.from[&second].x);
        let slot = motion.slot.unwrap();
        widget.as_widget_mut().update(
            &mut tree,
            &Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            Layout::new(&node),
            mouse::Cursor::Available(Point::new(450.0, 240.0)),
            &(),
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(size),
        );
        let (pane, target) = messages
            .into_iter()
            .find_map(|event| match event {
                pane_grid::DragEvent::Dropped { pane, target } => Some((pane, target)),
                _ => None,
            })
            .unwrap();
        drop(widget);
        panes.drop(pane, target);
        let committed = panes.layout().pane_regions(10.0, 50.0, size);
        assert_eq!(slot, committed[&first]);
    }

    #[test]
    fn ordinary_resizing_uses_new_geometry() {
        let (mut panes, first) = pane_grid::State::new(());
        let (_, split) = panes.split(pane_grid::Axis::Vertical, first, ()).unwrap();
        let mut tree = Tree::empty();
        for ratio in [0.5, 0.7] {
            panes.resize(split, ratio);
            let grid: Element<'_, (), Theme, ()> =
                pane_grid::PaneGrid::new(&panes, |_, _, _| pane_grid::Content::new(Space::new()))
                    .spacing(10)
                    .into();
            let mut widget = animated(&panes, None, grid);
            tree.diff(widget.as_widget());
            let _node = widget.as_widget_mut().layout(
                &mut tree,
                &(),
                &layout::Limits::new(Size::ZERO, Size::new(600.0, 300.0)),
            );
            let motion = tree.state.downcast_ref::<Motion>();
            let expected = panes
                .layout()
                .pane_regions(10.0, 50.0, Size::new(600.0, 300.0));
            assert_eq!(motion.regions(Instant::now()), expected);
        }
    }
}
