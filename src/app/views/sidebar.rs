use super::*;

impl Desktop {
    /// Sidebar width: an icon rail when collapsed.
    pub(in crate::app) fn sidebar_width(&self, window: &Window) -> f32 {
        if self.ui.pins.is_rail() {
            56.
        } else if window.viewport_size().width < px(900.) {
            196.
        } else {
            216.
        }
    }

    /// A sidebar row with move up/down buttons revealed on hover.
    pub(super) fn reorderable(
        &self,
        key: String,
        item: AnyElement,
        arrows: Option<(Action, Action)>,
        drag: SidebarDrag,
        cx: &Context<Self>,
    ) -> AnyElement {
        let target = drag.item;
        let target_group = drag.group.clone();
        let drop_group = drag.group.clone();
        let accent = self.ui.appearance.accent();
        div()
            .id(SharedString::from(format!("reorder-{key}")))
            .group("sidebar-item")
            .relative()
            .rounded_md()
            // Drag an item onto another to move it there.
            .on_drag(drag, |drag: &SidebarDrag, _, _, cx| {
                let label = drag.label.clone();
                cx.new(|_| DragPreview(label))
            })
            .drag_over::<SidebarDrag>(move |style, dragged, _, _| {
                if dragged.accepts(target, &target_group) {
                    style.bg(rgba((accent << 8) | 0x30))
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |this, dragged: &SidebarDrag, window, cx| {
                if dragged.accepts(target, &drop_group)
                    && let Some(action) = this.sidebar_drop(dragged.item, target)
                {
                    this.action(action, window, cx);
                }
            }))
            .child(item)
            .children(arrows.map(|(up, down)| {
                row()
                    .absolute()
                    .top_0()
                    .right_1()
                    .h_full()
                    .gap_0p5()
                    .opacity(0.)
                    .group_hover("sidebar-item", |s| s.opacity(1.))
                    .child(
                        self.icon_button(format!("{key}-up"), "arrow-up", "Move up", up, true, cx)
                            .xsmall(),
                    )
                    .child(
                        self.icon_button(
                            format!("{key}-down"),
                            "arrow-down",
                            "Move down",
                            down,
                            true,
                            cx,
                        )
                        .xsmall(),
                    )
            }))
            .into_any_element()
    }

    /// A collapsible, reorderable sidebar group (T3 Code style).
    pub(super) fn sidebar_group(&self, group: SidebarGroup, cx: &Context<Self>) -> AnyElement {
        let location = self.workspace.location;
        let game = location.context.game;
        let collapsed = self.ui.pins.is_collapsed(group);
        let position = self
            .ui
            .pins
            .groups()
            .iter()
            .position(|g| *g == group)
            .unwrap_or(0);
        let last = self.ui.pins.groups().len().saturating_sub(1);
        let workspaces: Vec<_> = self
            .workspaces
            .store
            .entries
            .iter()
            .filter(|w| w.for_game(game))
            .collect();
        let count = match group {
            SidebarGroup::Pinned => self
                .ui
                .pins
                .pins()
                .iter()
                .filter(|s| s.available(game))
                .count(),
            SidebarGroup::Workspaces => workspaces.len(),
        };
        let key = format!("{group:?}");
        let header = row()
            .id(SharedString::from(format!("group-{key}")))
            .group("sidebar-group")
            .relative()
            .h(px(28.))
            .mt_3()
            .pl_2()
            .pr_1()
            .gap_1()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::Pin(PinEdit::Collapse(group)), window, cx)
            }))
            .when(count > 0, |s| {
                s.child(
                    icon(if collapsed { "chevron" } else { "expand" })
                        .size(px(14.))
                        .text_color(rgb(MUTED)),
                )
            })
            .child(muted(group.label()).text_size(px(12.)))
            .when(collapsed && count > 0, |s| {
                s.child(muted(count.to_string()).text_size(px(11.)))
            })
            .child(div().flex_1())
            .when(group == SidebarGroup::Workspaces, |s| {
                s.child(
                    self.icon_button(
                        "new-custom",
                        "add",
                        "New workspace",
                        Action::NewCustom,
                        true,
                        cx,
                    )
                    .xsmall(),
                )
            })
            // Secondary actions overlay the header on hover instead of taking
            // space from the title.
            .child(
                row()
                    .absolute()
                    .top_0()
                    .right(px(if group == SidebarGroup::Workspaces {
                        26.
                    } else {
                        4.
                    }))
                    .h_full()
                    .gap_0p5()
                    .pl_2()
                    .bg(rgb(HOVER))
                    .opacity(0.)
                    .group_hover("sidebar-group", |s| s.opacity(1.))
                    .when(group == SidebarGroup::Workspaces, |s| {
                        s.child(
                            self.icon_button(
                                "workspace-picker",
                                "search",
                                "Find a workspace · Ctrl+P",
                                Action::WorkspacePicker,
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                        .child(
                            self.icon_button(
                                "import-custom",
                                "paste",
                                "Paste a workspace share code",
                                Action::ImportCustom,
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                    })
                    .when(position > 0, |s| {
                        s.child(
                            self.icon_button(
                                format!("group-up-{key}"),
                                "arrow-up",
                                "Move group up",
                                Action::Pin(PinEdit::MoveGroup(group, -1)),
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                    })
                    .when(position < last, |s| {
                        s.child(
                            self.icon_button(
                                format!("group-down-{key}"),
                                "arrow-down",
                                "Move group down",
                                Action::Pin(PinEdit::MoveGroup(group, 1)),
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                    }),
            );
        let rail = self.ui.pins.is_rail();
        let mut body = column().gap_1();
        if !collapsed || rail {
            match group {
                SidebarGroup::Pinned => {
                    for (index, section) in self.ui.pins.pins().iter().copied().enumerate() {
                        if !section.available(game) {
                            continue;
                        }
                        let item = self.nav(
                            format!("pin-{index}"),
                            section.label(),
                            section_icon(section),
                            Action::Go(Destination::Feature(section)),
                            location.tab == Tab::Practice
                                && location.context.section == section
                                && self.workspaces.open.is_none(),
                            cx,
                        );
                        body = body.child(self.reorderable(
                            format!("pin-{index}"),
                            item.into_any_element(),
                            (!rail).then_some((
                                Action::Pin(PinEdit::Move(section, -1)),
                                Action::Pin(PinEdit::Move(section, 1)),
                            )),
                            SidebarDrag {
                                item: SidebarItem::Pin(section),
                                group: SharedString::default(),
                                label: section.label().into(),
                            },
                            cx,
                        ));
                    }
                }
                SidebarGroup::Workspaces => {
                    let mut sorted = workspaces.clone();
                    // Group by run but keep the user's order within a run.
                    sorted.sort_by(|a, b| a.run.cmp(&b.run));
                    let mut run = None;
                    for workspace in sorted {
                        if rail {
                            let id = workspace.id;
                            let selected = self.workspaces.open == Some(id);
                            let item = div()
                                .id(SharedString::from(format!("custom-menu-{id}")))
                                .w_full()
                                .context_menu(workspace_menu(cx.entity(), id))
                                .child(
                                    Button::new(SharedString::from(format!("custom-{id}")))
                                        .ghost()
                                        .selected(selected)
                                        .w_full()
                                        .accessibility_label(workspace.name.clone())
                                        .tooltip(workspace.name.clone())
                                        .child(
                                            row()
                                                .w_full()
                                                .justify_center()
                                                .text_color(rgb(if selected {
                                                    self.ui.appearance.accent()
                                                } else {
                                                    TEXT
                                                }))
                                                .child(workspace_icon(workspace)),
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.action(Action::OpenCustom(id), window, cx)
                                        })),
                                );
                            body = body.child(self.reorderable(
                                format!("custom-{id}"),
                                item.into_any_element(),
                                None,
                                SidebarDrag {
                                    item: SidebarItem::Workspace(id),
                                    group: workspace.run.clone().into(),
                                    label: workspace.name.clone().into(),
                                },
                                cx,
                            ));
                            continue;
                        }
                        if !workspace.run.is_empty() && run != Some(workspace.run.as_str()) {
                            body = body.child(
                                muted(workspace.run.clone())
                                    .text_size(px(11.))
                                    .pl(px(36.))
                                    .pt_1()
                                    .truncate(),
                            );
                        }
                        run = Some(workspace.run.as_str());
                        let id = workspace.id;
                        let selected = self.workspaces.open == Some(id);
                        body = body.child(
                            self.reorderable(
                                format!("custom-{id}"),
                                div()
                                    .id(SharedString::from(format!("custom-menu-{id}")))
                                    .w_full()
                                    .child(
                                        Button::new(SharedString::from(format!("custom-{id}")))
                                            .ghost()
                                            .selected(selected)
                                            .w_full()
                                            .accessibility_label(workspace.name.clone())
                                            .child(
                                                row()
                                                    .w_full()
                                                    .gap_3()
                                                    .text_color(rgb(if selected {
                                                        self.ui.appearance.accent()
                                                    } else {
                                                        TEXT
                                                    }))
                                                    .child(workspace_icon(workspace))
                                                    .child(
                                                        label(workspace.name.clone()).truncate(),
                                                    ),
                                            )
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.action(Action::OpenCustom(id), window, cx)
                                            }))
                                            .into_any_element(),
                                    )
                                    .context_menu(workspace_menu(cx.entity(), id))
                                    .into_any_element(),
                                Some((Action::MoveWorkspace(id, -1), Action::MoveWorkspace(id, 1))),
                                SidebarDrag {
                                    item: SidebarItem::Workspace(id),
                                    group: workspace.run.clone().into(),
                                    label: workspace.name.clone().into(),
                                },
                                cx,
                            ),
                        );
                    }
                }
            }
        }
        if self.ui.pins.is_rail() {
            return column()
                .gap_1()
                .child(div().mt_2().mb_1().mx_2().h(px(1.)).bg(rgb(BORDER)))
                .child(body)
                .into_any_element();
        }
        column().child(header).child(body).into_any_element()
    }

    /// Saved layouts for the current feature, plus share and reset actions.
    pub(super) fn layouts_menu(&self, context: FeatureContext, cx: &Context<Self>) -> AnyElement {
        let desktop = cx.entity();
        let names: Vec<String> = self
            .presets
            .store
            .for_context(context)
            .map(|p| p.name.clone())
            .collect();
        Button::new("layouts-menu")
            .ghost()
            .icon(icon("dashboard"))
            .tooltip("Layouts")
            .accessibility_label("Layouts")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, window, cx| {
                if names.is_empty() {
                    menu = menu.label("No saved layouts yet");
                }
                for name in &names {
                    menu = menu.item(Desktop::menu_action(
                        &desktop,
                        name.clone(),
                        Action::ApplyPreset(context, name.clone()),
                    ));
                }
                menu = menu
                    .separator()
                    .item(Desktop::menu_action(
                        &desktop,
                        "Save current layout…",
                        Action::SavePreset,
                    ))
                    .item(Desktop::menu_action(
                        &desktop,
                        "Copy layout share code",
                        Action::ExportLayout(context),
                    ))
                    .item(Desktop::menu_action(
                        &desktop,
                        "Paste layout from clipboard",
                        Action::ImportLayout(context),
                    ))
                    .item(Desktop::menu_action(
                        &desktop,
                        "Reset to default",
                        Action::ResetLayout(context),
                    ));
                if !names.is_empty() {
                    let desktop = desktop.clone();
                    let names = names.clone();
                    menu = menu.separator().submenu(
                        "Delete layout",
                        window,
                        cx,
                        move |mut menu, _, _| {
                            for name in &names {
                                menu = menu.item(Desktop::menu_action(
                                    &desktop,
                                    name.clone(),
                                    Action::DeletePreset(context, name.clone()),
                                ));
                            }
                            menu
                        },
                    );
                }
                menu
            })
            .into_any_element()
    }

    /// The move that drops `dragged` where `target` is.
    pub(super) fn sidebar_drop(&self, dragged: SidebarItem, target: SidebarItem) -> Option<Action> {
        match (dragged, target) {
            (SidebarItem::Pin(from), SidebarItem::Pin(to)) if from != to => {
                let pins = self.ui.pins.pins();
                let a = pins.iter().position(|s| *s == from)?;
                let b = pins.iter().position(|s| *s == to)?;
                Some(Action::Pin(PinEdit::Move(from, b as isize - a as isize)))
            }
            (SidebarItem::Workspace(from), SidebarItem::Workspace(to)) if from != to => {
                let entries = &self.workspaces.store.entries;
                let a = entries.iter().position(|w| w.id == from)?;
                let b = entries.iter().position(|w| w.id == to)?;
                Some(Action::MoveWorkspace(from, b as isize - a as isize))
            }
            _ => None,
        }
    }
}
