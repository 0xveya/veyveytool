//! The rules that fights are played under: choosing whose fights to show, and making
//! or changing a category.
use super::*;
use gpui::component::{checkbox::Checkbox, menu::PopupMenuItem, popover::Popover};
use veyveytool_core::fights::NORMAL;
use veyveytool_fights::{attempt::FailsOn, record::Category, rules::Rule};

/// The rules in rows of three.
const RULES: [Option<Rule>; 9] = [
    Some(Rule::NoRoll),
    Some(Rule::NoAow),
    Some(Rule::NoTalismans),
    Some(Rule::NoJump),
    Some(Rule::NoAux),
    None,
    Some(Rule::NoSprint),
    Some(Rule::NoBuffs),
    None,
];
/// How long the name of a category can be, in letters.
const LONGEST: usize = 40;

/// A category that is being made or changed.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct Draft {
    /// `None` for a new one.
    id: Option<i64>,
    name: String,
    fails_on: FailsOn,
    rules: Vec<Rule>,
}

impl Draft {
    fn new() -> Self {
        Self {
            id: None,
            name: String::new(),
            fails_on: FailsOn::Death,
            rules: Vec::new(),
        }
    }

    fn of(category: &Category) -> Self {
        Self {
            id: Some(category.id),
            name: category.name.clone(),
            fails_on: category.fails_on,
            rules: category.rules.clone(),
        }
    }

    /// What keeps it from being saved, empty while nothing is wrong but the name is
    /// still missing.
    fn problem(&self, categories: &[Category]) -> Option<&'static str> {
        let name = self.name.trim();
        let same = |one: &&Category| {
            Some(one.id) != self.id && one.name.to_lowercase() == name.to_lowercase()
        };
        match categories.iter().find(same) {
            Some(_) => Some("Another category has this name"),
            None if name.is_empty() => Some(""),
            None => None,
        }
    }
}

/// Changes to which categories are shown, and to the categories.
#[derive(Clone, Debug)]
pub(in crate::app) enum Change {
    Menu(bool),
    /// Shows only the fights of this one.
    Show(i64),
    /// Lets the reader choose several.
    Combine,
    /// Adds this one to those that are shown, or takes it away.
    Toggle(i64),
    /// Opens the card for a new one, or for one that there is.
    Draft(Option<i64>),
    FailsOn(FailsOn),
    Rule(Rule),
    Save,
    Cancel,
}

/// What a rule means, where its name doesn't say it.
fn about(rule: Rule) -> Option<&'static str> {
    match rule {
        Rule::NoRoll => Some("Backsteps are allowed"),
        Rule::NoSprint => Some("Nor running attacks"),
        Rule::NoAow => Some("Weapon skills, including Quickstep. Parrying is allowed."),
        Rule::NoAux => Some("No status effect may trigger on the boss"),
        Rule::NoBuffs => Some("Great Runes, consumables, greases, physick and buff spells"),
        Rule::NoJump | Rule::NoTalismans => None,
    }
}

/// What a fight did against the rules of its category, one text for each rule in
/// the order they were first broken: "Rolled at 0:12", "Jumped at 0:30 and 2 more".
pub(super) fn broken_names(book: &Book, entry: &Entry) -> Vec<String> {
    let broken = entry.broken(&book.rules(&[entry.category]));
    let mut firsts: Vec<(Rule, Ticks, usize)> = Vec::new();
    for (rule, at) in broken {
        match firsts.iter_mut().find(|(one, ..)| *one == rule) {
            Some((.., more)) => *more += 1,
            None => firsts.push((rule, at, 0)),
        }
    }
    let name = |(rule, at, more): (Rule, Ticks, usize)| {
        let first = format!("{} at {}", rule.broken(), clock(entry.played(at)));
        match more {
            0 => first,
            more => format!("{first} and {more} more"),
        }
    };
    firsts.into_iter().map(name).collect()
}

impl FightsState {
    /// Closes the card of a category without saving it, unless a menu is open
    /// above it. Says whether there was one.
    pub(in crate::app) fn drop_draft(&mut self) -> bool {
        !self.category_menu && self.draft.take().is_some()
    }

    /// The categories whose fights are shown, the one to record in first.
    pub(super) fn shown_categories(&self) -> Vec<i64> {
        let known = |id: &i64| {
            let book = self.book.as_ref();
            book.is_none_or(|book| book.categories.iter().any(|one| one.id == *id))
        };
        let shown: Vec<i64> = self.categories.iter().copied().filter(known).collect();
        match shown.is_empty() {
            true => vec![NORMAL],
            false => shown,
        }
    }

    pub(super) fn category_name(&self, id: i64) -> Option<&str> {
        let categories = &self.book.as_ref()?.categories;
        let category = categories.iter().find(|one| one.id == id)?;
        Some(&category.name)
    }

    /// What fights are or would be recorded in, unless that is the only thing shown.
    pub(super) fn other_category(&self, status: &veyveytool_core::fights::Status) -> Option<&str> {
        let shown = self.shown_categories();
        let recorded = match status.is_on() {
            true => status.category,
            false => shown[0],
        };
        let only = shown == [recorded];
        self.category_name(recorded).filter(|_| !only)
    }

    /// Whether each fight of the book is in one of the shown categories.
    pub(super) fn in_categories(&self, book: &Book) -> Vec<bool> {
        let shown = self.shown_categories();
        let entries = book.entries.iter();
        entries
            .map(|entry| shown.contains(&entry.category))
            .collect()
    }
}

impl Desktop {
    pub(super) fn change_category(
        &mut self,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.fights;
        match change {
            Change::Menu(open) => {
                state.category_menu = open;
                state.combining = open && state.shown_categories().len() > 1;
            }
            Change::Combine => state.combining = true,
            Change::Show(id) => {
                state.category_menu = false;
                self.show_categories(vec![id], cx);
            }
            Change::Toggle(id) => {
                let mut shown = state.shown_categories();
                match shown.iter().position(|one| *one == id) {
                    // One always stays.
                    Some(_) if shown.len() == 1 => {}
                    Some(place) => {
                        shown.remove(place);
                    }
                    None => shown.push(id),
                }
                self.show_categories(shown, cx);
            }
            Change::Draft(id) => {
                state.category_menu = false;
                let book = state.book.as_ref();
                let found = id.and_then(|id| {
                    let mut categories = book?.categories.iter();
                    categories.find(|one| one.id == id)
                });
                state.draft = Some(found.map_or_else(Draft::new, Draft::of));
                self.focus_field(Field::CategoryName, window, cx);
            }
            Change::FailsOn(fails_on) => {
                if let Some(draft) = &mut state.draft {
                    draft.fails_on = fails_on;
                }
            }
            Change::Rule(rule) => {
                if let Some(draft) = &mut state.draft {
                    match draft.rules.iter().position(|one| *one == rule) {
                        Some(place) => {
                            draft.rules.remove(place);
                        }
                        None => draft.rules.push(rule),
                    }
                }
            }
            Change::Cancel => {
                state.draft = None;
                window.focus(&self.ui.focus, cx);
            }
            Change::Save => {
                self.save_category(cx);
                if self.fights.saving_draft {
                    window.focus(&self.ui.focus, cx);
                }
            }
        }
    }

    /// Shows the fights of these categories. What is chosen about the attacks stays,
    /// so that they can be compared by switching back and forth.
    fn show_categories(&mut self, categories: Vec<i64>, cx: &mut Context<Self>) {
        let record_in = categories[0];
        let state = &mut self.fights;
        if !state.one_pane {
            // Another one can be the first of the list there.
            state.attack = state.attack().map(|attack| attack.act);
            state.single = state.single().map(|attack| attack.number);
            state.form = state.form().map(|list| list.param);
        }
        state.categories = categories;
        state.to_newest = true;
        state.tried = None;
        let shown = state.shown_categories();
        if state
            .shown()
            .is_some_and(|entry| !shown.contains(&entry.category))
        {
            state.opened = None;
        }
        if let Some(mock) = &mut self.mock {
            mock.fight_category = record_in;
        }
        self.keep_fights_view(cx);
    }

    fn save_category(&mut self, cx: &mut Context<Self>) {
        let (Some(draft), Some(book)) = (self.fights.draft.clone(), self.fights.book.clone())
        else {
            return;
        };
        if draft.problem(&book.categories).is_some() || self.fights.saving_draft {
            return;
        }
        self.fights.saving_draft = true;
        let invented = self.mock.is_some();
        cx.spawn(async move |this, cx| {
            let new = draft.id.is_none();
            let saved = cx.background_executor().spawn({
                let draft = draft.clone();
                async move {
                    // The first category can be made before the first fight.
                    let fights = match store(invented)? {
                        Some(fights) => fights,
                        None => veyveytool_storage::fights()?,
                    };
                    let name = draft.name.trim();
                    fights.save_category(draft.id, name, draft.fails_on, &draft.rules)
                }
            });
            let saved = saved.await;
            let _ = this.update(cx, |this, cx| {
                this.fights.saving_draft = false;
                match saved {
                    Ok(id) => {
                        if this.fights.draft.as_ref() == Some(&draft) {
                            this.fights.draft = None;
                        }
                        this.fights.edits += 1;
                        this.fights.made = new.then_some(id);
                    }
                    Err(error) => this.set_status(format!("Save the category: {error:#}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Shows a category that was just made, once it is in the book.
    pub(super) fn show_made_category(&mut self, cx: &mut Context<Self>) {
        let made = self.fights.made;
        if let Some(id) = made.filter(|id| self.fights.category_name(*id).is_some()) {
            self.fights.made = None;
            self.show_categories(vec![id], cx);
        }
    }

    /// Which categories the page is about.
    pub(in crate::app) fn fights_category_picker(
        &self,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let state = &self.fights;
        let book = state.book.clone()?;
        let shown = state.shown_categories();
        let names: Vec<&str> = shown
            .iter()
            .filter_map(|id| state.category_name(*id))
            .collect();
        let name = names.join(" + ");
        let combining = state.combining;
        let desktop = cx.entity();
        let toggle = desktop.clone();
        let button = Button::new("fights-category")
            .outline()
            .accessibility_label(format!("Category: {name}"))
            .max_w_full()
            .child(label(name).truncate())
            .dropdown_caret(true);
        let mut sizes: HashMap<i64, usize> = HashMap::new();
        for entry in &book.entries {
            *sizes.entry(entry.category).or_default() += 1;
        }
        Some(
            Popover::new("fights-categories")
                .trigger(button)
                .trigger_style(StyleRefinement::default().flex_shrink_1().min_w(dp(80.)))
                .open(state.category_menu)
                .on_open_change(move |open, window, cx| {
                    let change = Change::Menu(*open);
                    toggle.update(cx, |this, cx| {
                        this.action(Action::Fights(Edit::Category(change)), window, cx);
                    });
                })
                .p_1()
                .content(move |_, _, _| {
                    let change = |change: Change| {
                        let desktop = desktop.clone();
                        move |window: &mut Window, cx: &mut App| {
                            let action = Action::Fights(Edit::Category(change.clone()));
                            desktop.update(cx, |this, cx| this.action(action, window, cx));
                        }
                    };
                    let line = |id: SharedString, on: bool, name: String, count: Option<usize>| {
                        pop_line(id.clone(), name.clone())
                            .role(if combining {
                                Role::CheckBox
                            } else {
                                Role::RadioButton
                            })
                            .aria_selected(on)
                            .child(tick(on, combining))
                            .child(label(name).flex_1().truncate())
                            .children(count.map(|count| muted(count.to_string())))
                    };
                    let categories = book.categories.iter().map(|one| {
                        let id = SharedString::from(format!("category-{}", one.id));
                        let count = sizes.get(&one.id).copied().unwrap_or(0);
                        let choose = change(match combining {
                            true => Change::Toggle(one.id),
                            false => Change::Show(one.id),
                        });
                        line(id, shown.contains(&one.id), one.name.clone(), Some(count))
                            .on_click(move |_, window, cx| choose(window, cx))
                    });
                    let other = |id: &'static str, name: &'static str, what: Change| {
                        let choose = change(what);
                        pop_line(id.into(), name.into())
                            .role(Role::Button)
                            .child(div().w(dp(16.)).flex_shrink_0())
                            .child(name)
                            .on_click(move |_, window, cx| choose(window, cx))
                    };
                    let mut others = Vec::new();
                    if combining {
                        others.push(other("category-done", "Done", Change::Menu(false)));
                    } else {
                        if book.categories.len() > 1 {
                            others.push(other("category-combine", "Combine…", Change::Combine));
                        }
                        others.push(other("category-new", "New category…", Change::Draft(None)));
                        others.push(other(
                            "category-edit",
                            "Edit category…",
                            Change::Draft(Some(shown[0])),
                        ));
                    }
                    column()
                        .w(dp(240.))
                        .child(
                            div()
                                .id("fights-categories")
                                .max_h(dp(320.))
                                .overflow_y_scroll()
                                .children(categories.collect::<Vec<_>>()),
                        )
                        .child(div().h(px(1.)).mx_1().my_1().bg(BORDER.rgb()))
                        .children(others)
                }),
        )
    }

    /// What a category is, while it is made or changed.
    pub(in crate::app) fn fights_category_card(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let draft = self.fights.draft.clone()?;
        let book = self.fights.book.clone()?;
        let problem = draft.problem(&book.categories);
        let name = self.input(
            context,
            Field::CategoryName,
            draft.name.clone(),
            "Name",
            window,
            cx,
        );
        let edit = |change| Edit::Category(change);
        let fails_on = self.segments(
            "category-fails-on",
            [
                (
                    "Death",
                    draft.fails_on == FailsOn::Death,
                    edit(Change::FailsOn(FailsOn::Death)),
                ),
                (
                    "First hit",
                    draft.fails_on == FailsOn::Hit,
                    edit(Change::FailsOn(FailsOn::Hit)),
                ),
            ],
            cx,
        );
        let rule = |rule: Rule| {
            let box_ = Checkbox::new(rule.name())
                .label(rule.name())
                .checked(draft.rules.contains(&rule))
                .on_change(cx.listener(move |this, _, window, cx| {
                    let action = Action::Fights(Edit::Category(Change::Rule(rule)));
                    this.action(action, window, cx);
                }));
            match about(rule) {
                Some(about) => box_.tooltip(about),
                None => box_,
            }
        };
        let rules = RULES.chunks(3).map(|line| {
            let cells = line
                .iter()
                .map(|cell| div().w(dp(130.)).children(cell.map(rule)));
            row().children(cells.collect::<Vec<_>>())
        });
        let field = |name: &'static str| {
            row()
                .items_start()
                .gap_3()
                .child(muted(name).w(dp(64.)).pt(dp(2.)))
        };
        let act = |change| Action::Fights(edit(change));
        let empty = |id: i64| id != NORMAL && !book.category_sizes.contains_key(&id);
        let delete = draft.id.filter(|id| empty(*id)).map(|id| {
            let deletion = Deletion::Category {
                id,
                name: draft.name.clone(),
            };
            self.button(
                "category-delete",
                "Delete…",
                Action::Fights(Edit::Ask(deletion)),
                true,
                cx,
            )
            .small()
            .ghost()
        });
        let save = match draft.id {
            Some(_) => "Save",
            None => "Create",
        };
        Some(
            column()
                .flex_shrink_0()
                .w(dp(500.))
                .max_w_full()
                .p_3()
                .gap_3()
                .rounded_md()
                .bg(SURFACE.rgb())
                .child(
                    row()
                        .gap_3()
                        .child(muted("Name").w(dp(64.)))
                        .child(div().flex_1().child(name.small())),
                )
                .child(field("Fails on").child(fails_on))
                .child(field("Rules").child(column().gap_2().children(rules.collect::<Vec<_>>())))
                .child(
                    row()
                        .gap_2()
                        .children(delete)
                        .child(
                            label(problem.unwrap_or_default())
                                .flex_1()
                                .text_size(dp(12.))
                                .text_color(WARNING.rgb()),
                        )
                        .child(
                            self.button("category-cancel", "Cancel", act(Change::Cancel), true, cx)
                                .small()
                                .ghost(),
                        )
                        .child(
                            self.button(
                                "category-save",
                                save,
                                act(Change::Save),
                                problem.is_none(),
                                cx,
                            )
                            .small()
                            .primary(),
                        ),
                ),
        )
    }

    pub(in crate::app) fn category_typed(&mut self, name: &str) {
        if let Some(draft) = &mut self.fights.draft {
            draft.name = name.chars().take(LONGEST).collect();
        }
    }

    pub(in crate::app) fn category_draft_name(&self) -> String {
        let draft = self.fights.draft.as_ref();
        draft.map(|draft| draft.name.clone()).unwrap_or_default()
    }

    /// Moving a fight to each of the other categories.
    pub(super) fn category_moves(
        &self,
        entry: &Entry,
        desktop: &Entity<Self>,
    ) -> Vec<PopupMenuItem> {
        let Some(book) = &self.fights.book else {
            return Vec::new();
        };
        let others = book
            .categories
            .iter()
            .filter(|one| one.id != entry.category);
        let moves = others.map(|one| {
            let action = Action::Fights(Edit::Move(entry.id, one.id));
            Self::menu_action(desktop, one.name.clone(), action)
        });
        moves.collect()
    }
}

/// One line of a menu that can stay open.
pub(super) fn pop_line(id: SharedString, name: String) -> Stateful<Div> {
    row()
        .id(id)
        .aria_label(name)
        .w_full()
        .h(dp(28.))
        .flex_shrink_0()
        .px_2()
        .gap_2()
        .rounded(dp(4.))
        .cursor_pointer()
        .text_size(dp(13.))
        .hover(|s| s.bg(HOVER.rgb()))
}

/// Shows that something in a menu is chosen, in a box when several can be.
pub(super) fn tick(on: bool, boxed: bool) -> Div {
    div()
        .size(dp(16.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .when(boxed, |s| {
            s.rounded(dp(3.)).border_1().border_color(MUTED.rgb())
        })
        .children(on.then(|| icon("check").size(dp(if boxed { 12. } else { 16. }))))
}

#[cfg(test)]
mod tests {
    use super::{Category, Draft, FailsOn, RULES, Rule};

    #[test]
    fn every_rule_can_be_chosen() {
        let mut rules: Vec<Rule> = RULES.into_iter().flatten().collect();
        rules.sort_unstable();
        assert_eq!(rules, Rule::ALL);
    }

    #[test]
    fn a_category_needs_a_name_of_its_own() {
        let category = |id, name: &str| Category {
            id,
            key: id.to_string(),
            name: name.into(),
            fails_on: FailsOn::Death,
            rules: Vec::new(),
        };
        let all = [category(1, "Normal"), category(2, "No roll")];
        let named = |draft: Draft, name: &str| Draft {
            name: name.into(),
            ..draft
        };
        let is_fine = |draft: Draft| draft.problem(&all).is_none();
        assert!(!is_fine(named(Draft::new(), "  ")));
        assert!(!is_fine(named(Draft::new(), " no ROLL")));
        assert!(is_fine(named(Draft::new(), "No roll 2")));
        assert!(is_fine(Draft::of(&all[1])), "it can keep its name");
    }
}
