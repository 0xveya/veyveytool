use super::decisions::Look;
use super::*;
use veyveytool_inspector::Script;

/// "battle script" for `224000_battle.lua`, "State script" for ezstate files.
fn script_label(file: &str) -> String {
    if file.ends_with(".esd") {
        return "State script".to_owned();
    }
    let name = file.trim_end_matches(".lua");
    name.trim_end_matches("_battle").to_owned()
}

/// A helper's own name: the part after its module or goal prefix.
fn short_function_name(name: &str) -> &str {
    name.rsplit(['_', '.']).next().unwrap_or(name)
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
        let mode = self.inspector.encounters[title].ai.mode;
        let shown = self.shown_script(title, &data);
        let states = shown.is_some_and(ScriptRef::is_state_machine);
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
        let function = self.inspector.encounters[title]
            .ai
            .function
            .filter(|f| *f < script.functions.len())
            .or_else(|| script.activate())
            .unwrap_or(0);
        if mode == AiMode::Fight {
            let look = self.inspector.look;
            return if look == Look::Places {
                self.tree_view(context, source, window, cx)
            } else {
                self.decisions_view(context, source, look, window, cx)
            };
        }
        let functions = if states {
            self.state_group_bar(source, function, cx)
        } else {
            self.function_bar(source, function, cx)
        };
        let body = match mode {
            AiMode::Source => self.lua_view(source, Some(function), cx),
            AiMode::Lua => self.lua_view(source, None, cx),
            _ => self.flowchart(source, function, window, cx),
        };
        let acts = (!states && mode != AiMode::Lua)
            .then(|| self.acts_view(context, source, function, window, cx));
        column()
            .size_full()
            .child(self.script_bar(source, cx))
            .when(mode != AiMode::Lua, |c| c.child(functions))
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_w_0().h_full().child(body))
                    .children(acts.map(|acts| {
                        div()
                            .w(dp(260.))
                            .h_full()
                            .flex_shrink_0()
                            .border_l_1()
                            .border_color(DIVIDER.rgb())
                            .child(acts)
                    })),
            )
            .into_any_element()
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
        let mode = self.inspector.encounters[title].ai.mode;
        let script = self.shown_script(title, &data);
        let fightless = fightless(&data);
        let states = script.is_some_and(ScriptRef::is_state_machine);
        let stats = self.met_acts(title, &data, cx).map(|met| {
            let ai = &self.inspector.encounters[title].ai;
            let act = match mode {
                AiMode::Fight => self.inspector.encounters[title].tree.focus,
                AiMode::Attacks => None,
                _ => script.and_then(|script| {
                    let mut acts = script.get().acts.iter();
                    let chosen = acts.find(|act| Some(act.function) == ai.function)?;
                    Some(chosen.number)
                }),
            };
            let link = Self::stats_link(&met, &data, act);
            self.icon_button("boss-stats", "bars", "Show in Boss stats", link, true, cx)
        });
        let places = self.inspector.look == Look::Places;
        let assume = script.filter(|_| mode == AiMode::Fight && !states && places);
        // Places shows a form for a script that only picks one.
        let script = match places && !states && mode == AiMode::Fight {
            true => script.and_then(|script| self.script_with_acts(script)),
            false => script,
        };
        let assume = assume
            .and(script)
            .and_then(|script| self.assume_menu(script, cx));
        let looks = (mode == AiMode::Fight).then(|| self.look_switch(title, states, cx));
        let bar = bar.children(looks);
        bar.when(mode == AiMode::Fight && places, |bar| {
            bar.children(self.phase_chips(title, cx))
        })
        .children(assume)
        .child(div().flex_1())
        .children(stats)
        .children(
            script
                .filter(|_| data.scripts.len() > 1)
                .map(|script| script_menu(script, cx)),
        )
        .child(
            segments().children(
                [
                    (AiMode::Fight, "Fight"),
                    (AiMode::Attacks, "All attacks"),
                    (AiMode::Flow, "Script"),
                ]
                .into_iter()
                .filter(|(shows, _)| !(fightless && *shows == AiMode::Fight))
                .map(|(shows, text)| {
                    let selected = match shows {
                        AiMode::Attacks if fightless => {
                            matches!(mode, AiMode::Fight | AiMode::Attacks)
                        }
                        AiMode::Flow => !matches!(mode, AiMode::Fight | AiMode::Attacks),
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

    /// The ways to read the script, and the names given to what is in it.
    fn script_bar(&self, source: ScriptRef<'_>, cx: &Context<Self>) -> Div {
        const RAW_LUA: &str = "Whole script reconstructed from bytecode. Original comments and local names are unavailable; output may contain pseudo-Lua.";
        let title = source.title;
        let current = self.inspector.encounters[title].ai.mode;
        row()
            .flex_shrink_0()
            .gap_1()
            .px_2()
            .py_1()
            .children(
                [
                    (
                        AiMode::Flow,
                        "Plain words",
                        "The selected function in plain English",
                    ),
                    (AiMode::Raw, "Lua flowchart", "Decompiled function"),
                    (AiMode::Source, "Pseudo-Lua", "Decompiled function"),
                    (AiMode::Lua, "Raw Lua", RAW_LUA),
                ]
                .map(|(mode, text, tip)| {
                    let action = EncounterAction::AiMode(mode).of(title);
                    self.chip(
                        format!("code-mode-{mode:?}"),
                        text,
                        action,
                        current == mode,
                        cx,
                    )
                    .xsmall()
                    .tooltip(tip)
                }),
            )
            .child(div().flex_1())
            .child(muted(source.get().file.clone()).text_size(dp(11.)))
            .child(names_menu(cx))
    }

    /// The script's helper functions; its acts are in the list beside.
    fn function_bar(&self, source: ScriptRef<'_>, selected: usize, cx: &Context<Self>) -> Div {
        let script = source.get();
        let mut bar = row()
            .flex_shrink_0()
            .gap_1()
            .px_2()
            .py_1()
            .flex_wrap()
            .border_b_1()
            .border_color(DIVIDER.rgb());
        for (i, function) in script.functions.iter().enumerate() {
            if function.depth == 0 || script.acts.iter().any(|act| act.function == i) {
                continue;
            }
            let scope = source.scope(Some(i));
            let name = self
                .inspector
                .labels
                .book
                .name(&scope.key(veyveytool_labels::Kind::Function, &function.name))
                .unwrap_or_else(|| short_function_name(&function.name));
            let text = if function.attacks.is_empty() {
                name.to_owned()
            } else {
                format!("{name} · {}", function.attacks.len())
            };
            bar = bar.child(
                self.chip(
                    format!("fn-{i}"),
                    text,
                    EncounterAction::Function(i).of(source.title),
                    i == selected,
                    cx,
                )
                .tooltip(function.name.clone())
                .context_menu(self.symbol_menu(
                    scope,
                    format!("{}()", function.name),
                    cx,
                )),
            );
        }
        bar
    }

    /// What a state group is called: its own name or its number.
    pub(super) fn state_group(&self, source: ScriptRef<'_>, index: usize, group: &str) -> String {
        let scope = source.scope(Some(index));
        let key = scope.key(veyveytool_labels::Kind::StateGroup, group);
        match self.inspector.labels.book.name(&key) {
            Some(name) => name.to_owned(),
            None => veyveytool_inspector::fight::human::esd_group(
                group.trim_start_matches("StateGroup_"),
            ),
        }
    }

    /// The state groups of a Dark Souls II script.
    fn state_group_bar(&self, source: ScriptRef<'_>, selected: usize, cx: &Context<Self>) -> Div {
        let choices: Vec<String> = source
            .get()
            .functions
            .iter()
            .enumerate()
            .map(|(i, function)| {
                let name = self.state_group(source, i, &function.name);
                format!("State group {name}")
            })
            .collect();
        row()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(DIVIDER.rgb())
            .child(choice_menu(
                Button::new("state-group-picker").label(choices[selected].clone()),
                (choices.into_iter().enumerate())
                    .map(|(index, name)| (name, EncounterAction::Function(index)))
                    .collect(),
                selected,
                source.title,
                cx,
            ))
    }
}

/// Chips that belong together, one of them selected.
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
        .map(|(index, script)| (script_label(&script.file), EncounterAction::Script(index)))
        .collect();
    choice_menu(
        Button::new("script-picker").label(script_label(&source.get().file)),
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

fn names_menu(cx: &Context<Desktop>) -> impl IntoElement {
    let desktop = cx.entity();
    Button::new("symbol-names-menu")
        .ghost()
        .xsmall()
        .label("Names")
        .dropdown_caret(true)
        .dropdown_menu(move |menu, _, _| {
            menu.item(Desktop::menu_action(
                &desktop,
                "Export names",
                Action::Inspector(InspectorAction::Label(labels::Edit::Export)),
            ))
            .item(Desktop::menu_action(
                &desktop,
                "Import names",
                Action::Inspector(InspectorAction::Label(labels::Edit::Import)),
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::{fight_names, script_label, short_function_name};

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
        assert_eq!(script_label("ai_c5300.esd"), "State script");
    }

    #[test]
    fn function_names_lose_their_prefix() {
        assert_eq!(short_function_name("OnIf_224000"), "224000");
        assert_eq!(short_function_name("Goal.Update"), "Update");
        assert_eq!(short_function_name("Update"), "Update");
    }
}
