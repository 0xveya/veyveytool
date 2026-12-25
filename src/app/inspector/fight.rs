//! What the boss's battle script does, read by `veyveytool-fight`: the script
//! that picks its acts, the situation it is asked about, and what it is told
//! to assume.
use super::*;
use gpui::component::menu::PopupMenu;
use veyveytool_inspector::Situation;
use veyveytool_inspector::fight::human;

/// Parsed fights by script.
#[derive(Default)]
pub(super) struct State {
    scripts: HashMap<String, Arc<veyveytool_inspector::Fight>>,
}

pub(super) fn percent(p: f64) -> String {
    let v = p * 100.0;
    if v > 0.0 && v < 1.0 {
        "<1%".into()
    } else {
        format!("{:.0}%", v.round())
    }
}

fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(letters).collect()
}

/// AI memory goes through the values scripts compare it with.
fn next_memory_value(current: f64) -> f64 {
    if current >= 2.0 { 0.0 } else { current + 1.0 }
}

impl Desktop {
    pub(super) fn fight_for(&mut self, script: ScriptRef<'_>) -> Arc<veyveytool_inspector::Fight> {
        let key = self.inspector.source_key(script);
        self.inspector
            .fights
            .scripts
            .entry(key)
            .or_insert_with(|| Arc::new(veyveytool_inspector::Fight::new(&script.get().functions)))
            .clone()
    }

    /// The script that picks acts. Battle entry scripts often only hand off to
    /// a sub-goal script (DS3's 511000_battle -> Gunda_battle): then the first
    /// one with acts.
    pub(super) fn script_with_acts<'a>(&mut self, script: ScriptRef<'a>) -> Option<ScriptRef<'a>> {
        std::iter::once(script.index)
            .chain(0..script.data.scripts.len())
            .map(|index| script.at(index))
            .find(|script| self.fight_for(*script).has_activate())
    }

    pub(super) fn situation(&self, title: Title) -> Situation {
        let effects = self.current(title).map(|data| data.effects.clone());
        Situation {
            effects: effects.into_iter().flatten().collect(),
            distance: self.inspector.encounters[title].player.distance,
            angle: self.inspector.encounters[title].player.angle,
            hp: self.inspector.encounters[title].player.boss_hp,
            numbers: self.inspector.encounters[title].player.memory.clone(),
            flags: self.inspector.encounters[title].player.flags.clone(),
            ..Situation::default()
        }
    }

    /// Conditions the AI checks that the tool can't read, and its memory, to
    /// set by hand. `None` when it checks nothing of the kind.
    pub(super) fn assume_menu(
        &mut self,
        script: ScriptRef<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let title = script.title;
        let encounter = &self.inspector.encounters[title];
        let tree = (encounter.tree.cache.as_ref()).and_then(|(_, tree)| tree.clone());
        let player = &encounter.player;
        let mut assumptions = tree
            .as_ref()
            .map(|tree| tree.assumptions.clone())
            .unwrap_or_default();
        // What was assumed stays here to take back, asked or not.
        for (raw, on) in &player.flags {
            assumptions.entry(raw.clone()).or_insert(*on);
        }
        let by_hand = player.flags.values().filter(|on| **on).count()
            + player.memory.values().filter(|value| **value != 0.).count();
        let changed = !player.flags.is_empty() || by_hand > 0;
        let memory = self.fight_for(script).memory_reads();
        if assumptions.is_empty() && memory.is_empty() {
            return None;
        }
        let scope = script.act_scope();
        // Scripts ask some things in several ways, such as whether you are down.
        let mut questions: Vec<(String, bool, Vec<String>)> = Vec::new();
        for (raw, on) in assumptions {
            let text = self.named_text(&scope, &human::question(&raw));
            // An effect it always has says nothing about an attack.
            let always = on
                && !self.inspector.encounters[title]
                    .player
                    .flags
                    .contains_key(&raw);
            let named = (tree.as_ref())
                .filter(|_| !always)
                .and_then(|tree| tree::after_attack(&text, tree));
            let text = capitalized(&named.unwrap_or(text));
            match questions.iter_mut().find(|(told, ..)| *told == text) {
                Some((_, any, asked)) => {
                    *any |= on;
                    asked.push(raw);
                }
                None => questions.push((text, on, vec![raw])),
            }
        }
        let questions = questions
            .into_iter()
            .map(|(text, on, asked)| (text, on, EncounterAction::Flags(asked, !on)));
        let player = &self.inspector.encounters[title].player;
        let remembered = memory.into_iter().map(|index| {
            let value = player.memory.get(&index).copied().unwrap_or(0.0);
            let text = self.named_text(&scope, &format!("#{index} = {value}"));
            let next = EncounterAction::Memory(index, next_memory_value(value));
            (format!("Memory {text}"), value != 0.0, next)
        });
        let choices: Vec<_> = questions.chain(remembered).collect();
        let desktop = cx.entity();
        let menu = move |mut menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            for (text, on, action) in &choices {
                let action = Action::Inspector(action.clone().of(title));
                menu = menu.item(Self::menu_action(&desktop, text.clone(), action).checked(*on));
            }
            menu.scrollable(true)
        };
        let button = Button::new("assume")
            .label(match by_hand {
                0 => "Assume".to_owned(),
                set => format!("Assume · {set}"),
            })
            .small()
            .ghost()
            .dropdown_caret(true)
            .dropdown_menu(menu);
        let clear = Button::new("assume-nothing")
            .icon(icon("close"))
            .tooltip("Assume nothing")
            .xsmall()
            .ghost()
            .on_click(cx.listener(move |this, _, window, cx| {
                let action = Action::Inspector(EncounterAction::AssumeNothing.of(title));
                this.action(action, window, cx);
            }));
        let menu = row().child(button).when(changed, |menu| menu.child(clear));
        Some(menu.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{next_memory_value, percent};

    #[test]
    fn memory_goes_around_the_values_scripts_use() {
        assert_eq!(next_memory_value(0.0), 1.0);
        assert_eq!(next_memory_value(2.0), 0.0);
    }

    #[test]
    fn percent_formats_tiny_and_rounded_probabilities() {
        assert_eq!(percent(0.0), "0%");
        assert_eq!(percent(0.004), "<1%");
        assert_eq!(percent(0.336), "34%");
        assert_eq!(percent(1.0), "100%");
    }
}
