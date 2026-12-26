use super::*;
use widgets::SettingsSection;

mod hits;
mod hotkeys;
mod saves;

/// The subjects of the settings, each on a page of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum SettingsPage {
    #[default]
    General,
    Saves,
    SaveKeys,
    Hits,
    Panel,
    Games,
    Hotkeys,
    Shortcuts,
    Updates,
}

impl SettingsPage {
    const ALL: [Self; 9] = [
        Self::General,
        Self::Saves,
        Self::SaveKeys,
        Self::Hits,
        Self::Panel,
        Self::Games,
        Self::Hotkeys,
        Self::Shortcuts,
        Self::Updates,
    ];

    /// The page with the section that's called `name`.
    pub(in crate::app) fn with(name: &str) -> Self {
        match name {
            "Saves" => Self::Saves,
            "Saves keys" => Self::SaveKeys,
            "Hits" => Self::Hits,
            "Game panel" => Self::Panel,
            "Game folders" | "Startup spawn" | "DS1 shortcuts" => Self::Games,
            "Global hotkeys" => Self::Hotkeys,
            "Navigation" | "Practice" => Self::Shortcuts,
            "Updates" => Self::Updates,
            _ => Self::General,
        }
    }

    pub(in crate::app) fn is_about_saves(self) -> bool {
        matches!(self, Self::Saves | Self::SaveKeys)
    }

    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Saves => "Saves",
            Self::SaveKeys => "Saves keys",
            Self::Hits => "Hits",
            Self::Panel => "Game panel",
            Self::Games => "Games",
            Self::Hotkeys => "Global hotkeys",
            Self::Shortcuts => "Shortcuts",
            Self::Updates => "Updates",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::General => "settings",
            Self::Saves => "saves",
            Self::SaveKeys => "terminal",
            Self::Hits => "hits",
            Self::Panel => "dashboard",
            Self::Games => "folder",
            Self::Hotkeys => "gamepad",
            Self::Shortcuts => "keyboard",
            Self::Updates => "refresh",
        }
    }
}

const PAGE_WIDTH: f32 = 760.;
const NAV_WIDTH: f32 = 190.;

impl Desktop {
    pub(super) fn settings_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = self.settings.page;
        let scroll = self
            .ui
            .scrolls
            .entry(format!("settings-{page:?}"))
            .or_default()
            .clone();
        let sections: Vec<AnyElement> = match page {
            SettingsPage::General => vec![
                self.appearance_view(scroll.clone(), window, cx),
                self.notes_settings(cx),
                self.setup_settings(cx),
            ],
            SettingsPage::Saves => self.saves_settings(&scroll, cx),
            SettingsPage::SaveKeys => self.save_keys_settings(&scroll, cx),
            SettingsPage::Hits => self.hits_settings(&scroll, cx),
            SettingsPage::Panel => self.panel_settings(&scroll, cx),
            SettingsPage::Games => {
                vec![
                    #[cfg(feature = "inspector")]
                    self.game_folders_view(scroll.clone(), cx),
                    self.startup_spawn_view(scroll.clone(), cx)
                        .into_any_element(),
                    self.ds1_shortcuts_view(scroll.clone(), window, cx),
                ]
            }
            SettingsPage::Hotkeys => vec![self.hotkeys_view(window, cx)],
            SettingsPage::Shortcuts => self.shortcuts_view(&scroll, cx),
            SettingsPage::Updates => vec![
                self.updates_view(scroll.clone(), window, cx)
                    .into_any_element(),
            ],
        };
        let room = scale::units(window.viewport_size().width) - self.sidebar_width(window);
        let beside = room > PAGE_WIDTH;
        let nav = SettingsPage::ALL.map(|other| {
            let updates = other == SettingsPage::Updates && self.updates.available();
            Button::new(SharedString::from(format!("settings-page-{other:?}")))
                .ghost()
                .selected(other == page)
                .when(beside, |button| button.w_full())
                .accessibility_label(other.label())
                .child(
                    row()
                        .w_full()
                        .gap_3()
                        .when(other == page, |line| {
                            line.text_color(rgb(self.ui.appearance.accent()))
                        })
                        .child(icon(other.icon()))
                        .child(label(other.label()))
                        .when(updates, |line| {
                            line.child(div().flex_1()).child(
                                div()
                                    .size(dp(7.))
                                    .rounded_full()
                                    .bg(rgb(self.ui.appearance.accent())),
                            )
                        }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::SettingsPage(other), window, cx)
                }))
        });
        let nav = if beside {
            column()
                .w(dp(NAV_WIDTH))
                .flex_shrink_0()
                .gap_1()
                .p_3()
                .border_r_1()
                .border_color(rgb(BORDER))
                .children(nav)
        } else {
            row()
                .flex_shrink_0()
                .flex_wrap()
                .gap_1()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(rgb(BORDER))
                .children(nav)
        };
        column()
            .flex_1()
            .child(page_header().child(page_title("Settings")))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(!beside, |line| line.flex_col())
                    .child(nav)
                    .child(
                        div()
                            .id("settings-page")
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .vertical_scrollbar(&scroll)
                            .child(
                                column().items_center().px_6().py_6().child(
                                    column()
                                        .w_full()
                                        .max_w(dp(PAGE_WIDTH))
                                        .gap_8()
                                        .children(sections),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn appearance_view(
        &mut self,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut themes = row().gap_1();
        for appearance in Appearance::ALL {
            let action = Action::Go(Destination::Theme(appearance));
            themes = themes.child(
                Button::new(SharedString::from(format!("theme-{appearance:?}")))
                    .ghost()
                    .selected(self.ui.appearance == appearance)
                    .accessibility_label(appearance.label())
                    .child(
                        row()
                            .gap_2()
                            .child(
                                div()
                                    .size(dp(12.))
                                    .rounded_full()
                                    .bg(rgb(appearance.accent())),
                            )
                            .child(appearance.label()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(action.clone(), window, cx)
                    })),
            );
        }
        let mut appearance = SettingsSection::new("Appearance")
            .setting("Accent color", themes)
            .setting("Size", self.scale_setting(cx))
            .setting(
                "App icon",
                row()
                    .gap_3()
                    .child(
                        img(self.ui.app_icon.clone())
                            .size(dp(28.))
                            .rounded(dp(6.))
                            .object_fit(ObjectFit::Cover),
                    )
                    .child({
                        let desktop = cx.entity();
                        Button::new("app-icon-change")
                            .small()
                            .label("Change icon")
                            .dropdown_caret(true)
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                menu.item(
                                    Desktop::menu_action(
                                        &desktop,
                                        "Paste image",
                                        Action::PasteImage(APP_ICON),
                                    )
                                    .icon(icon("paste")),
                                )
                                .item(
                                    Desktop::menu_action(
                                        &desktop,
                                        "Choose a file",
                                        Action::EditImage(APP_ICON),
                                    )
                                    .icon(icon("image")),
                                )
                                .separator()
                                .item(Desktop::menu_action(
                                    &desktop,
                                    "Reset to default",
                                    Action::ResetAppIcon,
                                ))
                            })
                    }),
            );
        if let Some((_, path)) = self
            .workspaces
            .image_edit
            .clone()
            .filter(|(id, _)| *id == APP_ICON)
        {
            appearance = appearance.child(
                row()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            self.input(
                                self.context(),
                                Field::ImagePath(APP_ICON),
                                path,
                                "Path to a PNG, JPG, WebP, GIF or SVG",
                                window,
                                cx,
                            )
                            .small(),
                        ),
                    )
                    .child(
                        self.button(
                            "app-icon-use",
                            "Use image",
                            Action::ConfirmImage(APP_ICON),
                            true,
                            cx,
                        )
                        .small()
                        .primary(),
                    ),
            );
        }
        (appearance.view())
            .id("settings-appearance")
            .on_prepaint(self.settings_anchor("Appearance", scroll, cx))
            .into_any_element()
    }

    fn notes_settings(&self, cx: &Context<Self>) -> AnyElement {
        let (name, vim) = ("Vim's keys", self.notes.settings.vim);
        let section = SettingsSection::new("Notes").setting(
            name,
            self.setting_switch("notes-vim", name, vim, Action::NoteVim(!vim), cx),
        );
        #[cfg(feature = "lua")]
        let section = section.setting(
            "Your own keys",
            row()
                .gap_3()
                .children(self.notes.keys.problem.clone().map(|problem| {
                    div()
                        .min_w_0()
                        .text_size(dp(12.))
                        .text_color(rgb(0xf85149))
                        .child(problem)
                }))
                .child(
                    self.button(
                        "notes-keys",
                        "Edit notes.lua",
                        Action::EditNoteKeys,
                        vim,
                        cx,
                    )
                    .small()
                    .tooltip("Mappings, options and functions in Lua, as in Neovim"),
                ),
        );
        section.view().into_any_element()
    }

    fn setup_settings(&self, cx: &Context<Self>) -> AnyElement {
        let import = Action::Go(Destination::Import);
        let button = self.button("settings-import", "Import…", import, true, cx);
        (SettingsSection::new("Setup"))
            .setting(
                "Other tools",
                (button.small()).tooltip("Saves, splits, hotkeys and overlays"),
            )
            .view()
            .into_any_element()
    }

    /// The app's own shortcuts, which can't be changed.
    fn shortcuts_view(&self, scroll: &ScrollHandle, cx: &Context<Self>) -> Vec<AnyElement> {
        (self.shortcut_groups().into_iter())
            .map(|(heading, shortcuts)| {
                let mut section = SettingsSection::new(heading);
                for (name, shortcut) in shortcuts {
                    section = section.setting(name, kbd(shortcut));
                }
                (section.view())
                    .id(SharedString::from(format!("settings-{heading}")))
                    .on_prepaint(self.settings_anchor(heading, scroll.clone(), cx))
                    .into_any_element()
            })
            .collect()
    }

    /// Every game's new-game item spawn in one place, whichever game is
    /// selected, so a spawn can always be found and switched off.
    pub(super) fn startup_spawn_view(
        &mut self,
        scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut content = SettingsSection::new("Startup spawn");
        for game in veyveytool_core::custom::GAMES {
            let entry = self.snapshot.startup_spawn.get(game);
            if veyveytool_core::startup_spawn::unsupported_reason(game).is_some() && !entry.enabled
            {
                continue;
            }
            content = content.child(
                row()
                    .gap_3()
                    .child(
                        div()
                            .w(dp(44.))
                            .flex_shrink_0()
                            .child(muted(veyveytool_core::custom::game_label(game))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(self.startup_spawn_row(game, false, cx)),
                    ),
            );
        }
        (content.view())
            .id("settings-startup-spawn")
            .on_prepaint(self.settings_anchor("Startup spawn", scroll, cx))
    }

    pub(in crate::app) fn settings_anchor(
        &self,
        name: &'static str,
        scroll: ScrollHandle,
        cx: &Context<Self>,
    ) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
        let entity = cx.weak_entity();
        move |bounds, _, cx| {
            let _ = entity.update(cx, |this, cx| {
                if this.settings.target == Some(name) {
                    this.settings.target = None;
                    let offset = scroll.offset();
                    scroll.set_offset(point(
                        px(0.),
                        (offset.y + scroll.bounds().origin.y - bounds.origin.y).min(px(0.)),
                    ));
                    cx.notify();
                }
            });
        }
    }
}
