use super::*;

/// What names given to the acts of an enemy are kept under, the best one first.
pub(super) fn act_keys(game: Game, enemy: &veyveytool_inspector::Enemy) -> Vec<String> {
    let mut keys = vec![enemy.key()];
    keys.extend(veyveytool_core::acts::model_key(game, None, enemy.chr));
    keys.extend(enemy.names.iter().cloned());
    keys.push(enemy.model());
    keys
}

impl Desktop {
    /// "3000/3001" for an act of a battle script, loading it in the
    /// background the first time (used by the Target view's act list).
    pub(in crate::app) fn inspector_attacks(
        &mut self,
        battle_id: u32,
        act: u32,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let title = Title::DarkSoulsRemastered;
        self.ensure_catalog(title, cx);
        let chr = self.encounter_for_battle(title, battle_id)?;
        self.ensure_enemy(title, chr, cx);
        let Some(Load::Ready(data)) = self.inspector.enemies.data.get(&(title, chr)) else {
            return None;
        };
        let script = data.scripts.iter().find(|s| s.battle_id == battle_id)?;
        let act = script.acts.iter().find(|a| a.number == act)?;
        let mut ids: Vec<String> = Vec::new();
        for attack in act.attacks.iter().filter(|a| a.animation >= 1000) {
            let id = attack.animation.to_string();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Some(ids.join("/"))
    }

    /// Advance the shared playhead (timeline and 3D view), looping.
    pub(super) fn tick_playback(
        &mut self,
        title: Title,
        length: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((started, from)) = self.inspector.encounters[title].playback.playing {
            let t = from + started.elapsed().as_secs_f32();
            if t > length
                && let Some(next) = self.inspector.encounters[title]
                    .playback
                    .sequence
                    .pop_front()
            {
                if let Some(done) = self.inspector.encounters[title].playback.animation {
                    self.inspector.encounters[title].playback.chain.push(done);
                }
                self.inspector.encounters[title].playback.start(next);
                // The chart and the other panes show which attack it is.
                cx.notify();
                return;
            }
            self.inspector.encounters[title].playback.playhead = if t > length + 0.4 {
                self.inspector.encounters[title].playback.playing =
                    Some((std::time::Instant::now(), 0.));
                0.
            } else {
                t.min(length)
            };
            window.request_animation_frame();
        }
    }

    /// Act-name key of the selected enemy, as the Target view uses it.
    pub(super) fn act_key(&self, game: Game, data: &Arc<EnemyData>, battle_id: u32) -> String {
        if game == Game::DarkSouls1 {
            battle_id.to_string()
        } else {
            data.enemy.key()
        }
    }

    pub(in crate::app) fn inspector_act_keys(&self, game: Game, enemy: &str) -> Vec<String> {
        if game == Game::DarkSouls1 {
            return vec![enemy.into()];
        }
        let Some(title) = title_of(game) else {
            return vec![enemy.into()];
        };
        let aliases = |encounter: &veyveytool_inspector::Enemy| act_keys(game, encounter);
        if let Some(target) = self
            .snapshot
            .target
            .as_ref()
            .filter(|target| target.name.trim() == enemy)
            && let (Some(model), Some(think)) = (target.model, target.think_param)
            && let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title)
            && let Some(encounter) = catalog
                .enemies
                .iter()
                .find(|row| row.chr == model && row.think_param == Some(think))
        {
            return aliases(encounter);
        }
        if let Some(data) = self.current(title) {
            let keys = aliases(&data.enemy);
            if keys.iter().any(|key| key == enemy) {
                return keys;
            }
        }
        if let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) {
            let mut matches = catalog
                .enemies
                .iter()
                .map(aliases)
                .filter(|keys| keys.iter().any(|key| key == enemy));
            if let Some(keys) = matches.next()
                && matches.next().is_none()
            {
                return keys;
            }
        }
        vec![enemy.into()]
    }

    /// The name somebody gave the attack or an act that uses it.
    pub(super) fn attack_name(
        &self,
        title: Title,
        data: &Arc<EnemyData>,
        animation: u64,
    ) -> Option<String> {
        for (index, script) in data.scripts.iter().enumerate() {
            let scope = labels::scope(title, data, index, None);
            if let Some(name) = self
                .inspector
                .labels
                .book
                .name(&scope.key(veyveytool_labels::Kind::Attack, &animation.to_string()))
            {
                return Some(name.into());
            }
            let Some(game) = game_of(title) else {
                continue;
            };
            let key = self.act_key(game, data, script.battle_id);
            for act in &script.acts {
                if act
                    .attacks
                    .iter()
                    .any(|a| u64::from(a.animation) == animation)
                    && let Some(name) = self.act_name(game, &key, act.number)
                {
                    return Some(name.to_owned());
                }
            }
        }
        None
    }

    pub(super) fn attack_label(
        &self,
        title: Title,
        data: &Arc<EnemyData>,
        animation: u64,
    ) -> String {
        let words = self.attack_words(title, data, &[animation]);
        if words != format!("a{animation}") {
            return words;
        }
        let attack = data
            .scripts
            .iter()
            .flat_map(|script| &script.functions)
            .flat_map(|function| &function.attacks)
            .find(|attack| u64::from(attack.animation) == animation);
        match attack {
            Some(attack) if attack.goal.contains("Combo") => "Combo attack".into(),
            Some(_) => "Attack".into(),
            None if animation == 0 => "Idle".into(),
            None => "Animation".into(),
        }
    }

    /// The attacks of a chain in a few words: the name one was given, else
    /// how they hit, else the number.
    pub(super) fn attack_words(
        &self,
        title: Title,
        data: &Arc<EnemyData>,
        chain: &[u64],
    ) -> String {
        let Some(first) = chain.first() else {
            return String::new();
        };
        let hits = || chain.iter().filter_map(|id| data.blows.get(id)).flatten();
        let travels = self.inspector.enemies.travels.get(&(title, data.enemy.id));
        let travel = |id: Option<&u64>| {
            let travel = travels.zip(id).and_then(|(travels, id)| travels.get(id));
            travel.copied().unwrap_or_default()
        };
        self.attack_name(title, data, *first)
            .or_else(|| blows::describe(hits(), (travel(Some(first)), travel(chain.last()))))
            .unwrap_or_else(|| format!("a{first}"))
    }

    /// Where a step goes, once the model is loaded.
    pub(super) fn step_words(
        &self,
        title: Title,
        data: &EnemyData,
        animation: u32,
    ) -> Option<String> {
        let travels = self
            .inspector
            .enemies
            .travels
            .get(&(title, data.enemy.id))?;
        let travel = *travels.get(&u64::from(animation))?;
        blows::describe(&[], (travel, travel))
    }

    pub(super) fn behavior_line(
        &self,
        title: Title,
        script_index: usize,
        text: &str,
        attack: Option<u32>,
    ) -> String {
        let Some(data) = self.current(title) else {
            return text.into();
        };
        if let Some(animation) = attack {
            return self.attack_label(title, &data, u64::from(animation));
        }
        if let Some((number, rest)) = text.strip_prefix("Act ").and_then(|s| s.split_once(' '))
            && let Ok(act) = number.parse::<u32>()
            && let Some(game) = game_of(title)
        {
            let key = self.act_key(game, &data, data.scripts[script_index].battle_id);
            if let Some(name) = self.act_name(game, &key, act) {
                return format!("{name} · Act {act:02} {rest}");
            }
        }
        let scope = labels::scope(
            title,
            &data,
            script_index,
            self.inspector.encounters[title]
                .ai
                .function
                .or_else(|| data.scripts[script_index].activate()),
        );
        self.named_text(&scope, text)
    }

    pub(super) fn acts_view(
        &mut self,
        context: FeatureContext,
        source: ScriptRef<'_>,
        function_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let ScriptRef { title, data, .. } = source;
        let script = source.get();
        let key = self.act_key(context.game, data, script.battle_id);
        let mut view = row().p_2().gap_2().flex_wrap();
        for act in &script.acts {
            let number = act.number;
            if let Some(editor) = self.act_editor(context, &key, number, window, cx) {
                view = view.child(editor);
                continue;
            }
            let chain = act
                .attacks
                .first()
                .map(|attack| u64::from(attack.animation))
                .into_iter()
                .collect();
            view = view.child(
                self.act_tile(
                    title,
                    data,
                    tiles::Tile {
                        id: format!("act-list-{number}"),
                        look: tiles::Look::Picture,
                        label: format!("Act {number}"),
                        number: format!("Act {number}"),
                        since: None,
                        chance: None,
                        preview: act
                            .attacks
                            .iter()
                            .map(|attack| u64::from(attack.animation))
                            .collect(),
                        fallback: act_fallback(script, act),
                        ambiguous: true,
                        chain,
                        selected: act.function == function_index,
                        follows: false,
                        select: EncounterAction::Function(act.function),
                        name: Some((key.clone(), number)),
                        scale: 1.,
                    },
                    cx,
                ),
            );
        }
        if script.acts.is_empty() {
            view = view.child(muted("This script defines no ActNN functions."));
        }
        let scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-acts-{title:?}"))
            .or_default()
            .clone();
        div()
            .id(SharedString::from(format!("inspector-acts-{title:?}")))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .child(view)
            .into_any_element()
    }
}

/// What an act does when it has no preview to show: its first attack, else
/// the first goal it queues that reads as plain English.
fn act_fallback(script: &veyveytool_inspector::Script, act: &veyveytool_inspector::Act) -> String {
    use veyveytool_inspector::fight::{Step, human};
    if let Some(attack) = act.attacks.first() {
        return Step::from_goal(&attack.goal, Some(f64::from(attack.animation)), &[])
            .preview_label();
    }
    script.functions[act.function]
        .graph
        .blocks
        .iter()
        .flat_map(|block| &block.stmts)
        .filter(|stmt| stmt.text.contains(":AddSubGoal(") || stmt.text.contains(":AddTopGoal("))
        .find_map(|stmt| human::statement(&stmt.text, None, &Default::default()))
        .unwrap_or_else(|| "Wait".into())
}

#[cfg(test)]
mod tests {
    use super::act_fallback;
    use veyveytool_inspector::luadec::{Attack, Block, Exit, FunctionView, Graph, Stmt};
    use veyveytool_inspector::{Act, Script};

    #[test]
    fn act_fallback_prefers_an_attack_then_a_queued_goal() {
        let script = |text: &str| Script {
            battle_id: 1,
            binder: String::new(),
            file: String::new(),
            functions: vec![FunctionView {
                name: "Act01".into(),
                params: vec![],
                line: 0,
                depth: 1,
                attacks: vec![],
                graph: Graph {
                    blocks: vec![Block {
                        id: 0,
                        start: 0,
                        end: 0,
                        stmts: vec![Stmt {
                            text: text.into(),
                            attacks: vec![],
                        }],
                        exit: Exit::Return,
                    }],
                },
            }],
            acts: vec![],
            states: None,
            error: None,
        };
        let act = |attacks| Act {
            number: 1,
            function: 0,
            attacks,
        };
        let queued = "goal:AddSubGoal(GOAL_COMMON_SidewayMove, 3, TARGET_ENE_0, 1)";
        assert_ne!(act_fallback(&script(queued), &act(vec![])), "Wait");
        assert_eq!(act_fallback(&script("local x = 1"), &act(vec![])), "Wait");
        let attack = Attack {
            animation: 3021,
            goal: "GOAL_COMMON_AttackTunableSpin".into(),
        };
        assert_eq!(act_fallback(&script(queued), &act(vec![attack])), "Attack");
    }
}
