use super::*;
use widgets::SettingsSection;

mod found;
pub(in crate::app) use found::settings_width;
mod hits;
mod hotkeys;
mod saves;
mod screens;

/// The subjects of the settings, each on a page of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum SettingsPage {
    #[default]
    General,
    Appearance,
    Controls,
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
    pub(in crate::app) const ALL: [Self; 11] = [
        Self::General,
        Self::Appearance,
        Self::Controls,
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
            "Appearance" => Self::Appearance,
            "Look" | "Controls" => Self::Controls,
            "Saves" => Self::Saves,
            "Saves keys" => Self::SaveKeys,
            "Hits" => Self::Hits,
            "Game panel" => Self::Panel,
            "Games" | "Game folders" | "Startup spawn" | "DS1 shortcuts" => Self::Games,
            "Global hotkeys" => Self::Hotkeys,
            "Shortcuts" | "Navigation" | "Practice" => Self::Shortcuts,
            "Updates" => Self::Updates,
            _ => Self::General,
        }
    }

    pub(in crate::app) fn is_about_saves(self) -> bool {
        matches!(self, Self::Saves | Self::SaveKeys)
    }

    pub(in crate::app) fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Controls => "Controls",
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
            Self::Appearance => "palette",
            Self::Controls => "grid",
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

impl Desktop {
    pub(in crate::app) fn open_settings_page(
        &mut self,
        page: SettingsPage,
        cx: &mut Context<Self>,
    ) {
        if self.settings.page == page
            && !self.settings.is_searched()
            && let Some(scroll) = self.ui.scrolls.get(&format!("settings-{page:?}"))
        {
            scroll.set_offset(point(px(0.), px(0.)));
        }
        self.settings.page = page;
        self.settings.query.clear();
        self.save_settings_shown();
        self.set_capture(None, cx);
        self.hotkeys.capture_error = None;
    }

    pub(in crate::app) fn show_settings(&mut self, page: SettingsPage, section: SharedString) {
        self.settings.page = page;
        self.settings.query.clear();
        self.settings.target = Some(section);
        self.save_settings_shown();
    }

    /// How large the app is, and its icon.
    fn size_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> SettingsSection {
        let mut section = SettingsSection::new("App")
            .setting("Size", self.scale_setting(cx))
            .kept("appearance.scale")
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
            section = section.child(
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
        section
    }

    fn notes_settings(&self, cx: &Context<Self>) -> SettingsSection {
        let (name, vim) = ("Vim's keys", self.notes.settings.vim);
        let section = SettingsSection::new("Notes").setting(
            name,
            self.setting_switch("notes-vim", name, vim, Action::NoteVim(!vim), cx),
        );
        let section = section.kept("notes.vim");
        #[cfg(feature = "lua")]
        let section = section.setting(
            "Your own keys",
            row()
                .gap_3()
                .children(self.lua.problems_in(lua::NOTES).map(|problem| {
                    div()
                        .min_w_0()
                        .text_size(dp(12.))
                        .text_color(BAD.rgb())
                        .child(problem.clone())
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
        section
    }

    /// `init.lua`, and what's wrong with it.
    #[cfg(feature = "lua")]
    fn lua_settings(&self, section: SettingsSection, cx: &Context<Self>) -> SettingsSection {
        let buttons = row()
            .gap_2()
            .child(
                self.button("lua-copy", "Copy", Action::CopyAsLua, true, cx)
                    .small()
                    .ghost()
                    .tooltip("Copy the settings there are now as an init.lua"),
            )
            .child(
                self.button("lua-edit", "Edit init.lua", Action::EditLua, true, cx)
                    .small()
                    .tooltip("Settings, keys and functions in Lua"),
            );
        let section = section.setting("Settings in Lua", buttons);
        (self.lua.problems_in(lua::NAME)).fold(section, |section, problem| {
            let line = div().min_w_0().text_color(BAD.rgb()).child(problem.clone());
            section.found_by(problem.clone(), line)
        })
    }

    fn setup_settings(&self, cx: &Context<Self>) -> SettingsSection {
        let import = Action::Go(Destination::Import);
        let button = self.button("settings-import", "Import…", import, true, cx);
        let section = SettingsSection::new("Setup").setting(
            "Other tools",
            (button.small()).tooltip("Saves, splits, hotkeys and overlays"),
        );
        #[cfg(feature = "lua")]
        let section = self.lua_settings(section, cx);
        section
    }

    /// The app's own shortcuts, which can't be changed.
    fn shortcuts_view(&self) -> Vec<SettingsSection> {
        (self.shortcut_groups().into_iter())
            .map(|(heading, shortcuts)| {
                let mut section = SettingsSection::new(heading);
                for (name, shortcut) in shortcuts {
                    section = section.setting(name, kbd(shortcut));
                }
                section
            })
            .collect()
    }

    /// Every game's new-game item spawn in one place, whichever game is
    /// selected, so a spawn can always be found and switched off.
    pub(super) fn startup_spawn_view(&mut self, cx: &mut Context<Self>) -> SettingsSection {
        let mut content = SettingsSection::new("Startup spawn");
        for game in veyveytool_core::custom::GAMES {
            let entry = self.snapshot.startup_spawn.get(game);
            if veyveytool_core::startup_spawn::unsupported_reason(game).is_some() && !entry.enabled
            {
                continue;
            }
            content = content.found_by(
                format!("{game} {}", veyveytool_core::custom::game_label(game)),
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
            let id = veyveytool_core::route::game_id(game);
            content = content.kept(&format!("startup-spawn.games.{id}"));
        }
        content
    }
}
