//! Choosing how controls look, and making a look of one's own.
use super::*;
use gpui::component::{
    ElementExt as _,
    menu::{DropdownMenu as _, PopupMenu},
};
use panes::Sample;
use std::{cell::Cell, ops::RangeInclusive, rc::Rc};
use veyveytool_core::{
    domain::Section,
    looks::{self, Around, Choice, Look, Mark, Number, Press, Switch},
    presets,
};
use widgets::SettingsSection;

#[derive(Clone, Debug)]
pub(super) enum Edit {
    /// The look of every page without one of its own.
    Choose(String),
    /// The look of one page, or what the others have.
    ChooseFor(String, Option<String>),
    /// Shows its options.
    Open(String),
    /// Changes the one whose options are shown.
    Set(Look),
    /// A copy of the open one, to change.
    Copy,
    /// As text on the clipboard, and from there.
    CopyText,
    PasteText,
    Remove,
    /// Clicks a switch of the sample.
    Try(usize),
    /// The list of them.
    Pick,
}

/// What's open in the settings of looks.
#[derive(Default)]
pub(super) struct Editor {
    /// The one whose options are shown, if not the one in use.
    open: Option<String>,
    /// A name that's being typed, which may not work yet.
    name: Option<String>,
    /// Its trash can was clicked once.
    is_leaving: bool,
    sample: Sample,
    /// Where the options are, for the sample to stay beside them.
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

/// The looks a page can have, for its menu.
#[derive(Clone)]
pub(super) struct Offered {
    page: String,
    names: Vec<String>,
    /// The one it has, if that's its own.
    chosen: Option<String>,
}

impl Offered {
    pub(super) fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// The pages with controls.
const PAGES: [Section; 4] = [
    Section::Player,
    Section::Target,
    Section::Utility,
    Section::Events,
];

/// How wide what a small preview shows is, before it's made smaller.
const PREVIEW: f32 = 400.;
const CARD: f32 = 234.;
const SAMPLE: f32 = 292.;

impl Desktop {
    pub(super) fn edit_looks(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.open_look();
        let looks = &mut self.panes.looks;
        match edit {
            Edit::Choose(name) => {
                if !looks.choose(None, Some(&name)) {
                    return;
                }
                self.ui.looks.open = None;
            }
            Edit::ChooseFor(page, name) => {
                if !looks.choose(Some(&page), name.as_deref()) {
                    return;
                }
            }
            Edit::Open(name) => {
                self.ui.looks.open = Some(name);
                self.ui.looks.name = None;
                self.ui.looks.is_leaving = false;
                return cx.notify();
            }
            Edit::Set(look) => {
                let was_in_use = looks.name_of(None) == open;
                let name = looks.edit(&open, look);
                self.ui.looks.open = name.filter(|_| !was_in_use);
            }
            Edit::Copy => self.ui.looks.open = looks.copy(&open),
            Edit::CopyText => {
                let text = looks::export(&open, looks.get(&open).unwrap_or_default());
                match text {
                    Ok(text) => {
                        self.set_status(veyveytool_core::share::size_note(&text), false);
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    Err(error) => self.set_status(format!("{error:#}"), true),
                }
                return;
            }
            Edit::PasteText => {
                let text = cx.read_from_clipboard().and_then(|item| item.text());
                match looks::import(looks, &text.unwrap_or_default()) {
                    Ok(name) => {
                        self.set_status(format!("Added {name}"), false);
                        self.ui.looks.open = Some(name);
                    }
                    Err(error) => {
                        return self.set_status(format!("That isn't a look: {error:#}"), true);
                    }
                }
            }
            Edit::Remove if !self.ui.looks.is_leaving => {
                self.ui.looks.is_leaving = true;
                return cx.notify();
            }
            Edit::Remove => {
                looks.remove(&open);
                self.ui.looks.open = None;
            }
            Edit::Try(index) => {
                self.ui.looks.sample.toggle(index);
                return cx.notify();
            }
            Edit::Pick => return self.pick_look(window, cx),
        }
        self.looks_changed(cx);
    }

    fn looks_changed(&mut self, cx: &mut Context<Self>) {
        self.ui.looks.name = None;
        self.ui.looks.is_leaving = false;
        // Panes are as tall as what is in them now.
        self.ui.measure += 1;
        self.schedule_save(saver::SaveTarget::Looks, cx);
        cx.notify();
        cx.refresh_windows();
    }

    pub(super) fn rename_look(&mut self, name: String, cx: &mut Context<Self>) {
        let open = self.open_look();
        if self.panes.looks.rename(&open, &name) {
            if self.ui.looks.open.is_some() {
                self.ui.looks.open = Some(name.trim().to_owned());
            }
            self.schedule_save(saver::SaveTarget::Looks, cx);
        }
        self.ui.looks.name = Some(name);
    }

    /// The look whose options are shown.
    fn open_look(&self) -> String {
        let looks = &self.panes.looks;
        let open = (self.ui.looks.open.as_deref()).filter(|name| looks.get(name).is_some());
        open.unwrap_or_else(|| looks.name_of(None)).to_owned()
    }

    /// For Ctrl+K.
    pub(super) fn look_item() -> PickItem {
        PickItem {
            title: "Look of the controls…".into(),
            detail: String::new(),
            action: Action::Looks(Edit::Pick),
            game: None,
        }
    }

    fn pick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let looks = &self.panes.looks;
        let current = looks.name_of(None).to_owned();
        let items: Vec<_> = (looks.all())
            .map(|(name, ..)| PickItem {
                title: name.to_owned(),
                detail: if name == current { "Selected" } else { "" }.into(),
                action: Action::Looks(Edit::Choose(name.to_owned())),
                game: None,
            })
            .collect();
        let at = items.iter().position(|item| item.title == current);
        self.open_picker(items, "Look of the controls…", window, cx);
        if let Some(palette) = &mut self.ui.palette {
            palette.selected = at.unwrap_or(0);
        }
        self.show_picked(ScrollStrategy::Center);
    }

    /// The looks the page can have, none if it has no controls.
    pub(super) fn looks_for(&self, context: FeatureContext) -> Offered {
        let page = presets::key(context);
        let looks = &self.panes.looks;
        let chosen = (looks.is_chosen_for(&page)).then(|| looks.name_of(Some(&page)).to_owned());
        let has_controls = PAGES.contains(&context.section);
        let names = looks.all().filter(|_| has_controls);
        Offered {
            names: names.map(|(name, ..)| name.to_owned()).collect(),
            page,
            chosen,
        }
    }

    pub(super) fn looks_menu(
        mut menu: PopupMenu,
        desktop: &Entity<Self>,
        offered: &Offered,
    ) -> PopupMenu {
        let choose = |name: Option<&String>| {
            let action = Edit::ChooseFor(offered.page.clone(), name.cloned());
            let text = name.map_or("Like the others", String::as_str);
            Self::menu_action(desktop, text.to_owned(), Action::Looks(action))
                .checked(offered.chosen.as_ref() == name)
        };
        menu = menu.item(choose(None)).separator();
        for name in &offered.names {
            menu = menu.item(choose(Some(name)));
        }
        menu.separator().item(Self::menu_action(
            desktop,
            "Settings",
            Action::Go(Destination::Settings("Look")),
        ))
    }

    pub(super) fn looks_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<SettingsSection> {
        vec![
            self.looks_section(cx),
            self.look_options(window, cx),
            self.look_pages(cx),
        ]
    }

    fn looks_section(&self, cx: &Context<Self>) -> SettingsSection {
        let looks = &self.panes.looks;
        let current = looks.name_of(None);
        let names: Vec<_> = looks.all().map(|(name, ..)| name).collect();
        let open = self.open_look();
        let cards = looks.all().map(|(name, look, _)| {
            let is_current = name == current;
            let choose = Action::Looks(Edit::Choose(name.to_owned()));
            let picked = choose.clone();
            let preview = scale::zoomed((CARD - 14.) / PREVIEW, || {
                div()
                    .w(dp(PREVIEW))
                    .h_full()
                    .p(dp(18.))
                    .overflow_hidden()
                    .child(self.sample_view(&look, PREVIEW - 36., Sample::default(), None, cx))
                    .into_any_element()
            });
            let card = self
                .button(format!("look-{name}"), "", choose, true, cx)
                .ghost()
                .w(dp(CARD))
                .h(dp(188.))
                .p(dp(6.))
                .rounded(dp(8.))
                .toggled(is_current)
                .selected(is_current)
                .accessibility_label(name.to_owned())
                .child(
                    column()
                        .w(dp(CARD - 12.))
                        .gap(dp(6.))
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .h(dp(148.))
                                .overflow_hidden()
                                .rounded(dp(5.))
                                .border_1()
                                .border_color(BORDER.rgb())
                                .bg(BG.rgb())
                                .child(preview),
                        )
                        .child(
                            row()
                                .gap_1()
                                .text_size(dp(13.))
                                .when(is_current, |line| line.text_color(ACCENT.rgb()))
                                .child(label(name.to_owned()).flex_1().truncate())
                                .when(is_current, |line| line.child(icon("check").size(dp(14.)))),
                        ),
                );
            // Its options, without using it.
            let edit = (!is_current).then(|| {
                let open_it = Action::Looks(Edit::Open(name.to_owned()));
                div()
                    .absolute()
                    .right(dp(6.))
                    .top(dp(6.))
                    .occlude()
                    .opacity(if open == name { 1. } else { 0. })
                    .group_hover("look", |edit| edit.opacity(1.))
                    .hover(|edit| edit.opacity(1.))
                    .child(
                        self.icon_button(
                            format!("look-open-{name}"),
                            "tune",
                            format!("Options of {name}"),
                            open_it,
                            true,
                            cx,
                        )
                        .xsmall()
                        .bg(POPUP.rgb()),
                    )
            });
            // What's in the picture is only to look at.
            let cover = div()
                .group("look")
                .absolute()
                .top(dp(7.))
                .left(dp(7.))
                .w(dp(CARD - 14.))
                .h(dp(146.))
                .block_mouse_except_scroll()
                .child(
                    div()
                        .id(SharedString::from(format!("look-picture-{name}")))
                        .size_full()
                        .rounded(dp(4.))
                        .cursor_pointer()
                        .hover(|cover| cover.bg(TEXT.alpha(0x0c)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.action(picked.clone(), window, cx)
                        })),
                )
                .children(edit);
            div().relative().child(card).child(cover).into_any_element()
        });
        let cards = row().flex_wrap().gap_2().children(cards);
        SettingsSection::new("Look")
            .alias("Controls")
            .action(self.look_button("look-paste", "paste", "Paste a look", Edit::PasteText, cx))
            .found_by(names.join(" "), cards)
            .kept("looks.look")
    }

    fn look_button(
        &self,
        id: &'static str,
        glyph: &str,
        tip: &'static str,
        edit: Edit,
        cx: &Context<Self>,
    ) -> Button {
        self.icon_button(id, glyph, tip, Action::Looks(edit), true, cx)
            .small()
    }

    /// Everything a look says, beside controls that look like it.
    fn look_options(&mut self, window: &mut Window, cx: &mut Context<Self>) -> SettingsSection {
        let open = self.open_look();
        let looks = &self.panes.looks;
        let look = looks.get(&open).unwrap_or_default();
        let is_own = looks.is_own(&open);
        let name = if is_own {
            let name = self.ui.looks.name.clone().unwrap_or(open.clone());
            let input = self.input(self.context(), Field::LookName, name, "Name", window, cx);
            input.small().w(dp(200.)).into_any_element()
        } else {
            muted(open.clone()).into_any_element()
        };
        let button = |id, glyph, tip, edit| self.look_button(id, glyph, tip, edit, cx);
        let mut section = SettingsSection::new("Look options")
            .action(button("look-copy", "add", "New look from this", Edit::Copy))
            .action(button(
                "look-share",
                "copy",
                "Copy share code",
                Edit::CopyText,
            ));
        if is_own {
            let is_leaving = self.ui.looks.is_leaving;
            let tip = if is_leaving {
                "Click again to delete"
            } else {
                "Delete"
            };
            let bin = button("look-remove", "delete", tip, Edit::Remove);
            section = section.action(bin.when(is_leaving, |bin| bin.danger()));
        }
        // What's in Lua can only be changed there.
        let place = format!("looks.own.{open}");
        let rows = Rows {
            desktop: self,
            look,
            cx,
        };
        let options: [(&'static str, AnyElement); 16] = [
            ("Name", name),
            (
                "Switches",
                rows.choice(
                    "look-switch",
                    "Switches",
                    Switch::ALL,
                    look.switch,
                    |l, v| {
                        l.switch = v;
                    },
                ),
            ),
            (
                "When on",
                rows.choice("look-on", "When on", Mark::ALL, look.on, |l, v| l.on = v),
            ),
            (
                "Buttons",
                rows.choice("look-press", "Buttons", Press::ALL, look.press, |l, v| {
                    l.press = v;
                }),
            ),
            (
                "Numbers",
                rows.choice(
                    "look-number",
                    "Numbers",
                    Number::ALL,
                    look.number,
                    |l, v| {
                        l.number = v;
                    },
                ),
            ),
            (
                "Choices",
                rows.choice(
                    "look-choice",
                    "Choices",
                    Choice::ALL,
                    look.choice,
                    |l, v| {
                        l.choice = v;
                    },
                ),
            ),
            (
                "Columns",
                rows.stepper(
                    ("look-columns", u16::from(look.columns)),
                    wider(Look::COLUMNS),
                    1,
                    |l, v| l.columns = v as u8,
                ),
            ),
            (
                "Numbers side by side",
                rows.switch(
                    "look-beside",
                    "Numbers side by side",
                    look.numbers_beside,
                    |l| {
                        l.numbers_beside = !l.numbers_beside;
                    },
                ),
            ),
            (
                "Width",
                rows.stepper(("look-width", look.width), Look::WIDTHS, 10, |l, v| {
                    l.width = v;
                }),
            ),
            (
                "Height",
                rows.stepper(("look-height", look.height), Look::HEIGHTS, 2, |l, v| {
                    l.height = v;
                }),
            ),
            (
                "Space between",
                rows.stepper(("look-space", look.space), Look::SPACES, 1, |l, v| {
                    l.space = v;
                }),
            ),
            (
                "Corners",
                rows.stepper(("look-radius", look.radius), Look::RADII, 1, |l, v| {
                    l.radius = v;
                }),
            ),
            (
                "Text size",
                rows.stepper(("look-text", look.text), Look::TEXTS, 1, |l, v| l.text = v),
            ),
            (
                "Around groups",
                rows.choice(
                    "look-around",
                    "Around groups",
                    Around::ALL,
                    look.around,
                    |l, v| l.around = v,
                ),
            ),
            (
                "Titles of groups",
                rows.switch("look-titles", "Titles of groups", look.titles, |l| {
                    l.titles = !l.titles;
                }),
            ),
            (
                "Hotkeys",
                rows.switch("look-hotkeys", "Hotkeys", look.hotkeys, |l| {
                    l.hotkeys = !l.hotkeys;
                }),
            ),
        ];
        for (name, control) in options {
            section = section.setting(name, control).kept(&place);
        }
        let (is_beside, wide) = self.look_room(window);
        let sample = |wide| {
            let try_it = |index| Action::Looks(Edit::Try(index));
            self.sample_view(&look, wide, self.ui.looks.sample, Some(try_it), cx)
        };
        if !is_beside {
            return section.first(sample(wide - 32.));
        }
        let bounds = self.ui.looks.bounds.clone();
        let offset = self.sample_offset(bounds.get());
        let sample = div()
            .flex_shrink_0()
            .w(dp(SAMPLE))
            .on_prepaint(move |now, _, _| bounds.set(now))
            .child(
                div()
                    .mt(offset)
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(BORDER.rgb())
                    .bg(BG.rgb())
                    .overflow_hidden()
                    .child(sample(SAMPLE - 32.)),
            );
        section.beside(sample)
    }

    /// Whether the sample has room beside the options, and how wide the page is.
    fn look_room(&self, window: &Window) -> (bool, f32) {
        let room = scale::units(window.viewport_size().width) - self.sidebar_width(window);
        let wide = views::settings_width(room);
        (wide >= 640., wide)
    }

    /// How far down the sample is, so that it stays in sight beside the options.
    fn sample_offset(&self, options: Bounds<Pixels>) -> Pixels {
        let page = views::SettingsPage::Controls;
        let Some(scroll) = (self.ui.scrolls.get(&format!("settings-{page:?}")))
            .filter(|_| !self.settings.is_searched())
        else {
            return px(0.);
        };
        let most = (options.size.height - scroll.bounds().size.height * 0.6).max(px(0.));
        (scroll.bounds().top() + dp(16.) - options.top()).clamp(px(0.), most)
    }

    /// Which pages have a look of their own.
    fn look_pages(&self, cx: &Context<Self>) -> SettingsSection {
        let game = self.context().game;
        let pages = PAGES.map(|section| FeatureContext { game, section });
        let mut section = SettingsSection::new("Pages");
        for context in pages {
            if veyveytool_core::catalog::controls(game, context.section).is_empty() {
                continue;
            }
            let offered = self.looks_for(context);
            let name = context.section.label();
            let place = format!("looks.pages.{}", offered.page);
            let chosen = (offered.chosen.clone()).unwrap_or_else(|| "Like the others".into());
            let desktop = cx.entity();
            let button = Button::new(SharedString::from(format!("look-of-{name}")))
                .small()
                .label(chosen.clone())
                .accessibility_label(format!("{name}: {chosen}"))
                .dropdown_caret(true)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    for name in std::iter::once(None).chain(offered.names.iter().map(Some)) {
                        let action = Edit::ChooseFor(offered.page.clone(), name.cloned());
                        let text = name.map_or("Like the others", String::as_str).to_owned();
                        let item = Self::menu_action(&desktop, text, Action::Looks(action));
                        menu = menu.item(item.checked(offered.chosen.as_ref() == name));
                    }
                    menu
                });
            section = section
                .setting(format!("{game} · {name}"), button)
                .kept(&place);
        }
        section
    }
}

fn wider(range: RangeInclusive<u8>) -> RangeInclusive<u16> {
    u16::from(*range.start())..=u16::from(*range.end())
}

/// Makes the controls that change a look.
struct Rows<'a, 'b> {
    desktop: &'a Desktop,
    look: Look,
    cx: &'a Context<'b, Desktop>,
}

/// What can be chosen in a look.
trait Word: Copy + PartialEq {
    fn label(self) -> &'static str;
}

macro_rules! words {
    ($($name:ty),*) => {
        $(impl Word for $name {
            fn label(self) -> &'static str {
                self.label()
            }
        })*
    };
}
words!(Switch, Mark, Press, Number, Choice, Around);

impl Rows<'_, '_> {
    fn with(&self, change: impl FnOnce(&mut Look)) -> Action {
        let mut look = self.look;
        change(&mut look);
        Action::Looks(Edit::Set(look))
    }

    fn choice<T: Word>(
        &self,
        id: &'static str,
        name: &'static str,
        all: &[T],
        now: T,
        change: impl Fn(&mut Look, T),
    ) -> AnyElement {
        let choices = (all.iter())
            .map(|&word| {
                let action = self.with(|look| change(look, word));
                (word.label(), word == now, action)
            })
            .collect();
        (self.desktop)
            .setting_choice(id, name, choices, self.cx)
            .into_any_element()
    }

    fn switch(
        &self,
        id: &'static str,
        name: &'static str,
        on: bool,
        change: impl FnOnce(&mut Look),
    ) -> AnyElement {
        (self.desktop)
            .setting_switch(id, name, on, self.with(change), self.cx)
            .into_any_element()
    }

    fn stepper(
        &self,
        (id, now): (&'static str, u16),
        range: RangeInclusive<u16>,
        by: u16,
        change: impl Fn(&mut Look, u16),
    ) -> AnyElement {
        let (least, most) = (*range.start(), *range.end());
        let step = |id: String, glyph, tip, next: u16| {
            let action = self.with(|look| change(look, next));
            (self.desktop)
                .icon_button(id, glyph, tip, action, next != now, self.cx)
                .small()
        };
        let less = now.saturating_sub(by).max(least);
        let more = (now + by).min(most);
        let text = if id == "look-columns" && now == 0 {
            "Any".to_owned()
        } else {
            now.to_string()
        };
        row()
            .gap_1()
            .child(step(format!("{id}-less"), "remove", "Less", less))
            .child(label(text).w(dp(32.)).text_center())
            .child(step(format!("{id}-more"), "add", "More", more))
            .into_any_element()
    }
}
