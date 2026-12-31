//! Buttons that open a list to choose from: a menu, or with Shift held a
//! search over the same rows.
use super::*;
use gpui::component::menu::DropdownMenu as _;
use std::rc::Rc;

/// Above this many rows a menu scrolls, instead of filling the window.
const TALL: f32 = 460.;

#[derive(Clone)]
pub(super) enum Choice {
    Pick {
        text: String,
        action: Action,
        on: bool,
        glyph: Option<&'static str>,
        /// Small text at the right edge, like a count.
        note: Option<String>,
    },
    Line,
}

impl Choice {
    pub(super) fn new(text: impl Into<String>, action: Action) -> Self {
        Self::Pick {
            text: text.into(),
            action,
            on: false,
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
    let mut items: Vec<_> = (choices.iter())
        .filter_map(|choice| match choice {
            Choice::Pick {
                text,
                action,
                on,
                note,
                ..
            } => Some((
                !on,
                PickItem {
                    title: text.clone(),
                    detail: match note {
                        _ if *on => "Selected".to_owned(),
                        note => note.clone().unwrap_or_default(),
                    },
                    action: action.clone(),
                    game: None,
                },
            )),
            Choice::Line => None,
        })
        .collect();
    items.sort_by_key(|(is_off, _)| *is_off);
    items.into_iter().map(|(_, item)| item).collect()
}

impl Desktop {
    /// `button` with a menu of `choices` below it, or a search over them if
    /// it's clicked with Shift.
    pub(super) fn choose_with(
        button: Button,
        anchor: Anchor,
        choices: Vec<Choice>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let choices: Rc<[Choice]> = choices.into();
        let desktop = cx.entity();
        let rows = choices.clone();
        let menu =
            button
                .dropdown_caret(true)
                .dropdown_menu_with_anchor(anchor, move |mut menu, _, _| {
                    for choice in &*rows {
                        menu = match choice {
                            Choice::Line => menu.separator(),
                            Choice::Pick {
                                text,
                                action,
                                on,
                                glyph,
                                note,
                            } => {
                                let item = match note {
                                    Some(note) => Self::noted_action(
                                        &desktop,
                                        text.clone(),
                                        note.clone(),
                                        action.clone(),
                                    ),
                                    None => {
                                        Self::menu_action(&desktop, text.clone(), action.clone())
                                    }
                                };
                                let item = item.checked(*on);
                                menu.item(match glyph {
                                    Some(name) => item.icon(icon(name)),
                                    None => item,
                                })
                            }
                        };
                    }
                    menu.min_w(dp(200.)).max_h(dp(TALL)).scrollable(true)
                });
        div()
            .flex_shrink_0()
            .capture_any_mouse_down(
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if event.button == MouseButton::Left && event.modifiers.shift {
                        cx.stop_propagation();
                        this.open_picker(pick_items(&choices), "Search", window, cx);
                        cx.notify();
                    }
                }),
            )
            .child(menu)
            .into_any_element()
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
}
