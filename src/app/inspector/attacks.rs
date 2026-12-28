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

    /// What a name given to an attack of an enemy is kept under: each script of it that uses
    /// the attack, or all of them when none does, as with what the game itself begins.
    pub(super) fn attack_keys(
        &self,
        title: Title,
        data: &Arc<EnemyData>,
        animation: u32,
    ) -> Vec<veyveytool_labels::Key> {
        let uses = |script: &veyveytool_inspector::Script| {
            let mut attacks = script.functions.iter().flat_map(|one| &one.attacks);
            attacks.any(|attack| attack.animation == animation)
        };
        let any = data.scripts.iter().any(uses);
        let scripts = data.scripts.iter().enumerate();
        let scripts = scripts.filter(|(_, script)| !any || uses(script));
        scripts
            .map(|(place, _)| {
                let scope = labels::scope(title, data, place, None);
                scope.key(veyveytool_labels::Kind::Attack, &animation.to_string())
            })
            .collect()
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
        if let Some(name) = self.attack_name(title, data, animation) {
            return name;
        }
        let attack = data
            .scripts
            .iter()
            .flat_map(|script| &script.functions)
            .flat_map(|function| &function.attacks)
            .find(|attack| u64::from(attack.animation) == animation);
        match attack {
            Some(attack) => attack.goal.trim_start_matches("GOAL_COMMON_").to_owned(),
            None if animation == 0 => "Idle".into(),
            None => "Animation".into(),
        }
    }

    /// The attacks of a chain: the name one was given, else their numbers.
    pub(super) fn attack_words(
        &self,
        title: Title,
        data: &Arc<EnemyData>,
        chain: &[u64],
    ) -> String {
        self.attack_words_as(title, data, chain, u64::to_string)
    }

    /// The same with `number` for what an attack without a name is called.
    pub(super) fn attack_words_as(
        &self,
        title: Title,
        data: &Arc<EnemyData>,
        chain: &[u64],
        number: impl Fn(&u64) -> String,
    ) -> String {
        /// More than these are only counted.
        const SHOWN: usize = 3;
        let first = chain.first().copied();
        let name = first.and_then(|first| self.attack_name(title, data, first));
        name.unwrap_or_else(|| {
            let numbers = chain.iter().take(SHOWN).map(number);
            let mut text = numbers.collect::<Vec<_>>().join(" → ");
            if let Some(more) = chain.len().checked_sub(SHOWN).filter(|more| *more > 0) {
                text.push_str(&format!(" +{more}"));
            }
            text
        })
    }
}
