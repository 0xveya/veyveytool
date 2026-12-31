mod events;
mod help;
mod home;
mod palette;
mod settings;
mod sidebar;
mod workspace;

pub(super) use home::processes_of;
pub(super) use palette::marked;
pub(super) use settings::{SettingsPage, settings_width};
pub(super) use sidebar::{Entry, Reorder, below};

use super::*;
use gpui::component::ElementExt as _;
use gpui::component::menu::DropdownMenu as _;
use gpui::component::menu::{ContextMenuExt as _, PopupMenu};
use gpui::component::switch::Switch;
use veyveytool_core::sidebar::Group as SidebarGroup;
use widgets::{card_title, kbd, page_header, page_title};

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
                        .child(label("Search").text_color(MUTED.rgb()))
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
        let open = self.workspaces.open.is_some();
        for tab in [Tab::Home, Tab::Practice, Tab::Saves, Tab::Hits] {
            nav = nav.child(match tab {
                Tab::Practice => self.practice_pages(location.tab == tab && !open, cx),
                Tab::Saves => self.saves_group(location.tab == tab && !open, cx),
                Tab::Hits => self.hits_group(location.tab == tab && !open, cx),
                _ => self
                    .nav(
                        format!("nav-{tab:?}"),
                        tab.label(),
                        "home",
                        Action::Go(Destination::Tab(tab)),
                        location.tab == tab && !open,
                        cx,
                    )
                    .into_any_element(),
            });
        }
        if let Some(reorder) = &self.ui.reorder
            && reorder.is_sliding()
        {
            window.request_animation_frame();
        }
        #[cfg(feature = "unpacker")]
        {
            nav = nav.child(self.nav(
                "nav-Unpack",
                "Unpack",
                "folder",
                Action::Go(Destination::Tab(Tab::Unpack)),
                location.tab == Tab::Unpack && !open,
                cx,
            ));
        }
        nav = nav.child(self.workspaces_group(cx));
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
                .h(dp(HEADER_HEIGHT))
                .flex_shrink_0()
                .justify_center()
                .child(toggle)
        } else {
            row()
                .h(dp(HEADER_HEIGHT))
                .flex_shrink_0()
                .pl_4()
                .pr_2()
                .gap_2()
                .child(
                    img(self.ui.app_icon.clone())
                        .size(dp(22.))
                        .rounded(dp(6.))
                        .object_fit(ObjectFit::Cover),
                )
                .child(label("veyveytool").font_weight(FontWeight::SEMIBOLD))
                .child(div().flex_1())
                .child(toggle)
        };
        let scroll = (self.ui.scrolls.entry("sidebar".into()))
            .or_default()
            .clone();
        let sidebar = column()
            .w(dp(self.sidebar_width(window)))
            .h_full()
            .flex_shrink_0()
            .bg(SURFACE.rgb())
            .child(brand)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("sidebar-scroll")
                            .size_full()
                            .p_2()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .child(nav),
                    )
                    .child(widgets::scroll_fades(&scroll, SURFACE.get()))
                    .vertical_scrollbar(&scroll),
            )
            .child(
                div()
                    .p_2()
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
            Tab::Hits => self.hits_view(window, cx),
            #[cfg(feature = "unpacker")]
            Tab::Unpack => self.unpack_view(window, cx),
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
            && self.feedback.notification_timer != Some(notice.at)
        {
            let at = notice.at;
            self.feedback.notification_timer = Some(at);
            // An error takes longer to read. It stays on the Diagnostics page.
            let stays = std::time::Duration::from_secs(if notice.error { 12 } else { 4 });
            let remaining = stays.saturating_sub(at.elapsed());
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
        let recorder = self.fights_status(cx);
        let Some(notice) = &self.feedback.notification else {
            return recorder;
        };
        let (text, error) = (notice.message.clone(), notice.error);
        // A message may have several lines, the bar has one.
        let message = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let tooltip = if error {
            format!("{text} · Click to copy diagnostics")
        } else {
            text.clone()
        };
        let line = row()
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
            // Confirmations come with every press and go by themselves. They
            // lie over the page, so it doesn't move each time.
            .when(!error, |row| {
                row.absolute().bottom_0().left_0().right_0().bg(BG.rgb())
            })
            .h(dp(26.))
            .flex_shrink_0()
            .px_4()
            .gap_2()
            .border_t_1()
            .border_color(BORDER.rgb())
            .text_size(dp(12.))
            .text_color(if error {
                Theme::global(cx).danger
            } else {
                MUTED.rgb().into()
            })
            .child(label(message).flex_1().truncate())
            .tooltip(move |window, cx| crate::app::widgets::tip(tooltip.clone(), window, cx));
        Some(match recorder {
            Some(recorder) => column()
                .flex_shrink_0()
                .child(recorder)
                .child(line)
                .into_any_element(),
            None => line.into_any_element(),
        })
    }
}

impl Desktop {
    /// Sidebar and header icon for a custom workspace: the one chosen for it,
    /// its image if set, otherwise its built-in glyph.
    fn workspace_icon(&self, workspace: &veyveytool_core::custom::CustomWorkspace) -> AnyElement {
        let chosen = self.chosen_icon(&icons::workspace(workspace.id), 20.);
        chosen.unwrap_or_else(|| match &workspace.image {
            Some(path) => img(std::path::PathBuf::from(path))
                .size(dp(18.))
                .rounded(dp(4.))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => icon(workspace.glyph.as_deref().unwrap_or("dashboard")).into_any_element(),
        })
    }
}

/// Right-click menu of a workspace in the sidebar.
fn workspace_menu(
    desktop: Entity<Desktop>,
    id: u64,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    // The name of one in `init.lua` is changed there.
    let is_own = veyveytool_core::custom::written::place(id).is_none();
    move |menu, _, _| {
        let own = |menu: PopupMenu, name, action| {
            if is_own {
                menu.item(Desktop::menu_action(&desktop, name, action))
            } else {
                menu
            }
        };
        let menu = own(menu, "Rename", Action::RenameCustom(id))
            .item(icons::change_icon(&desktop, icons::workspace(id)));
        own(menu, "Delete", Action::DeleteCustom(id))
    }
}

/// Something in the sidebar that can be dragged to another place in its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SidebarItem {
    Page(Section),
    Workspace(u64),
}

/// Marks a drag from the sidebar. `Reorder` knows of what.
pub(super) struct SidebarDrag;
