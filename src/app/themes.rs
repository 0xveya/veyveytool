//! Choosing a theme and making one's own.
use super::*;
use hits::Swatch;
use veyveytool_core::themes;
use veyveytool_theme::{Color, Role, Theme as Colors};
use widgets::SettingsSection;

#[derive(Clone, Debug)]
pub(super) enum ThemeEdit {
    Choose(String),
    /// A copy of the one in use, to change.
    Copy,
    /// As text on the clipboard, and from there.
    CopyText,
    PasteText,
    Remove,
    ShowFiles,
    /// The list, which shows each one as it's gone through.
    Pick,
}

/// The themes, and what the app looks like at the moment.
pub(super) struct Look {
    pub(super) themes: themes::Themes,
    /// The one in the list that's looked at.
    previewed: Option<String>,
    /// A name that's being typed, which may not work yet.
    name: Option<String>,
    /// Its trash can was clicked once.
    is_leaving: bool,
}

impl Look {
    pub(super) fn new(themes: themes::Themes) -> Self {
        Self {
            themes,
            previewed: None,
            name: None,
            is_leaving: false,
        }
    }
}

const CARD: f32 = 168.;

impl Desktop {
    pub(super) fn edit_theme(
        &mut self,
        edit: ThemeEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match edit {
            ThemeEdit::Choose(name) => {
                if !self.ui.look.themes.choose(&name) {
                    return;
                }
                self.ui.look.previewed = None;
            }
            ThemeEdit::Copy => {
                self.ui.look.themes.copy();
            }
            ThemeEdit::CopyText => {
                match self.ui.look.themes.current().text() {
                    Ok(text) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        self.set_status("Copied the theme".into(), false);
                    }
                    Err(error) => self.set_status(error, true),
                }
                return;
            }
            ThemeEdit::PasteText => {
                let text = cx.read_from_clipboard().and_then(|item| item.text());
                match Colors::parse(&text.unwrap_or_default()) {
                    Ok(theme) => {
                        self.ui.look.themes.add(theme);
                        let name = &self.ui.look.themes.current().name;
                        self.set_status(format!("Added {name}"), false);
                    }
                    Err(error) => {
                        let error = error.lines().next().unwrap_or_default();
                        return self.set_status(format!("That isn't a theme: {error}"), true);
                    }
                }
            }
            ThemeEdit::Remove if !self.ui.look.is_leaving => {
                self.ui.look.is_leaving = true;
                return;
            }
            ThemeEdit::Remove => match self.ui.look.themes.remove() {
                Ok(_) => {}
                Err(error) => return self.set_status(format!("{error:#}"), true),
            },
            ThemeEdit::ShowFiles => {
                match themes::folder().and_then(|folder| {
                    std::fs::create_dir_all(&folder)?;
                    Ok(folder)
                }) {
                    Ok(folder) => cx.reveal_path(&folder),
                    Err(error) => self.set_status(format!("{error:#}"), true),
                }
                return;
            }
            ThemeEdit::Pick => return self.pick_theme(window, cx),
        }
        self.hits.close_wheel();
        self.theme_changed(cx);
    }

    fn theme_changed(&mut self, cx: &mut Context<Self>) {
        self.ui.look.name = None;
        self.ui.look.is_leaving = false;
        colors::apply(self.ui.look.themes.current(), cx);
        self.schedule_save(saver::SaveTarget::Theme, cx);
        #[cfg(feature = "lua")]
        self.tell_lua(cx);
        cx.notify();
    }

    pub(super) fn theme_color(&self, role: Role) -> (Color, bool) {
        let themes = &self.ui.look.themes;
        let theme = themes.current();
        let is_own = themes.is_own() && theme.colors.contains_key(&role);
        (theme.palette().color(role), is_own)
    }

    pub(super) fn set_theme_color(
        &mut self,
        role: Role,
        color: Option<Color>,
        cx: &mut Context<Self>,
    ) {
        self.ui.look.themes.set(role, color);
        self.theme_changed(cx);
    }

    pub(super) fn rename_theme(&mut self, name: String, cx: &mut Context<Self>) {
        if self.ui.look.themes.rename(&name) {
            self.schedule_save(saver::SaveTarget::Theme, cx);
        }
        self.ui.look.name = Some(name);
    }

    /// Takes over what was changed in the files.
    pub(super) fn read_themes(&mut self, cx: &mut Context<Self>) {
        let Some(problems) = self.ui.look.themes.read_changes() else {
            return;
        };
        if !problems.is_empty() {
            self.set_status(problems.join("; "), true);
        }
        colors::apply(self.ui.look.themes.current(), cx);
        cx.notify();
    }

    /// For Ctrl+K. Not every theme on its own, as their names would come before
    /// what's meant.
    pub(super) fn theme_item() -> PickItem {
        PickItem {
            title: "Theme…".into(),
            detail: "F12".into(),
            action: Action::Theme(ThemeEdit::Pick),
            game: None,
        }
    }

    fn pick_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let themes = &self.ui.look.themes;
        let current = themes.current().name.clone();
        let items: Vec<_> = (themes.all())
            .map(|theme| PickItem {
                title: theme.name.clone(),
                detail: String::new(),
                action: Action::Theme(ThemeEdit::Choose(theme.name.clone())),
                game: None,
            })
            .collect();
        let at = items.iter().position(|item| item.title == current);
        self.open_picker(items, "Theme…", window, cx);
        if let Some(palette) = &mut self.ui.palette {
            palette.selected = at.unwrap_or(0);
        }
        self.show_picked(ScrollStrategy::Center);
    }

    /// Shows the theme that's selected in a list, and the one in use again
    /// after it.
    pub(super) fn preview_theme(&mut self, cx: &mut Context<Self>) {
        let selected = self.ui.palette.as_ref().and_then(|palette| {
            if !palette.only_items {
                return None;
            }
            let item = palette.picked.get(palette.selected)?;
            match &palette.items.get(*item)?.action {
                Action::Theme(ThemeEdit::Choose(name)) => Some(name.clone()),
                _ => None,
            }
        });
        if selected == self.ui.look.previewed {
            return;
        }
        self.ui.look.previewed = selected;
        let desktop = cx.entity();
        // Not while the window is being drawn with the colors of before.
        cx.defer(move |cx| {
            desktop.update(cx, |this, cx| {
                let look = &this.ui.look;
                let shown = (look.previewed.as_ref()).and_then(|name| look.themes.get(name));
                colors::apply(shown.unwrap_or(look.themes.current()), cx);
            });
        });
    }

    pub(super) fn themes_view(&self, cx: &Context<Self>) -> SettingsSection {
        let current = &self.ui.look.themes.current().name;
        let act = Action::Theme;
        let names: Vec<_> = self
            .ui
            .look
            .themes
            .all()
            .map(|theme| theme.name.as_str())
            .collect();
        let names = names.join(" ");
        let cards = self.ui.look.themes.all().map(|theme| {
            let is_current = theme.name == *current;
            self.button(
                format!("theme-{}", theme.name),
                "",
                act(ThemeEdit::Choose(theme.name.clone())),
                true,
                cx,
            )
            .ghost()
            .w(dp(CARD))
            .h(dp(116.))
            .p(dp(6.))
            .rounded(dp(8.))
            .toggled(is_current)
            .selected(is_current)
            .accessibility_label(theme.name.clone())
            .child(
                column()
                    .w(dp(CARD - 12.))
                    .gap(dp(5.))
                    .child(miniature(theme))
                    .child(
                        row()
                            .gap_1()
                            .text_size(dp(13.))
                            .when(is_current, |line| line.text_color(ACCENT.rgb()))
                            .child(label(theme.name.clone()).flex_1().truncate())
                            .when(is_current, |line| line.child(icon("check").size(dp(14.)))),
                    ),
            )
            .into_any_element()
        });
        let button = |id: &str, glyph: &str, tip: &str, edit| {
            self.icon_button(id.to_owned(), glyph, tip.to_owned(), act(edit), true, cx)
                .small()
        };
        SettingsSection::new("Theme")
            .action(button(
                "theme-paste",
                "paste",
                "Paste a theme",
                ThemeEdit::PasteText,
            ))
            .action(button(
                "theme-files",
                "folder",
                "Show the theme files",
                ThemeEdit::ShowFiles,
            ))
            .found_by(names, row().flex_wrap().gap_2().children(cards))
            .kept("appearance.appearance")
    }

    /// The colors of the theme in use, which can all be changed.
    pub(super) fn theme_colors_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SettingsSection {
        let theme = self.ui.look.themes.current().clone();
        let is_own = self.ui.look.themes.is_own();
        let weak = theme.hard_to_read();
        let name = if is_own {
            let name = self.ui.look.name.clone().unwrap_or(theme.name.clone());
            let input = self.input(self.context(), Field::ThemeName, name, "Name", window, cx);
            input.small().w(dp(220.)).into_any_element()
        } else {
            muted(theme.name.clone()).into_any_element()
        };
        let button = |id: &str, glyph: &str, tip: &str, edit| {
            let action = Action::Theme(edit);
            self.icon_button(id.to_owned(), glyph, tip.to_owned(), action, true, cx)
                .small()
        };
        let mut section = SettingsSection::new("Colors")
            .action(button("theme-copy", "add", "Make a copy", ThemeEdit::Copy))
            .action(button(
                "theme-text",
                "copy",
                "Copy as text",
                ThemeEdit::CopyText,
            ));
        if is_own {
            let is_leaving = self.ui.look.is_leaving;
            let tip = if is_leaving {
                "Click again to delete"
            } else {
                "Delete"
            };
            let bin = button("theme-remove", "delete", tip, ThemeEdit::Remove);
            section = section.action(bin.when(is_leaving, |bin| bin.danger()));
        }
        // Its colors are in the file, if it's from there.
        let place = format!("themes.{}", theme.name);
        section = section.setting("Name", name).kept(&place);
        for (role, name) in Role::ALL {
            let hint = weak.contains(&role).then(|| {
                div()
                    .id(SharedString::from(format!("theme-weak-{name}")))
                    .text_color(WARNING.rgb())
                    .child(icon("warning").size(dp(16.)))
                    .tooltip(|window, cx| {
                        widgets::tip("Hard to read on this background", window, cx)
                    })
                    .into_any_element()
            });
            section = section
                .named(name, self.color_line(Swatch::Theme(role), name, hint, cx))
                .kept(&place);
        }
        section
    }
}

/// The app in the colors of a theme, very small.
fn miniature(theme: &Colors) -> Div {
    let colors = theme.palette();
    let paint = |color: Color| rgb(color.0);
    let line = |color, wide: f32| div().h(dp(4.)).w(dp(wide)).rounded(dp(2.)).bg(paint(color));
    let tile = |color, dot| {
        row()
            .h(dp(14.))
            .w(dp(44.))
            .px(dp(4.))
            .gap(dp(4.))
            .rounded(dp(3.))
            .bg(paint(color))
            .child(line(colors.text, 22.))
            .child(div().size(dp(4.)).rounded_full().bg(paint(dot)))
    };
    row()
        .w_full()
        .h(dp(76.))
        .items_stretch()
        .overflow_hidden()
        .rounded(dp(5.))
        .border_1()
        .border_color(paint(colors.border))
        .bg(paint(colors.background))
        .child(
            column()
                .w(dp(40.))
                .p(dp(6.))
                .gap(dp(6.))
                .bg(paint(colors.surface))
                .child(line(colors.accent, 22.))
                .children([26., 20., 24.].map(|wide| line(colors.muted, wide))),
        )
        .child(
            column()
                .flex_1()
                .p(dp(7.))
                .gap(dp(7.))
                .child(line(colors.text, 58.))
                .child(
                    row()
                        .gap(dp(5.))
                        .child(tile(colors.surface, colors.good))
                        .child(tile(colors.surface.mix(colors.accent, 0.2), colors.accent)),
                )
                .child(
                    row().gap(dp(5.)).children(
                        [colors.good, colors.warning, colors.bad, colors.info]
                            .map(|color| div().size(dp(7.)).rounded_full().bg(paint(color))),
                    ),
                ),
        )
}
