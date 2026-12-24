use super::*;

/// "battle script" for `224000_battle.lua`, "State script" for ezstate files.
fn script_label(file: &str) -> String {
    if file.ends_with(".esd") {
        return "State script".to_owned();
    }
    format!(
        "{} script",
        file.trim_end_matches(".lua")
            .split_once('_')
            .map(|(_, kind)| kind)
            .unwrap_or("battle")
    )
}

/// A helper's own name: the part after its module or goal prefix.
fn short_function_name(name: &str) -> &str {
    name.rsplit(['_', '.']).next().unwrap_or(name)
}

impl Desktop {
    pub(super) fn ai_view(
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
        if data.scripts.is_empty() {
            return column()
                .p_4()
                .gap_2()
                .child(card_title(data.enemy.label()))
                .children(data.notes.iter().map(|note| muted(note.clone())))
                .into_any_element();
        }
        let source = ScriptRef {
            title,
            data: &data,
            index: self.inspector.encounters[title]
                .ai
                .script
                .min(data.scripts.len() - 1),
        };
        let script = source.get();
        let function = self.inspector.encounters[title]
            .ai
            .function
            .filter(|f| *f < script.functions.len())
            .or_else(|| script.activate())
            .unwrap_or(0);
        let header = self.ai_header(source, cx);
        let nothing = script.functions.is_empty().then_some("No functions");
        if let Some(reason) = script.error.as_deref().or(nothing) {
            return column()
                .size_full()
                .child(header)
                .child(column().p_4().child(muted(reason.to_owned())))
                .into_any_element();
        }
        let mode = self.inspector.encounters[title].ai.mode;
        // Dark Souls II's ezstate AI has no acts to weigh: every mode but
        // the source shows its state flowchart.
        let states = source.is_state_machine();
        let functions = if states {
            self.state_group_bar(source, function, cx)
        } else {
            self.function_bar(source, function, cx)
        };
        let body = match mode {
            AiMode::Source => self.lua_view(source, Some(function), cx),
            AiMode::Lua => self.lua_view(source, None, cx),
            _ if states => column()
                .size_full()
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(self.flowchart(source, function, window, cx)),
                )
                .into_any_element(),
            AiMode::Raw | AiMode::Flow => self.flowchart(source, function, window, cx),
            AiMode::Fight => self.fight_view(context, source, cx),
            AiMode::Tree => self.tree_view(context, source, window, cx),
        };
        let acts = self.acts_view(context, source, function, window, cx);
        column()
            .size_full()
            .child(header)
            .children(self.label_editor(cx))
            .when(
                states || matches!(mode, AiMode::Flow | AiMode::Raw | AiMode::Source),
                |c| c.child(functions),
            )
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_w_0().h_full().child(body))
                    .when(
                        !states && !matches!(mode, AiMode::Lua | AiMode::Tree),
                        |r| {
                            r.child(
                                div()
                                    .w(dp(300.))
                                    .h_full()
                                    .flex_shrink_0()
                                    .border_l_1()
                                    .border_color(rgb(DIVIDER))
                                    .child(acts),
                            )
                        },
                    ),
            )
            .into_any_element()
    }

    fn ai_header(&self, source: ScriptRef<'_>, cx: &Context<Self>) -> Div {
        let ScriptRef { title, data, .. } = source;
        let script = source.get();
        let code = matches!(
            self.inspector.encounters[title].ai.mode,
            AiMode::Raw | AiMode::Source | AiMode::Lua
        );
        row()
            .flex_shrink_0()
            .gap_1()
            .p_2()
            .flex_wrap()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(
                label(
                    data.enemy
                        .names
                        .first()
                        .cloned()
                        .unwrap_or_else(|| data.enemy.model()),
                )
                .text_size(dp(13.)),
            )
            .child(if data.scripts.len() == 1 {
                label(script_label(&script.file))
                    .text_size(dp(12.))
                    .into_any_element()
            } else {
                let choices = data
                    .scripts
                    .iter()
                    .map(|s| format!("{} · {}", script_label(&s.file), s.file))
                    .collect();
                choice_menu(
                    Button::new("script-picker").label(script_label(&script.file)),
                    choices,
                    source.index,
                    (title, EncounterAction::Script),
                    cx,
                )
            })
            .child(muted(script.battle_id.to_string()).text_size(dp(10.)))
            .child(div().flex_1())
            .children(self.ai_mode_chips(title, cx))
            .when(code, |header| header.child(self.code_mode_chips(title, cx)))
            .child(names_menu(cx))
    }

    fn ai_mode_chips(&self, title: Title, cx: &Context<Self>) -> [Button; 4] {
        let current = self.inspector.encounters[title].ai.mode;
        [
            (
                AiMode::Fight,
                "At this position",
                "What it does where the player stands",
            ),
            (
                AiMode::Tree,
                "Behavior tree",
                "Phase, position and distance, then its attacks",
            ),
            (
                AiMode::Flow,
                "Function flow",
                "The selected function in plain English",
            ),
            (AiMode::Raw, "Code", "Technical views of the decompiled Lua"),
        ]
        .map(|(mode, text, tip)| {
            self.chip(
                format!("ai-mode-{mode:?}"),
                text,
                EncounterAction::AiMode(mode).of(title),
                current == mode
                    || (mode == AiMode::Raw && matches!(current, AiMode::Source | AiMode::Lua)),
                cx,
            )
            .tooltip(tip)
        })
    }

    fn code_mode_chips(&self, title: Title, cx: &Context<Self>) -> Div {
        const RAW_LUA: &str = "Whole script reconstructed from bytecode. Original comments and local names are unavailable; output may contain pseudo-Lua.";
        row().gap_1().children(
            [
                (AiMode::Raw, "Lua flowchart", "Decompiled function"),
                (AiMode::Source, "Pseudo-Lua", "Decompiled function"),
                (AiMode::Lua, "Raw Lua", RAW_LUA),
            ]
            .map(|(mode, text, tip)| {
                self.chip(
                    format!("code-mode-{mode:?}"),
                    text,
                    EncounterAction::AiMode(mode).of(title),
                    self.inspector.encounters[title].ai.mode == mode,
                    cx,
                )
                .xsmall()
                .tooltip(tip)
            }),
        )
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
            .border_color(rgb(DIVIDER));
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

    /// The state groups of a Dark Souls II script.
    fn state_group_bar(&self, source: ScriptRef<'_>, selected: usize, cx: &Context<Self>) -> Div {
        let choices: Vec<String> = source
            .get()
            .functions
            .iter()
            .enumerate()
            .map(|(i, function)| {
                let key = source
                    .scope(Some(i))
                    .key(veyveytool_labels::Kind::StateGroup, &function.name);
                let name = match self.inspector.labels.book.name(&key) {
                    Some(name) => name.to_owned(),
                    None => veyveytool_inspector::fight::human::esd_group(
                        function.name.trim_start_matches("StateGroup_"),
                    ),
                };
                format!("State group {name}")
            })
            .collect();
        row()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(choice_menu(
                Button::new("state-group-picker").label(choices[selected].clone()),
                choices,
                selected,
                (source.title, EncounterAction::Function),
                cx,
            ))
    }
}

/// `button` as a dropdown of numbered choices, each sending `action` for the game.
fn choice_menu(
    button: Button,
    choices: Vec<String>,
    selected: usize,
    (title, action): (Title, fn(usize) -> EncounterAction),
    cx: &Context<Desktop>,
) -> AnyElement {
    let desktop = cx.entity();
    button
        .small()
        .ghost()
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            for (i, name) in choices.iter().enumerate() {
                let desktop = desktop.clone();
                menu = menu.item(
                    PopupMenuItem::new(name.clone())
                        .checked(i == selected)
                        .on_click(move |_, window, cx| {
                            desktop.update(cx, |this, cx| {
                                this.inspector_action(action(i).of(title), window, cx);
                            })
                        }),
                );
            }
            menu
        })
        .into_any_element()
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
                "Export names…",
                Action::Inspector(InspectorAction::Label(labels::Edit::Export)),
            ))
            .item(Desktop::menu_action(
                &desktop,
                "Import names…",
                Action::Inspector(InspectorAction::Label(labels::Edit::Import)),
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::{script_label, short_function_name};

    #[test]
    fn scripts_are_labelled_by_kind() {
        assert_eq!(script_label("224000_battle.lua"), "battle script");
        assert_eq!(script_label("224000_logic.lua"), "logic script");
        assert_eq!(script_label("Gunda.lua"), "battle script");
        assert_eq!(script_label("ai_c5300.esd"), "State script");
    }

    #[test]
    fn function_names_lose_their_prefix() {
        assert_eq!(short_function_name("OnIf_224000"), "224000");
        assert_eq!(short_function_name("Goal.Update"), "Update");
        assert_eq!(short_function_name("Update"), "Update");
    }
}
