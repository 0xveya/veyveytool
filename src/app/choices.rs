//! Buttons that open a list to choose from: a menu, or with Shift held a
//! search over the same rows.
use super::*;
use gpui::component::menu::{DropdownMenu as _, PopupMenu};
use std::rc::Rc;

/// Above this many rows a menu scrolls, instead of filling the window.
const TALL: f32 = 460.;

#[derive(Clone)]
pub(super) enum Choice {
    Pick {
        text: String,
        action: Action,
        on: bool,
        off: bool,
        glyph: Option<&'static str>,
        /// Small text at the right edge, like a count.
        note: Option<String>,
    },
    Line,
    /// Small text that can't be chosen.
    Heading(String),
    /// More rows beside the menu.
    Group(String, Vec<Self>),
}

impl Choice {
    pub(super) fn new(text: impl Into<String>, action: Action) -> Self {
        Self::Pick {
            text: text.into(),
            action,
            on: false,
            off: false,
            glyph: None,
            note: None,
        }
    }

    /// Shows a check mark if it's what is chosen now.
    pub(super) fn checked(mut self, is_on: bool) -> Self {
        if let Self::Pick { on, .. } = &mut self {
            *on = is_on;
        }
        self
    }

    pub(super) fn disabled(mut self, is_off: bool) -> Self {
        if let Self::Pick { off, .. } = &mut self {
            *off = is_off;
        }
        self
    }

    pub(super) fn glyph(mut self, name: &'static str) -> Self {
        if let Self::Pick { glyph, .. } = &mut self {
            *glyph = Some(name);
        }
        self
    }

    #[cfg(feature = "unpacker")]
    pub(super) fn note(mut self, text: String) -> Self {
        if let Self::Pick { note, .. } = &mut self {
            *note = Some(text);
        }
        self
    }
}

/// The rows of a search over `choices`, the chosen ones first.
fn pick_items(choices: &[Choice]) -> Vec<PickItem> {
    let mut items = Vec::new();
    collect(choices, None, &mut items);
    items.sort_by_key(|(is_off, _)| *is_off);
    items.into_iter().map(|(_, item)| item).collect()
}

/// What can be chosen of `choices` in the group called `group`, and whether
/// it isn't chosen yet.
fn collect(choices: &[Choice], group: Option<&str>, items: &mut Vec<(bool, PickItem)>) {
    for choice in choices {
        match choice {
            Choice::Pick { off: true, .. } | Choice::Line | Choice::Heading(_) => {}
            Choice::Group(name, choices) => collect(choices, Some(name), items),
            Choice::Pick {
                text,
                action,
                on,
                note,
                ..
            } => {
                let detail = match (on, note) {
                    (true, _) => "Selected",
                    (false, Some(note)) => note,
                    (false, None) => group.unwrap_or_default(),
                };
                let item = PickItem {
                    title: text.clone(),
                    detail: detail.to_owned(),
                    action: action.clone(),
                    game: None,
                };
                items.push((!on, item));
            }
        }
    }
}

/// Puts `choices` into `menu`.
fn fill(
    mut menu: PopupMenu,
    choices: &[Choice],
    desktop: &Entity<Desktop>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for choice in choices {
        menu = match choice {
            Choice::Line => menu.separator(),
            Choice::Heading(text) => menu.label(text.clone()),
            Choice::Group(name, choices) => {
                let (desktop, choices) = (desktop.clone(), choices.clone());
                menu.submenu(name.clone(), window, cx, move |menu, window, cx| {
                    fill(menu, &choices, &desktop, window, cx)
                })
            }
            Choice::Pick {
                text,
                action,
                on,
                off,
                glyph,
                note,
            } => {
                let (text, action) = (text.clone(), action.clone());
                let item = match note {
                    Some(note) => Desktop::noted_action(desktop, text, note.clone(), action),
                    None => Desktop::menu_action(desktop, text, action),
                };
                let item = item.checked(*on).disabled(*off);
                menu.item(match glyph {
                    Some(name) => item.icon(icon(name)),
                    None => item,
                })
            }
        };
    }
    menu.min_w(dp(200.)).max_h(dp(TALL)).scrollable(true)
}

/// Searches on a click with Shift, instead of what a click on `child` does.
pub(super) fn searched_with_shift(
    child: impl IntoElement,
    search: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    div()
        .capture_any_mouse_down(move |event, window, cx| {
            if event.button == MouseButton::Left && event.modifiers.shift {
                cx.stop_propagation();
                search(window, cx);
            }
        })
        .child(child)
}

impl Desktop {
    /// `button`, which says what is chosen, with a menu of `choices` below it,
    /// or a search over them if it's clicked with Shift.
    pub(super) fn choose_with(
        button: Button,
        anchor: Anchor,
        choices: Vec<Choice>,
        cx: &Context<Self>,
    ) -> AnyElement {
        Self::menu_with(button.dropdown_caret(true), anchor, choices, cx)
    }

    /// [`Self::choose_with`] without the caret, for a button that is an icon.
    pub(super) fn menu_with(
        button: Button,
        anchor: Anchor,
        choices: Vec<Choice>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let choices: Rc<[Choice]> = choices.into();
        let desktop = cx.entity();
        let (rows, owner) = (choices.clone(), desktop.clone());
        let menu = button.dropdown_menu_with_anchor(anchor, move |menu, window, cx| {
            fill(menu, &rows, &owner, window, cx)
        });
        searched_with_shift(menu, move |window, cx| {
            desktop.update(cx, |this, cx| {
                this.search_choices(&choices, window, cx);
            });
        })
        .flex_shrink_0()
        .into_any_element()
    }

    pub(super) fn search_choices(
        &mut self,
        choices: &[Choice],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_picker(pick_items(choices), "Search", window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Choice, pick_items};

    #[test]
    fn the_search_starts_with_what_is_chosen_and_has_no_lines() {
        let choice = |text: &str| Choice::new(text, Action::ClosePalette);
        let choices = [
            choice("Limgrave"),
            Choice::Line,
            choice("Liurnia").checked(true),
            choice("Caelid"),
        ];
        let titles: Vec<_> = (pick_items(&choices).into_iter())
            .map(|item| (item.title, item.detail))
            .collect();
        let row = |title: &str, detail: &str| (title.to_owned(), detail.to_owned());
        assert_eq!(
            titles,
            [
                row("Liurnia", "Selected"),
                row("Limgrave", ""),
                row("Caelid", "")
            ]
        );
    }
    #[test]
    fn the_search_says_which_group_a_row_is_in_and_leaves_out_what_is_off() {
        let choice = |text: &str| Choice::new(text, Action::ClosePalette);
        let choices = [
            Choice::Heading("Layouts".into()),
            choice("Save").disabled(true),
            Choice::Group("Delete".into(), vec![choice("Mine")]),
        ];
        let items = pick_items(&choices);
        let rows: Vec<_> = (items.iter())
            .map(|item| (item.title.as_str(), item.detail.as_str()))
            .collect();
        assert_eq!(rows, [("Mine", "Delete")]);
    }
}
