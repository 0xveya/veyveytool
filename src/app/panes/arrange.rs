//! Rearranging a page: its groups move by their title, and while its layout is
//! edited everything on it is a card to move or hide.
use super::{tiles::Frame, *};
use gpui::component::menu::DropdownMenu as _;
use veyveytool_core::arrangement::Arrangement;

/// How far from a group one is still dropped next to it.
const REACH: f32 = 48.;

#[derive(Clone, Debug)]
pub(in crate::app) enum Arrange {
    /// Start or stop editing the layout of the open page.
    Edit(bool),
    Group {
        context: FeatureContext,
        group: String,
        shown: bool,
    },
    Pane {
        context: FeatureContext,
        pane: Pane,
        shown: bool,
    },
}

/// One group in a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::app) struct GroupKey {
    pub(super) scope: Scope,
    pub(super) context: FeatureContext,
    pub(super) pane: ControlPane,
    pub(super) title: &'static str,
}

/// Where each group was last drawn.
pub(in crate::app) type GroupBounds =
    std::cell::RefCell<std::collections::HashMap<GroupKey, Rc<Cell<Bounds<Pixels>>>>>;

/// A group being moved. The others make room as it goes.
pub(in crate::app) struct GroupDrag {
    group: GroupKey,
    /// The groups of its pane in their default order.
    names: Rc<[&'static str]>,
    origin: Point<Pixels>,
    position: Point<Pixels>,
    /// From the corner of the group to where it was taken.
    grab: Point<Pixels>,
    size: Size<Pixels>,
    active: bool,
    /// How the page was before, to go back to.
    before: Arrangement,
}

impl GroupDrag {
    pub(in crate::app) fn is_active(&self) -> bool {
        self.active
    }
}

/// How far a point is from a rectangle.
fn distance(position: Point<Pixels>, bounds: Bounds<Pixels>) -> f32 {
    let outside = |at: Pixels, low: Pixels, high: Pixels| {
        f32::from(low - at).max(f32::from(at - high)).max(0.)
    };
    outside(position.x, bounds.left(), bounds.right()).hypot(outside(
        position.y,
        bounds.top(),
        bounds.bottom(),
    ))
}

/// The group one dropped at `position` goes next to, and whether before it.
fn drop_place(
    position: Point<Pixels>,
    groups: &[(&'static str, Bounds<Pixels>)],
    reach: f32,
) -> Option<(&'static str, bool)> {
    let (title, bounds) = (groups.iter())
        .map(|group| (group, distance(position, group.1)))
        .filter(|(_, distance)| *distance <= reach)
        .min_by(|(_, a), (_, b)| a.total_cmp(b))?
        .0;
    let before = if position.y < bounds.top() {
        true
    } else if position.y > bounds.bottom() {
        false
    } else {
        position.x < bounds.center().x
    };
    Some((title, before))
}

impl Desktop {
    /// Whether the layout of the page a pane is on is being edited.
    pub(super) fn is_arranging(&self, scope: Scope, context: FeatureContext, pane: Pane) -> bool {
        self.panes.arranging && scope == Scope::Feature(context) && !self.is_detached(context, pane)
    }

    /// The layout of a page with what else was rearranged, if it has panes.
    pub(in crate::app) fn arranged_page(
        &mut self,
        context: FeatureContext,
    ) -> Option<veyveytool_core::presets::Page> {
        let layout = self.workspace.ensure(context).layout.clone()?;
        Some((layout, self.panes.pages.page(context)))
    }

    fn is_detached(&self, context: FeatureContext, pane: Pane) -> bool {
        (self.panes.detached.iter()).any(|d| d.context == context && d.pane == pane)
    }

    /// The panes of a feature that aren't on its page.
    pub(in crate::app) fn absent_panes(&self, context: FeatureContext) -> Vec<Pane> {
        let detached = (self.panes.detached.iter())
            .filter(|d| d.context == context)
            .map(|d| d.pane);
        let mut panes = self.panes.pages.page(context).hidden_panes().to_vec();
        panes.extend(detached);
        panes
    }

    pub(in crate::app) fn arrange_action(&mut self, action: Arrange, cx: &mut Context<Self>) {
        // Cards are taller than what's in them.
        self.ui.measure += 1;
        match action {
            Arrange::Edit(on) => {
                self.panes.arranging = on;
                self.panes.zoomed = None;
            }
            Arrange::Group {
                context,
                group,
                shown,
            } => {
                (self.panes.pages).edit(context, |page| page.show_group(&group, shown));
                self.save_now(super::super::saver::SaveTarget::Pages, cx);
            }
            Arrange::Pane {
                context,
                pane,
                shown,
            } => {
                let feature = self.workspace.ensure(context);
                if shown {
                    feature.dock(pane);
                } else if (feature.layout.as_ref()).is_some_and(|l| l.values().len() > 1) {
                    feature.detach(pane);
                } else {
                    return;
                }
                (self.panes.pages).edit(context, |page| page.show_pane(pane, shown));
                self.store_layout(context, cx);
                self.save_now(super::super::saver::SaveTarget::Pages, cx);
            }
        }
        cx.notify();
    }

    /// What is hidden on a page, to bring it back, and the way out.
    pub(in crate::app) fn arrange_bar(&self, context: FeatureContext, cx: &Context<Self>) -> Div {
        let page = self.panes.pages.page(context);
        let hidden: Vec<(String, Action)> = (page.hidden_panes().iter())
            .map(|pane| {
                let show = Arrange::Pane {
                    context,
                    pane: *pane,
                    shown: true,
                };
                (pane.label().to_owned(), Action::Arrange(show))
            })
            .chain(page.hidden_groups().map(|group| {
                let show = Arrange::Group {
                    context,
                    group: group.to_owned(),
                    shown: true,
                };
                (group_label(group).to_owned(), Action::Arrange(show))
            }))
            .collect();
        let desktop = cx.entity();
        row()
            .flex_shrink_0()
            .gap_2()
            .when(!hidden.is_empty(), |s| {
                s.child(
                    Button::new("arrange-hidden")
                        .ghost()
                        .label(format!("{} hidden", hidden.len()))
                        .dropdown_caret(true)
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                            for (name, action) in &hidden {
                                menu = menu.item(Desktop::menu_action(
                                    &desktop,
                                    format!("Show {name}"),
                                    action.clone(),
                                ));
                            }
                            menu
                        }),
                )
            })
            .child(
                self.button(
                    "arrange-reset",
                    "Reset",
                    Action::ResetLayout(context),
                    true,
                    cx,
                )
                .ghost(),
            )
            .child(
                self.button(
                    "arrange-done",
                    "Done",
                    Action::Arrange(Arrange::Edit(false)),
                    true,
                    cx,
                )
                .primary(),
            )
    }

    fn group_bounds(&self, group: GroupKey) -> Rc<Cell<Bounds<Pixels>>> {
        let mut bounds = self.ui.group_bounds.borrow_mut();
        bounds.entry(group).or_default().clone()
    }

    /// A group with its title, which moves it. `content` is called again for
    /// the copy that follows the pointer.
    pub(super) fn group_view(
        &self,
        group: GroupKey,
        names: &Rc<[&'static str]>,
        frame: Frame,
        content: impl Fn() -> (Option<Div>, Div),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let GroupKey {
            scope,
            context,
            pane,
            title,
        } = group;
        let pane = Pane::Control(pane);
        let arranging = self.is_arranging(scope, context, pane);
        let is_boxed = frame.is_card || frame.is_outlined || arranging;
        let movable = !self.is_detached(context, pane);
        let bounds = self.group_bounds(group);
        let drag = (self.panes.group.as_ref()).filter(|drag| drag.active && drag.group == group);
        let grab = |s: Stateful<Div>| {
            let names = names.clone();
            s.cursor_grab().on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.begin_group_drag(group, names.clone(), event.position);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
        };
        let inside = |heading: Option<Stateful<Div>>, content: Div| {
            column()
                .gap_2()
                .when(is_boxed, |s| s.py(dp(12.)).px(dp(frame.padding)))
                .children(heading)
                .child(content.when(arranging, |s| s.opacity(0.6)))
        };
        let (heading, tiles) = content();
        let heading = heading.map(|heading| {
            let heading = heading.id("title");
            if movable && !arranging {
                grab(heading)
            } else {
                heading
            }
        });
        div()
            .id(SharedString::from(format!("group-{title}")))
            .relative()
            .flex_shrink_0()
            .max_w_full()
            .rounded_lg()
            .when(frame.is_card || arranging, |s| s.bg(SURFACE.rgb()))
            .when(frame.is_outlined, |s| {
                s.border_1().border_color(BORDER.rgb())
            })
            .child(inside(heading, tiles).when(drag.is_some(), |s| s.opacity(0.)))
            .when(arranging, |s| {
                let hide = Arrange::Group {
                    context,
                    group: title.into(),
                    shown: false,
                };
                // Over the tiles, which do nothing meanwhile.
                s.child(grab(self.cover())).child(
                    div().absolute().top_2().right_2().child(
                        self.icon_button(
                            "hide",
                            "close",
                            format!("Hide {}", group_label(title)),
                            Action::Arrange(hide),
                            true,
                            cx,
                        )
                        .xsmall(),
                    ),
                )
            })
            .when_some(drag, |s, drag| {
                let (heading, tiles) = content();
                // Without a card, it gets some room around it.
                let room = dp(if is_boxed { 0. } else { 12. });
                let copy = lifted()
                    .id("moving")
                    .p(room)
                    .w(drag.size.width + room * 2.)
                    .child(inside(heading.map(|heading| heading.id("title")), tiles));
                s.bg(landing(ACCENT.get())).child(
                    gpui::deferred(
                        gpui::anchored()
                            .position(drag.position - drag.grab - point(room, room))
                            .child(copy),
                    )
                    .with_priority(1),
                )
            })
            .on_prepaint(move |at, _, _| bounds.set(at))
    }

    /// Over what does nothing while the layout is edited. A drag needs the
    /// pointer to reach the window below.
    pub(super) fn cover(&self) -> Stateful<Div> {
        let dragging = self.panes.drag.is_some() || self.panes.group.is_some();
        (div().id("move").absolute().inset_0()).when(!dragging, |s| s.block_mouse_except_scroll())
    }

    fn begin_group_drag(
        &mut self,
        group: GroupKey,
        names: Rc<[&'static str]>,
        position: Point<Pixels>,
    ) {
        let bounds = self.group_bounds(group).get();
        self.panes.group = Some(GroupDrag {
            group,
            names,
            origin: position,
            position,
            grab: position - bounds.origin,
            size: bounds.size,
            active: false,
            before: self.panes.pages.page(group.context),
        });
    }

    /// Follows the pointer with a group; whether the frame needs redrawing.
    pub(super) fn move_group(&mut self, position: Point<Pixels>) -> bool {
        let Some(drag) = &mut self.panes.group else {
            return false;
        };
        drag.position = position;
        let far = position - drag.origin;
        if !drag.active && f32::from(far.x).abs() + f32::from(far.y).abs() < DRAG_STARTS {
            return false;
        }
        drag.active = true;
        let (group, names) = (drag.group, drag.names.clone());
        let page = self.panes.pages.page(group.context);
        let groups: Vec<_> = (names.iter())
            .filter(|title| !page.is_hidden(title))
            .map(|title| (*title, self.group_bounds(GroupKey { title, ..group }).get()))
            .collect();
        let reach = REACH * scale::factor();
        if let Some((target, before)) = drop_place(position, &groups, reach)
            && target != group.title
        {
            (self.panes.pages).edit(group.context, |page| {
                page.move_group(&names, group.title, target, before)
            });
        }
        true
    }

    /// Lets go of a group, which stays where it is shown.
    pub(super) fn drop_group(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.panes.group.take().filter(|drag| drag.active) {
            if self.panes.pages.page(drag.group.context) != drag.before {
                self.save_now(super::super::saver::SaveTarget::Pages, cx);
            }
            self.ui.measure += 1;
            cx.notify();
        }
    }

    /// Puts a group being moved back; whether there was one.
    pub(in crate::app) fn cancel_group(&mut self) -> bool {
        let Some(drag) = self.panes.group.take() else {
            return false;
        };
        self.panes.pages.set(drag.group.context, drag.before);
        true
    }

    /// The groups of a pane as the user arranged them. A search also finds
    /// what is hidden.
    pub(super) fn arranged<T>(
        &self,
        context: FeatureContext,
        groups: Vec<(&'static str, T)>,
    ) -> Vec<(&'static str, T)> {
        let page = self.panes.pages.page(context);
        let searching = (self.workspace.features.iter())
            .any(|f| f.context == context && !f.filter.trim().is_empty());
        let mut groups = page.sort(groups);
        groups.retain(|(title, _)| searching || !page.is_hidden(title));
        groups
    }
}

/// The name of a group; the first buttons of a page have none on it.
pub(super) fn group_label(title: &str) -> &str {
    if title.is_empty() { "Basic" } else { title }
}

#[cfg(test)]
mod tests {
    use super::{Bounds, Pixels, distance, drop_place, point, px, size};

    fn at(x: f32, y: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(200.), px(60.)),
        }
    }

    #[test]
    fn a_group_is_dropped_on_the_near_side_of_the_nearest_one() {
        let groups = [("a", at(0., 0.)), ("b", at(224., 0.)), ("c", at(0., 80.))];
        let place = |x, y| drop_place(point(px(x), px(y)), &groups, 48.);
        assert_eq!(place(20., 30.), Some(("a", true)));
        assert_eq!(place(180., 30.), Some(("a", false)));
        assert_eq!(place(230., 30.), Some(("b", true)));
        // Beside the last of a line, and below all of them.
        assert_eq!(place(230., 110.), Some(("c", false)));
        assert_eq!(place(20., 170.), Some(("c", false)));
        assert_eq!(place(20., 400.), None);
        assert_eq!(distance(point(px(-3.), px(-4.)), at(0., 0.)), 5.);
    }
}
