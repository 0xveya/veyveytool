//! Rearranging a page: its groups move by their title, and while its layout is
//! edited everything on it is a card to move or hide.
use super::{controls::ShownGroup, edit::Edit, tiles::Frame, *};
use gpui::component::menu::DropdownMenu as _;
use veyveytool_core::{arrangement::Arrangement, controls::Group};

/// Whatever is shown beside a pane.
const ALL_PANES: veyveytool_core::controls::Beside = veyveytool_core::controls::Beside {
    values: true,
    actions: true,
};
/// How far from a group one is still dropped next to it.
pub(super) const REACH: f32 = 48.;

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
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::app) struct GroupKey {
    pub(super) scope: Scope,
    pub(super) context: FeatureContext,
    pub(super) pane: ControlPane,
    pub(super) key: SharedString,
}

/// Where a group and everything in it was last drawn.
#[derive(Default)]
pub(in crate::app) struct Places {
    pub(super) group: Cell<Bounds<Pixels>>,
    /// Only while a page is edited.
    pub(super) items: std::cell::RefCell<Vec<Bounds<Pixels>>>,
}

pub(in crate::app) type GroupPlaces =
    std::cell::RefCell<std::collections::HashMap<GroupKey, Rc<Places>>>;

/// The title of a group and what's below it.
type Content = (Option<Div>, Div);

/// A group being moved. The others make room as it goes.
pub(in crate::app) struct GroupDrag {
    group: GroupKey,
    /// The groups of its pane as they are shown.
    names: Rc<[SharedString]>,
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

    pub(super) fn group(&self) -> &GroupKey {
        &self.group
    }

    pub(super) fn position(&self) -> Point<Pixels> {
        self.position
    }
}

/// How far a point is from a rectangle.
pub(super) fn distance(position: Point<Pixels>, bounds: Bounds<Pixels>) -> f32 {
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
fn drop_place<'a>(
    position: Point<Pixels>,
    groups: &[(&'a str, Bounds<Pixels>)],
    reach: f32,
) -> Option<(&'a str, bool)> {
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
                self.start_editing();
            }
            Arrange::Group {
                context,
                group,
                shown,
            } => {
                (self.panes.pages).edit(context, |page| page.show_group(&group, shown));
                self.remember_page(false);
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

    /// The panes and groups that aren't shown on a page, and what brings them
    /// back.
    pub(super) fn hidden_parts(&self, context: FeatureContext) -> Vec<(SharedString, Action)> {
        let Some(page) = self.panes.pages.get(context) else {
            return Vec::new();
        };
        let panes = page.hidden_panes().iter().map(|pane| {
            let show = Arrange::Pane {
                context,
                pane: *pane,
                shown: true,
            };
            (pane.label().into(), Action::Arrange(show))
        });
        let groups = self.page_groups(context, ALL_PANES, false);
        let groups = page.hidden_groups().map(|key| {
            let group = groups.iter().find(|group| &*group.key == key);
            let name = group.map_or_else(|| key.to_owned().into(), group_label);
            let show = Arrange::Group {
                context,
                group: key.to_owned(),
                shown: true,
            };
            (name, Action::Arrange(show))
        });
        panes.chain(groups).collect()
    }

    /// Changes of a page to take back, and the way out.
    pub(in crate::app) fn arrange_bar(&self, context: FeatureContext, cx: &Context<Self>) -> Div {
        let hidden = self.hidden_parts(context);
        let desktop = cx.entity();
        let step = |id, glyph, tip, edit, is_ready| {
            self.icon_button(id, glyph, tip, Action::EditPage(edit), is_ready, cx)
        };
        let (can_undo, can_redo) = self.panes.edit.can_step();
        // Pages with controls have them beside the page.
        let has_list = !self.has_drawer(context) && !hidden.is_empty();
        row()
            .flex_shrink_0()
            .gap_2()
            .child(step(
                "arrange-undo",
                "undo",
                "Undo · Ctrl+Z",
                Edit::Undo,
                can_undo,
            ))
            .child(step(
                "arrange-redo",
                "redo",
                "Redo · Ctrl+Shift+Z",
                Edit::Redo,
                can_redo,
            ))
            .when(has_list, |s| {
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

    pub(super) fn group_places(&self, group: &GroupKey) -> Rc<Places> {
        let mut places = self.ui.group_places.borrow_mut();
        if let Some(places) = places.get(group) {
            return places.clone();
        }
        places.entry(group.clone()).or_default().clone()
    }

    /// A group with its title, which moves it. `ghost` is drawn once more where
    /// the pointer is while it's moved.
    pub(super) fn group_view(
        &self,
        group: GroupKey,
        shown: &ShownGroup,
        names: &Rc<[SharedString]>,
        frame: Frame,
        ((heading, tiles), ghost): (Content, Option<Content>),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let context = group.context;
        let pane = Pane::Control(group.pane);
        let arranging = self.is_arranging(group.scope, context, pane);
        let is_boxed = frame.is_card || frame.is_outlined || arranging;
        let movable = !self.is_detached(context, pane);
        let places = self.group_places(&group);
        if arranging {
            let mut items = places.items.borrow_mut();
            items.resize(shown.group.items.len(), Bounds::default());
        }
        let drawn = self.panes.edit.drawn();
        let key = group.key.clone();
        let is_picked = arranging && self.panes.edit.is_picked_group(&key);
        let grab = |s: Stateful<Div>| {
            let (group, names) = (group.clone(), names.clone());
            s.cursor_grab().on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.begin_group_drag(group.clone(), names.clone(), event.position, cx);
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
                .child(content)
        };
        let heading = heading.map(|heading| {
            let heading = heading.id("title");
            match () {
                // Beside the button that hides it.
                () if arranging => heading.pr(dp(20.)),
                () if movable => grab(heading),
                () => heading,
            }
        });
        let drag = (self.panes.group.as_ref()).filter(|drag| drag.active && drag.group == group);
        let moving = drag.zip(ghost).map(|(drag, (heading, tiles))| {
            // Without a card, it gets some room around it.
            let room = dp(if is_boxed { 0. } else { 12. });
            let copy = lifted()
                .id("moving")
                .p(room)
                .w(drag.size.width + room * 2.)
                .child(inside(heading.map(|heading| heading.id("title")), tiles));
            let at = drag.position - drag.grab - point(room, room);
            gpui::deferred(gpui::anchored().position(at).child(copy)).with_priority(1)
        });
        let is_moving = moving.is_some();
        div()
            .id(SharedString::from(format!("group-{key}")))
            .relative()
            .flex_shrink_0()
            .max_w_full()
            .rounded_lg()
            .when(frame.is_card || arranging, |s| s.bg(SURFACE.rgb()))
            .when(frame.is_outlined, |s| {
                s.border_1().border_color(BORDER.rgb())
            })
            // Below what's in it, which has something to take it by as well.
            .when(arranging, |s| s.child(grab(self.cover("move"))))
            .child(inside(heading, tiles).when(is_moving, |s| s.opacity(0.)))
            .when(arranging && !is_moving, |s| {
                s.child(self.away_button(context, shown.group, cx))
            })
            // Over it, as a border of its own would leave less room inside.
            .children(is_picked.then(|| {
                let ring = div().absolute().inset_0().rounded_lg();
                ring.border_1().border_color(ACCENT.rgb())
            }))
            .when(is_moving, |s| s.bg(landing(ACCENT.get())))
            .children(moving)
            .on_prepaint(move |at, _, _| {
                places.group.set(at);
                drawn.set(drawn.get() + 1);
            })
    }

    /// Hides a group, or deletes one of one's own.
    fn away_button(&self, context: FeatureContext, group: &Group, cx: &Context<Self>) -> Div {
        let name = group_label(group);
        let (glyph, tip, action) = if group.is_own {
            let action = Action::EditPage(Edit::RemoveGroup(group.key.clone()));
            ("delete", format!("Delete {name}"), action)
        } else {
            let hide = Arrange::Group {
                context,
                group: group.key.to_string(),
                shown: false,
            };
            ("close", format!("Hide {name}"), Action::Arrange(hide))
        };
        div().absolute().top_2().right_2().child(
            self.icon_button("hide", glyph, tip, action, true, cx)
                .xsmall(),
        )
    }

    /// Over what does nothing while the layout is edited. A drag needs the
    /// pointer to reach the window below.
    pub(super) fn cover(&self, id: impl Into<gpui::ElementId>) -> Stateful<Div> {
        let dragging = self.panes.drag.is_some()
            || self.panes.group.is_some()
            || self.panes.edit.is_dragging();
        (div().id(id).absolute().inset_0()).when(!dragging, |s| s.block_mouse_except_scroll())
    }

    fn begin_group_drag(
        &mut self,
        group: GroupKey,
        names: Rc<[SharedString]>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let bounds = self.group_places(&group).group.get();
        let before = self.panes.pages.page(group.context);
        self.panes.group = Some(GroupDrag {
            group,
            names,
            origin: position,
            position,
            grab: position - bounds.origin,
            size: bounds.size,
            active: false,
            before,
        });
        self.scroll_with_drag(cx);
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
        let (group, names) = (drag.group.clone(), drag.names.clone());
        let page = self.panes.pages.page(group.context);
        let groups: Vec<_> = (names.iter())
            .filter(|key| !page.is_hidden(key))
            .map(|key| {
                let place = GroupKey {
                    key: key.clone(),
                    ..group.clone()
                };
                (&**key, self.group_places(&place).group.get())
            })
            .collect();
        let reach = REACH * scale::factor();
        if let Some((target, before)) = drop_place(position, &groups, reach)
            && *target != *group.key
        {
            let names: Vec<&str> = names.iter().map(|key| &**key).collect();
            (self.panes.pages).edit(group.context, |page| {
                page.move_group(&names, &group.key, target, before)
            });
        }
        true
    }

    /// Lets go of a group, which stays where it is shown.
    pub(super) fn drop_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = self.panes.group.take() {
            if !drag.active {
                if self.panes.arranging {
                    self.pick_group(&drag.group.key, window, cx);
                }
                return;
            }
            self.remember_page(false);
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
}

/// What to call a group where it needs a name.
pub(super) fn group_label(group: &Group) -> SharedString {
    match () {
        () if !group.title.is_empty() => group.title.clone().into(),
        () if group.is_own => "Group".into(),
        // The first buttons of a page.
        () if group.key.is_empty() => "Basic".into(),
        () => group.key.clone().into(),
    }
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
