use super::*;
use gpui::component::switch::Switch;
use std::{cell::Cell, rc::Rc};
use veyveytool_core::game::Command;
use veyveytool_core::{
    layout::Layout,
    workspace::{BrowserPane, ControlPane, TargetPanel},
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
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct WindowConfig {
    windows: Vec<WindowRecord>,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct WindowRecord {
    game: String,
    section: Section,
    pane: Pane,
    width: f32,
    height: f32,
    position: Option<[f32; 2]>,
}
struct PaneWindow {
    desktop: Entity<Desktop>,
    context: FeatureContext,
    pane: Pane,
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
        let layout = self.workspace.ensure(context).layout.clone();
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
                this.pointer(event.position);
                cx.notify();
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
        if let Some(drag) = &self.drag {
            root = root.child(
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(12.))
                    .p_3()
                    .rounded_md()
                    .bg(rgb(SURFACE))
                    .border_1()
                    .border_color(rgb(self.appearance.accent()))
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
                    .child(label(pane.label()).font_weight(FontWeight::MEDIUM))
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
        column()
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
            .into_any_element()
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
            let mut control = column()
                .gap_2()
                .py_3()
                .border_b_1()
                .border_color(rgb(0x202026));
            if matches!(command, Command::Toggle(_)) {
                let action = Action::Control(context, index, false);
                control = control.child(
                    row()
                        .justify_between()
                        .gap_2()
                        .child(label(name.clone()).flex_1())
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
                    self.button(
                        format!("unit-{index}"),
                        name.clone(),
                        Action::Control(context, index, false),
                        ready,
                        cx,
                    )
                    .justify_start(),
                );
            } else {
                control = control.child(
                    row()
                        .justify_between()
                        .child(label(name.clone()))
                        .child(muted(value)),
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
            if context.section != Section::AttachOptions
                && let Some(key) = command.key()
            {
                control = control.child(
                    self.button(
                        format!("copy-{index}"),
                        "Copy CLI",
                        Action::Go(Destination::Copy(search::cli(
                            context.game,
                            key,
                            veyveytool_core::action::template_value(command),
                        ))),
                        true,
                        cx,
                    )
                    .ghost(),
                );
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
            .child(list)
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
        div()
            .id("browser-details")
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
        if self
            .detached
            .iter()
            .any(|d| d.context == context && d.pane == pane)
        {
            return;
        }
        let desktop = cx.entity();
        let close = desktop.downgrade();
        let result = gpui::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(480.), px(420.)),
                    cx,
                ))),
                window_min_size: Some(size(px(280.), px(220.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(format!("{} · {} · veyveytool", context.game, pane.label()).into()),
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
                cx.new(|_| PaneWindow {
                    desktop,
                    context,
                    pane,
                })
            },
        );
        match result {
            Ok((handle, _)) => {
                let f = self.workspace.ensure(context);
                f.layout = f.layout.take().and_then(|layout| layout.without(pane));
                self.detached.push(Detached {
                    context,
                    pane,
                    handle,
                    size: size(px(480.), px(420.)),
                    position: None,
                });
                self.save_windows();
            }
            Err(error) => self.status = format!("Open pane: {error:#}"),
        }
    }
    fn return_pane(&mut self, context: FeatureContext, pane: Pane) {
        self.detached
            .retain(|d| d.context != context || d.pane != pane);
        let f = self.workspace.ensure(context);
        if let Some(layout) = &mut f.layout {
            if !layout.values().contains(&pane) {
                let target = layout.values()[0];
                layout.split(target, pane, false, false);
            }
        } else {
            f.layout = Some(Layout::Pane { value: pane });
        }
        self.save_windows();
    }
    pub(super) fn dock(&mut self, context: FeatureContext, pane: Pane, cx: &mut Context<Self>) {
        if let Some(handle) = self
            .detached
            .iter()
            .find(|d| d.context == context && d.pane == pane)
            .map(|d| d.handle)
        {
            self.return_pane(context, pane);
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }
    fn save_windows(&mut self) {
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
                for record in config.windows {
                    if let Some(game) = GAMES
                        .into_iter()
                        .find(|g| veyveytool_core::route::game_id(*g) == record.game)
                        && record.section.available(game)
                    {
                        self.pop_out(
                            FeatureContext {
                                game,
                                section: record.section,
                            },
                            record.pane,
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
