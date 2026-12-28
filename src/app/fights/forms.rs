//! Chooses whose attacks are listed, and from which part of the fights.
use super::*;
use gpui::component::menu::DropdownMenu as _;

/// About how wide the header of the pane is without the names of the bosses and
/// phases, how wide a letter of those is, and what a button has around its name.
/// The button that lists the strats is only there when there are any.
const REST: f32 = 200.;
const STRATS: f32 = 44.;
const LETTER: f32 = 6.8;
const AROUND: f32 = 18.;

/// Names without what only adds to them, and without the words that all of them begin
/// or end with. Names that are the same are counted.
fn short(names: &[String]) -> Vec<String> {
    let names: Vec<&str> = names
        .iter()
        .map(|name| {
            name.split_once(", ")
                .map_or(name.as_str(), |(name, _)| name)
        })
        .collect();
    let words: Vec<Vec<&str>> = names.iter().map(|name| name.split(' ').collect()).collect();
    let shortest = words.iter().map(Vec::len).min().unwrap_or(0);
    let before = (0..shortest)
        .take_while(|at| words.iter().all(|name| name[*at] == words[0][*at]))
        .count();
    let last = |name: &[&str], at: usize| name[name.len() - 1 - at].to_owned();
    let after = (0..shortest - before)
        .take_while(|at| {
            words
                .iter()
                .all(|name| last(name, *at) == last(&words[0], *at))
        })
        .count();
    let short: Vec<String> = if before + after < shortest {
        let own = words.iter().map(|name| &name[before..name.len() - after]);
        own.map(|name| name.join(" ")).collect()
    } else {
        names.into_iter().map(str::to_owned).collect()
    };
    let count = |name: &str, among: &[String]| among.iter().filter(|one| *one == name).count();
    let counted = short.iter().enumerate().map(|(place, name)| {
        if count(name, &short) == 1 {
            name.clone()
        } else {
            format!("{name} {}", count(name, &short[..=place]))
        }
    });
    counted.collect()
}

/// How wide buttons with these names are next to each other.
pub(super) fn width(choices: &[(String, bool, Edit)]) -> f32 {
    let one = |name: &str| name.chars().count() as f32 * LETTER + AROUND;
    choices.iter().map(|(name, ..)| one(name)).sum()
}

impl Desktop {
    /// The phases of the boss. Where it has another form in each, choosing one shows
    /// the attacks of that form.
    fn phase_choices(&self) -> Vec<(String, bool, Edit)> {
        let state = &self.fights;
        let Some(book) = state.book.as_ref().filter(|book| book.phases.len() > 1) else {
            return Vec::new();
        };
        let names = book.phases.iter().cloned();
        if let Some(forms) = book.phase_forms() {
            let shown = state.form().map(|list| list.param);
            let choices = names.zip(forms);
            let choices = choices.map(|(name, form)| (name, Some(form) == shown, Edit::Form(form)));
            return choices.collect();
        }
        let choice = |name, phase| (name, state.phase == phase, Edit::Phase(phase));
        let each = names.enumerate();
        let each = each.map(|(phase, name)| choice(name, Some(phase)));
        [choice("All".into(), None)]
            .into_iter()
            .chain(each)
            .collect()
    }

    /// How wide everything that switches between bosses and phases can be.
    fn switch_room(&self, cx: &Context<Self>) -> f32 {
        let bounds = self.ui.bounds.get("fights-attacks");
        let room = bounds.map_or(0., |bounds| scale::units(bounds.get().size.width));
        room - REST - self.strats_button(cx).map_or(0., |_| STRATS)
    }

    /// Switches between the phases of the boss.
    pub(super) fn phase_switch(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let choices = self.phase_choices();
        if choices.is_empty() {
            return None;
        }
        Some(if width(&choices) <= self.switch_room(cx) {
            self.segments("fights-phase", choices, cx)
                .into_any_element()
        } else {
            self.choice_menu("fights-phase", "Phase", choices, cx)
        })
    }

    /// What the bosses of one fight are called, or the forms that phases don't tell
    /// apart, by their NPC parameters.
    pub(super) fn boss_names(&self) -> Vec<(u32, String)> {
        let state = &self.fights;
        if (state.book.as_ref()).is_some_and(|book| book.phase_forms().is_some()) {
            return Vec::new();
        }
        let lists = state.lists.as_deref().map_or(&[][..], Vec::as_slice);
        // The lists themselves are sorted by hits, which changes with every filter.
        let mut forms: Vec<(u32, String)> = lists
            .iter()
            .map(|list| {
                let name = list.form.name.clone();
                let name = name.unwrap_or_else(|| format!("Form {}", list.param));
                (list.param, name)
            })
            .collect();
        forms.sort_by_key(|(param, _)| *param);
        let (params, names): (Vec<u32>, Vec<String>) = forms.into_iter().unzip();
        params.into_iter().zip(short(&names)).collect()
    }

    /// Switches between those bosses or forms.
    pub(super) fn form_switch(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let forms = self.boss_names();
        let shown = self.fights.form().filter(|_| forms.len() > 1)?.param;
        let choices = forms
            .into_iter()
            .map(|(param, name)| (name, param == shown, Edit::Form(param)));
        let choices: Vec<(String, bool, Edit)> = choices.collect();
        let room = self.switch_room(cx);
        // Phases take what they need first, or as much as the widest of them.
        let phases = self.phase_choices();
        let room = match width(&phases) {
            all if all <= room => room - all,
            _ => room - phases.chunks(1).map(width).fold(0., f32::max),
        };
        Some(if width(&choices) <= room {
            self.segments("fights-form", choices, cx).into_any_element()
        } else {
            let menu = self.choice_menu("fights-form", "Boss", choices, cx);
            let menu = div().min_w_0().max_w(dp(room.max(60.))).child(menu);
            menu.into_any_element()
        })
    }

    /// Chooses whether attacks count that a boss did while others were alive.
    pub(super) fn company_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let state = &self.fights;
        let book = state.book.as_ref()?;
        if book.together < 2 || book.phase_forms().is_some() {
            return None;
        }
        let together = match book.together {
            2 => "Both alive",
            _ => "Others alive",
        };
        let choices = [
            ("Any time", Company::Any),
            (together, Company::Together),
            ("Alone", Company::Alone),
        ];
        let choices = choices.map(|(name, company)| {
            let on = state.company == company;
            (name.to_owned(), on, Edit::Company(company))
        });
        Some(self.choice_menu("fights-company", "Attacks", choices, cx))
    }

    /// A menu that is called like what was chosen in it.
    pub(super) fn choice_menu(
        &self,
        id: &'static str,
        what: &str,
        choices: impl IntoIterator<Item = (String, bool, Edit)>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let choices: Vec<(String, bool, Edit)> = choices.into_iter().collect();
        let current = choices.iter().find(|(_, on, _)| *on);
        let current = current.map_or(String::new(), |(name, ..)| name.clone());
        let desktop = cx.entity();
        Button::new(id)
            .ghost()
            .xsmall()
            .label(current.clone())
            .accessibility_label(format!("{what}: {current}"))
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                choices.iter().fold(menu, |menu, (name, on, edit)| {
                    let action = Action::Fights(edit.clone());
                    menu.item(Desktop::menu_action(&desktop, name.clone(), action).checked(*on))
                })
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn bosses_are_told_apart_by_what_their_names_do_not_share() {
        let shorter = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(ToString::to_string).collect();
            short(&names).join(", ")
        };
        assert_eq!(
            shorter(&["Godskin Noble", "Godskin Apostle"]),
            "Noble, Apostle"
        );
        assert_eq!(
            shorter(&["Morgott, the Omen King", "Margit, the Fell Omen"]),
            "Morgott, Margit"
        );
        assert_eq!(
            shorter(&["Valiant Gargoyle", "Valiant Gargoyle"]),
            "Valiant Gargoyle 1, Valiant Gargoyle 2"
        );
        // Nothing would be left of the shorter one.
        assert_eq!(
            shorter(&["Crystalian", "Crystalian Spear"]),
            "Crystalian, Crystalian Spear"
        );
    }
}
