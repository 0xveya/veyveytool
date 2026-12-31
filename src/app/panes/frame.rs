//! The chrome around a pane: a compact header that moves it by its title,
//! with hover-revealed buttons to zoom it and to pop out, dock or remove it.
use super::{arrange::Arrange, *};
use gpui::component::menu::{ContextMenuExt as _, PopupMenu};

/// How tall the header of a pane is.
pub(in crate::app) const HEADER_HEIGHT: f32 = 32.;

pub(super) struct PaneFrame {
    pub(super) scope: Scope,
    pub(super) slot: Slot,
    pub(super) title: SharedString,
    /// What a page shows in the place of the title, and a workspace after it.
    pub(super) lead: Option<AnyElement>,
    /// Buttons of the pane itself, at the end of the header.
    pub(super) controls: Option<AnyElement>,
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

/// Tiles have headings of their own, and what fills a page has its title.
fn has_headings(frame: &PaneFrame) -> bool {
    use ControlPane::{Actions, Modifiers};
    frame.title.is_empty()
        || frame.host == Host::Feature
            && matches!(frame.focus, Some((_, Pane::Control(Modifiers | Actions))))
}

/// Whether what's in a pane can be moved on its own.
fn has_groups(pane: Pane) -> bool {
    matches!(pane, Pane::Control(kind) if veyveytool_core::controls::PANES.contains(&kind))
}

impl Desktop {
    pub(super) fn pane_frame(
        &mut self,
        mut frame: PaneFrame,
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
        let arranging =
            focus.is_some_and(|(context, pane)| self.is_arranging(scope, context, pane));
        let headings = has_headings(&frame);
        let zoomed = self.panes.zoomed == Some((scope, slot));
        let controls = frame.controls.take();
        let lead = frame.lead.take();
        let header = (!headings || arranging || zoomed)
            .then(|| self.pane_header(&frame, (lead, controls), &key, focused, cx));
        // While its layout is edited a pane is a card that moves as a whole;
        // controls are in cards of their own.
        let has_parts = focus.is_some_and(|(_, pane)| has_groups(pane));
        let body = if arranging && !has_parts {
            self.movable_body(&frame, body, cx)
        } else {
            body
        };
        // While dragging, only the place it goes to is accented.
        let focused = focused && self.panes.drag.as_ref().is_none_or(|d| !d.is_active());
        // The panes of a page make up one surface. On a canvas and in a
        // workspace they are cards, as they come from anywhere.
        let is_controls = matches!(focus, Some((_, Pane::Control(_))));
        let is_card = matches!(frame.host, Host::Custom(_));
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
            .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                if this.panes.in_use != Some((scope, slot)) {
                    this.panes.in_use = Some((scope, slot));
                    cx.notify();
                }
                if this.saves.has_keys != (slot == Slot::Saves) {
                    this.saves.has_keys = slot == Slot::Saves;
                    cx.notify();
                }
                if let Some(id) = this.canvas_of(scope) {
                    this.canvas_click(id, slot, event.modifiers.shift);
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
            .group("pane")
            .bg(rgb(if arranging && !has_parts {
                SURFACE.get()
            } else {
                BG.get()
            }))
            .when(is_card || focused, |s| {
                s.border_1()
                    .border_color(rgb(if focused { ACCENT.get() } else { BORDER.get() }))
            })
            .rounded_md()
            .overflow_hidden()
            .children(header)
            .child(body)
            .on_prepaint(move |area, window, _| {
                // Tiles are laid out for the width the pane had.
                if is_controls && bounds.get().size.width != area.size.width {
                    window.on_next_frame(|window, _| window.refresh());
                }
                bounds.set(area);
            })
            .into_any_element()
    }

    /// Whether to mark a pane as the one in use. On a page that only matters
    /// to the shortcuts that go from pane to pane.
    fn is_pane_focused(&mut self, frame: &PaneFrame) -> bool {
        match frame.host {
            // On a canvas the selection says it.
            Host::Custom(id) => {
                !self.shows_canvas(id) && self.panes.in_use == Some((frame.scope, frame.slot))
            }
            Host::Detached => false,
            Host::Feature => {
                self.ui.hints.control().is_some()
                    && frame.focus.is_some_and(|(context, pane)| {
                        self.workspace.ensure(context).focused == Some(pane)
                    })
            }
        }
    }

    /// The shortcut that goes to this pane, on the one it goes to.
    fn pane_hint(&self, frame: &PaneFrame) -> Option<&'static str> {
        let shown = self.ui.hints.control()?;
        let (context, pane) = frame.focus?;
        let goes_there = frame.host == Host::Feature
            && context == self.context()
            && self.pane_beside(shown.shift) == Some(pane);
        goes_there.then_some(if shown.shift {
            "Ctrl+Shift+J"
        } else {
            "Ctrl+J"
        })
    }

    /// The workspace of a scope, if its panes are shown on a canvas.
    fn canvas_of(&self, scope: Scope) -> Option<u64> {
        match scope {
            Scope::Custom(id) => self.shows_canvas(id).then_some(id),
            _ => None,
        }
    }

    fn pane_header(
        &self,
        frame: &PaneFrame,
        (lead, controls): (Option<AnyElement>, Option<AnyElement>),
        key: &str,
        focused: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let PaneFrame { scope, host, .. } = *frame;
        let is_card = matches!(host, Host::Custom(_));
        let arranging =
            (frame.focus).is_some_and(|(context, pane)| self.is_arranging(scope, context, pane));
        // In a workspace the name also tells where a pane is from, so it stays there.
        let (title, before, after) = match lead {
            Some(lead) if !is_card => (SharedString::default(), Some(lead), None),
            lead => (frame.title.clone(), None, lead),
        };
        let header = row()
            .id(SharedString::from(format!("header-{key}")))
            .group("pane-header")
            .h(dp(HEADER_HEIGHT))
            .flex_shrink_0()
            .pl(dp(12.))
            .pr_1()
            .gap_1()
            .when(is_card, |s| {
                s.bg(SURFACE.rgb()).border_b_1().border_color(BORDER.rgb())
            })
            .children(before)
            .child(
                row()
                    .id(SharedString::from(format!("title-{key}")))
                    .flex_1()
                    .h_full()
                    .gap_1()
                    // The title moves the pane.
                    .when(host != Host::Detached, |s| self.grab_pane(s, frame, cx))
                    .child(
                        label(title)
                            .text_size(dp(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(!is_card, |s| s.text_color(MUTED.rgb()))
                            .when(focused, |s| s.text_color(ACCENT.rgb()))
                            .truncate(),
                    )
                    .children(self.pane_hint(frame).map(kbd)),
            )
            .children(after)
            .child(self.zoom_button(frame, key, cx))
            .children(window_action(frame).map(|(action, glyph, tip)| {
                div()
                    .when(!arranging, |s| {
                        s.opacity(0.).group_hover("pane-header", |s| s.opacity(1.))
                    })
                    .child(
                        self.button(format!("window-{key}"), "", action, true, cx)
                            .accessibility_label(tip)
                            .ghost()
                            .xsmall()
                            .tab_stop(false)
                            .icon(icon(glyph).size(dp(16.)))
                            .tooltip(tip),
                    )
            }))
            .children(controls)
            .children(arranging.then(|| self.hide_button(frame, cx)).flatten());
        if self.canvas_of(scope).is_some() {
            // The canvas has the menu, so that it isn't zoomed with the pane.
            return header.into_any_element();
        }
        header
            .context_menu(self.pane_menu(frame, cx.entity()))
            .into_any_element()
    }

    /// The menu of a pane on canvas `id`, for the `height` its header takes.
    pub(in crate::app) fn canvas_pane_menu(
        &self,
        id: u64,
        slot: Slot,
        height: Length,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let scope = Scope::Custom(id);
        let frame = PaneFrame {
            scope,
            slot,
            title: SharedString::default(),
            lead: None,
            controls: None,
            focus: None,
            host: Host::Custom(id),
        };
        let key = scope.slot_key(slot);
        div().absolute().top_0().left_0().w_full().h(height).child(
            div()
                .id(SharedString::from(format!("menu-{key}")))
                .size_full()
                .context_menu(self.pane_menu(&frame, cx.entity())),
        )
    }

    /// What a right click on a pane's header offers.
    fn pane_menu(
        &self,
        frame: &PaneFrame,
        desktop: Entity<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let PaneFrame {
            scope, slot, host, ..
        } = *frame;
        let here = match host {
            Host::Custom(id) => Some(id),
            _ => None,
        };
        let zoomed = self.panes.zoomed == Some((scope, slot));
        let window_action = window_action(frame).map(|(action, _, tip)| {
            let name = tip.split(" · ").next().unwrap_or(tip);
            (name.to_owned(), action)
        });
        let game = slot.context().map(|(context, _)| context.game);
        let workspaces: Vec<_> = (self.workspaces.store.entries.iter())
            .filter(|workspace| Some(workspace.id) != here)
            .filter(|workspace| game.is_none_or(|game| workspace.for_game(game)))
            .map(|workspace| {
                let has_it = self.slots_of(workspace.id).contains(&slot);
                (workspace.id, workspace.name.clone(), has_it)
            })
            .collect();
        let beside = here.map_or(Vec::new(), |id| self.other_panes(id, slot));
        move |mut menu, window, cx| {
            menu = menu.item(Self::menu_action(
                &desktop,
                if zoomed {
                    "Restore layout"
                } else {
                    "Fullscreen"
                },
                Action::ZoomPane((!zoomed).then_some((scope, slot))),
            ));
            if !beside.is_empty()
                && let Some(id) = here
            {
                let (desktop, beside) = (desktop.clone(), beside.clone());
                menu = menu.submenu("Add beside it", window, cx, move |mut menu, _, _| {
                    for (name, other) in &beside {
                        let action = Action::AddBeside(id, slot, *other);
                        menu = menu.item(Self::menu_action(&desktop, name.clone(), action));
                    }
                    menu
                });
            }
            let to = if here.is_some() {
                "Move to workspace"
            } else {
                "Add to workspace"
            };
            let (list, targets) = (desktop.clone(), workspaces.clone());
            menu = menu.submenu(to, window, cx, move |mut menu, _, _| {
                for (id, name, has_it) in &targets {
                    let action = Action::SendSlot(here, slot, Some(*id));
                    let item = Self::menu_action(&list, name.clone(), action);
                    menu = menu.item(item.checked(*has_it).disabled(*has_it));
                }
                if !targets.is_empty() {
                    menu = menu.separator();
                }
                let new = Action::SendSlot(here, slot, None);
                menu.item(Self::menu_action(&list, "New workspace", new))
            });
            match &window_action {
                Some((name, action)) => (menu.separator()).item(Self::menu_action(
                    &desktop,
                    name.clone(),
                    action.clone(),
                )),
                None => menu,
            }
        }
    }

    /// The panes of the same page that workspace `id` doesn't have yet.
    fn other_panes(&self, id: u64, slot: Slot) -> Vec<(String, Slot)> {
        let Some((context, _)) = slot.context() else {
            return Vec::new();
        };
        let here = self.slots_of(id);
        (veyveytool_core::workspace::Feature::new(context).default_layout())
            .values()
            .into_iter()
            .map(|pane| (pane.label().to_owned(), Slot::pane(context, pane)))
            .filter(|(_, other)| !here.contains(other))
            .collect()
    }

    /// Makes an element pick its pane up.
    fn grab_pane(
        &self,
        element: Stateful<Div>,
        frame: &PaneFrame,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let PaneFrame { scope, slot, .. } = *frame;
        let title = frame.title.clone();
        element.cursor_grab().on_mouse_down(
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
    }

    /// What is in a pane while the layout is edited: it moves the pane and
    /// does nothing else.
    fn movable_body(&self, frame: &PaneFrame, body: AnyElement, cx: &Context<Self>) -> AnyElement {
        column()
            .relative()
            .flex_1()
            .min_h_0()
            .child(column().flex_1().min_h_0().opacity(0.6).child(body))
            .child(self.grab_pane(self.cover("move"), frame, cx))
            .into_any_element()
    }

    fn hide_button(&self, frame: &PaneFrame, cx: &Context<Self>) -> Option<Button> {
        let (context, pane) = frame.focus?;
        let hide = Arrange::Pane {
            context,
            pane,
            shown: false,
        };
        Some(
            self.icon_button(
                "hide",
                "close",
                format!("Hide {}", frame.title),
                Action::Arrange(hide),
                true,
                cx,
            )
            .xsmall(),
        )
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
                    .size(dp(16.)),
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
                lead: None,
                controls: None,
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
