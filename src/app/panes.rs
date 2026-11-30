use super::*;
use gpui::component::{ElementExt as _, switch::Switch};
use std::{cell::Cell, rc::Rc};
use veyveytool_core::game::Command;
use veyveytool_core::{
    layout::Layout,
    workspace::{BrowserPane, ControlPane, TargetPanel, WindowConfig, WindowRecord},
};
use widgets::Selection;

pub(super) struct Drag {
    context: FeatureContext,
    pane: Pane,
    position: Point<Pixels>,
    target: Option<(Pane, bool, bool)>,
    origin: Point<Pixels>,
    active: bool,
    layout: Layout<Pane>,
    hitboxes: Vec<(Pane, Bounds<Pixels>)>,
    from: Vec<(Pane, Bounds<Pixels>)>,
    to: Vec<(Pane, Bounds<Pixels>)>,
    changed: std::time::Instant,
    area: Bounds<Pixels>,
    narrow: bool,
}

impl Drag {
    fn progress(&self) -> f32 {
        let t = (self.changed.elapsed().as_secs_f32() / 0.14).min(1.);
        1. - (1. - t).powi(3)
    }

    fn geometry(&self) -> Vec<(Pane, Bounds<Pixels>)> {
        let t = self.progress();
        self.to
            .iter()
            .map(|(pane, to)| {
                let from = self
                    .from
                    .iter()
                    .find(|(p, _)| p == pane)
                    .map(|(_, b)| b)
                    .unwrap_or(to);
                (
                    *pane,
                    Bounds {
                        origin: point(
                            from.origin.x + (to.origin.x - from.origin.x) * t,
                            from.origin.y + (to.origin.y - from.origin.y) * t,
                        ),
                        size: size(
                            from.size.width + (to.size.width - from.size.width) * t,
                            from.size.height + (to.size.height - from.size.height) * t,
                        ),
                    },
                )
            })
            .collect()
    }
}

fn pane_rects(
    layout: &Layout<Pane>,
    bounds: Bounds<Pixels>,
    output: &mut Vec<(Pane, Bounds<Pixels>)>,
) {
    match layout {
        Layout::Pane { value } => output.push((*value, bounds)),
        Layout::Split {
            horizontal,
            ratio,
            a,
            b,
        } => {
            let mut first = bounds;
            let mut second = bounds;
            if *horizontal {
                first.size.height = bounds.size.height * *ratio;
                second.origin.y += first.size.height + px(5.);
                second.size.height = (bounds.size.height - first.size.height - px(5.)).max(px(0.));
            } else {
                first.size.width = bounds.size.width * *ratio;
                second.origin.x += first.size.width + px(5.);
                second.size.width = (bounds.size.width - first.size.width - px(5.)).max(px(0.));
            }
            pane_rects(a, first, output);
            pane_rects(b, second, output);
        }
    }
}
pub(super) struct Resize {
    context: FeatureContext,
    path: Vec<bool>,
    bounds: Bounds<Pixels>,
    horizontal: bool,
}
pub(super) struct Detached {
    context: FeatureContext,
    pane: Pane,
    handle: AnyWindowHandle,
    size: Size<Pixels>,
    position: Option<Point<Pixels>>,
}
struct PaneWindow {
    desktop: Entity<Desktop>,
    context: FeatureContext,
    pane: Pane,
    _bounds: Subscription,
}
impl Render for PaneWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.desktop.update(cx, |desktop, cx| {
            let content = desktop.pane_view(self.context, self.pane, true, window, cx);
            div()
                .size_full()
                .bg(rgb(BG))
                .text_color(rgb(TEXT))
                .text_size(px(14.))
                .track_focus(&desktop.focus)
                .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                    this.modifiers = event.modifiers;
                    cx.notify();
                }))
                .capture_key_down(cx.listener(Desktop::key))
                .child(content)
                .children(desktop.palette_view(window, cx))
        })
    }
}

impl Desktop {
    pub(super) fn layout_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = f32::from(window.viewport_size().width);
        let layout = self
            .workspace
            .ensure(context)
            .layout
            .as_ref()
            .map(|layout| {
                if width < 1000. {
                    layout.fit_width((width - 260.).max(200.), 200.)
                } else {
                    layout.clone()
                }
            });
        let preview = self
            .drag
            .as_ref()
            .filter(|drag| drag.context == context && drag.active)
            .map(|drag| (drag.pane, drag.geometry(), drag.area, drag.progress() < 1.));
        let content = if let Some((source, geometry, area, animating)) = preview {
            if animating {
                window.request_animation_frame();
            }
            let mut panes = div().relative().size_full();
            for (pane, bounds) in geometry {
                let body = if pane == source {
                    div()
                        .size_full()
                        .rounded_md()
                        .border_2()
                        .border_color(rgb(self.appearance.accent()))
                        .bg(rgba((self.appearance.accent() << 8) | 0x12))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(muted("Drop here"))
                        .into_any_element()
                } else {
                    self.pane_view(context, pane, false, window, cx)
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
            self.split_view(context, layout, Vec::new(), window, cx)
        } else {
            muted("Panes opened in separate windows.").into_any_element()
        };
        let mut root = div()
            .id("pane-workspace")
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(content)
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.drag.is_some() || this.resize.is_some() {
                    this.pointer(event.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.release(event.position, window, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.release(event.position, window, cx)
                }),
            );
        let area = self
            .bounds
            .entry(format!("area-{context:?}"))
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone();
        let capture = area.clone();
        root = root.on_prepaint(move |bounds, _, _| capture.set(bounds));
        let ghost = self.drag.as_ref().filter(|drag| drag.active).map(|drag| {
            let source = drag
                .hitboxes
                .iter()
                .find(|(pane, _)| *pane == drag.pane)
                .map(|(_, bounds)| *bounds)
                .unwrap_or(drag.area);
            let width = source.size.width.min(px(560.));
            let height = source.size.height.min(px(400.));
            let offset = drag.origin - source.origin;
            (
                drag.pane,
                point(
                    drag.position.x - drag.area.origin.x - offset.x.min(width - px(24.)),
                    drag.position.y - drag.area.origin.y - offset.y,
                ),
                width,
                height,
            )
        });
        if let Some((pane, position, width, height)) = ghost {
            let content = self.pane_view(context, pane, false, window, cx);
            root = root.child(
                div()
                    .absolute()
                    .left(position.x)
                    .top(position.y)
                    .w(width)
                    .h(height)
                    .shadow_lg()
                    .opacity(0.92)
                    .child(content),
            );
        }
        root.into_any_element()
    }
    fn split_view(
        &mut self,
        context: FeatureContext,
        layout: Layout<Pane>,
        path: Vec<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layout {
            Layout::Pane { value } => self.pane_view(context, value, false, window, cx),
            Layout::Split {
                horizontal,
                ratio,
                a,
                b,
            } => {
                let key = format!("split-{context:?}-{path:?}");
                let bounds = self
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
                let a = self.split_view(context, *a, a_path, window, cx);
                let b = self.split_view(context, *b, b_path, window, cx);
                let handle = div()
                    .id(SharedString::from(key))
                    .bg(rgb(BORDER))
                    .hover(|s| s.bg(rgb(self.appearance.accent())))
                    .when(horizontal, |s| s.h(px(5.)).w_full().cursor_row_resize())
                    .when(!horizontal, |s| s.w(px(5.)).h_full().cursor_col_resize())
                    .flex_shrink_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.resize = Some(Resize {
                                context,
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
    pub(super) fn pane_view(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        detached: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = format!("pane-{context:?}-{pane:?}");
        let bounds = self
            .bounds
            .entry(key.clone())
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone();
        let capture = bounds.clone();
        let focused = self.workspace.ensure(context).focused == Some(pane);
        let header = row()
            .h(px(36.))
            .flex_shrink_0()
            .px_2()
            .gap_2()
            .bg(rgb(SURFACE))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .flex_1()
                    .gap_2()
                    .cursor_grab()
                    .child(icon("grip"))
                    .child(
                        label(pane.label())
                            .font_weight(FontWeight::MEDIUM)
                            .truncate(),
                    )
                    .children(
                        self.modifiers
                            .control
                            .then(|| muted("Ctrl+F6").text_size(px(11.))),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.workspace.ensure(context).focused = Some(pane);
                            if !detached {
                                this.begin_drag(context, pane, event.position, window);
                            }
                            cx.notify();
                        }),
                    ),
            )
            .child(
                self.button(
                    format!("window-{key}"),
                    "",
                    if detached {
                        Action::Dock(context, pane)
                    } else {
                        Action::PopOut(context, pane)
                    },
                    true,
                    cx,
                )
                .accessibility_label(format!(
                    "{} {}",
                    if detached { "Dock" } else { "Pop out" },
                    pane.label()
                ))
                .ghost()
                .icon(icon("open"))
                .tooltip(if detached {
                    "Dock pane"
                } else {
                    "Pop out pane"
                }),
            );
        let body = match pane {
            Pane::Browser(BrowserPane::List) => self.browser_list(context, window, cx),
            Pane::Browser(BrowserPane::Detail) => self.browser_detail(context, window, cx),
            Pane::Control(ControlPane::Target(panel)) => {
                self.target_view(context, panel, window, cx)
            }
            Pane::Control(ControlPane::Tools) => self.tools_view(context, window, cx),
            Pane::Control(kind) => self.controls_view(context, kind, window, cx),
            _ => muted("Pane opened in a separate window.").into_any_element(),
        };
        let drop_target = self
            .drag
            .as_ref()
            .and_then(|d| d.target)
            .is_some_and(|(target, _, _)| target == pane);
        let view = column()
            .relative()
            .size_full()
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(if focused || drop_target {
                self.appearance.accent()
            } else {
                BORDER
            }))
            .rounded_md()
            .overflow_hidden()
            .child(header)
            .child(body)
            .on_prepaint(move |bounds, _, _| capture.set(bounds));
        view.into_any_element()
    }
    fn controls_view(
        &mut self,
        context: FeatureContext,
        kind: ControlPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let filter = feature.filter.to_lowercase();
        let inputs = feature.inputs.clone();
        let ready = self.pending.is_none()
            && (context.game != Game::DarkSouls1 || self.snapshot.ds1_ready)
            && (context.game != Game::DarkSouls1
                || context.section != Section::Target
                || self.snapshot.ds1_settings.target_polling && self.snapshot.target.is_some())
            && (context.section == Section::AttachOptions
                || self.snapshot.connection.is_some() && self.snapshot.game == Some(context.game));
        let values = self
            .snapshot
            .values
            .iter()
            .find(|(s, _)| *s == context.section)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let mut content = column().gap_1().p_3();
        let mut count = 0;
        for (index, command) in catalog::controls(context.game, context.section)
            .iter()
            .enumerate()
        {
            let visible = match kind {
                ControlPane::Modifiers => matches!(command, Command::Toggle(_)),
                ControlPane::Stats => matches!(command, Command::Stat(_)),
                ControlPane::Actions => !matches!(command, Command::Toggle(_) | Command::Stat(_)),
                _ => false,
            };
            let name = command.to_string();
            if !visible || !name.to_lowercase().contains(&filter) {
                continue;
            }
            count += 1;
            let value = values
                .get(index)
                .and_then(|v| v.clone())
                .unwrap_or_default();
            let copy = if context.section != Section::AttachOptions {
                command
                    .key()
                    .filter(|key| {
                        veyveytool_core::game::commands(context.game)
                            .get_command(key)
                            .is_some()
                    })
                    .map(|key| {
                        self.button(
                            format!("copy-{index}"),
                            "",
                            Action::Go(Destination::Copy(search::cli(
                                context.game,
                                key,
                                veyveytool_core::action::template_value(command),
                            ))),
                            true,
                            cx,
                        )
                        .ghost()
                        .xsmall()
                        .icon(icon("keyboard"))
                        .accessibility_label(format!("Copy {name} CLI command"))
                        .tooltip("Copy CLI command")
                    })
            } else {
                None
            };
            let mut control = column()
                .relative()
                .gap_2()
                .py_3()
                .border_b_1()
                .border_color(rgb(0x202026));
            if let Some(color) = self.landing_color(context, Some(index)) {
                control = control.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .rounded_md()
                        .border_color(color),
                );
            }
            if matches!(command, Command::Toggle(_)) {
                let action = Action::Control(context, index, false);
                control = control.child(
                    row()
                        .justify_between()
                        .gap_2()
                        .child(label(name.clone()).flex_1())
                        .children(copy)
                        .child(
                            Switch::new(SharedString::from(format!("toggle-{index}")))
                                .small()
                                .accessibility_label(name.clone())
                                .checked(value == "On")
                                .disabled(!ready)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.action(action.clone(), window, cx)
                                })),
                        ),
                );
            } else if matches!(command, Command::Unit(_)) {
                control = control.child(
                    row()
                        .gap_2()
                        .child(self.button(
                            format!("unit-{index}"),
                            name.clone(),
                            Action::Control(context, index, false),
                            ready,
                            cx,
                        ))
                        .child(div().flex_1())
                        .children(copy),
                );
            } else {
                control = control.child(
                    row()
                        .justify_between()
                        .child(label(name.clone()).flex_1())
                        .child(muted(value))
                        .children(copy),
                );
                let input = self
                    .input(
                        context,
                        Field::Control(index),
                        inputs.get(index).cloned().unwrap_or_default(),
                        veyveytool_core::connection::input_label(command),
                        window,
                        cx,
                    )
                    .disabled(!ready);
                let mut line = row()
                    .flex_wrap()
                    .gap_2()
                    .child(div().flex_1().min_w(px(55.)).child(input))
                    .child(self.button(
                        format!("apply-{index}"),
                        "Set",
                        Action::Control(context, index, false),
                        ready,
                        cx,
                    ));
                if matches!(command, Command::Option(_)) {
                    line = line.child(self.button(
                        format!("off-{index}"),
                        "Off",
                        Action::Control(context, index, true),
                        ready,
                        cx,
                    ));
                }
                if matches!(command, Command::Stat(_)) {
                    line = line
                        .child(self.button(
                            format!("dec-{index}"),
                            "−",
                            Action::Increment(context, index, -1),
                            ready,
                            cx,
                        ))
                        .child(self.button(
                            format!("inc-{index}"),
                            "+",
                            Action::Increment(context, index, 1),
                            ready,
                            cx,
                        ));
                }
                control = control.child(line);
            }
            content = content.child(control);
        }
        if kind == ControlPane::Stats
            && context.section == Section::Player
            && context.game == Game::DarkSouls2
            && filter.is_empty()
        {
            let choices = (0u8..)
                .map_while(|v| {
                    veyveytool_core::game::darksouls2::covenant::CovenantKind::try_from(v).ok()
                })
                .map(|v| v.to_string())
                .collect();
            content = content.child(
                column().gap_2().py_3().child(label("Covenant")).child(
                    self.select(
                        (context, Selection::Covenant),
                        choices,
                        self.snapshot.covenant.map(usize::from),
                        "Choose covenant",
                        window,
                        cx,
                    )
                    .disabled(!ready),
                ),
            );
            count += 1;
        }
        if count == 0 {
            content = content.child(muted(if filter.is_empty() {
                "No controls in this pane."
            } else {
                "No matching controls."
            }));
        }
        if context.game == Game::DarkSouls1
            && context.section == Section::Events
            && kind == ControlPane::Actions
        {
            let event_id = self.workspace.ensure(context).event_id.clone();
            content = content
                .child(label("Event flag ID"))
                .child(self.input(
                    context,
                    Field::EventId,
                    event_id,
                    "Unsigned event ID",
                    window,
                    cx,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .child(self.button(
                            "event-read",
                            "Read flag",
                            Action::EventRead(context),
                            ready,
                            cx,
                        ))
                        .child(self.button(
                            "event-set",
                            "Set ON",
                            Action::EventWrite(context, true),
                            ready,
                            cx,
                        ))
                        .child(self.button(
                            "event-clear",
                            "Set OFF",
                            Action::EventWrite(context, false),
                            ready,
                            cx,
                        )),
                );
            if let Some((id, value)) = self.snapshot.ds1_event {
                content = content.child(muted(format!(
                    "Flag {id}: {}",
                    if value { "ON" } else { "OFF" }
                )));
            }
        }
        if context.game == Game::DarkSouls1 && context.section == Section::Player {
            if kind == ControlPane::Stats
                && let Some(level) = self.snapshot.ds1_soul_level
            {
                content = content.child(muted(format!("Soul level: {level}")));
            }
            if kind == ControlPane::Actions
                && let Some(position) = self.snapshot.ds1_position
            {
                content = content.child(muted(format!(
                    "Position: {:.2}, {:.2}, {:.2} · Angle {:.2} · Map {}",
                    position.coords[0],
                    position.coords[1],
                    position.coords[2],
                    position.angle,
                    position.block
                )));
            }
        }
        let scroll = self
            .scrolls
            .entry(format!("controls-{context:?}-{kind:?}"))
            .or_default()
            .clone();
        div()
            .id(SharedString::from(format!("controls-scroll-{kind:?}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .child(content)
            .into_any_element()
    }
    fn browser_list(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let matched = feature.matched.clone();
        let selected = feature.selected;
        let categories = feature.categories.clone();
        let category = feature
            .category
            .as_ref()
            .and_then(|value| categories.iter().position(|v| v == value));
        let count = matched.len();
        let mut content = column().size_full().gap_2().p_2();
        if !categories.is_empty() {
            content = content.child(
                self.select(
                    (context, Selection::Category),
                    categories,
                    category,
                    "All categories",
                    window,
                    cx,
                )
                .cleanable(true),
            );
        }
        let entity = cx.entity();
        let list_scroll = self
            .lists
            .entry(format!("{context:?}"))
            .or_default()
            .clone();
        let list = uniform_list(
            SharedString::from(format!("library-{context:?}")),
            count,
            cx.processor(
                move |this,
                      range: std::ops::Range<usize>,
                      _: &mut Window,
                      _cx: &mut Context<Self>| {
                    let feature = this.workspace.ensure(context);
                    range
                        .filter_map(|row| {
                            matched.get(row).map(|index| {
                                (
                                    *index,
                                    feature.entries[*index].name.clone(),
                                    feature.entries[*index].detail.clone(),
                                )
                            })
                        })
                        .map(|(index, name, detail)| {
                            let entity = entity.clone();
                            div()
                                .id(("entry", index))
                                .w_full()
                                .role(Role::ListBoxOption)
                                .aria_label(name.clone())
                                .aria_description(detail.clone())
                                .aria_selected(selected == Some(index))
                                .h(px(48.))
                                .px_2()
                                .flex()
                                .flex_col()
                                .justify_center()
                                .rounded_md()
                                .bg(rgb(if selected == Some(index) {
                                    0x30232c
                                } else {
                                    BG
                                }))
                                .hover(|s| s.bg(rgb(0x232127)))
                                .cursor_pointer()
                                .on_click(move |_, window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.action(Action::Select(context, index), window, cx)
                                    })
                                })
                                .child(label(name).truncate())
                                .child(muted(detail).truncate())
                                .into_any_element()
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&list_scroll)
        .h_full();
        content
            .child(muted(format!("{count} results")))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .vertical_scrollbar(&list_scroll),
            )
            .into_any_element()
    }
    fn browser_detail(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let Some(index) = feature.selected else {
            return column()
                .p_5()
                .gap_3()
                .child(label("Select an entry").text_size(px(18.)))
                .child(muted(
                    "Choose from the list to see details and available actions.",
                ))
                .into_any_element();
        };
        let Some(entry) = feature.entries.get(index) else {
            return muted("Choose a valid entry.").into_any_element();
        };
        let library = feature.library;
        let name = entry.name.clone();
        let route_hint = (context.game == Game::DarkSouls1 && feature.library == Library::Bosses).then_some(match name.as_str() {
            "Asylum Demon" => "Arrives on the upper balcony. Drop into the room and let the encounter begin.",
            "Sif" => "Arrives on the bridge, about 43 m before the fog. Cross into the arena; the first encounter also needs the sword cutscene trigger.",
            "Stray Demon" => "Arrives upstairs. The return-state floor collapse and drop into the basement are still required.",
            "Four Kings" => "Equip Covenant of Artorias before dropping into the Abyss. The shared boss health must be depleted; killing one King is not a full clear.",
            "Ornstein and Smough" => "Defeat one boss, wait for the super phase, then defeat the remaining active boss.",
            "Bed of Chaos" => "This is a multipart fight. Break both branches and reach the core; destroying an appendage is not a full clear.",
            "Seath" => "Enter the Crystal Cave encounter and destroy the immortality crystal before attacking Seath.",
            "Kalameet" => "Arrives in the valley. Use the Kalameet setup shortcut and enter the grounded-fight trigger.",
            "Gwyn" => "Enter the fog and defeat Gwyn. After his death, wait for the bonfire, then interact with it to complete the ending.",
            _ => "Boss warps are approaches. Enter the fog or battle trigger, and wait for the full death sequence before leaving.",
        });
        let detail = entry.detail.clone();
        let quantity = feature.quantity.clone();
        let upgrade = feature.upgrade.clone();
        let modifier = feature.modifier;
        let affinity = feature.affinity;
        let mut view = column()
            .p_4()
            .gap_4()
            .child(label(name).text_size(px(20.)))
            .child(muted(detail));
        if let Some(hint) = route_hint {
            view = view.child(muted(hint));
        }
        let ready = self.ready() && self.snapshot.game == Some(context.game);
        if context.game == Game::DarkSouls1 && library == Library::Categories {
            let progress = &self.snapshot.spawn_progress;
            view = view
                .child(muted(format!(
                    "Spawned {} / {}{}",
                    progress.done,
                    progress.total,
                    if progress.running { " · running" } else { "" }
                )))
                .child(self.button(
                    "cancel-spawn",
                    "Cancel spawning",
                    Action::CancelSpawn,
                    progress.running,
                    cx,
                ));
        }
        if matches!(library, Library::Items | Library::Categories) {
            if let Ok(options) = library::options(context.game, library, index, modifier) {
                if let Some(hint) = options.hint {
                    view = view.child(muted(hint));
                }
                if options.quantity {
                    view = view.child(column().gap_2().child(muted("Quantity")).child(self.input(
                        context,
                        Field::Quantity,
                        quantity,
                        "1",
                        window,
                        cx,
                    )));
                }
                if options.upgrade {
                    view = view.child(column().gap_2().child(muted("Upgrade")).child(self.input(
                        context,
                        Field::Upgrade,
                        upgrade,
                        "0",
                        window,
                        cx,
                    )));
                }
                if !options.modifiers.is_empty() {
                    view = view.child(column().gap_2().child(muted(options.modifier_label)).child(
                        self.select(
                            (context, Selection::Modifier),
                            options.modifiers.into_iter().map(|c| c.label).collect(),
                            modifier,
                            options.modifier_label,
                            window,
                            cx,
                        ),
                    ));
                }
                if !options.affinities.is_empty() {
                    view =
                        view.child(column().gap_2().child(muted("Affinity")).child(self.select(
                            (context, Selection::Affinity),
                            options.affinities.into_iter().map(|c| c.label).collect(),
                            affinity,
                            "Affinity",
                            window,
                            cx,
                        )));
                }
            }
            if context.game == Game::DarkSouls1 && library == Library::Items {
                let item = &veyveytool_core::game::darksouls1::resources::ITEMS[index];
                if item.group == veyveytool_core::game::darksouls1::resources::ItemGroup::Weapons {
                    view = view.child(
                        self.button(
                            "auto-weapon",
                            "Spawn this weapon on new game",
                            Action::Ds1Practice(veyveytool_core::ds1_practice::Action::AutoWeapon(
                                Some(item.id),
                            )),
                            self.snapshot.game == Some(context.game),
                            cx,
                        )
                        .selected(self.snapshot.ds1_settings.auto_weapon == Some(item.id)),
                    );
                }
            }
            view = view.child(
                self.button(
                    "spawn",
                    "Spawn",
                    Action::RunLibrary(context, library::Operation::Spawn),
                    ready,
                    cx,
                )
                .primary(),
            );
        } else {
            let mut actions = row().flex_wrap().gap_2().child(
                self.button(
                    "warp",
                    "Warp",
                    Action::RunLibrary(context, library::Operation::Warp),
                    ready,
                    cx,
                )
                .primary(),
            );
            for (name, operation) in library::travel_actions(context.game, library) {
                actions = actions.child(self.button(
                    format!("travel-{name}"),
                    *name,
                    Action::RunLibrary(context, *operation),
                    ready,
                    cx,
                ));
            }
            view = view.child(actions);
        }
        if !ready {
            view = view.child(muted("Attach to this game to use its actions."));
        }
        let scroll = self
            .scrolls
            .entry(format!("details-{context:?}"))
            .or_default()
            .clone();
        div()
            .id("browser-details")
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(view)
            .into_any_element()
    }
    fn tools_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let utility = veyveytool_core::utility::Utility::new(context.game);
        let mut view = column().gap_4().p_3();
        for (group, options) in utility.groups.into_iter().enumerate() {
            let selected = self
                .tools
                .get(&format!("{:?}-{group}", context.game))
                .copied();
            view = view.child(
                column()
                    .gap_2()
                    .child(muted(options.tool.label()))
                    .child(self.select(
                        (context, Selection::Tool(group)),
                        options.choices.into_iter().map(|c| c.1).collect(),
                        selected,
                        options.tool.label(),
                        window,
                        cx,
                    ))
                    .child(self.button(
                        format!("tool-{group}"),
                        "Open",
                        Action::Tool(options.tool, selected.unwrap_or(0)),
                        self.ready()
                            && self.snapshot.game == Some(context.game)
                            && selected.is_some(),
                        cx,
                    )),
            );
        }
        if context.game == Game::DarkSouls1 {
            use veyveytool_core::ds1_practice::{Action as Practice, Meter, Preference};
            let settings = self.snapshot.ds1_settings.clone();
            if self.snapshot.ds1_temporal_aa == Some(true) {
                view = view.child(muted("Temporal AA is enabled in game and can hide debug drawing. Change AA in the game's graphics settings if needed."));
            }
            view = view.child(label("Practice preferences"));
            for preference in Preference::ALL
                .into_iter()
                .chain(Meter::ALL.map(Preference::Meter))
            {
                view = view.child(
                    row()
                        .gap_2()
                        .justify_between()
                        .child(label(preference.label()))
                        .child(
                            self.button(
                                format!("practice-{preference:?}"),
                                if preference.enabled(&settings) {
                                    "On"
                                } else {
                                    "Off"
                                },
                                Action::Ds1Practice(Practice::Toggle(preference)),
                                self.snapshot.game == Some(context.game),
                                cx,
                            )
                            .selected(preference.enabled(&settings)),
                        ),
                );
            }
            view = view
                .child(muted(
                    "Healing: 3.3% max HP every 64 ms. Enabled flags are reapplied after load. Apply Niri floating-window preferences from Settings.",
                ))
                .child(self.button("ds1-shortcut-settings", "Configure global shortcuts and Niri windows", Action::Go(Destination::Settings("DS1 shortcuts")), true, cx))
                .child(self.button(
                    "speed-toggle",
                    "Toggle desired animation speed",
                    Action::Ds1Practice(Practice::ToggleSpeed),
                    self.ready(),
                    cx,
                ))
                .child(
                    row()
                        .gap_2()
                        .child(self.button(
                            "speed-down",
                            "Speed −0.25",
                            Action::Ds1Practice(Practice::AdjustSpeed(false)),
                            self.ready(),
                            cx,
                        ))
                        .child(self.button(
                            "speed-up",
                            "Speed +0.25",
                            Action::Ds1Practice(Practice::AdjustSpeed(true)),
                            self.ready(),
                            cx,
                        )),
                )
                .child(self.button(
                    "auto-weapon-off",
                    "Disable new-game weapon spawn",
                    Action::Ds1Practice(Practice::AutoWeapon(None)),
                    settings.auto_weapon.is_some(),
                    cx,
                ));
        }
        div()
            .id("tools-scroll")
            .flex_1()
            .overflow_y_scroll()
            .child(view)
            .into_any_element()
    }
    fn target_view(
        &mut self,
        context: FeatureContext,
        panel: TargetPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target_scroll = self
            .scrolls
            .entry(format!("target-{context:?}-{panel:?}"))
            .or_default()
            .clone();
        let content = |view: Div| {
            if context.game == Game::DarkSouls1 {
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id(SharedString::from(format!("target-{panel:?}")))
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(&target_scroll)
                            .child(view),
                    )
                    .vertical_scrollbar(&target_scroll)
                    .into_any_element()
            } else {
                view.into_any_element()
            }
        };
        let mut view = column().gap_3().p_4();
        if context.game == Game::DarkSouls1 && panel == TargetPanel::Overview {
            view = view.child(self.button(
                "target-polling",
                if self.snapshot.ds1_settings.target_polling {
                    "Disable target options"
                } else {
                    "Enable target options"
                },
                Action::Ds1Practice(veyveytool_core::ds1_practice::Action::Toggle(
                    veyveytool_core::ds1_practice::Preference::TargetPolling,
                )),
                self.pending.is_none() && self.snapshot.game == Some(context.game),
                cx,
            ));
        }
        if context.game == Game::DarkSouls1 && panel == TargetPanel::Activity {
            view = view.child(self.button(
                "repeat-act-off",
                "Stop repeating",
                Action::Ds1Practice(veyveytool_core::ds1_practice::Action::RepeatAct(None)),
                self.connected() && self.snapshot.game == Some(context.game),
                cx,
            ));
        }
        let target = if self.snapshot.game == Some(context.game) {
            self.snapshot.target.clone()
        } else {
            None
        };
        let Some(target) = target else {
            return content(view.child(muted("Lock onto a target to inspect it.")));
        };
        match panel {
            TargetPanel::Overview => {
                view = view.child(label(target.name.clone()).text_size(px(17.)));
                if context.game == Game::DarkSouls1 {
                    view = view.child(row().flex_wrap().gap_1().children(
                        [0, 25, 50, 75, 100].map(|percent| {
                            self.button(
                                format!("target-hp-{percent}"),
                                format!("{percent}%"),
                                Action::Ds1Practice(
                                    veyveytool_core::ds1_practice::Action::TargetHp(percent),
                                ),
                                self.ready(),
                                cx,
                            )
                        }),
                    ));
                }
                if let Some(health) = &target.health
                    && (context.game != Game::DarkSouls1
                        || self
                            .snapshot
                            .ds1_settings
                            .meters
                            .contains(&veyveytool_core::ds1_practice::Meter::Health))
                {
                    view = view.child(meter("Health", health, 0xf69ac0));
                }
                if let Some(distance) = target.distance {
                    view = view.child(muted(format!("Distance  {distance:.1}")));
                }
            }
            TargetPanel::Poise => {
                if let Some(poise) = &target.poise
                    && (context.game != Game::DarkSouls1
                        || self
                            .snapshot
                            .ds1_settings
                            .meters
                            .contains(&veyveytool_core::ds1_practice::Meter::Poise))
                {
                    view = view.child(meter("Poise", poise, 0xf6c785));
                }
                if let Some(posture) = &target.posture {
                    view = view.child(meter("Posture", posture, 0x9ccef8));
                }
                if let Some(timer) = target.timer {
                    view = view.child(muted(format!("Recovery  {timer:.2} s")));
                }
            }
            TargetPanel::Resistances => {
                if self.snapshot.ds1_settings.resistance_overlay {
                    if self
                        .snapshot
                        .ds1_settings
                        .meters
                        .contains(&veyveytool_core::ds1_practice::Meter::Health)
                        && let Some(health) = &target.health
                    {
                        view = view.child(meter("Health", health, 0xf69ac0));
                    }
                    if self
                        .snapshot
                        .ds1_settings
                        .meters
                        .contains(&veyveytool_core::ds1_practice::Meter::Poise)
                    {
                        if let Some(poise) = &target.poise {
                            view = view.child(meter("Poise", poise, 0xf6c785));
                        }
                        if let Some(timer) = target.timer {
                            view = view.child(muted(format!("Recovery  {timer:.2} s")));
                        }
                    }
                    for resistance in &target.resistances {
                        if !self.snapshot.ds1_settings.meters.contains(&resistance.kind) {
                            continue;
                        }
                        if resistance.immune {
                            view =
                                view.child(muted(format!("{}  Immune", resistance.kind.label())));
                        } else if let Some(gauge) = &resistance.gauge {
                            view = view.child(meter(resistance.kind.label(), gauge, 0x9ccef8));
                        }
                    }
                } else {
                    view = view.child(muted("Enable resistance meters in Utility."));
                }
            }
            TargetPanel::Activity if context.game == Game::DarkSouls1 => {
                view = view.child(muted(if target.acts.is_empty() {
                    "This target has no exported AI acts."
                } else {
                    "Available AI acts"
                }));
                if !target.acts.is_empty() {
                    view = view.child(muted("Left-click to repeat. Right-click to name an Act."));
                }
                for act in &target.acts {
                    let Some(battle_id) = target.battle_id else {
                        continue;
                    };
                    let act = *act;
                    if let Some((_, _, draft)) = self
                        .act_edit
                        .clone()
                        .filter(|(enemy, label, _)| *enemy == battle_id && *label == act)
                    {
                        view = view.child(
                            column()
                                .flex_shrink_0()
                                .gap_2()
                                .p_3()
                                .border_1()
                                .border_color(rgb(self.appearance.accent()))
                                .rounded_md()
                                .child(label(format!("Name Act {act}")))
                                .child(
                                    self.input(
                                        context,
                                        Field::ActName,
                                        draft,
                                        "Act name (empty to reset)",
                                        window,
                                        cx,
                                    )
                                    .w_full(),
                                )
                                .child(
                                    row()
                                        .flex_wrap()
                                        .gap_2()
                                        .child(self.button(
                                            format!("save-act-{act}"),
                                            "Save name",
                                            Action::ConfirmAct,
                                            self.pending.is_none(),
                                            cx,
                                        ))
                                        .child(self.button(
                                            format!("cancel-act-{act}"),
                                            "Cancel",
                                            Action::CancelAct,
                                            true,
                                            cx,
                                        )),
                                ),
                        );
                        continue;
                    }
                    let title = self
                        .snapshot
                        .ds1_settings
                        .act_name(battle_id, act)
                        .map(|name| format!("Act {act} · {name}"))
                        .unwrap_or_else(|| format!("Repeat Act {act}"));
                    view = view.child(
                        div()
                            .id(SharedString::from(format!("act-row-{act}")))
                            .flex_shrink_0()
                            .w_full()
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, window, cx| {
                                    this.action(Action::EditAct(battle_id, act), window, cx);
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                self.button(
                                    format!("repeat-act-{act}"),
                                    title,
                                    Action::Ds1Practice(
                                        veyveytool_core::ds1_practice::Action::RepeatAct(Some(act)),
                                    ),
                                    self.ready(),
                                    cx,
                                )
                                .w_full()
                                .tooltip("Right-click to name this Act")
                                .selected(target.repeating_act == Some(act)),
                            ),
                    );
                }
            }
            TargetPanel::Activity => {
                view = view
                    .child(muted(format!(
                        "Last act  {}",
                        target.last_act.as_deref().unwrap_or("—")
                    )))
                    .child(muted(format!(
                        "Animation  {}",
                        target.animation.as_deref().unwrap_or("—")
                    )));
            }
        }
        content(view)
    }
    fn pointer(&mut self, position: Point<Pixels>) {
        if let Some(resize) = &self.resize {
            let ratio = if resize.horizontal {
                (position.y - resize.bounds.origin.y) / resize.bounds.size.height
            } else {
                (position.x - resize.bounds.origin.x) / resize.bounds.size.width
            };
            if let Some(layout) = &mut self.workspace.ensure(resize.context).layout {
                let mut node = layout;
                for right in &resize.path {
                    if let Layout::Split { a, b, .. } = node {
                        node = if *right { b } else { a };
                    }
                }
                if let Layout::Split { ratio: current, .. } = node {
                    *current = ratio.clamp(0.1, 0.9);
                }
            }
        }
        if let Some(drag) = &mut self.drag {
            drag.position = position;
            if !drag.active
                && (position.x - drag.origin.x).abs() + (position.y - drag.origin.y).abs() < px(6.)
            {
                return;
            }
            drag.active = true;
            let mut target = None;
            for (pane, bounds) in &drag.hitboxes {
                if *pane == drag.pane || !bounds.contains(&position) {
                    continue;
                }
                let x = (position.x - bounds.origin.x) / bounds.size.width;
                let y = (position.y - bounds.origin.y) / bounds.size.height;
                let mut horizontal = (y - 0.5).abs() > (x - 0.5).abs();
                let previous = drag.target.filter(|(previous, _, _)| previous == pane);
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
                target = Some((*pane, horizontal, before));
                break;
            }
            if target != drag.target {
                drag.from = drag.geometry();
                drag.to = drag.hitboxes.clone();
                if let Some((pane, horizontal, before)) = target
                    && let Some(mut layout) = drag.layout.clone().without(drag.pane)
                    && layout.split(pane, drag.pane, horizontal, before)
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
    }
    fn begin_drag(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        position: Point<Pixels>,
        window: &Window,
    ) {
        let Some(layout) = self.workspace.ensure(context).layout.clone() else {
            return;
        };
        let hitboxes: Vec<_> = layout
            .values()
            .into_iter()
            .filter_map(|pane| {
                self.bounds
                    .get(&format!("pane-{context:?}-{pane:?}"))
                    .map(|bounds| (pane, bounds.get()))
            })
            .collect();
        let Some(area) = self
            .bounds
            .get(&format!("area-{context:?}"))
            .map(|bounds| bounds.get())
        else {
            return;
        };
        self.drag = Some(Drag {
            context,
            pane,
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
    fn release(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(resize) = self.resize.take()
            && let Err(error) = self.workspace.ensure(resize.context).save_layout()
        {
            self.status = error.to_string();
        }
        if let Some(drag) = self.drag.take().filter(|drag| drag.active) {
            if let Some((target, horizontal, before)) = drag.target {
                let f = self.workspace.ensure(drag.context);
                if f.move_pane(drag.pane, target, horizontal, before)
                    && let Err(error) = f.save_layout()
                {
                    self.status = error.to_string();
                }
            } else if position.x < px(0.)
                || position.y < px(0.)
                || position.x > window.viewport_size().width
                || position.y > window.viewport_size().height
            {
                self.pop_out(drag.context, drag.pane, cx);
            }
        }
        cx.notify();
        cx.refresh_windows();
    }
    pub(super) fn pop_out(&mut self, context: FeatureContext, pane: Pane, cx: &mut Context<Self>) {
        self.open_pane(context, pane, (size(px(480.), px(420.)), None), cx);
    }
    fn open_pane(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        placement: (Size<Pixels>, Option<Point<Pixels>>),
        cx: &mut Context<Self>,
    ) {
        let (size, position) = placement;
        if self
            .detached
            .iter()
            .any(|d| d.context == context && d.pane == pane)
        {
            return;
        }
        let desktop = cx.entity();
        let close = desktop.downgrade();
        cx.spawn(async move |parent, cx| {
            let result = cx.update(|cx| {
                let kind = gpui::WindowKind::Normal;
                #[cfg(target_os = "linux")]
                let kind = if context.game == Game::DarkSouls1
                    && pane == Pane::Control(ControlPane::Target(TargetPanel::Resistances))
                    && std::env::var_os("WAYLAND_DISPLAY").is_some()
                    && std::env::var_os("NIRI_SOCKET").is_some()
                {
                    use gpui::layer_shell::{
                        Anchor, KeyboardInteractivity, Layer, LayerShellOptions,
                    };
                    gpui::WindowKind::LayerShell(LayerShellOptions {
                        namespace: "veyveytool-ds1-resistances".into(),
                        layer: Layer::Overlay,
                        anchor: Anchor::TOP | Anchor::RIGHT,
                        margin: Some((px(16.), px(16.), px(0.), px(0.))),
                        keyboard_interactivity: KeyboardInteractivity::None,
                        ..Default::default()
                    })
                } else {
                    kind
                };
                gpui::open_window(
                    WindowOptions {
                        kind,
                        app_id: Some("veyveytool".into()),
                        window_bounds: Some(WindowBounds::Windowed(
                            position
                                .map(|origin| Bounds { origin, size })
                                .unwrap_or_else(|| Bounds::centered(None, size, cx)),
                        )),
                        window_min_size: Some(gpui::size(px(280.), px(220.))),
                        titlebar: Some(TitlebarOptions {
                            title: Some(
                                format!("{} · {} · veyveytool", context.game, pane.label()).into(),
                            ),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    cx,
                    move |window, cx| {
                        window.on_window_should_close(cx, move |_, cx| {
                            let _ = close.update(cx, |this, cx| {
                                this.return_pane(context, pane);
                                cx.notify();
                                cx.refresh_windows();
                            });
                            true
                        });
                        cx.new(|cx| {
                            let bounds = cx.observe_window_bounds(
                                window,
                                |this: &mut PaneWindow, window, cx| {
                                    this.desktop.update(cx, |desktop, cx| {
                                        if let Some(detached) =
                                            desktop.detached.iter_mut().find(|d| {
                                                d.context == this.context && d.pane == this.pane
                                            })
                                        {
                                            detached.size = window.viewport_size();
                                            // Native Wayland compositors own absolute placement.
                                            detached.position = None;
                                        }
                                        desktop.schedule_window_save(cx);
                                        cx.notify();
                                    });
                                },
                            );
                            PaneWindow {
                                desktop,
                                context,
                                pane,
                                _bounds: bounds,
                            }
                        })
                    },
                )
            });
            let _ = parent.update(cx, |this, cx| {
                match result {
                    Ok((handle, _)) => {
                        this.workspace.ensure(context).detach(pane);
                        this.detached.push(Detached {
                            context,
                            pane,
                            handle,
                            size,
                            position,
                        });
                        this.save_windows();
                    }
                    Err(error) => this.status = format!("Open pane: {error:#}"),
                }
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
    }
    fn return_pane(&mut self, context: FeatureContext, pane: Pane) {
        self.detached
            .retain(|d| d.context != context || d.pane != pane);
        let f = self.workspace.ensure(context);
        f.dock(pane);
        if let Err(error) = f.save_layout() {
            self.status = format!("Save layout: {error:#}");
        }
        self.save_windows();
    }
    pub(super) fn dock(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(handle) = self
            .detached
            .iter()
            .find(|d| d.context == context && d.pane == pane)
            .map(|d| d.handle)
        {
            self.return_pane(context, pane);
            if handle.window_id() == window.window_handle().window_id() {
                window.remove_window();
            } else if let Err(error) = handle.update(cx, |_, window, _| window.remove_window()) {
                self.status = format!("Close pane: {error:#}");
            }
        }
    }
    pub(super) fn save_windows(&mut self) {
        let config = WindowConfig {
            windows: self
                .detached
                .iter()
                .map(|d| WindowRecord {
                    game: veyveytool_core::route::game_id(d.context.game).into(),
                    section: d.context.section,
                    pane: d.pane,
                    width: d.size.width.into(),
                    height: d.size.height.into(),
                    position: d.position.map(|p| [p.x.into(), p.y.into()]),
                })
                .collect(),
        };
        if let Err(error) = config::save("detached-panes.toml", &config) {
            self.status = format!("Save windows: {error:#}");
        }
    }
    pub(super) fn restore_windows(&mut self, cx: &mut Context<Self>) {
        match config::load::<WindowConfig>("detached-panes.toml") {
            Ok(config) => {
                for record in &config.windows {
                    if let Some(context) = record.context() {
                        let detached: Vec<_> = config
                            .windows
                            .iter()
                            .filter(|r| r.context() == Some(context))
                            .map(|r| r.pane)
                            .collect();
                        if let Err(error) = self
                            .workspace
                            .ensure(context)
                            .load_layout_with_detached(&detached)
                        {
                            self.status = format!("Load layout: {error:#}");
                        }
                    }
                }
                for record in config.windows {
                    if let Some(context) = record.context() {
                        let [width, height] = record.size();
                        self.open_pane(
                            context,
                            record.pane,
                            (
                                size(px(width), px(height)),
                                record
                                    .position
                                    .filter(|p| p.iter().all(|v| v.is_finite()))
                                    .map(|p| point(px(p[0]), px(p[1]))),
                            ),
                            cx,
                        );
                    }
                }
            }
            Err(error) => self.status = format!("Load windows: {error:#}"),
        }
    }
}
fn meter(name: &str, gauge: &veyveytool_core::target::Gauge, color: u32) -> AnyElement {
    column()
        .gap_2()
        .child(
            row()
                .justify_between()
                .child(label(SharedString::from(name.to_owned())))
                .child(muted(format!(
                    "{:.digits$} / {:.digits$}",
                    gauge.current,
                    gauge.max,
                    digits = gauge.fraction_digits
                ))),
        )
        .child(
            div().h(px(5.)).bg(rgb(BORDER)).rounded_full().child(
                div()
                    .h_full()
                    .w(relative((gauge.current / gauge.max).clamp(0., 1.)))
                    .bg(rgb(color))
                    .rounded_full(),
            ),
        )
        .into_any_element()
}
