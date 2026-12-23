use super::*;

impl Desktop {
    pub(in crate::app) fn layout_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = self
            .workspace
            .ensure(context)
            .layout
            .clone()
            .map(|layout| map_layout(layout, |pane| Slot::pane(context, pane)));
        self.scope_view(Scope::Feature(context), layout, window, cx)
    }

    pub(in crate::app) fn custom_layout_view(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self
            .workspaces
            .store
            .get(id)
            .is_some_and(|w| w.canvas.enabled)
        {
            return self.custom_canvas_view(id, window, cx);
        }
        let layout = self.workspaces.store.get(id).and_then(|w| w.layout.clone());
        self.scope_view(Scope::Custom(id), layout, window, cx)
    }

    pub(super) fn scope_view(
        &mut self,
        scope: Scope,
        layout: Option<Layout<Slot>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = f32::from(window.viewport_size().width);
        let layout = layout.map(|layout| {
            if width < 1000. {
                layout.fit_width((width - 260.).max(200.), 200.)
            } else {
                layout
            }
        });
        let preview = self
            .panes
            .drag
            .as_ref()
            .filter(|drag| drag.scope == scope && drag.active)
            .map(|drag| (drag.pane, drag.geometry(), drag.area, drag.progress() < 1.));
        // Ctrl+Space: one pane alone (cheap to draw, so it toggles instantly).
        let zoomed = self.panes.zoomed.filter(|(s, slot)| {
            *s == scope && layout.as_ref().is_some_and(|l| l.values().contains(slot))
        });
        let content = if let Some((_, slot)) = zoomed {
            self.leaf_view(scope, slot, window, cx)
        } else if let Some((source, geometry, area, animating)) = preview {
            if animating {
                window.request_animation_frame();
            }
            let mut panes = div().relative().size_full();
            for (slot, bounds) in geometry {
                let body = if slot == source {
                    div()
                        .size_full()
                        .rounded_md()
                        .border_2()
                        .border_color(rgb(self.ui.appearance.accent()))
                        .bg(rgba((self.ui.appearance.accent() << 8) | 0x12))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(muted("Drop here"))
                        .into_any_element()
                } else {
                    self.leaf_view(scope, slot, window, cx)
                };
                panes = panes.child(
                    div()
                        .absolute()
                        .left(bounds.origin.x - area.origin.x)
                        .top(bounds.origin.y - area.origin.y)
                        .w(bounds.size.width)
                        .h(bounds.size.height)
                        .child(body),
                );
            }
            panes.into_any_element()
        } else if let Some(layout) = layout {
            self.split_view(scope, layout, Vec::new(), window, cx)
        } else {
            match scope {
                Scope::Feature(_) => muted("Panes opened in separate windows.").into_any_element(),
                Scope::Custom(id) => self.custom_empty(id, cx),
            }
        };
        let mut root = div()
            .id(SharedString::from(format!("pane-workspace-{scope:?}")))
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(content);
        let area = self
            .ui
            .bounds
            .entry(scope.area_key())
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone();
        let capture = area.clone();
        let timer = self.panes.zoom_timer.clone();
        root = root.on_prepaint(move |bounds, _, _| {
            capture.set(bounds);
            if let Some(started) = timer.take() {
                eprintln!(
                    "zoom laid out in {:.1} ms",
                    started.elapsed().as_secs_f64() * 1e3
                );
            }
        });
        let ghost = self
            .panes
            .drag
            .as_ref()
            .filter(|drag| drag.active && drag.scope == scope)
            .map(|drag| {
                let source = drag
                    .hitboxes
                    .iter()
                    .find(|(slot, _)| *slot == drag.pane)
                    .map(|(_, bounds)| *bounds)
                    .unwrap_or(drag.area);
                // A light header-sized chip follows the pointer; the real pane
                // stays in the layout preview, so nothing heavy is drawn twice.
                let width = source.size.width.min(px(280.));
                let offset = drag.origin - source.origin;
                (
                    drag.label.clone(),
                    point(
                        drag.position.x - drag.area.origin.x - offset.x.min(width - px(24.)),
                        drag.position.y - drag.area.origin.y - offset.y.min(px(18.)),
                    ),
                    width,
                )
            });
        if let Some((title, position, width)) = ghost {
            root = root.child(
                row()
                    .absolute()
                    .left(position.x)
                    .top(position.y)
                    .w(width)
                    .h(px(36.))
                    .px_3()
                    .gap_2()
                    .bg(rgb(SURFACE))
                    .border_1()
                    .border_color(rgb(self.ui.appearance.accent()))
                    .rounded_md()
                    .shadow_lg()
                    .child(icon("grip").text_color(rgb(self.ui.appearance.accent())))
                    .child(label(title).font_weight(FontWeight::MEDIUM).truncate()),
            );
        }
        root.into_any_element()
    }

    /// One pane of a layout, rendered for its scope.
    pub(in crate::app) fn leaf_view(
        &mut self,
        scope: Scope,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let host = match scope {
            Scope::Feature(_) => Host::Feature,
            Scope::Custom(id) => Host::Custom(id),
        };
        match (slot.context(), scope) {
            (Some((context, pane)), _) => self.pane_view(context, pane, host, window, cx),
            (None, Scope::Custom(id)) if slot == Slot::Notes => self.notes_view(id, window, cx),
            (None, Scope::Custom(_)) if slot == Slot::Saves => {
                let body = self.saves_view(window, cx);
                self.pane_frame(scope, slot, "Saves".into(), None, host, body, cx)
            }
            (None, _) => {
                let body = column()
                    .p_3()
                    .child(muted("This pane is not available for its game."))
                    .into_any_element();
                self.pane_frame(scope, slot, "Unavailable pane".into(), None, host, body, cx)
            }
        }
    }

    pub(super) fn split_view(
        &mut self,
        scope: Scope,
        layout: Layout<Slot>,
        path: Vec<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layout {
            Layout::Pane { value } => self.leaf_view(scope, value, window, cx),
            Layout::Split {
                horizontal,
                ratio,
                a,
                b,
            } => {
                let key = format!("split-{scope:?}-{path:?}");
                let bounds = self
                    .ui
                    .bounds
                    .entry(key.clone())
                    .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
                    .clone();
                let capture = bounds.clone();
                let resize_path = path.clone();
                let mut a_path = path.clone();
                a_path.push(false);
                let mut b_path = path;
                b_path.push(true);
                let enemy_list = horizontal
                    && matches!(&*a, Layout::Pane { value } if value.context().is_some_and(|(_, pane)| pane == Pane::Inspector(veyveytool_core::workspace::InspectorPane::Enemies)));
                let a = self.split_view(scope, *a, a_path, window, cx);
                let b = self.split_view(scope, *b, b_path, window, cx);
                let handle = div()
                    .id(SharedString::from(key))
                    .flex()
                    .group("pane-resize")
                    .items_center()
                    .justify_center()
                    .when(horizontal, |s| {
                        s.h(px(PANE_GAP)).w_full().cursor_row_resize()
                    })
                    .when(!horizontal, |s| {
                        s.w(px(PANE_GAP)).h_full().cursor_col_resize()
                    })
                    .flex_shrink_0()
                    .child(
                        div()
                            .bg(rgb(BORDER))
                            .group_hover("pane-resize", |s| s.bg(rgb(self.ui.appearance.accent())))
                            .rounded_full()
                            .when(horizontal, |s| s.w(px(32.)).h(px(2.)))
                            .when(!horizontal, |s| s.h(px(32.)).w(px(2.))),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.panes.resize = Some(Resize {
                                scope,
                                path: resize_path.clone(),
                                bounds: bounds.get(),
                                horizontal,
                            });
                            cx.stop_propagation();
                        }),
                    );
                div()
                    .relative()
                    .size_full()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .when(horizontal, |s| s.flex_col())
                    .child(
                        div()
                            .min_h_0()
                            .min_w_0()
                            .flex_basis(relative(ratio))
                            .when(enemy_list, |d| d.min_h(px(260.)))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .child(a),
                    )
                    .child(handle)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_hidden()
                            .child(b),
                    )
                    .on_prepaint(move |bounds, _, _| capture.set(bounds))
                    .into_any_element()
            }
        }
    }

    /// Shared pane chrome: a compact header that doubles as the drag handle,
    /// with one hover-revealed action (pop out, dock or remove).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pane_frame(
        &mut self,
        scope: Scope,
        slot: Slot,
        title: SharedString,
        focus: Option<(FeatureContext, Pane)>,
        host: Host,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = scope.slot_key(slot);
        let bounds = self
            .ui
            .bounds
            .entry(key.clone())
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone();
        let capture = bounds.clone();
        // While the Saves pane has the keys, no other pane is in use.
        let saves_in_use =
            self.saves.has_keys && matches!(host, Host::Custom(id) if self.has_saves_pane(id));
        let focused = if saves_in_use {
            slot == Slot::Saves
        } else {
            focus
                .is_some_and(|(context, pane)| self.workspace.ensure(context).focused == Some(pane))
        };
        let draggable = host != Host::Detached;
        let (action, glyph, tip) = match (host, focus) {
            (Host::Custom(id), _) => (
                Some(Action::RemoveSlot(id, slot)),
                "close",
                "Remove from workspace",
            ),
            (Host::Detached, Some((context, pane))) => (
                Some(Action::Dock(context, pane)),
                "open",
                "Dock pane · Ctrl+Shift+O",
            ),
            (Host::Feature, Some((context, pane))) => (
                Some(Action::PopOut(context, pane)),
                "open",
                "Pop out pane · Ctrl+Shift+O",
            ),
            _ => (None, "open", ""),
        };
        let drag_title = title.clone();
        let header = row()
            .id(SharedString::from(format!("header-{key}")))
            .group("pane-header")
            .h(px(32.))
            .flex_shrink_0()
            .pl_2()
            .pr_1()
            .gap_1()
            .bg(rgb(SURFACE))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .id(SharedString::from(format!("title-{key}")))
                    .flex_1()
                    .h_full()
                    .gap_1()
                    // On a canvas the whole header picks the pane up.
                    .when(
                        matches!(scope, Scope::Custom(id) if self.workspaces.store.get(id).is_some_and(|w| w.canvas.enabled)),
                        |s| {
                            s.cursor_grab().on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    if let Scope::Custom(id) = scope {
                                        this.canvas_begin_move(
                                            id,
                                            slot,
                                            event.position,
                                            event.modifiers.shift,
                                        );
                                        cx.stop_propagation();
                                        cx.notify();
                                    }
                                }),
                            )
                        },
                    )
                    // Drag from the grip; the rest of the header only focuses.
                    .child(
                        div()
                            .id(SharedString::from(format!("handle-{key}")))
                            .flex_shrink_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .when(draggable, |s| s.cursor_grab())
                            .child(icon("grip").size(px(16.)).text_color(rgb(if focused {
                                self.ui.appearance.accent()
                            } else {
                                MUTED
                            })))
                            .when(host == Host::Feature, |s| {
                                s.tooltip(|window, cx| {
                                    gpui::component::tooltip::Tooltip::new(
                                        "Drag to rearrange · drop outside the window to pop out",
                                    )
                                    .build(window, cx)
                                })
                            })
                            .when(draggable, |s| {
                                s.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                        if let Scope::Custom(id) = scope
                                            && this.workspaces.store.get(id).is_some_and(|w| w.canvas.enabled)
                                        {
                                            this.canvas_begin_move(
                                                id,
                                                slot,
                                                event.position,
                                                event.modifiers.shift,
                                            );
                                            cx.stop_propagation();
                                        } else {
                                            this.begin_drag(
                                                scope,
                                                slot,
                                                drag_title.clone(),
                                                event.position,
                                                window,
                                            );
                                        }
                                        cx.notify();
                                    }),
                                )
                            }),
                    )
                    .child(
                        label(title)
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate(),
                    )
                    .children((self.ui.modifiers.control && focus.is_some()).then(|| kbd("Ctrl+F6"))),
            )
            .child({
                let zoomed = self.panes.zoomed == Some((scope, slot));
                let tip = if zoomed {
                    "Restore layout · Ctrl+Space"
                } else {
                    "Fullscreen pane · Ctrl+Space"
                };
                div()
                    .when(!zoomed, |d| {
                        d.opacity(0.).group_hover("pane-header", |s| s.opacity(1.))
                    })
                    .child(
                        self.button(
                            format!("zoom-{key}"),
                            "",
                            Action::ZoomPane((!zoomed).then_some((scope, slot))),
                            true,
                            cx,
                        )
                        .accessibility_label(tip)
                        .ghost()
                        .xsmall()
                        .tab_stop(false)
                        .icon(
                            icon(if zoomed {
                                "fullscreen-exit"
                            } else {
                                "fullscreen"
                            })
                            .size(px(16.)),
                        )
                        .tooltip(tip),
                    )
            })
            .children(action.map(|action| {
                div()
                    .opacity(0.)
                    .group_hover("pane-header", |s| s.opacity(1.))
                    .child(
                        self.button(format!("window-{key}"), "", action, true, cx)
                            .accessibility_label(tip)
                            .ghost()
                            .xsmall()
                            .tab_stop(false)
                            .icon(icon(glyph).size(px(16.)))
                            .tooltip(tip),
                    )
            }));
        // While dragging, only the outlined "Drop here" slot is accented.
        let focused = focused && self.panes.drag.as_ref().is_none_or(|d| !d.is_active());
        let hovered = self.panes.hovered_pane.clone();
        column()
            .id(SharedString::from(format!("pane-{key}")))
            .on_mouse_move(move |_, _, _| {
                if hovered.get() != Some((scope, slot)) {
                    hovered.set(Some((scope, slot)));
                }
            })
            // Clicking anywhere in a pane focuses it (capture phase, so the
            // click still reaches the control under the pointer).
            .capture_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                if this.saves.has_keys != (slot == Slot::Saves) {
                    this.saves.has_keys = slot == Slot::Saves;
                    cx.notify();
                }
                if let Some((context, pane)) = focus
                    && this.workspace.ensure(context).focused != Some(pane)
                {
                    this.workspace.ensure(context).focused = Some(pane);
                    cx.notify();
                }
            }))
            .relative()
            .size_full()
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(if focused {
                self.ui.appearance.accent()
            } else {
                BORDER
            }))
            .rounded_md()
            .overflow_hidden()
            .child(header)
            .child(body)
            .on_prepaint(move |bounds, _, _| capture.set(bounds))
            .into_any_element()
    }
}
