use super::frame::PaneFrame;
use super::*;
use veyveytool_core::workspace::FightsPane;

/// Where an enemy is picked while none is.
#[cfg(feature = "inspector")]
const PICKER: Pane = Pane::Inspector(veyveytool_core::workspace::InspectorPane::Ai);

impl Desktop {
    pub(in crate::app) fn layout_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = self.workspace.ensure(context).layout.clone();
        // Until an enemy is picked, all of the page is there to do that.
        #[cfg(feature = "inspector")]
        let layout = match layout {
            Some(layout) if self.picks_enemy(context) && layout.values().contains(&PICKER) => {
                Some(Layout::Pane { value: PICKER })
            }
            layout => layout,
        };
        let layout = layout.map(|layout| map_layout(layout, |pane| Slot::pane(context, pane)));
        self.scope_view(Scope::Feature(context), layout, window, cx)
    }

    pub(in crate::app) fn custom_layout_view(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.shows_canvas(id) {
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
        let narrow = super::fit::narrow(window);
        let fitted = layout.map(|layout| {
            let layout = self.take_turns(layout, narrow.is_some());
            self.fitted(scope, layout, narrow)
        });
        let scrolls = fitted.as_ref().and_then(|fitted| fitted.scrolls);
        let layout = fitted.map(|fitted| fitted.layout);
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
                        .rounded_lg()
                        .bg(landing(ACCENT.get()))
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
            let panes = self.split_view(scope, layout, Vec::new(), window, cx);
            match scrolls {
                None => panes,
                Some(height) => self.scrolling_panes(scope, panes, height),
            }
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
            .overflow_hidden()
            .child(content);
        let area = self
            .ui
            .bounds
            .entry(scope.area_key())
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone();
        let capture = area.clone();
        let timer = self.panes.zoom_timer.clone();
        root = root.on_prepaint(move |bounds, window, _| {
            // How tall the panes are depends on it.
            if capture.replace(bounds).size != bounds.size {
                window.on_next_frame(|window, _| window.refresh());
            }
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
                lifted()
                    .absolute()
                    .left(position.x)
                    .top(position.y)
                    .w(width)
                    .h(dp(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .child(label(title).font_weight(FontWeight::MEDIUM).truncate()),
            );
        }
        root.into_any_element()
    }

    /// The attacks and the details of recorded fights take turns in a narrow
    /// window. Beside each other, there would be no room for the names of attacks.
    /// Combos have the room of both.
    fn take_turns(&mut self, layout: Layout<Slot>, is_narrow: bool) -> Layout<Slot> {
        let is_whole = self.lists_combos();
        if !is_narrow && !is_whole {
            self.fights.set_shared(false, false);
            return layout;
        }
        let mut is_shared = false;
        let shows_details = !is_whole && self.fights.has_chosen_attack();
        let layout = layout.one_instead(&mut |a, b| {
            let pane = |slot: Slot| slot.context().map(|(_, pane)| pane);
            let is = |slot, kind| pane(slot) == Some(Pane::Fights(kind));
            let (attacks, details) = match () {
                () if is(a, FightsPane::Attacks) && is(b, FightsPane::Details) => (a, b),
                () if is(b, FightsPane::Attacks) && is(a, FightsPane::Details) => (b, a),
                () => return None,
            };
            is_shared = true;
            Some(if shows_details { details } else { attacks })
        });
        self.fights
            .set_shared(is_shared && is_narrow, is_shared && is_whole);
        layout
    }

    /// Panes that are taller than the window, all of them in one page.
    fn scrolling_panes(&mut self, scope: Scope, panes: AnyElement, height: f32) -> AnyElement {
        let key = format!("page-{scope:?}");
        let scroll = (self.ui.scrolls.entry(key.clone()).or_default()).clone();
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id(SharedString::from(key))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(
                        // The scrollbar is beside the panes, not on them.
                        div().w_full().h(px(height)).pr(dp(8.)).child(panes),
                    ),
            )
            .vertical_scrollbar(&scroll)
            .into_any_element()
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
        let plain = |title: &'static str| PaneFrame {
            scope,
            slot,
            title: title.into(),
            lead: None,
            controls: None,
            focus: None,
            host,
        };
        match (slot.context(), scope) {
            (Some((context, pane)), _) => self.pane_view(context, pane, host, window, cx),
            (None, Scope::Custom(id)) if slot == Slot::Notes => self.notes_view(id, window, cx),
            (None, Scope::Custom(_)) if slot == Slot::Saves => {
                let body = self.saves_view(window, cx);
                self.pane_frame(plain("Saves"), body, cx)
            }
            (None, Scope::Custom(_)) if slot == Slot::Hits => {
                let body = self.hits_view(window, cx);
                self.pane_frame(plain("Hits"), body, cx)
            }
            (None, _) => {
                let body = column()
                    .p_3()
                    .child(muted("This pane is not available for its game."))
                    .into_any_element();
                self.pane_frame(plain("Unavailable pane"), body, cx)
            }
        }
    }

    /// Whether only the header of a pane shows, so the pane above or below it
    /// gets the rest of the height.
    fn is_folded(&self, slot: Slot) -> bool {
        matches!(
            slot.context(),
            Some((_, Pane::Fights(FightsPane::Attempts)))
        ) && self.fights.is_folded()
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
                let folds = |this: &Self, layout: &Layout<Slot>| {
                    horizontal && matches!(layout, Layout::Pane { value } if this.is_folded(*value))
                };
                let (folded, below_folded) = (folds(self, &a), folds(self, &b));
                self.fights.set_foldable(horizontal);
                // The list of attacks has no use for more than some of the room.
                let is = |layout: &Layout<Slot>, kind| {
                    let pane = |value: &Slot| value.context().map(|(_, pane)| pane);
                    matches!(layout, Layout::Pane { value } if pane(value) == Some(Pane::Fights(kind)))
                };
                let beside =
                    !horizontal && is(&a, FightsPane::Attacks) && is(&b, FightsPane::Details);
                let room = Some(bounds.get().size.width).filter(|room| beside && *room > px(0.));
                let most = room.and_then(|room| self.attacks_width(room));
                let a = self.split_view(scope, *a, a_path, window, cx);
                self.fights.set_foldable(horizontal);
                let b = self.split_view(scope, *b, b_path, window, cx);
                let handle = div()
                    .id(SharedString::from(key))
                    .flex()
                    .group("pane-resize")
                    .items_center()
                    .justify_center()
                    .when(horizontal, |s| {
                        s.h(dp(PANE_GAP)).w_full().cursor_row_resize()
                    })
                    .when(!horizontal, |s| {
                        s.w(dp(PANE_GAP)).h_full().cursor_col_resize()
                    })
                    .flex_shrink_0()
                    .child(
                        div()
                            .bg(ACCENT.rgb())
                            .opacity(0.)
                            .group_hover("pane-resize", |s| s.opacity(1.))
                            .rounded_full()
                            .when(horizontal, |s| s.w(dp(32.)).h(dp(2.)))
                            .when(!horizontal, |s| s.h(dp(32.)).w(dp(2.))),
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
                            .map(|s| match (folded, below_folded) {
                                // Its header and border.
                                (true, _) => s.h(dp(FOLDED_HEIGHT)).flex_shrink_0(),
                                (_, true) => s.flex_1(),
                                _ => s.flex_basis(relative(ratio)).flex_shrink_0(),
                            })
                            .when_some(most, |s, most| s.max_w(most))
                            .when(enemy_list, |d| d.min_h(dp(260.)))
                            .overflow_hidden()
                            .child(a),
                    )
                    .child(handle)
                    .child(
                        div()
                            .when(!below_folded, |s| s.flex_1())
                            .when(below_folded, |s| s.h(dp(FOLDED_HEIGHT)).flex_shrink_0())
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
}
