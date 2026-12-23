//! The chrome around a pane: a compact header that doubles as the drag handle,
//! with hover-revealed buttons to zoom it and to pop out, dock or remove it.
use super::*;

pub(super) struct PaneFrame {
    pub(super) scope: Scope,
    pub(super) slot: Slot,
    pub(super) title: SharedString,
    /// The feature's pane that clicking in it focuses.
    pub(super) focus: Option<(FeatureContext, Pane)>,
    pub(super) host: Host,
}

/// What the last button of a header does, with its icon and tooltip.
fn window_action(
    PaneFrame {
        slot, focus, host, ..
    }: &PaneFrame,
) -> Option<(Action, &'static str, &'static str)> {
    match (*host, *focus) {
        (Host::Custom(id), _) => Some((
            Action::RemoveSlot(id, *slot),
            "close",
            "Remove from workspace",
        )),
        (Host::Detached, Some((context, pane))) => Some((
            Action::Dock(context, pane),
            "open",
            "Dock pane · Ctrl+Shift+O",
        )),
        (Host::Feature, Some((context, pane))) => Some((
            Action::PopOut(context, pane),
            "open",
            "Pop out pane · Ctrl+Shift+O",
        )),
        (_, None) => None,
    }
}

impl Desktop {
    pub(super) fn pane_frame(
        &mut self,
        frame: PaneFrame,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let PaneFrame {
            scope, slot, focus, ..
        } = frame;
        let key = scope.slot_key(slot);
        let bounds = self
            .ui
            .bounds
            .entry(key.clone())
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone();
        let focused = self.is_pane_focused(&frame);
        let header = self.pane_header(&frame, &key, focused, cx);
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
            .on_prepaint(move |area, _, _| bounds.set(area))
            .into_any_element()
    }

    fn is_pane_focused(&mut self, frame: &PaneFrame) -> bool {
        // While the Saves pane has the keys, no other pane is in use.
        let saves_in_use = self.saves.has_keys
            && matches!(frame.host, Host::Custom(id) if self.has_saves_pane(id));
        if saves_in_use {
            return frame.slot == Slot::Saves;
        }
        frame
            .focus
            .is_some_and(|(context, pane)| self.workspace.ensure(context).focused == Some(pane))
    }

    /// The workspace of a scope, if its panes are on a canvas.
    fn canvas_of(&self, scope: Scope) -> Option<u64> {
        match scope {
            Scope::Custom(id) => (self.workspaces.store.get(id))
                .is_some_and(|w| w.canvas.enabled)
                .then_some(id),
            _ => None,
        }
    }

    fn pane_header(
        &self,
        frame: &PaneFrame,
        key: &str,
        focused: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let PaneFrame { scope, slot, .. } = *frame;
        row()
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
                    .when_some(self.canvas_of(scope), |s, id| {
                        s.cursor_grab().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                this.canvas_begin_move(
                                    id,
                                    slot,
                                    event.position,
                                    event.modifiers.shift,
                                );
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                    })
                    // Drag from the grip; the rest of the header only focuses.
                    .child(self.pane_grip(frame, key, focused, cx))
                    .child(
                        label(frame.title.clone())
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate(),
                    )
                    .children(
                        (self.ui.modifiers.control && frame.focus.is_some())
                            .then(|| kbd("Ctrl+F6")),
                    ),
            )
            .child(self.zoom_button(frame, key, cx))
            .children(window_action(frame).map(|(action, glyph, tip)| {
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
            }))
    }

    fn pane_grip(
        &self,
        frame: &PaneFrame,
        key: &str,
        focused: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let PaneFrame {
            scope, slot, host, ..
        } = *frame;
        let draggable = host != Host::Detached;
        let title = frame.title.clone();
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
                        if let Some(id) = this.canvas_of(scope) {
                            this.canvas_begin_move(id, slot, event.position, event.modifiers.shift);
                            cx.stop_propagation();
                        } else {
                            this.begin_drag(scope, slot, title.clone(), event.position, window);
                        }
                        cx.notify();
                    }),
                )
            })
    }

    fn zoom_button(&self, frame: &PaneFrame, key: &str, cx: &Context<Self>) -> Div {
        let PaneFrame { scope, slot, .. } = *frame;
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
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Action, FeatureContext, Game, Host, Pane, PaneFrame, Scope, Section, Slot, window_action,
    };
    use veyveytool_core::workspace::BrowserPane;

    #[test]
    fn the_last_button_fits_where_the_pane_is_shown() {
        let context = FeatureContext {
            game: Game::EldenRing,
            section: Section::Items,
        };
        let pane = Pane::Browser(BrowserPane::List);
        let slot = Slot::pane(context, pane);
        let action = |host, focus| {
            let frame = PaneFrame {
                scope: Scope::Feature(context),
                slot,
                title: "".into(),
                focus,
                host,
            };
            window_action(&frame).map(|(action, ..)| action)
        };
        let focus = Some((context, pane));
        assert!(matches!(
            action(Host::Feature, focus),
            Some(Action::PopOut(c, p)) if (c, p) == (context, pane)
        ));
        assert!(matches!(
            action(Host::Detached, focus),
            Some(Action::Dock(c, p)) if (c, p) == (context, pane)
        ));
        // In a workspace it goes from there, even if it's of no feature.
        for focus in [focus, None] {
            assert!(matches!(
                action(Host::Custom(7), focus),
                Some(Action::RemoveSlot(7, s)) if s == slot
            ));
        }
        assert!(action(Host::Feature, None).is_none());
    }
}
