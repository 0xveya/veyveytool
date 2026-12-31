mod reorder;

use super::*;
use panes::arrange::Arrange;
pub(in crate::app) use reorder::Reorder;
use veyveytool_core::custom::CustomWorkspace;
use veyveytool_icons::Thing;

/// Something that's listed below a destination.
pub(in crate::app) struct Entry<'a> {
    pub(in crate::app) id: String,
    pub(in crate::app) name: &'a str,
    /// It belongs to the one above.
    pub(in crate::app) nested: bool,
    /// It's what is open.
    pub(in crate::app) here: bool,
    /// What it is, if it can have an icon.
    pub(in crate::app) thing: Option<Thing>,
}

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

    /// Practice with its pages below it. The page in use shows even if it's
    /// hidden, so the sidebar always tells where you are.
    pub(super) fn practice_pages(&self, active: bool, cx: &Context<Self>) -> AnyElement {
        let context = self.context();
        let pins = &self.ui.pins;
        let rail = pins.is_rail();
        let folded = !rail && pins.is_collapsed(SidebarGroup::Practice);
        let mut pages: Vec<_> = pins
            .all_pages(context.game)
            .filter(|page| !pins.is_hidden(*page) || active && *page == context.section)
            .collect();
        if let Some(reorder) = &self.ui.reorder {
            reorder.sort(&mut pages, |page| SidebarItem::Page(*page));
        }
        let entity = cx.entity();
        let nav = self.nav(
            "nav-Practice",
            Tab::Practice.label(),
            "gamepad",
            Action::Go(Destination::Tab(Tab::Practice)),
            active && folded,
            cx,
        );
        let heading = self
            .foldable(SidebarGroup::Practice, "pages", nav, cx)
            .context_menu(self.pages_menu(None, entity.clone()));
        let rows = pages.into_iter().map(|page| {
            let item = div()
                .id(SharedString::from(format!("page-menu-{page:?}")))
                .child(self.nav(
                    format!("page-{page:?}"),
                    page.label(),
                    section_icon(page),
                    Action::Go(Destination::Feature(page)),
                    active && context.section == page,
                    cx,
                ))
                .context_menu(self.pages_menu(Some(page), entity.clone()));
            self.reorderable(SidebarItem::Page(page), item, cx)
        });
        column()
            .gap_0p5()
            .child(heading)
            .when(!folded, |group| group.child(below(rail).children(rows)))
            .into_any_element()
    }

    /// A destination of the sidebar with a button that shows or hides `what`
    /// is below it.
    pub(in crate::app) fn foldable(
        &self,
        group: SidebarGroup,
        what: &str,
        nav: impl IntoElement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let pins = &self.ui.pins;
        let folded = pins.is_collapsed(group);
        div()
            .id(SharedString::from(format!("{group:?}-heading")))
            .relative()
            .child(nav)
            // A shortcut takes its place while they show.
            .when(
                !pins.is_rail() && self.ui.hints.shown().is_none(),
                |heading| {
                    heading.child(
                        row().absolute().top_0().right_1().h_full().child(
                            self.icon_button(
                                format!("{group:?}-fold"),
                                if folded { "chevron" } else { "expand" },
                                format!("{} {what}", if folded { "Show" } else { "Hide" }),
                                Action::Pin(PinEdit::Collapse(group)),
                                true,
                                cx,
                            )
                            .xsmall(),
                        ),
                    )
                },
            )
    }

    /// Something of `tab` that's listed below it. A click shows it there.
    pub(in crate::app) fn sidebar_entry(
        &self,
        tab: Tab,
        entry: Entry,
        show: Action,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Entry {
            id,
            name,
            nested,
            here,
            thing,
        } = entry;
        let chosen = (thing.as_ref()).and_then(|thing| self.chosen_icon(thing, 20.));
        let desktop = cx.entity();
        let accent = ACCENT.get();
        let line = row()
            .id(SharedString::from(format!("sidebar-{tab:?}-{id}")))
            .h(dp(30.))
            .pl(dp(if nested { 22. } else { 8. }))
            .pr_2()
            .rounded_md()
            .cursor_pointer()
            .hover(|row| row.bg(HOVER.rgb()))
            .when(here, |row| row.bg(HOVER.rgb()).text_color(rgb(accent)))
            .gap_2()
            .children(chosen)
            .child(label(name.to_owned()).truncate())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::Go(Destination::Tab(tab)), window, cx);
                if !here {
                    this.action(show.clone(), window, cx);
                }
            }));
        match thing {
            Some(thing) => (line)
                .context_menu(move |menu, _, _| {
                    menu.item(icons::change_icon(&desktop, thing.clone()))
                })
                .into_any_element(),
            None => line.into_any_element(),
        }
    }

    /// Hides `page`, and switches any page on or off.
    fn pages_menu(
        &self,
        page: Option<Section>,
        desktop: Entity<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let pages: Vec<_> = (self.ui.pins.all_pages(self.context().game))
            .map(|page| (page, !self.ui.pins.is_hidden(page)))
            .collect();
        move |mut menu, _, _| {
            if let Some(page) = page {
                menu = menu
                    .item(Desktop::menu_action(
                        &desktop,
                        format!("Hide {}", page.label()),
                        Action::Pin(PinEdit::Toggle(page)),
                    ))
                    .separator();
            }
            for (page, shown) in &pages {
                menu = menu.item(
                    Desktop::menu_action(
                        &desktop,
                        page.label(),
                        Action::Pin(PinEdit::Toggle(*page)),
                    )
                    .checked(*shown),
                );
            }
            menu
        }
    }

    pub(super) fn workspaces_group(&self, cx: &Context<Self>) -> AnyElement {
        let rail = self.ui.pins.is_rail();
        let mut body = column().gap_0p5();
        if rail || !self.ui.pins.is_collapsed(SidebarGroup::Workspaces) {
            body = body.children(self.workspace_rows(cx));
        }
        if rail {
            return column()
                .gap_1()
                .child(div().mt_2().mb_1().mx_2().h(dp(1.)).bg(BORDER.rgb()))
                .child(body)
                .into_any_element();
        }
        column()
            .child(self.workspaces_header(cx))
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

    fn workspaces_header(&self, cx: &Context<Self>) -> Stateful<Div> {
        let group = SidebarGroup::Workspaces;
        let collapsed = self.ui.pins.is_collapsed(group);
        let count = self.sidebar_workspaces().count();
        row()
            .id("workspaces-heading")
            .group("sidebar-group")
            .h(dp(28.))
            .mt_3()
            .pl_2()
            .pr_1()
            .gap_1()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(HOVER.rgb()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::Pin(PinEdit::Collapse(group)), window, cx)
            }))
            .when(count > 0, |s| {
                s.child(
                    icon(if collapsed { "chevron" } else { "expand" })
                        .size(dp(14.))
                        .text_color(MUTED.rgb()),
                )
            })
            .child(muted("Workspaces").text_size(dp(12.)))
            .when(collapsed && count > 0, |s| {
                s.child(muted(count.to_string()).text_size(dp(11.)))
            })
            .child(div().flex_1())
            .child(self.workspace_buttons(cx))
    }

    /// Finding and pasting a workspace show while the pointer is over them.
    fn workspace_buttons(&self, cx: &Context<Self>) -> Div {
        let button = |id: &'static str, glyph: &'static str, tip: &'static str, action: Action| {
            self.icon_button(id, glyph, tip, action, true, cx).xsmall()
        };
        row()
            .gap_0p5()
            // A click on one of them would also fold the group.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .gap_0p5()
                    .opacity(0.)
                    .group_hover("sidebar-group", |s| s.opacity(1.))
                    .child(button(
                        "workspace-picker",
                        "search",
                        "Find a workspace · Ctrl+P",
                        Action::WorkspacePicker,
                    ))
                    .child(button(
                        "import-custom",
                        "paste",
                        "Paste a workspace share code",
                        Action::ImportCustom,
                    )),
            )
            .child(button(
                "new-custom",
                "add",
                "New workspace",
                Action::NewCustom,
            ))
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
            .text_color(rgb(if selected { ACCENT.get() } else { TEXT.get() }))
            .child(self.workspace_icon(workspace));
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
        let looks = self.looks_for(context);
        Button::new("layouts-menu")
            .ghost()
            .icon(icon("dashboard"))
            .tooltip("Layouts")
            .accessibility_label("Layouts")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, window, cx| {
                menu = menu.item(Desktop::menu_action(
                    &desktop,
                    "Edit layout",
                    Action::Arrange(Arrange::Edit(true)),
                ));
                if !names.is_empty() {
                    menu = menu.separator();
                }
                for name in &names {
                    menu = menu.item(Desktop::menu_action(
                        &desktop,
                        name.clone(),
                        Action::ApplyPreset(context, name.clone()),
                    ));
                }
                if !looks.is_empty() {
                    let (desktop, looks) = (desktop.clone(), looks.clone());
                    menu = menu
                        .separator()
                        .submenu("Controls", window, cx, move |menu, _, _| {
                            Desktop::looks_menu(menu, &desktop, &looks)
                        });
                }
                menu = menu
                    .separator()
                    .item(Desktop::menu_action(
                        &desktop,
                        "Save current layout",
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

/// What a destination unfolds to, on a line below its icon.
pub(in crate::app) fn below(rail: bool) -> Div {
    column().gap_0p5().when(!rail, |rows| {
        (rows.ml(dp(17.)).pl_2())
            .border_l_1()
            .border_color(BORDER.rgb())
    })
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
