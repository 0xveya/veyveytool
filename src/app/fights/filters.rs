//! Leaving fights, or parts of them, out of the numbers.
use super::categories::{pop_line, tick};
use super::*;
use crate::app::saves::fought::short_name;
use gpui::component::popover::Popover;
use veyveytool_core::fights::{
    scope::{Filters, Scope},
    weapons,
};

/// How wide the line above the panes needs the picker of the boss to be at least, and
/// everything beside its names and those of the filters.
const BOSS: f32 = 150.;
const AROUND: f32 = 40.;
const GAP: f32 = 8.;
/// The button that says how many filters don't fit.
const MORE: f32 = 36.;

/// What is different from the beginning, by its name and without it.
fn changed(filters: Filters, book: &Book) -> Vec<(String, Filters)> {
    let weapon = filters.weapon.map(|weapon| {
        let without = Filters {
            weapon: None,
            ..filters
        };
        (weapons::name(weapon), without)
    });
    let save = filters.save.map(|save| {
        let without = Filters {
            save: None,
            ..filters
        };
        (save_name(book, save), without)
    });
    let before_failing = Filters {
        before_failing: false,
        ..filters
    };
    let no_death = Filters {
        no_death: false,
        ..filters
    };
    let missing = Filters {
        missing: false,
        ..filters
    };
    let others = [
        ("Before failing", before_failing),
        ("Without No Death", no_death),
        ("No missing hits", missing),
    ];
    let others = others.map(|(name, without)| (name.to_owned(), without));
    let all = save.into_iter().chain(weapon).chain(others);
    all.filter(|(_, without)| *without != filters).collect()
}

pub(super) fn save_name(book: &Book, save: i64) -> String {
    let known = book.saves.iter().find(|one| one.id == save);
    known.map_or_else(|| "Save".into(), |save| short_name(&save.name))
}

/// How many of the filters fit into `room`, given how wide each is, when a button
/// counts the rest.
fn fitting(widths: &[f32], room: f32) -> usize {
    let mut taken = 0.;
    let ends: Vec<f32> = widths
        .iter()
        .map(|width| {
            taken += width + GAP;
            taken
        })
        .collect();
    if taken <= room {
        return widths.len();
    }
    ends.partition_point(|end| end + MORE + GAP <= room)
}

/// What there is to choose from, with how many fights or uses each has.
struct Choices {
    fights: usize,
    weapons: Vec<(i64, usize)>,
    /// The saves they are from, the one with the newest fight first.
    saves: Vec<(i64, usize)>,
    /// Of all play, and until attempts failed.
    uses: [usize; 2],
    no_death: usize,
    missing: usize,
}

impl Choices {
    /// `fights` says which fights the page is about otherwise.
    fn new(book: &Book, fights: Vec<bool>) -> Self {
        let chosen = book.entries.iter().zip(&fights);
        let entries: Vec<&Entry> = chosen
            .filter_map(|(one, chosen)| chosen.then_some(one))
            .collect();
        let mut weapons: Vec<(i64, usize)> = Vec::new();
        for &weapon in entries.iter().flat_map(|entry| &entry.story.weapons) {
            match weapons.iter_mut().find(|(one, _)| *one == weapon) {
                Some((_, count)) => *count += 1,
                None => weapons.push((weapon, 1)),
            }
        }
        let mut saves: Vec<(i64, usize)> = Vec::new();
        for save in entries.iter().rev().filter_map(|entry| entry.save) {
            match saves.iter_mut().find(|(one, _)| *one == save) {
                Some((_, count)) => *count += 1,
                None => saves.push((save, 1)),
            }
        }
        weapons.sort_by_key(|(weapon, count)| (std::cmp::Reverse(*count), *weapon));
        let mut scope = Scope {
            fights,
            ..Scope::default()
        };
        let all = scope.uses(book);
        scope.filters.before_failing = true;
        Self {
            fights: entries.len(),
            weapons,
            saves,
            uses: [all, scope.uses(book)],
            no_death: entries.iter().filter(|entry| entry.story.no_death).count(),
            missing: entries.iter().filter(|entry| entry.story.missing).count(),
        }
    }
}

impl Desktop {
    /// The menu with everything that can be left out, and what is.
    pub(in crate::app) fn fights_filters(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(book) = self.fights.book.clone() else {
            return Vec::new();
        };
        let filters = self.fights.filters;
        let changed = changed(filters, &book);
        let run = window.text_style().to_run(0);
        let size = rems(0.875).to_pixels(window.rem_size());
        let wide = |text: &str| {
            let run = gpui::TextRun {
                len: text.len(),
                ..run.clone()
            };
            let line = window
                .text_system()
                .shape_line(text.to_owned().into(), size, &[run], None);
            scale::units(line.width()) + AROUND
        };
        let bounds = self.ui.bounds.entry("fights-bar".into()).or_default();
        let room = scale::units(bounds.get().size.width);
        let names = self.fights.shown_categories();
        let names = names.iter().filter_map(|id| self.fights.category_name(*id));
        let category = names.collect::<Vec<_>>().join(" + ");
        let room = room - BOSS - wide(&category) - wide("Filters") - 3. * GAP;
        let widths: Vec<f32> = changed.iter().map(|(name, _)| wide(name)).collect();
        let fits = fitting(&widths, room);
        let hidden = changed.len() - fits;
        let accent = ACCENT.get();
        let chip = |id: SharedString, about: String| {
            row()
                .id(id)
                .role(Role::Button)
                .aria_label(about)
                .h(dp(28.))
                .flex_shrink_0()
                .px(dp(9.))
                .gap_1()
                .rounded(dp(6.))
                .bg(rgba((accent << 8) | 0x2e))
                .hover(|s| s.bg(rgba((accent << 8) | 0x46)))
                .cursor_pointer()
                .text_size(dp(13.))
                .whitespace_nowrap()
        };
        let shown = changed.into_iter().take(fits).map(|(name, without)| {
            chip(format!("filter-{name}").into(), format!("Remove {name}"))
                .child(name)
                .child(icon("close").size(dp(12.)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let action = Action::Fights(Edit::Filters(without));
                    this.action(action, window, cx);
                }))
                .into_any_element()
        });
        let shown: Vec<AnyElement> = shown.collect();
        let more = (hidden > 0).then(|| {
            chip("filters-more".into(), format!("{hidden} more filters"))
                .child(format!("+{hidden}"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.action(Action::Fights(Edit::FilterMenu(true)), window, cx);
                }))
                .into_any_element()
        });
        let menu = self.filter_menu(&book, cx);
        [menu].into_iter().chain(shown).chain(more).collect()
    }

    fn filter_menu(&self, book: &Arc<Book>, cx: &Context<Self>) -> AnyElement {
        let filters = self.fights.filters;
        let open = self.fights.filter_menu;
        // Counting takes a moment, and nobody sees it otherwise.
        let choices = open.then(|| Choices::new(book, self.fights.in_categories(book)));
        let desktop = cx.entity();
        let toggle = desktop.clone();
        let book = book.clone();
        Popover::new("fights-filters")
            .trigger(
                Button::new("fights-filter")
                    .outline()
                    .label("Filters")
                    .dropdown_caret(true),
            )
            .trigger_style(StyleRefinement::default().flex_shrink_0())
            .open(open)
            .on_open_change(move |open, window, cx| {
                let action = Action::Fights(Edit::FilterMenu(*open));
                toggle.update(cx, |this, cx| this.action(action, window, cx));
            })
            .p_1()
            .content(move |_, _, _| {
                let Some(choices) = &choices else {
                    return column();
                };
                let line = |name: String, on: bool, boxed: bool, count: String, to: Filters| {
                    let desktop = desktop.clone();
                    pop_line(format!("filter-{name}").into(), name.clone())
                        .role(if boxed {
                            Role::CheckBox
                        } else {
                            Role::RadioButton
                        })
                        .aria_selected(on)
                        .child(tick(on, boxed))
                        .child(label(name).flex_1().truncate())
                        .child(muted(count))
                        .on_click(move |_, window, cx| {
                            desktop.update(cx, |this, cx| {
                                this.action(Action::Fights(Edit::Filters(to)), window, cx);
                                // Boxes are there to choose several.
                                if !boxed {
                                    let close = Action::Fights(Edit::FilterMenu(false));
                                    this.action(close, window, cx);
                                }
                            });
                        })
                };
                let separator = || div().h(px(1.)).mx_1().my_1().bg(BORDER.rgb());
                let fights = choices.fights;
                let weapon = |name: String, weapon: Option<i64>, count: usize| {
                    let on = filters.weapon == weapon;
                    let to = Filters { weapon, ..filters };
                    line(name, on, false, count.to_string(), to)
                };
                let mut each_weapon = vec![weapon("All weapons".into(), None, fights)];
                let each = choices.weapons.iter();
                each_weapon.extend(
                    each.map(|(one, count)| weapon(weapons::name(*one), Some(*one), *count)),
                );
                let save = |name: String, save: Option<i64>, count: usize| {
                    let on = filters.save == save;
                    let to = Filters { save, ..filters };
                    line(name, on, false, count.to_string(), to)
                };
                // One that has none of these fights any more can still be chosen.
                let is_offered = !choices.saves.is_empty() || filters.save.is_some();
                let each_save = is_offered.then(|| {
                    let each = choices.saves.iter();
                    let each =
                        each.map(|(one, count)| save(save_name(&book, *one), Some(*one), *count));
                    div()
                        .id("filter-saves")
                        .max_h(dp(200.))
                        .overflow_y_scroll()
                        .child(save("All saves".into(), None, fights))
                        .children(each)
                });
                let play = |name: &str, before_failing: bool| {
                    let on = filters.before_failing == before_failing;
                    let uses = choices.uses[usize::from(before_failing)];
                    let to = Filters {
                        before_failing,
                        ..filters
                    };
                    line(name.into(), on, false, format!("{uses} attacks"), to)
                };
                let mut boxes = Vec::new();
                if choices.no_death > 0 || filters.no_death {
                    let to = Filters {
                        no_death: !filters.no_death,
                        ..filters
                    };
                    let count = choices.no_death.to_string();
                    let name = "Fights with No Death".into();
                    boxes.push(line(name, !filters.no_death, true, count, to));
                }
                if choices.missing > 0 || filters.missing {
                    let to = Filters {
                        missing: !filters.missing,
                        ..filters
                    };
                    let count = choices.missing.to_string();
                    let name = "Fights where hits may be missing".into();
                    boxes.push(line(name, !filters.missing, true, count, to));
                }
                column()
                    .w(dp(300.))
                    .child(
                        div()
                            .id("filter-weapons")
                            .max_h(dp(240.))
                            .overflow_y_scroll()
                            .children(each_weapon),
                    )
                    .children(each_save.map(|saves| column().child(separator()).child(saves)))
                    .child(separator())
                    .child(play("All play", false))
                    .child(play("Before failing", true))
                    .children((!boxes.is_empty()).then(separator))
                    .children(boxes)
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::fitting;

    #[test]
    fn filters_that_do_not_fit_leave_room_for_how_many_they_are() {
        // Two of 100, each with 8 after it.
        let fits = |room| fitting(&[100., 100.], room);
        assert_eq!(fits(216.), 2);
        // The first one needs 36 and 8 more for the number of the rest.
        assert_eq!(fits(215.), 1);
        assert_eq!(fits(152.), 1);
        assert_eq!(fits(151.), 0);
    }
}
