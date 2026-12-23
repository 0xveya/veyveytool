use super::*;
use veyveytool_core::custom::CustomWorkspace;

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
        let rail = self.ui.pins.is_rail();
        let mut body = column().gap_1();
        if rail || !self.ui.pins.is_collapsed(group) {
            body = body.children(match group {
                SidebarGroup::Pinned => self.pinned_items(cx),
                SidebarGroup::Workspaces => self.workspace_rows(cx),
            });
        }
        if rail {
            return column()
                .gap_1()
                .child(div().mt_2().mb_1().mx_2().h(px(1.)).bg(rgb(BORDER)))
                .child(body)
                .into_any_element();
        }
        column()
            .child(self.group_header(group, cx))
            .child(body)
            .into_any_element()
    }

    /// Custom workspaces of the current game.
    fn sidebar_workspaces(&self) -> impl Iterator<Item = &CustomWorkspace> {
        let game = self.context().game;
        self.workspaces
            .store
            .entries
            .iter()
            .filter(move |w| w.for_game(game))
    }

    fn group_header(&self, group: SidebarGroup, cx: &Context<Self>) -> Stateful<Div> {
        let game = self.context().game;
        let collapsed = self.ui.pins.is_collapsed(group);
        let count = match group {
            SidebarGroup::Pinned => self
                .ui
                .pins
                .pins()
                .iter()
                .filter(|s| s.available(game))
                .count(),
            SidebarGroup::Workspaces => self.sidebar_workspaces().count(),
        };
        row()
            .id(SharedString::from(format!("group-{group:?}")))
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
            .child(self.group_hover_actions(group, cx))
    }

    /// Secondary actions overlay the header on hover instead of taking space
    /// from the title.
    fn group_hover_actions(&self, group: SidebarGroup, cx: &Context<Self>) -> Div {
        let groups = self.ui.pins.groups();
        let position = groups.iter().position(|g| *g == group).unwrap_or(0);
        let last = groups.len().saturating_sub(1);
        let is_workspaces = group == SidebarGroup::Workspaces;
        row()
            .absolute()
            .top_0()
            // Clear of the button that adds a workspace.
            .right(px(if is_workspaces { 26. } else { 4. }))
            .h_full()
            .gap_0p5()
            .pl_2()
            .bg(rgb(HOVER))
            .opacity(0.)
            .group_hover("sidebar-group", |s| s.opacity(1.))
            .when(is_workspaces, |s| {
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
                        format!("group-up-{group:?}"),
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
                        format!("group-down-{group:?}"),
                        "arrow-down",
                        "Move group down",
                        Action::Pin(PinEdit::MoveGroup(group, 1)),
                        true,
                        cx,
                    )
                    .xsmall(),
                )
            })
    }

    fn pinned_items(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let location = self.workspace.location;
        let rail = self.ui.pins.is_rail();
        self.ui
            .pins
            .pins()
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, section)| section.available(location.context.game))
            .map(|(index, section)| {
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
                self.reorderable(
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
                )
            })
            .collect()
    }

    /// The game's workspaces, with a heading above each run.
    fn workspace_rows(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let rail = self.ui.pins.is_rail();
        let mut rows = Vec::new();
        for (heading, workspace) in by_run(self.sidebar_workspaces().collect()) {
            if let Some(run) = heading.filter(|_| !rail) {
                rows.push(
                    muted(run.to_owned())
                        .text_size(px(11.))
                        .pl(px(36.))
                        .pt_1()
                        .truncate()
                        .into_any_element(),
                );
            }
            rows.push(self.workspace_row(workspace, rail, cx));
        }
        rows
    }

    fn workspace_row(
        &self,
        workspace: &CustomWorkspace,
        rail: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = workspace.id;
        let selected = self.workspaces.open == Some(id);
        let content = row()
            .w_full()
            .text_color(rgb(if selected {
                self.ui.appearance.accent()
            } else {
                TEXT
            }))
            .child(workspace_icon(workspace));
        let button = Button::new(SharedString::from(format!("custom-{id}")))
            .ghost()
            .selected(selected)
            .w_full()
            .accessibility_label(workspace.name.clone())
            .map(|button| {
                if rail {
                    button
                        .tooltip(workspace.name.clone())
                        .child(content.justify_center())
                } else {
                    button.child(
                        content
                            .gap_3()
                            .child(label(workspace.name.clone()).truncate()),
                    )
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::OpenCustom(id), window, cx)
            }));
        let item = div()
            .id(SharedString::from(format!("custom-menu-{id}")))
            .w_full()
            .child(button)
            .context_menu(workspace_menu(cx.entity(), id));
        self.reorderable(
            format!("custom-{id}"),
            item.into_any_element(),
            (!rail).then_some((Action::MoveWorkspace(id, -1), Action::MoveWorkspace(id, 1))),
            SidebarDrag {
                item: SidebarItem::Workspace(id),
                group: workspace.run.clone().into(),
                label: workspace.name.clone().into(),
            },
            cx,
        )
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
            (SidebarItem::Pin(from), SidebarItem::Pin(to)) => {
                let by = steps_between(self.ui.pins.pins().iter().copied(), from, to)?;
                Some(Action::Pin(PinEdit::Move(from, by)))
            }
            (SidebarItem::Workspace(from), SidebarItem::Workspace(to)) => {
                let ids = self.workspaces.store.entries.iter().map(|w| w.id);
                Some(Action::MoveWorkspace(from, steps_between(ids, from, to)?))
            }
            _ => None,
        }
    }
}

/// Group workspaces by run, keeping the user's order within one. The first of
/// each named run comes with its name.
fn by_run(mut workspaces: Vec<&CustomWorkspace>) -> Vec<(Option<&str>, &CustomWorkspace)> {
    workspaces.sort_by(|a, b| a.run.cmp(&b.run));
    let mut run = "";
    workspaces
        .into_iter()
        .map(|workspace| {
            let starts = workspace.run != run;
            run = &workspace.run;
            (starts.then_some(run), workspace)
        })
        .collect()
}

/// How far `from` moves in `items` to take the place of `to`, if it isn't there.
fn steps_between<T: PartialEq>(
    items: impl Iterator<Item = T> + Clone,
    from: T,
    to: T,
) -> Option<isize> {
    let at = items.clone().position(|item| item == from)?;
    let target = items.clone().position(|item| item == to)?;
    (at != target).then(|| target as isize - at as isize)
}

#[cfg(test)]
mod tests {
    use super::{Section, SidebarDrag, SidebarItem, by_run, steps_between};
    use veyveytool_core::custom::Workspaces;

    #[test]
    fn workspaces_are_grouped_by_run_in_their_own_order() {
        let mut store = Workspaces::default();
        for run in ["Glitchless", "", "All Bosses", "Glitchless", ""] {
            let id = store.create(None);
            store.get_mut(id).unwrap().run = run.into();
        }
        let ids: Vec<_> = store.entries.iter().map(|w| w.id).collect();
        let rows: Vec<_> = by_run(store.entries.iter().collect())
            .into_iter()
            .map(|(heading, workspace)| (heading, workspace.id))
            .collect();
        assert_eq!(
            rows,
            [
                (None, ids[1]),
                (None, ids[4]),
                (Some("All Bosses"), ids[2]),
                (Some("Glitchless"), ids[0]),
                (None, ids[3]),
            ]
        );
        assert!(by_run(Vec::new()).is_empty());
    }

    #[test]
    fn a_dropped_item_takes_the_place_of_its_target() {
        let steps = |from, to| steps_between([10, 20, 30].into_iter(), from, to);
        assert_eq!(steps(10, 30), Some(2));
        assert_eq!(steps(30, 20), Some(-1));
        assert_eq!(steps(20, 20), None);
        assert_eq!(steps(20, 99), None);
        assert_eq!(steps(99, 20), None);
    }

    #[test]
    fn sidebar_items_only_drop_within_their_group() {
        let drag = |item, group: &'static str| SidebarDrag {
            item,
            group: group.into(),
            label: "dragged".into(),
        };
        let one = drag(SidebarItem::Workspace(1), "Any%");
        assert!(one.accepts(SidebarItem::Workspace(2), &"Any%".into()));
        assert!(!one.accepts(SidebarItem::Workspace(1), &"Any%".into()));
        assert!(!one.accepts(SidebarItem::Workspace(2), &"Glitchless".into()));
        let pin = drag(SidebarItem::Pin(Section::Player), "");
        assert!(pin.accepts(SidebarItem::Pin(Section::Travel), &"".into()));
        assert!(!pin.accepts(SidebarItem::Workspace(2), &"".into()));
    }
}
