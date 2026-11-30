use super::*;
use gpui::component::switch::Switch;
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
        let content = if let Some(layout) = layout {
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
        root = root.child(
            canvas(move |bounds, _, _| capture.set(bounds), |_, _, _, _| {})
                .absolute()
                .size_full(),
        );
        if let Some(drag) = &self.drag {
            let bounds = area.get();
            root = root.child(
                row()
                    .absolute()
                    .left((drag.position.x - bounds.origin.x + px(14.)).max(px(0.)))
                    .top((drag.position.y - bounds.origin.y + px(14.)).max(px(0.)))
                    .p_3()
                    .gap_2()
                    .rounded_md()
                    .shadow_lg()
                    .bg(rgb(SURFACE))
                    .border_1()
                    .border_color(rgb(self.appearance.accent()))
                    .child(icon("grip"))
                    .child(drag.pane.label()),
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
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                capture.set(bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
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
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.workspace.ensure(context).focused = Some(pane);
                            if !detached {
                                this.drag = Some(Drag {
                                    context,
                                    pane,
                                    position: event.position,
                                    target: None,
                                });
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
            Pane::Control(ControlPane::Target(panel)) => self.target_view(context, panel),
            Pane::Control(ControlPane::Tools) => self.tools_view(context, window, cx),
            Pane::Control(kind) => self.controls_view(context, kind, window, cx),
            _ => muted("Pane opened in a separate window.").into_any_element(),
        };
        let drop_target = self
            .drag
            .as_ref()
            .and_then(|d| d.target)
            .is_some_and(|(target, _, _)| target == pane);
        let mut view = column()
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
            .child(
                canvas(move |bounds, _, _| capture.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .opacity(
                if self
                    .drag
                    .as_ref()
                    .is_some_and(|d| d.context == context && d.pane == pane)
                {
                    0.5
                } else {
                    1.
                },
            );
        if let Some((target, horizontal, before)) = self.drag.as_ref().and_then(|d| d.target)
            && target == pane
        {
            view = view.child(
                div()
                    .absolute()
                    .border_2()
                    .border_color(rgb(self.appearance.accent()))
                    .bg(rgba((self.appearance.accent() << 8) | 0x18))
                    .when(horizontal, |s| {
                        s.w_full()
                            .h(relative(0.5))
                            .when(before, |s| s.top_0())
                            .when(!before, |s| s.bottom_0())
                    })
                    .when(!horizontal, |s| {
                        s.h_full()
                            .w(relative(0.5))
                            .when(before, |s| s.left_0())
                            .when(!before, |s| s.right_0())
                    }),
            );
        }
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
        let ready = self.ready() && self.snapshot.game == Some(context.game);
        if matches!(library, Library::Items | Library::Categories) {
            if let Ok(options) = library::options(context.game, library, index, modifier) {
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
        div()
            .id("tools-scroll")
            .flex_1()
            .overflow_y_scroll()
            .child(view)
            .into_any_element()
    }
    fn target_view(&self, context: FeatureContext, panel: TargetPanel) -> AnyElement {
        let mut view = column().gap_3().p_4();
        let target = if self.snapshot.game == Some(context.game) {
            self.snapshot.target.as_ref()
        } else {
            None
        };
        let Some(target) = target else {
            return view
                .child(muted("Lock onto a target to inspect it."))
                .into_any_element();
        };
        match panel {
            TargetPanel::Overview => {
                view = view.child(label(target.name.clone()).text_size(px(17.)));
                if let Some(health) = &target.health {
                    view = view.child(meter("Health", health, 0xf69ac0));
                }
                if let Some(distance) = target.distance {
                    view = view.child(muted(format!("Distance  {distance:.1}")));
                }
            }
            TargetPanel::Poise => {
                if let Some(poise) = &target.poise {
                    view = view.child(meter("Poise", poise, 0xf6c785));
                }
                if let Some(posture) = &target.posture {
                    view = view.child(meter("Posture", posture, 0x9ccef8));
                }
                if let Some(timer) = target.timer {
                    view = view.child(muted(format!("Recovery  {timer:.2} s")));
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
        view.into_any_element()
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
            drag.target = None;
            if let Some(layout) = self.workspace.ensure(drag.context).layout.as_ref() {
                for pane in layout.values() {
                    if pane == drag.pane {
                        continue;
                    }
                    let key = format!("pane-{:?}-{pane:?}", drag.context);
                    if let Some(bounds) = self.bounds.get(&key).map(|b| b.get())
                        && bounds.contains(&position)
                    {
                        let x = (position.x - bounds.origin.x) / bounds.size.width;
                        let y = (position.y - bounds.origin.y) / bounds.size.height;
                        let horizontal = (y - 0.5).abs() > (x - 0.5).abs();
                        drag.target =
                            Some((pane, horizontal, if horizontal { y < 0.5 } else { x < 0.5 }));
                        break;
                    }
                }
            }
        }
    }
    fn release(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(resize) = self.resize.take()
            && let Err(error) = self.workspace.ensure(resize.context).save_layout()
        {
            self.status = error.to_string();
        }
        if let Some(drag) = self.drag.take() {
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
                gpui::open_window(
                    WindowOptions {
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
