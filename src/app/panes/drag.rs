use super::*;

impl Desktop {
    /// Track the pointer during a drag or resize; returns whether the frame
    /// needs redrawing.
    pub(in crate::app) fn pointer(&mut self, position: Point<Pixels>) -> bool {
        let mut changed = false;
        if let Some(resize) = &self.panes.resize {
            changed = true;
            let (ratio, total) = if resize.horizontal {
                (
                    (position.y - resize.bounds.origin.y) / resize.bounds.size.height,
                    f32::from(resize.bounds.size.height),
                )
            } else {
                (
                    (position.x - resize.bounds.origin.x) / resize.bounds.size.width,
                    f32::from(resize.bounds.size.width),
                )
            };
            let (path, horizontal) = (resize.path.clone(), resize.horizontal);
            match resize.scope {
                Scope::Feature(context) => {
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
                && (position.x - drag.origin.x).abs() + (position.y - drag.origin.y).abs() < px(6.)
            {
                return changed;
            }
            drag.active = true;
            changed = true;
            let mut target = None;
            for (slot, bounds) in &drag.hitboxes {
                if *slot == drag.pane || !bounds.contains(&position) {
                    continue;
                }
                let x = (position.x - bounds.origin.x) / bounds.size.width;
                let y = (position.y - bounds.origin.y) / bounds.size.height;
                let mut horizontal = (y - 0.5).abs() > (x - 0.5).abs();
                let previous = drag.target.filter(|(previous, _, _)| previous == slot);
                if let Some((_, axis, _)) = previous
                    && ((y - 0.5).abs() - (x - 0.5).abs()).abs() < 0.08
                {
                    horizontal = axis;
                }
                let fraction = if horizontal { y } else { x };
                let before = previous
                    .filter(|(_, axis, _)| *axis == horizontal && (fraction - 0.5).abs() < 0.08)
                    .map(|(_, _, before)| before)
                    .unwrap_or(fraction < 0.5);
                target = Some((*slot, horizontal, before));
                break;
            }
            if target != drag.target {
                drag.from = drag.geometry();
                drag.to = drag.hitboxes.clone();
                if let Some((slot, horizontal, before)) = target
                    && let Some(mut layout) = drag.layout.clone().without(drag.pane)
                    && layout.split(slot, drag.pane, horizontal, before)
                {
                    if drag.narrow {
                        layout = layout.fit_width(f32::from(drag.area.size.width), 200.);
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
            Scope::Feature(context) => self
                .workspace
                .ensure(context)
                .layout
                .clone()
                .map(|layout| map_layout(layout, |pane| Slot::pane(context, pane))),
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
            narrow: window.viewport_size().width < px(1000.),
        });
    }

    pub(in crate::app) fn release(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
