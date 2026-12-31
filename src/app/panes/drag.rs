use super::*;

/// How much of a split its first side gets when its divider is dragged here,
/// and how long the split is.
fn resize_ratio(position: Point<Pixels>, bounds: Bounds<Pixels>, horizontal: bool) -> (f32, f32) {
    if horizontal {
        (
            (position.y - bounds.origin.y) / bounds.size.height,
            f32::from(bounds.size.height),
        )
    } else {
        (
            (position.x - bounds.origin.x) / bounds.size.width,
            f32::from(bounds.size.width),
        )
    }
}

/// The side of a pane that one dropped on it goes to: whether above or below
/// (else beside), and whether before. Near where two sides meet it stays on the
/// `previous` one, so it doesn't flicker.
fn drop_side(
    position: Point<Pixels>,
    bounds: Bounds<Pixels>,
    previous: Option<(bool, bool)>,
) -> (bool, bool) {
    const STICKY: f32 = 0.08;
    let x = (position.x - bounds.origin.x) / bounds.size.width;
    let y = (position.y - bounds.origin.y) / bounds.size.height;
    let (from_x, from_y) = ((x - 0.5).abs(), (y - 0.5).abs());
    let horizontal = match previous {
        Some((horizontal, _)) if (from_y - from_x).abs() < STICKY => horizontal,
        _ => from_y > from_x,
    };
    let fraction = if horizontal { y } else { x };
    let before = match previous {
        Some((axis, before)) if axis == horizontal && (fraction - 0.5).abs() < STICKY => before,
        _ => fraction < 0.5,
    };
    (horizontal, before)
}

impl Desktop {
    /// Track the pointer during a drag or resize; returns whether the frame
    /// needs redrawing.
    pub(in crate::app) fn pointer(&mut self, position: Point<Pixels>) -> bool {
        let mut changed = self.move_group(position) | self.move_item(position);
        if let Some(resize) = &self.panes.resize {
            changed = true;
            let (ratio, total) = resize_ratio(position, resize.bounds, resize.horizontal);
            let (path, horizontal) = (resize.path.clone(), resize.horizontal);
            match resize.scope {
                Scope::Feature(context) => {
                    if horizontal {
                        self.keep_fitted(context);
                    }
                    if let Some(layout) = &mut self.workspace.ensure(context).layout {
                        set_ratio(layout, &path, horizontal, ratio, total);
                    }
                }
                Scope::Custom(id) => {
                    if let Some(layout) = self
                        .workspaces
                        .store
                        .get_mut(id)
                        .and_then(|w| w.layout.as_mut())
                    {
                        set_ratio(layout, &path, horizontal, ratio, total);
                    }
                }
            }
        }
        if let Some(drag) = &mut self.panes.drag {
            drag.position = position;
            if !drag.active
                && (position.x - drag.origin.x).abs() + (position.y - drag.origin.y).abs()
                    < px(DRAG_STARTS)
            {
                return changed;
            }
            drag.active = true;
            changed = true;
            let target = (drag.hitboxes.iter())
                .find(|(slot, bounds)| *slot != drag.pane && bounds.contains(&position))
                .map(|(slot, bounds)| {
                    let previous = (drag.target)
                        .filter(|(previous, ..)| previous == slot)
                        .map(|(_, horizontal, before)| (horizontal, before));
                    let (horizontal, before) = drop_side(position, *bounds, previous);
                    (*slot, horizontal, before)
                });
            if target != drag.target {
                drag.from = drag.geometry();
                drag.to = drag.hitboxes.clone();
                if let Some((slot, horizontal, before)) = target
                    && let Some(mut layout) = drag.layout.clone().without(drag.pane)
                    && layout.split(slot, drag.pane, horizontal, before)
                {
                    if drag.narrow {
                        let width = scale::units(drag.area.size.width);
                        layout = super::fit::in_columns(&layout, width);
                    }
                    drag.to.clear();
                    pane_rects(&layout, drag.area, &mut drag.to);
                }
                drag.changed = std::time::Instant::now();
                drag.target = target;
            }
        }
        changed
    }

    pub(super) fn scope_layout(&mut self, scope: Scope) -> Option<Layout<Slot>> {
        match scope {
            Scope::Feature(context) => self.fitted_layout(context),
            Scope::Custom(id) => self.workspaces.store.get(id).and_then(|w| w.layout.clone()),
        }
    }

    pub(super) fn save_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        match scope {
            Scope::Feature(context) => self.store_layout(context, cx),
            // Same file as notes and names: only the serialized writer touches it.
            Scope::Custom(_) => self.save_now(super::super::saver::SaveTarget::Workspaces, cx),
        }
    }

    pub(super) fn begin_drag(
        &mut self,
        scope: Scope,
        slot: Slot,
        label: SharedString,
        position: Point<Pixels>,
        window: &Window,
    ) {
        let Some(layout) = self.scope_layout(scope) else {
            return;
        };
        let hitboxes: Vec<_> = layout
            .values()
            .into_iter()
            .filter_map(|slot| {
                self.ui
                    .bounds
                    .get(&scope.slot_key(slot))
                    .map(|bounds| (slot, bounds.get()))
            })
            .collect();
        let Some(area) = self
            .ui
            .bounds
            .get(&scope.area_key())
            .map(|bounds| bounds.get())
        else {
            return;
        };
        self.panes.drag = Some(Drag {
            scope,
            pane: slot,
            label,
            position,
            target: None,
            origin: position,
            active: false,
            layout,
            from: hitboxes.clone(),
            to: hitboxes.clone(),
            hitboxes,
            changed: std::time::Instant::now(),
            area,
            narrow: super::fit::narrow(window).is_some(),
        });
    }

    pub(in crate::app) fn release(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drop_group(window, cx);
        self.drop_item(window, cx);
        if self.panes.drag.is_none() && self.panes.resize.is_none() {
            return;
        }
        if let Some(resize) = self.panes.resize.take() {
            self.save_scope(resize.scope, cx);
        }
        if let Some(drag) = self.panes.drag.take().filter(|drag| drag.active) {
            let outside = position.x < px(0.)
                || position.y < px(0.)
                || position.x > window.viewport_size().width
                || position.y > window.viewport_size().height;
            match (drag.scope, drag.target) {
                (Scope::Feature(context), Some((target, horizontal, before))) => {
                    if let (Some((_, source)), Some((_, target))) =
                        (drag.pane.context(), target.context())
                        && self
                            .workspace
                            .ensure(context)
                            .move_pane(source, target, horizontal, before)
                    {
                        self.save_scope(drag.scope, cx);
                    }
                }
                (Scope::Custom(id), Some((target, horizontal, before))) => {
                    if let Some(workspace) = self.workspaces.store.get_mut(id)
                        && let Some(mut layout) =
                            workspace.layout.clone().and_then(|l| l.without(drag.pane))
                        && layout.split(target, drag.pane, horizontal, before)
                    {
                        workspace.layout = Some(layout);
                        self.save_scope(drag.scope, cx);
                    }
                }
                (Scope::Feature(context), None) if outside => {
                    if let Some((_, pane)) = drag.pane.context() {
                        self.pop_out(context, pane, cx);
                    }
                }
                _ => {}
            }
        }
        cx.notify();
        cx.refresh_windows();
    }
}

#[cfg(test)]
mod tests {
    use super::{Bounds, Pixels, drop_side, point, px, resize_ratio, size};

    fn bounds() -> Bounds<Pixels> {
        Bounds {
            origin: point(px(100.), px(50.)),
            size: size(px(200.), px(400.)),
        }
    }

    #[test]
    fn a_pane_goes_to_the_side_it_is_nearest_to() {
        let at = |x, y| drop_side(point(px(x), px(y)), bounds(), None);
        let (above, below) = ((true, true), (true, false));
        let (left, right) = ((false, true), (false, false));
        assert_eq!(at(200., 60.), above);
        assert_eq!(at(200., 440.), below);
        assert_eq!(at(110., 250.), left);
        assert_eq!(at(290., 250.), right);
    }

    #[test]
    fn a_target_holds_on_until_the_pointer_is_clearly_past_it() {
        let at = |x, y, previous| drop_side(point(px(x), px(y)), bounds(), previous);
        // On the diagonal, both sides are as near.
        assert_eq!(at(130., 105., None), (true, true));
        assert_eq!(at(130., 105., Some((false, true))), (false, true));
        assert_eq!(at(130., 60., Some((false, true))), (true, true));
        // Just past the middle.
        assert_eq!(at(190., 250., Some((false, false))), (false, false));
        assert_eq!(at(180., 250., Some((false, false))), (false, true));
    }

    #[test]
    fn dividers_follow_the_pointer_along_their_axis() {
        let at = point(px(150.), px(150.));
        assert_eq!(resize_ratio(at, bounds(), false), (0.25, 200.));
        assert_eq!(resize_ratio(at, bounds(), true), (0.25, 400.));
        // Outside; `set_ratio` keeps it in.
        assert!(resize_ratio(point(px(0.), px(0.)), bounds(), true).0 < 0.);
    }
}
