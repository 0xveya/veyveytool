//! Dragging pins, workspaces and groups in the sidebar. As with panes, the rest
//! makes room while you drag, and letting go keeps the order you see.
use super::*;
use std::{cell::Cell, rc::Rc, time::Instant};

/// How long the others take to make room, in seconds.
const SLIDE: f32 = 0.09;

/// One thing in a list, with where it was when the drag began.
type Slot = (SidebarItem, f32, f32);

/// A list being reordered.
pub(in crate::app) struct Reorder {
    item: SidebarItem,
    /// Top and height of each item, in their first order.
    slots: Vec<Slot>,
    /// The order as shown.
    order: Vec<SidebarItem>,
    /// Where each item was drawn when `order` last changed.
    from: Vec<(SidebarItem, f32)>,
    changed: Instant,
    /// How far below its top the dragged item was grabbed.
    grab: f32,
    /// The pointer, once it moved.
    pointer: Option<f32>,
}

/// Where the dragged item goes with the pointer at `y`: past every item whose
/// near quarter the pointer is over. Measured where they were at first, so the
/// answer doesn't change as they move.
fn index_at(slots: &[Slot], item: SidebarItem, y: f32) -> usize {
    let start = slots.iter().position(|slot| slot.0 == item).unwrap_or(0);
    (slots.iter().enumerate())
        .filter(|(index, (_, top, height))| match index.cmp(&start) {
            std::cmp::Ordering::Less => y > top + height * 0.75,
            std::cmp::Ordering::Equal => false,
            std::cmp::Ordering::Greater => y > top + height * 0.25,
        })
        .count()
}

/// The top of each item when they are stacked in `order`, with the space
/// between them that they have now.
fn stacked(slots: &[Slot], order: &[SidebarItem]) -> Vec<(SidebarItem, f32)> {
    let Some((_, first, _)) = slots.first() else {
        return Vec::new();
    };
    let gaps: Vec<f32> = slots.windows(2).map(|w| w[1].1 - w[0].1 - w[0].2).collect();
    let mut top = *first;
    order
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let (_, _, height) = slots.iter().find(|slot| slot.0 == *item)?;
            let at = top;
            top += height + gaps.get(index).copied().unwrap_or(0.);
            Some((*item, at))
        })
        .collect()
}

impl Reorder {
    fn new(item: SidebarItem, grab: f32, slots: Vec<Slot>) -> Self {
        Self {
            item,
            order: slots.iter().map(|slot| slot.0).collect(),
            from: slots.iter().map(|slot| (slot.0, slot.1)).collect(),
            slots,
            changed: Instant::now(),
            grab,
            pointer: None,
        }
    }

    pub(in crate::app::views) fn is_sliding(&self) -> bool {
        self.changed.elapsed().as_secs_f32() < SLIDE
    }

    /// How far from its place an item is drawn.
    pub(super) fn offset(&self, item: SidebarItem) -> f32 {
        let of = |places: &[(SidebarItem, f32)]| {
            places.iter().find(|place| place.0 == item).map(|p| p.1)
        };
        let (Some(from), Some(to)) = (of(&self.from), of(&stacked(&self.slots, &self.order)))
        else {
            return 0.;
        };
        if item == self.item {
            return self.carried().map_or(0., |top| top - to);
        }
        let left = 1. - (self.changed.elapsed().as_secs_f32() / SLIDE).min(1.);
        (from - to) * left.powi(3)
    }

    /// The top of the dragged item, which stays under the pointer but inside
    /// its list.
    fn carried(&self) -> Option<f32> {
        let height = self.slots.iter().find(|slot| slot.0 == self.item)?.2;
        let (_, first, _) = self.slots.first()?;
        let (_, last, last_height) = self.slots.last()?;
        let top = self.pointer? - self.grab;
        Some(top.min(last + last_height - height).max(*first))
    }

    /// Follows the pointer; whether the order changed.
    fn follow(&mut self, y: f32) -> bool {
        self.pointer = Some(y);
        let index = index_at(&self.slots, self.item, y);
        if self.order.get(index) == Some(&self.item) {
            return false;
        }
        self.from = stacked(&self.slots, &self.order)
            .into_iter()
            .map(|(item, top)| (item, top + self.offset(item)))
            .collect();
        self.order.retain(|other| *other != self.item);
        self.order.insert(index.min(self.order.len()), self.item);
        self.changed = Instant::now();
        true
    }

    /// The item whose place the dragged one took.
    fn target(&self) -> Option<SidebarItem> {
        let index = self.order.iter().position(|item| *item == self.item)?;
        self.slots.get(index).map(|slot| slot.0)
    }

    /// `items` in the order shown, leaving those of other lists where they are.
    pub(in crate::app::views) fn sort<T>(
        &self,
        items: &mut [T],
        item_of: impl Fn(&T) -> SidebarItem,
    ) {
        let place = |item| self.order.iter().position(|other| *other == item);
        let Some(start) = items.iter().position(|item| place(item_of(item)).is_some()) else {
            return;
        };
        let end = start + self.order.len();
        if let Some(list) = items.get_mut(start..end) {
            list.sort_by_key(|item| place(item_of(item)));
        }
    }
}

impl Desktop {
    /// The list `item` can be moved in, as it is stored.
    fn sidebar_siblings(&self, item: SidebarItem) -> Vec<SidebarItem> {
        match item {
            SidebarItem::Pin(_) => {
                let game = self.context().game;
                (self.ui.pins.pins().iter())
                    .filter(|section| section.available(game))
                    .map(|section| SidebarItem::Pin(*section))
                    .collect()
            }
            SidebarItem::Workspace(id) => {
                let run = self.workspaces.store.get(id).map(|w| w.run.clone());
                (self.sidebar_workspaces())
                    .filter(|workspace| Some(&workspace.run) == run.as_ref())
                    .map(|workspace| SidebarItem::Workspace(workspace.id))
                    .collect()
            }
            SidebarItem::Group(_) => (self.ui.pins.groups().iter().copied())
                .map(SidebarItem::Group)
                .collect(),
        }
    }

    /// Makes an element of the sidebar draggable, and draws it where a drag puts
    /// it. `handle` is what can be grabbed.
    pub(super) fn reorderable(
        &self,
        item: SidebarItem,
        content: impl IntoElement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let bounds = self.sidebar_bounds(item);
        let reorder = self.ui.reorder.as_ref();
        let dragged = reorder.is_some_and(|reorder| reorder.item == item);
        let desktop = cx.weak_entity();
        div()
            .id(SharedString::from(format!("reorder-{item:?}")))
            .relative()
            .top(px(reorder.map_or(0., |reorder| reorder.offset(item))))
            .rounded_md()
            .on_prepaint(move |at, _, _| bounds.set(at))
            .on_drag(SidebarDrag, move |_, grab, _, cx| {
                let _ = desktop.update(cx, |this, cx| {
                    this.begin_reorder(item, f32::from(grab.y), cx);
                });
                // The item itself follows the pointer.
                cx.new(|_| gpui::Empty)
            })
            .map(|s| {
                if !dragged {
                    return s.child(content);
                }
                // Drawn last, so it passes over the others.
                let lifted = div().w_full().rounded_md().shadow_lg().bg(rgb(HOVER));
                s.child(gpui::deferred(lifted.child(content)))
            })
    }

    fn begin_reorder(&mut self, item: SidebarItem, grab: f32, cx: &mut Context<Self>) {
        let slots = (self.sidebar_siblings(item).into_iter())
            .map(|item| {
                let at = self.sidebar_bounds(item).get();
                (item, f32::from(at.top()), f32::from(at.size.height))
            })
            .collect();
        self.ui.reorder = Some(Reorder::new(item, grab, slots));
        cx.notify();
    }

    fn sidebar_bounds(&self, item: SidebarItem) -> Rc<Cell<Bounds<Pixels>>> {
        let mut bounds = self.ui.sidebar_bounds.borrow_mut();
        bounds.entry(item).or_default().clone()
    }

    pub(in crate::app) fn reorder_to(&mut self, y: Pixels, cx: &mut Context<Self>) {
        if let Some(reorder) = &mut self.ui.reorder {
            reorder.follow(f32::from(y));
            cx.notify();
        }
    }

    /// Keeps the order shown.
    pub(in crate::app) fn finish_reorder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reorder) = self.ui.reorder.take() else {
            return;
        };
        cx.notify();
        let Some(target) = reorder.target() else {
            return;
        };
        let pins = &self.ui.pins;
        let action = match (reorder.item, target) {
            (SidebarItem::Pin(from), SidebarItem::Pin(to)) => {
                steps_between(pins.pins().iter().copied(), from, to)
                    .map(|by| Action::Pin(PinEdit::Move(from, by)))
            }
            (SidebarItem::Workspace(from), SidebarItem::Workspace(to)) => {
                let ids = self.workspaces.store.entries.iter().map(|w| w.id);
                steps_between(ids, from, to).map(|by| Action::MoveWorkspace(from, by))
            }
            (SidebarItem::Group(from), SidebarItem::Group(to)) => {
                steps_between(pins.groups().iter().copied(), from, to)
                    .map(|by| Action::Pin(PinEdit::MoveGroup(from, by)))
            }
            _ => None,
        };
        if let Some(action) = action {
            self.action(action, window, cx);
        }
    }
}

/// How far `from` moves in `items` to take the place of `to`, if it isn't there.
fn steps_between<T: PartialEq>(
    items: impl Iterator<Item = T> + Clone,
    from: T,
    to: T,
) -> Option<isize> {
    let at = items.clone().position(|item| item == from)?;
    let target = items.clone().position(|item| item == to)?;
    (at != target).then(|| target as isize - at as isize)
}

#[cfg(test)]
mod tests {
    use super::{Reorder, SidebarItem, Slot, index_at, stacked, steps_between};

    const fn item(id: u64) -> SidebarItem {
        SidebarItem::Workspace(id)
    }

    /// Three rows of 32 with 4 between them, from 100 down.
    fn rows() -> Vec<Slot> {
        vec![
            (item(1), 100., 32.),
            (item(2), 136., 32.),
            (item(3), 172., 32.),
        ]
    }

    #[test]
    fn the_dragged_row_passes_another_as_soon_as_it_is_well_over_it() {
        let at = |id, y| index_at(&rows(), item(id), y);
        // From the top down, and past the end.
        assert_eq!(
            [116., 140., 146., 181., 900.].map(|y| at(1, y)),
            [0, 0, 1, 2, 2]
        );
        // From the bottom up.
        assert_eq!(
            [188., 165., 158., 120., 0.].map(|y| at(3, y)),
            [2, 2, 1, 0, 0]
        );
    }

    #[test]
    fn items_of_different_heights_stack_without_gaps_or_overlap() {
        let slots = [(item(1), 10., 200.), (item(2), 222., 50.)];
        assert_eq!(
            stacked(&slots, &[item(2), item(1)]),
            [(item(2), 10.), (item(1), 72.)]
        );
        assert!(stacked(&[], &[]).is_empty());
    }

    #[test]
    fn letting_go_keeps_the_order_shown() {
        let mut reorder = Reorder::new(item(1), 10., rows());
        assert!(!reorder.follow(116.), "it hasn't moved");
        assert!(reorder.follow(190.));
        assert_eq!(reorder.order, [item(2), item(3), item(1)]);
        assert_eq!(reorder.target(), Some(item(3)));
        // It stays under the pointer, but in the list.
        assert_eq!(reorder.carried(), Some(172.));
        assert_eq!(reorder.offset(item(1)), 0.);
        reorder.follow(181.);
        assert_eq!(reorder.offset(item(1)), -1.);
        // The others start sliding from where they were.
        assert!(reorder.offset(item(2)) > 30.);
        let mut shown = [9, 1, 2, 3, 8];
        reorder.sort(&mut shown, |id| item(*id));
        assert_eq!(shown, [9, 2, 3, 1, 8], "other runs stay in place");
        assert!(reorder.follow(0.));
        assert_eq!(reorder.target(), Some(item(1)), "back where it was");
    }

    #[test]
    fn a_moved_item_takes_the_place_of_its_target() {
        let steps = |from, to| steps_between([10, 20, 30].into_iter(), from, to);
        assert_eq!(steps(10, 30), Some(2));
        assert_eq!(steps(30, 20), Some(-1));
        assert_eq!(steps(20, 20), None);
        assert_eq!(steps(20, 99), None);
        assert_eq!(steps(99, 20), None);
    }
}
