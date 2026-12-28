use super::decisions::Look;
use super::*;
use veyveytool_inspector::Script;

/// `224000_battle.lua` and `ai224000.esd` without what all of them have.
fn script_label(file: &str) -> String {
    if let Some(name) = file.strip_suffix(".esd") {
        return name.trim_start_matches("ai").to_owned();
    }
    let name = file.trim_end_matches(".lua");
    let name = name.trim_end_matches("_battle");
    name.trim_end_matches("_Battle").to_owned()
}

/// Its label, whose it is, and whether it only picks the mode of the fight.
fn script_name(script: &Script) -> String {
    let mut label = script_label(&script.file);
    if script.logic {
        label.push_str(" logic");
    }
    if let Some(variant) = script.variant {
        label.push_str(&format!(" · {variant}"));
    }
    label
}

/// The scripts a boss goes through, in the order they come: one for each
/// phase of Champion Gundyr, one for each weapon of Soul of Cinder.
struct Forms {
    word: &'static str,
    scripts: Vec<(usize, String)>,
}

/// Nothing unless the boss's own script only picks one of several others.
fn forms(data: &EnemyData) -> Option<Forms> {
    let router = data.scripts.first()?;
    if !router.acts.is_empty() {
        return None;
    }
    let mut picked: Vec<usize> = (data.goal_scripts.values().copied())
        .filter(|index| *index > 0 && !data.scripts[*index].acts.is_empty())
        .collect();
    picked.sort_unstable();
    picked.dedup();
    // It asks for the last one first, and starts with what is left.
    picked.reverse();
    let files = picked
        .iter()
        .map(|index| script_label(&data.scripts[*index].file));
    let (word, names) = form_names(&files.collect::<Vec<_>>());
    (picked.len() > 1).then(|| Forms {
        word,
        scripts: picked.into_iter().zip(names).collect(),
    })
}

/// What tells the forms apart, and what they are.
fn form_names(files: &[String]) -> (&'static str, Vec<String>) {
    let heats_up = |name: &String| name.ends_with("_HU") || name.ends_with("HeatUp");
    if let [first, second] = files
        && !heats_up(first)
        && heats_up(second)
    {
        return ("Phase", vec!["1".into(), "2".into()]);
    }
    let shared = |start: &str| files.iter().all(|name| name.starts_with(start));
    let starts = files.first().into_iter().flat_map(|name| {
        let ends = name.match_indices('_').map(|(at, _)| &name[..=at]);
        ends.filter(|start| shared(start))
    });
    let start = starts.map(str::len).max().unwrap_or_default();
    let words = |name: &String| {
        let mut out = String::new();
        let mut last = ' ';
        for c in name[start..].chars() {
            if c.is_ascii_uppercase() && last.is_ascii_lowercase() {
                out.push(' ');
                out.push(c.to_ascii_lowercase());
            } else {
                out.push(if c == '_' { ' ' } else { c });
            }
            last = c;
        }
        out
    };
    ("Form", files.iter().map(words).collect())
}

/// The form it starts in, if it has several.
pub(super) fn first_form(data: &EnemyData) -> Option<usize> {
    Some(forms(data)?.scripts.first()?.0)
}

/// Whether what is known of it are its attacks, not when it picks them: a
/// state machine that leaves that to the game.
fn fightless(data: &EnemyData) -> bool {
    let states = |script: &Script| script.states.is_some();
    data.scripts.iter().any(states) && !data.scripts.iter().any(Script::picks_in_states)
}

impl Desktop {
    /// The script the pane shows, if the enemy is loaded and has any.
    fn shown_script<'a>(&self, title: Title, data: &'a Arc<EnemyData>) -> Option<ScriptRef<'a>> {
        let last = data.scripts.len().checked_sub(1)?;
        let index = self.inspector.encounters[title].ai.script.min(last);
        Some(ScriptRef { title, data, index })
    }

    /// The script is beside the chart where there is one.
    fn shown_mode(&self, title: Title, data: &EnemyData) -> AiMode {
        match self.inspector.encounters[title].ai.mode {
            AiMode::Script if !fightless(data) => AiMode::Fight,
            mode => mode,
        }
    }

    pub(super) fn ai_view(
        &mut self,
        context: FeatureContext,
        title: Title,
        in_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.inspector.enemies.selected.contains_key(&title) {
            return self.enemies_view(title, window, cx);
        }
        let bar = (!in_tab).then(|| {
            self.encounter_bar(title, window, cx)
                .flex_none()
                .p_2()
                .border_b_1()
                .border_color(DIVIDER.rgb())
        });
        let body = self.ai_body(context, title, window, cx);
        column()
            .size_full()
            .children(bar)
            .children(self.label_editor(cx))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    fn ai_body(
        &mut self,
        context: FeatureContext,
        title: Title,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(placeholder) = self.placeholder(title) {
            return placeholder;
        }
        let Some(data) = self.current(title) else {
            return div().into_any_element();
        };
        let mode = self.shown_mode(title, &data);
        let shown = self.shown_script(title, &data);
        if mode == AiMode::Attacks || (mode == AiMode::Fight && fightless(&data)) {
            return self.attacks_grid(title, &data, cx);
        }
        let Some(source) = shown else {
            return column()
                .p_4()
                .gap_2()
                .child(card_title(data.enemy.label()))
                .children(data.notes.iter().map(|note| muted(note.clone())))
                .into_any_element();
        };
        let script = source.get();
        let nothing = script.functions.is_empty().then_some("No functions");
        if let Some(reason) = script.error.as_deref().or(nothing) {
            return column()
                .p_4()
                .child(muted(reason.to_owned()))
                .into_any_element();
        }
        if mode == AiMode::Script {
            return self.whole_script(source, cx);
        }
        let look = self.inspector.look;
        if look.is_by_place() {
            self.tree_view(context, source, window, cx)
        } else {
            self.decisions_view(context, source, look, window, cx)
        }
    }

    /// The boss, the phase of the fight and what to look at: the tab's toolbar
    /// or, elsewhere, the top of the pane.
    pub(in crate::app) fn encounter_bar(
        &mut self,
        title: Title,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let boss = self.boss_picker(title, window, cx);
        let bar = row().flex_1().min_w_0().gap_2().flex_wrap();
        let bar = if self.inspector.enemies.selected.contains_key(&title) {
            let all = EncounterAction::ShowAll.of(title);
            bar.child(
                self.button("all-enemies", "", Action::Inspector(all), true, cx)
                    .ghost()
                    .icon(icon("grid"))
                    .accessibility_label("All enemies")
                    .tooltip("All enemies"),
            )
        } else {
            bar
        };
        let bar = bar.child(boss);
        let bar = bar.children(self.same_fight(title, cx));
        let bar = bar.children(self.live_switch(title, cx));
        let Some(data) = self.current(title) else {
            return bar;
        };
        let mode = self.shown_mode(title, &data);
        let script = self.shown_script(title, &data);
        let fightless = fightless(&data);
        let states = script.is_some_and(ScriptRef::is_state_machine);
        let stats = self.met_acts(title, &data, cx).map(|met| {
            let focus = self.inspector.encounters[title].tree.focus;
            let act = focus.filter(|_| mode == AiMode::Fight);
            let link = Self::stats_link(&met, &data, act);
            self.icon_button("boss-stats", "bars", "Show in Boss stats", link, true, cx)
        });
        let places = self.inspector.look.is_by_place();
        let assume = script.filter(|_| mode == AiMode::Fight && !states && places);
        // They show a form for a script that only picks one.
        let script = match places && !states && mode == AiMode::Fight {
            true => script.and_then(|script| self.script_with_acts(script)),
            false => script,
        };
        let assume = assume
            .and(script)
            .and_then(|script| self.assume_menu(script, cx));
        let looks = (mode == AiMode::Fight).then(|| self.look_switch(title, states, cx));
        let picked = script.filter(|_| mode == AiMode::Fight);
        let chips = picked.and_then(|script| self.form_chips(script, cx));
        let bar = bar.children(looks).children(chips);
        bar.when(mode == AiMode::Fight && places, |bar| {
            bar.children(self.phase_chips(title, cx))
        })
        .children(assume)
        .child(div().flex_1())
        .children(stats)
        .children(
            script
                // The forms are all there is to choose from then.
                .filter(|_| mode != AiMode::Fight || !places || forms(&data).is_none())
                .filter(|_| data.scripts.len() > 1)
                .map(|script| script_menu(script, cx)),
        )
        .child(
            segments().children(
                [
                    (AiMode::Fight, "Fight"),
                    (AiMode::Attacks, "All attacks"),
                    (AiMode::Script, "Code"),
                ]
                .into_iter()
                .filter(|(shows, _)| match shows {
                    AiMode::Fight => !fightless,
                    AiMode::Attacks => true,
                    AiMode::Script => fightless,
                })
                .map(|(shows, text)| {
                    let selected = match shows {
                        AiMode::Attacks if fightless => {
                            matches!(mode, AiMode::Fight | AiMode::Attacks)
                        }
                        shows => mode == shows,
                    };
                    let action = EncounterAction::AiMode(shows).of(title);
                    self.chip(format!("ai-mode-{shows:?}"), text, action, selected, cx)
                }),
            ),
        )
    }

    /// The ways to show a fight.
    fn look_switch(&self, title: Title, states: bool, cx: &Context<Self>) -> Div {
        segments().children(Look::ALL.map(|(look, text)| {
            // The states of Dark Souls II aren't Lua.
            let text = if states && look == Look::Lua {
                "Code"
            } else {
                text
            };
            let action = EncounterAction::Look(look).of(title);
            let selected = look == self.inspector.look;
            self.chip(format!("look-{look:?}"), text, action, selected, cx)
        }))
    }

    /// Everyone in the boss's fight, to look at one after another.
    fn same_fight(&self, title: Title, cx: &Context<Self>) -> Option<AnyElement> {
        /// Letters that fit side by side. A trio with long names goes in a
        /// menu, like anything bigger.
        const SIDE_BY_SIDE: usize = 36;
        let selected = *self.inspector.enemies.selected.get(&title)?;
        let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
            return None;
        };
        let mut fight = catalog.same_fight(selected);
        if fight.is_empty() {
            return None;
        }
        fight.extend(catalog.encounter(selected));
        // The one on screen stands for all with its name and script.
        fight.sort_by_key(|enemy| (enemy.name(), &enemy.battle_ids, enemy.id != selected));
        fight.dedup_by_key(|enemy| (enemy.name(), &enemy.battle_ids));
        if fight.len() < 2 {
            return None;
        }
        let names = fight_names(&fight);
        let letters: usize = names.iter().map(|name| name.chars().count()).sum();
        let choices = names.into_iter().zip(&fight);
        let choices = choices.map(|(name, enemy)| (name, EncounterAction::Select(enemy.id)));
        let current = fight.iter().position(|enemy| enemy.id == selected)?;
        if fight.len() > 3 || letters > SIDE_BY_SIDE {
            let button = Button::new("same-fight").label(format!("{} in this fight", fight.len()));
            return Some(choice_menu(button, choices.collect(), current, title, cx));
        }
        let chips = choices.enumerate().map(|(index, (name, action))| {
            let id = format!("same-fight-{index}");
            self.chip(id, name, action.of(title), index == current, cx)
        });
        Some(segments().children(chips).into_any_element())
    }

    /// The forms of a boss with a script for each.
    fn form_chips(&self, shown: ScriptRef<'_>, cx: &Context<Self>) -> Option<Div> {
        let ScriptRef { title, data, index } = shown;
        let Forms { word, scripts } = forms(data)?;
        let chips = scripts.into_iter().map(|(script, name)| {
            let action = EncounterAction::Script(script).of(title);
            self.chip(format!("form-{script}"), name, action, script == index, cx)
        });
        let chips = segments().children(chips);
        Some(row().gap_2().child(muted(word)).child(chips))
    }

    /// The HP ranges the fight differs in, if there is more than one.
    fn phase_chips(&self, title: Title, cx: &Context<Self>) -> Option<Div> {
        let encounter = &self.inspector.encounters[title];
        let phases = tree::hp_phases(encounter.tree.cache.as_ref()?.1.as_ref()?);
        let hp = encounter.player.boss_hp;
        (phases.len() > 1).then(|| {
            let chips =
                segments().children(phases.into_iter().enumerate().map(|(index, phase)| {
                    let inside = (phase.hp_from + phase.hp_to) / 2.;
                    let label = phase.label();
                    self.chip(
                        format!("phase-{index}"),
                        label.strip_suffix(" HP").unwrap_or(&label).to_owned(),
                        EncounterAction::BossHp(inside).of(title),
                        phase.contains(hp) && !(phase.hp_from < 1. && index > 0 && hp >= 1.),
                        cx,
                    )
                }));
            row().gap_2().child(muted("HP")).child(chips)
        })
    }

    /// What a state group is called: its own name or its number.
    pub(super) fn state_group(&self, source: ScriptRef<'_>, index: usize, group: &str) -> String {
        let scope = source.scope(Some(index));
        let key = scope.key(veyveytool_labels::Kind::StateGroup, group);
        match self.inspector.labels.book.name(&key) {
            Some(name) => name.to_owned(),
            None => veyveytool_labels::group_name(group),
        }
    }
}

/// Their names, with the script for those that share one: Ornstein and what
/// he turns into are both called "Dragon Slayer Ornstein".
fn fight_names(fight: &[&veyveytool_inspector::Enemy]) -> Vec<String> {
    let name = |enemy: &veyveytool_inspector::Enemy| {
        let name = enemy.name();
        match name.split_once(',') {
            Some((short, _)) => short.to_owned(),
            None => name,
        }
    };
    let named = fight.iter().map(|enemy| {
        let own = name(enemy);
        let shared = fight.iter().filter(|other| name(other) == own).count() > 1;
        match enemy.battle_ids.first() {
            Some(script) if shared => format!("{own} {script}"),
            _ => own,
        }
    });
    named.collect()
}

/// Chips that belong together, one of them selected.
fn segments() -> Div {
    row()
        .flex_shrink_0()
        .gap_0p5()
        .p(dp(3.))
        .rounded_lg()
        .bg(SURFACE.rgb())
}

fn script_menu(source: ScriptRef<'_>, cx: &Context<Desktop>) -> AnyElement {
    let scripts = &source.data.scripts;
    let choices = scripts
        .iter()
        .enumerate()
        .map(|(index, script)| (script_name(script), EncounterAction::Script(index)))
        .collect();
    choice_menu(
        Button::new("script-picker").label(script_name(source.get())),
        choices,
        source.index,
        source.title,
        cx,
    )
}

/// `button` as a dropdown of choices, each sending its action for the game.
fn choice_menu(
    button: Button,
    choices: Vec<(String, EncounterAction)>,
    selected: usize,
    title: Title,
    cx: &Context<Desktop>,
) -> AnyElement {
    let choices = (choices.into_iter().enumerate())
        .map(|(index, (name, action))| {
            Choice::new(name, Action::Inspector(action.of(title))).checked(index == selected)
        })
        .collect();
    Desktop::choose_with(button.small().ghost(), Anchor::TopLeft, choices, cx)
}

#[cfg(test)]
mod tests {
    use super::{fight_names, form_names, script_label};

    #[test]
    fn forms_are_told_apart_by_what_they_do_not_share() {
        let names = |files: &[&str]| {
            let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
            form_names(&files)
        };
        assert_eq!(names(&["Gunda", "Gunda_HU"]).1, ["1", "2"]);
        let skeleton = ["SkeletonKingDefault", "SkeletonKingHeatUp"];
        assert_eq!(names(&skeleton), ("Phase", vec!["1".into(), "2".into()]));
        let cinder = [
            "LastBoss_LargeSword",
            "LastBoss_CurvedBlade",
            "LastBoss_Gwyn",
        ];
        let (word, cinder) = names(&cinder);
        assert_eq!(word, "Form");
        assert_eq!(cinder, ["Large sword", "Curved blade", "Gwyn"]);
    }

    #[test]
    fn those_that_share_a_name_in_a_fight_are_told_apart() {
        let enemy = |name: &str, script| veyveytool_inspector::Enemy {
            id: script,
            chr: 5270,
            npc_param: None,
            think_param: None,
            behavior_variation: None,
            names: vec![name.into()],
            alias: None,
            boss: true,
            battle_ids: vec![script],
        };
        let ornstein = enemy("Dragon Slayer Ornstein", 527000);
        let grown = enemy("Dragon Slayer Ornstein", 527100);
        let gwyn = enemy("Gwyn, Lord of Cinder", 537000);
        assert_eq!(
            fight_names(&[&ornstein, &grown, &gwyn]),
            [
                "Dragon Slayer Ornstein 527000",
                "Dragon Slayer Ornstein 527100",
                "Gwyn"
            ]
        );
    }

    #[test]
    fn scripts_are_labelled_by_kind() {
        assert_eq!(script_label("224000_battle.lua"), "224000");
        assert_eq!(script_label("224000_logic.lua"), "224000_logic");
        assert_eq!(script_label("LastBoss_Gwyn_battle.lua"), "LastBoss_Gwyn");
        assert_eq!(script_label("Gunda.lua"), "Gunda");
        assert_eq!(script_label("Skeleton_Battle.lua"), "Skeleton");
        assert_eq!(script_label("ai651010.esd"), "651010");
    }
}
