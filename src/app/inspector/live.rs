//! Follows the enemy you target in the game: the page shows its fight, puts
//! you where you stand and marks what it does.
use super::*;
use veyveytool_core::ds1_practice::{Action as Practice, Preference};
use veyveytool_core::target::{Effect, Target, repeats};
use veyveytool_inspector::Enemy;
use veyveytool_inspector::fight::{Step, Tree};

/// What the enemy you target does in its fight.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Now {
    /// The act it picked last.
    pub(super) act: Option<u32>,
    /// Whether it still does it.
    pub(super) running: bool,
    /// Which of the tree's states it is in, where that is known.
    state: Option<usize>,
}

/// The enemy of a catalog that `target` is, `selected` if it could be more
/// than one.
fn who(enemies: &[Enemy], selected: Option<u32>, target: &Target) -> Option<u32> {
    let model = target.model?;
    let same_model = || enemies.iter().filter(|enemy| enemy.chr == model);
    let think = target.think_param;
    let same = |enemy: &&Enemy| think.is_some() && enemy.think_param == think;
    let exact: Vec<&Enemy> = same_model().filter(same).collect();
    let found = if exact.is_empty() {
        same_model().collect()
    } else {
        exact
    };
    let selected = found.iter().find(|enemy| Some(enemy.id) == selected);
    let boss = || found.iter().find(|enemy| enemy.boss);
    let enemy = selected.or_else(boss).or_else(|| found.first())?;
    Some(enemy.id)
}

/// The special effect a question asks about, if it is one on itself.
fn own_effect(question: &str) -> Option<u32> {
    let rest = question.strip_prefix("HasSpecialEffectId(TARGET_SELF,")?;
    rest.strip_suffix(')')?.trim().parse().ok()
}

/// The state its special effects put it in: the one that asks for the most
/// of them, the usual fight if none fits.
fn state(tree: &Tree, effects: &[Effect]) -> usize {
    let has = |id: u32| effects.iter().any(|effect| effect.id == id);
    let fits = |(question, answer): &(String, bool)| {
        own_effect(question).is_some_and(|id| has(id) == *answer)
    };
    let fitting = (tree.states.iter().enumerate()).filter(|(_, state)| state.when.iter().all(fits));
    fitting
        .rev()
        .max_by_key(|(_, state)| state.when.len())
        .map_or(0, |(index, _)| index)
}

/// The animation it plays, as its script calls it. The games number the
/// variants of a model's animations on top.
fn animation(game: Game, target: &Target) -> Option<u32> {
    let animation: u32 = target.animation.as_deref()?.trim().parse().ok()?;
    let variant = match game {
        Game::DarkSouls1 => 10_000,
        _ => 1_000_000,
    };
    Some(animation % variant)
}

/// Whether `animation` is of `act`.
fn does(tree: &Tree, act: u32, animation: u32) -> bool {
    let plans = tree.acts.get(&act).map(|node| node.plan.as_slice());
    let steps = plans
        .unwrap_or_default()
        .iter()
        .flat_map(|plan| &plan.steps);
    (steps.filter_map(Step::animation)).any(|of_act| of_act == animation)
}

/// Whether `act` can begin with `animation`.
fn begins(tree: &Tree, act: u32, animation: u32) -> bool {
    let plans = tree.acts.get(&act).map(|node| node.plan.as_slice());
    (plans.unwrap_or_default().iter())
        .any(|plan| plan.steps.iter().find_map(Step::animation) == Some(animation))
}

/// What it does and whether it still does, by the act the game names or else
/// by its animation. `last` is what it did before.
fn doing(
    tree: &Tree,
    named: Option<u32>,
    animation: Option<u32>,
    last: Option<u32>,
) -> (Option<u32>, bool) {
    let acts = || tree.acts.keys().copied();
    let by_animation = || {
        let animation = animation?;
        // More than one act can have it: it goes on with the last one, if
        // that has it later on.
        let goes_on =
            last.filter(|act| !begins(tree, *act, animation) && does(tree, *act, animation));
        goes_on
            .or_else(|| last.filter(|act| begins(tree, *act, animation)))
            .or_else(|| acts().find(|act| begins(tree, *act, animation)))
            .or_else(|| acts().find(|act| does(tree, *act, animation)))
    };
    let named = named.filter(|act| tree.acts.contains_key(act));
    let act = named.or_else(by_animation).or(last);
    let running = act.zip(animation);
    (
        act,
        running.is_none_or(|(act, animation)| does(tree, act, animation)),
    )
}

impl Desktop {
    /// Whether the game this page is about is attached.
    pub(super) fn plays(&self, title: Title) -> bool {
        self.ready() && self.snapshot.game.is_some() && self.snapshot.game == game_of(title)
    }

    /// Whether the enemy you target can be made to repeat an act now.
    pub(super) fn can_repeat(&self, title: Title) -> bool {
        self.plays(title) && self.snapshot.game.is_some_and(repeats)
    }

    pub(super) fn follow(&mut self, title: Title, on: bool, cx: &mut Context<Self>) {
        self.inspector.live = on;
        self.inspector.encounters[title].now = None;
        let ds1 = &self.snapshot.ds1_settings;
        if on && self.snapshot.game == Some(Game::DarkSouls1) && !ds1.target_polling {
            let polling = Practice::Toggle(Preference::TargetPolling);
            self.request(Request::Ds1Practice(polling));
        }
        self.follow_fight(cx);
        if on && self.mock.is_some() {
            self.go_on_with_mock(cx);
        }
    }

    /// The service only tells what changes in a real game.
    fn go_on_with_mock(&self, cx: &Context<Self>) {
        const TICK: std::time::Duration = std::time::Duration::from_millis(100);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let goes_on = this.update(cx, |this, cx| {
                    let game = this.context().game;
                    if let Some(mock) = &this.mock {
                        mock.apply(&mut this.snapshot, game);
                    }
                    this.follow_fight(cx);
                    cx.notify();
                    this.inspector.live
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Shows the fight as it is in the game now.
    pub(in crate::app) fn follow_fight(&mut self, cx: &mut Context<Self>) {
        if !self.inspector.live {
            return;
        }
        let Some(game) = self.snapshot.game else {
            return;
        };
        let title = self.inspector_title(FeatureContext {
            game,
            ..self.context()
        });
        let Some(title) = title else {
            return;
        };
        let Some(target) = self.snapshot.target.clone() else {
            self.inspector.encounters[title].now = None;
            return;
        };
        let selected = self.inspector.enemies.selected.get(&title).copied();
        let enemy = match target.battle_id.filter(|_| game == Game::DarkSouls1) {
            Some(battle) => self.encounter_for_battle(title, battle),
            None => match self.inspector.enemies.catalogs.get(&title) {
                Some(Load::Ready(catalog)) => who(&catalog.enemies, selected, &target),
                _ => None,
            },
        };
        let Some(enemy) = enemy else {
            self.inspector.encounters[title].now = None;
            return;
        };
        if selected != Some(enemy) {
            self.select_enemy(title, enemy, cx);
        }
        let encounter = &mut self.inspector.encounters[title];
        if let Some(distance) = target.distance {
            encounter.player.distance = (distance * 10.).round() / 10.;
        }
        if let Some(angle) = target.angle {
            encounter.player.angle = angle.round();
        }
        let tree = encounter
            .tree
            .cache
            .as_ref()
            .and_then(|(_, tree)| tree.clone());
        let Some(tree) = tree else {
            encounter.now = None;
            return;
        };
        if let Some(health) = target.health.as_ref().filter(|health| health.max > 0.) {
            // The middle of the part of the fight, as its chart only changes
            // from one part to the next.
            let hp = (health.current / health.max).clamp(0., 1.);
            let phases = tree::hp_phases(&tree);
            let phase = phases.iter().find(|phase| phase.contains(hp));
            let shown = encounter.player.boss_hp;
            if let Some(phase) = phase.filter(|phase| !phase.contains(shown)) {
                encounter.player.boss_hp = (phase.hp_from + phase.hp_to) / 2.;
            }
        }
        // The others don't say which effects an enemy has.
        let state = matches!(game, Game::DarkSouls1 | Game::DarkSouls3 | Game::EldenRing)
            .then(|| state(&tree, &target.effects));
        // Its number is the same with and without a dash.
        let dash = target.act.filter(|_| game == Game::DarkSouls2);
        let dash = dash.map(|act| act + 100).filter(|act| {
            let plain = target.act.is_some_and(|act| tree.acts.contains_key(&act));
            !plain && tree.acts.contains_key(act)
        });
        let target = Target {
            act: dash.or(target.act),
            ..target
        };
        let last = encounter.now.and_then(|now| now.act);
        let (act, running) = doing(&tree, target.act, animation(game, &target), last);
        let before = encounter.now.replace(Now {
            act,
            running,
            state,
        });
        if let Some(state) = state.filter(|_| before.is_none_or(|before| before.state != state)) {
            encounter.tree.part = tree::Part::State(state);
        }
        if before.is_none_or(|before| before.act != act) {
            encounter.tree.reveal = true;
        }
    }

    /// The switch that follows the game, and what ends a repeated act.
    pub(super) fn live_switch(&self, title: Title, cx: &Context<Self>) -> Option<Div> {
        const TIP: &str =
            "Show the enemy you target, where you stand and what it does, as it is in the game";
        if !self.plays(title) {
            return None;
        }
        let on = self.inspector.live;
        let target = self.snapshot.target.as_ref();
        let repeating = target.and_then(|target| target.repeating_act);
        let stop = repeating.filter(|_| self.can_repeat(title)).map(|act| {
            self.button(
                "stop-repeating",
                format!("Stop repeating A{act}"),
                Action::RepeatAct(None),
                true,
                cx,
            )
            .small()
            .ghost()
            .icon(icon("stop"))
        });
        let live = self
            .chip(
                "live-fight",
                "Live",
                EncounterAction::Live(!on).of(title),
                on,
                cx,
            )
            .icon(icon("play"))
            .tooltip(TIP);
        // Followed, it's the boss that's shown here.
        let phases =
            (target.filter(|_| on)).and_then(|target| self.target_phases(&target.phases, cx));
        Some(row().gap_1().child(live).children(phases).children(stop))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Effect, Enemy, Game, Step, Target, Tree, animation, doing, own_effect, state, who,
    };
    use veyveytool_inspector::fight::{ActNode, Outcome, State};

    fn enemy(id: u32, chr: u32, think: i32, boss: bool) -> Enemy {
        Enemy {
            id,
            npc_param: None,
            think_param: Some(think),
            behavior_variation: None,
            chr,
            names: vec![],
            alias: None,
            boss,
            battle_ids: vec![],
        }
    }

    #[test]
    fn the_target_is_found_by_its_parameters_then_its_model() {
        let enemies = [
            enemy(1, 2130, 10, false),
            enemy(2, 2130, 20, true),
            enemy(3, 2130, 30, true),
            enemy(4, 4000, 10, true),
        ];
        let target = |model, think_param| Target {
            model,
            think_param,
            ..Target::default()
        };
        let find = |selected, target: Target| who(&enemies, selected, &target);
        assert_eq!(find(None, target(Some(2130), Some(30))), Some(3));
        assert_eq!(find(Some(2), target(Some(2130), Some(30))), Some(3));
        // Which one isn't known: the one on screen, or a boss.
        assert_eq!(find(Some(3), target(Some(2130), None)), Some(3));
        assert_eq!(find(None, target(Some(2130), Some(99))), Some(2));
        assert_eq!(find(None, target(Some(9), None)), None);
        assert_eq!(find(Some(2), target(None, None)), None);
    }

    #[test]
    fn its_effects_say_which_state_it_is_in() {
        assert_eq!(
            own_effect("HasSpecialEffectId(TARGET_SELF, 14547)"),
            Some(14547)
        );
        assert_eq!(own_effect("HasSpecialEffectId(TARGET_ENE_0, 30)"), None);
        let when = |asks: &[(u32, bool)]| State {
            when: (asks.iter())
                .map(|(id, yes)| (format!("HasSpecialEffectId(TARGET_SELF, {id})"), *yes))
                .collect(),
            phases: vec![],
        };
        let mut tree = Tree {
            states: vec![when(&[]), when(&[(5, true)]), when(&[(5, true), (6, true)])],
            ..Tree::default()
        };
        let effects = |ids: &[u32]| {
            let effect = |id: &u32| Effect {
                id: *id,
                time_left: None,
            };
            ids.iter().map(effect).collect::<Vec<_>>()
        };
        assert_eq!(state(&tree, &effects(&[])), 0);
        assert_eq!(state(&tree, &effects(&[5])), 1);
        assert_eq!(state(&tree, &effects(&[5, 6])), 2);
        // What can't be read never counts as so.
        tree.states[1].when.push(("IsLadderAct()".into(), true));
        assert_eq!(state(&tree, &effects(&[5])), 0);
    }

    #[test]
    fn an_act_runs_while_its_animation_does() {
        let act = |anim| ActNode {
            elsewhere: vec![],
            plan: vec![Outcome {
                chance: 1.,
                steps: vec![Step::Attack {
                    anim,
                    goal: "Attack".into(),
                }],
            }],
            cooldown: vec![],
            sets: Default::default(),
            next: vec![],
            observes: vec![],
        };
        let tree = Tree {
            acts: [(1, act(3000)), (2, act(3006))].into(),
            ..Tree::default()
        };
        assert_eq!(doing(&tree, Some(1), Some(3000), None), (Some(1), true));
        assert_eq!(doing(&tree, Some(1), Some(0), None), (Some(1), false));
        assert_eq!(doing(&tree, Some(77), None, None).0, None);
    }

    #[test]
    fn the_animation_tells_the_act_where_the_game_does_not() {
        let attacks = |anims: &[u32]| ActNode {
            elsewhere: vec![],
            plan: vec![Outcome {
                chance: 1.,
                steps: (anims.iter())
                    .map(|anim| Step::Attack {
                        anim: *anim,
                        goal: "Attack".into(),
                    })
                    .collect(),
            }],
            cooldown: vec![],
            sets: Default::default(),
            next: vec![],
            observes: vec![],
        };
        let tree = Tree {
            acts: [
                (1, attacks(&[3000, 3006])),
                (2, attacks(&[3006])),
                (3, attacks(&[3009, 3010])),
            ]
            .into(),
            ..Tree::default()
        };
        assert_eq!(doing(&tree, None, Some(3006), None), (Some(2), true));
        assert_eq!(doing(&tree, None, Some(3006), Some(1)), (Some(1), true));
        assert_eq!(doing(&tree, None, Some(3006), Some(3)), (Some(2), true));
        assert_eq!(doing(&tree, None, Some(3010), None), (Some(3), true));
        // What it did stays while it does nothing.
        assert_eq!(doing(&tree, None, Some(0), Some(2)), (Some(2), false));
        assert_eq!(doing(&tree, None, Some(0), None).0, None);
    }

    #[test]
    fn variants_of_an_animation_are_the_same_attack() {
        let plays = |game, text: &str| {
            let target = Target {
                animation: Some(text.into()),
                ..Target::default()
            };
            animation(game, &target)
        };
        assert_eq!(plays(Game::EldenRing, "20003000"), Some(3000));
        assert_eq!(plays(Game::DarkSouls1, "23000"), Some(3000));
        assert_eq!(plays(Game::DarkSouls1, "-1"), None);
    }
}
