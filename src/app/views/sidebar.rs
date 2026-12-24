mod reorder;

use super::*;
pub(in crate::app) use reorder::Reorder;
use veyveytool_core::custom::CustomWorkspace;

impl Desktop {
    /// Sidebar width: an icon rail when collapsed.
    pub(in crate::app) fn sidebar_width(&self, window: &Window) -> f32 {
        if self.ui.pins.is_rail() {
            56.
        } else if window.viewport_size().width < dp(900.) {
            196.
        } else {
            216.
        }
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
                .child(div().mt_2().mb_1().mx_2().h(dp(1.)).bg(rgb(BORDER)))
                .child(body)
                .into_any_element();
        }
        let content = column().child(self.group_header(group, cx)).child(body);
        self.reorderable(SidebarItem::Group(group), content, cx)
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
            .h(dp(28.))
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
                        .size(dp(14.))
                        .text_color(rgb(MUTED)),
                )
            })
            .child(muted(group.label()).text_size(dp(12.)))
            .when(collapsed && count > 0, |s| {
                s.child(muted(count.to_string()).text_size(dp(11.)))
            })
            .child(div().flex_1())
            .when(group == SidebarGroup::Workspaces, |s| {
                s.child(
                    div()
                        .child(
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
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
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
            .right(dp(if is_workspaces { 26. } else { 4. }))
            .h_full()
            .gap_0p5()
            .pl_2()
            .bg(rgb(HOVER))
            .opacity(0.)
            .group_hover("sidebar-group", |s| s.opacity(1.))
            // A click on one of them would also fold the group.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
        let mut pins: Vec<_> = (self.ui.pins.pins().iter().copied())
            .filter(|section| section.available(location.context.game))
            .collect();
        if let Some(reorder) = &self.ui.reorder {
            reorder.sort(&mut pins, |section| SidebarItem::Pin(*section));
        }
        pins.into_iter()
            .map(|section| {
                let item = self.nav(
                    format!("pin-{section:?}"),
                    section.label(),
                    section_icon(section),
                    Action::Go(Destination::Feature(section)),
                    location.tab == Tab::Practice
                        && location.context.section == section
                        && self.workspaces.open.is_none(),
                    cx,
                );
                self.reorderable(SidebarItem::Pin(section), item, cx)
                    .into_any_element()
            })
            .collect()
    }

    /// The game's workspaces, with a heading above each run.
    fn workspace_rows(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let rail = self.ui.pins.is_rail();
        let mut rows = Vec::new();
        let mut workspaces: Vec<_> = self.sidebar_workspaces().collect();
        workspaces.sort_by(|a, b| a.run.cmp(&b.run));
        if let Some(reorder) = &self.ui.reorder {
            reorder.sort(&mut workspaces, |w| SidebarItem::Workspace(w.id));
        }
        for (heading, workspace) in by_run(workspaces) {
            if let Some(run) = heading.filter(|_| !rail) {
                rows.push(
                    muted(run.to_owned())
                        .text_size(dp(11.))
                        .pl(dp(36.))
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
        self.reorderable(SidebarItem::Workspace(id), item, cx)
            .into_any_element()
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

#[cfg(test)]
mod tests {
    use super::by_run;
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
}
