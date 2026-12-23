mod events;
mod help;
mod home;
mod palette;
mod settings;
mod sidebar;
mod workspace;

pub(super) use settings::SettingsPage;

use super::*;
use gpui::component::ElementExt as _;
use gpui::component::menu::DropdownMenu as _;
use gpui::component::menu::{ContextMenuExt as _, PopupMenu};
use gpui::component::switch::Switch;
use veyveytool_core::sidebar::Group as SidebarGroup;
use widgets::{card, card_title, kbd, page_header, page_title};

impl Desktop {
    pub(super) fn main_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let location = self.workspace.location;
        let rail = self.ui.pins.is_rail();
        let palette = if rail {
            self.icon_button(
                "palette",
                "search",
                "Search · Ctrl+K · > Commands · @ Games · # Library",
                Action::Palette(String::new()),
                true,
                cx,
            )
            .w_full()
            .into_any_element()
        } else {
            Button::new("palette")
                .w_full()
                .accessibility_label("Search anything")
                .tooltip("Search features and controls · > Commands · @ Games · # Library")
                .child(
                    row()
                        .w_full()
                        .gap_2()
                        .child(icon("search"))
                        .child(label("Search").text_color(rgb(MUTED)))
                        .child(div().flex_1())
                        .child(kbd("Ctrl+K")),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.action(Action::Palette(String::new()), window, cx)
                }))
                .into_any_element()
        };
        let mut nav = column().gap_1().child(palette);
        nav = nav.child(div().h_2());
        let pinned_active = location.tab == Tab::Practice
            && self.workspaces.open.is_none()
            && self.ui.pins.contains(location.context.section);
        for tab in [Tab::Home, Tab::Practice, Tab::Saves] {
            let selected = location.tab == tab
                && self.workspaces.open.is_none()
                && !(tab == Tab::Practice && pinned_active);
            nav = nav.child(self.nav(
                format!("nav-{tab:?}"),
                tab.label(),
                match tab {
                    Tab::Home => "home",
                    Tab::Practice => "tools",
                    _ => "saves",
                },
                Action::Go(Destination::Tab(tab)),
                selected,
                cx,
            ));
        }
        for group in self.ui.pins.groups().to_vec() {
            nav = nav.child(self.sidebar_group(group, cx));
        }
        let toggle = self
            .icon_button(
                "sidebar-toggle",
                if rail {
                    "sidebar-open"
                } else {
                    "sidebar-close"
                },
                if rail {
                    "Expand sidebar · Ctrl+B"
                } else {
                    "Collapse sidebar · Ctrl+B"
                },
                Action::Pin(PinEdit::ToggleRail),
                true,
                cx,
            )
            .small();
        let brand = if rail {
            row()
                .h(px(HEADER_HEIGHT))
                .flex_shrink_0()
                .justify_center()
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(toggle)
        } else {
            row()
                .h(px(HEADER_HEIGHT))
                .flex_shrink_0()
                .pl_4()
                .pr_2()
                .gap_2()
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(
                    img(self.ui.app_icon.clone())
                        .size(px(22.))
                        .rounded(px(6.))
                        .object_fit(ObjectFit::Cover),
                )
                .child(label("veyveytool").font_weight(FontWeight::SEMIBOLD))
                .child(div().flex_1())
                .child(toggle)
        };
        let sidebar = column()
            .w(px(self.sidebar_width(window)))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(SURFACE))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(brand)
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .p_2()
                    .overflow_y_scrollbar()
                    .child(nav),
            )
            .child(
                div()
                    .p_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .children(self.update_button(self.ui.pins.is_rail(), cx))
                    .child(self.nav(
                        "settings",
                        "Settings",
                        "settings",
                        Action::Go(Destination::Tab(Tab::Settings)),
                        location.tab == Tab::Settings && self.workspaces.open.is_none(),
                        cx,
                    )),
            );
        let custom = self
            .workspaces
            .open
            .filter(|id| self.workspaces.store.get(*id).is_some());
        let page = match location.tab {
            _ if custom.is_some() => self.custom_view(custom.unwrap_or_default(), window, cx),
            Tab::Home => self.home_view(window, cx),
            Tab::Settings => self.settings_view(window, cx),
            Tab::Saves => self.saves_view(window, cx),
            Tab::Practice => self.practice_view(window, cx),
        };
        row()
            .size_full()
            .items_stretch()
            .child(sidebar)
            .child(
                column()
                    .flex_1()
                    .h_full()
                    .child(column().flex_1().min_h_0().child(page))
                    .children(self.status_line(cx)),
            )
            .into_any_element()
    }
    pub(super) fn set_status(&mut self, message: String, error: bool) {
        if error && !message.is_empty() {
            self.log_error(&message);
        }
        self.feedback.status = message.clone();
        self.feedback.observed_status = message.clone();
        self.feedback.notification =
            (!message.is_empty()).then(|| service::Notification::new(message, error));
    }

    pub(super) fn sync_status(&mut self) {
        if self.feedback.status != self.feedback.observed_status {
            self.set_status(self.feedback.status.clone(), false);
        }
    }

    pub(super) fn status_line(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.sync_status();
        if let Some(notice) = &self.feedback.notification
            && !notice.error
            && self.feedback.notification_timer != Some(notice.at)
        {
            let at = notice.at;
            self.feedback.notification_timer = Some(at);
            let remaining = std::time::Duration::from_secs(4).saturating_sub(at.elapsed());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(remaining).await;
                let _ = this.update(cx, |this, cx| {
                    // Keep "Working…"-style progress up while a request is in
                    // flight; the next render re-arms the timer once it ends.
                    if this.practice.pending.is_some() {
                        this.feedback.notification_timer = None;
                        return;
                    }
                    if this
                        .feedback
                        .notification
                        .as_ref()
                        .is_some_and(|notice| notice.at == at)
                    {
                        this.feedback.notification = None;
                        cx.notify();
                        cx.refresh_windows();
                    }
                });
            })
            .detach();
        }
        let notice = self.feedback.notification.as_ref()?;
        let (text, error) = (notice.message.clone(), notice.error);
        // A message may have several lines, the bar has one.
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let tooltip = if error {
            format!("{text} · Click to copy diagnostics")
        } else {
            text.clone()
        };
        Some(
            row()
                .id("status-line")
                .when_some(
                    self.feedback.errors.last().filter(|_| error).cloned(),
                    |row, error| {
                        row.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_diagnostics(&error, cx);
                            }))
                    },
                )
                .h(px(26.))
                .flex_shrink_0()
                .px_4()
                .gap_2()
                .border_t_1()
                .border_color(rgb(BORDER))
                .text_size(px(12.))
                .text_color(if error {
                    Theme::global(cx).danger
                } else {
                    rgb(MUTED).into()
                })
                .child(label(line).flex_1().truncate())
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
                })
                .into_any_element(),
        )
    }
}

const WORKSPACE_GLYPHS: [&str; 9] = [
    "dashboard",
    "target",
    "travel",
    "items",
    "person",
    "events",
    "tools",
    "saves",
    "pin",
];
fn glyph_label(glyph: &str) -> &'static str {
    match glyph {
        "dashboard" => "Dashboard",
        "target" => "Target",
        "travel" => "Travel",
        "items" => "Items",
        "person" => "Player",
        "events" => "Events",
        "tools" => "Tools",
        "saves" => "Saves",
        _ => "Pin",
    }
}
/// Sidebar and header icon for a custom workspace: its image if set,
/// otherwise its built-in glyph.
fn workspace_icon(workspace: &veyveytool_core::custom::CustomWorkspace) -> AnyElement {
    match &workspace.image {
        Some(path) => img(std::path::PathBuf::from(path))
            .size(px(18.))
            .rounded(px(4.))
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => icon(workspace.glyph.as_deref().unwrap_or("dashboard")).into_any_element(),
    }
}

/// Right-click menu of a workspace in the sidebar.
fn workspace_menu(
    desktop: Entity<Desktop>,
    id: u64,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _, _| {
        menu.item(Desktop::menu_action(
            &desktop,
            "Rename",
            Action::RenameCustom(id),
        ))
        .item(Desktop::menu_action(
            &desktop,
            "Delete…",
            Action::DeleteCustom(id),
        ))
    }
}

/// What is being dragged in the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SidebarItem {
    Pin(Section),
    Workspace(u64),
}

impl SidebarItem {
    fn same_list(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Pin(_), Self::Pin(_)) | (Self::Workspace(_), Self::Workspace(_))
        )
    }
}

#[derive(Clone)]
pub(super) struct SidebarDrag {
    item: SidebarItem,
    /// Items reorder within one group (a workspace run); "" for pins.
    group: SharedString,
    label: SharedString,
}

impl SidebarDrag {
    /// Whether dropping this on `target` (in `group`) moves it there.
    fn accepts(&self, target: SidebarItem, group: &SharedString) -> bool {
        self.item.same_list(target) && self.item != target && &self.group == group
    }
}

/// The label that follows the pointer while dragging a sidebar item.
struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(rgb(HOVER))
            .text_color(rgb(TEXT))
            .text_size(px(13.))
            .child(self.0.clone())
    }
}
