//! The fight in Dark Souls II's state machines, which have no acts to weigh.
use crate::{EnemyData, Script};
use std::collections::{BTreeMap, BTreeSet};
use veyveytool_fight::Tree;
use veyveytool_statefight::{Moves, chart, hit_of, picks_attacks, tree};

impl Script {
    /// Whether it is a state machine that picks attacks, not one that only
    /// says when to change how it fights.
    pub fn picks_in_states(&self) -> bool {
        self.states.as_deref().is_some_and(picks_attacks)
    }

    /// The number of an attack where the number of its act already stands:
    /// `1020` for `65121020` beside `A12`. Only state machines number them so.
    pub fn number_beside(&self, act: u32, animation: u64) -> String {
        let hit = self.states.as_ref().and_then(|_| hit_of(animation, act));
        hit.unwrap_or(animation).to_string()
    }
}

impl EnemyData {
    fn moves(&self) -> Moves {
        let animations = self.tae.iter().flat_map(|tae| &tae.animations);
        Moves::new(animations.map(|animation| (animation.id, animation.motion)))
    }

    /// What the states of a script do one after another, `None` if it has none.
    pub fn states_chart(&self, script: &Script) -> Option<veyveytool_fight::chart::Chart> {
        Some(chart(script.states.as_deref()?, &self.moves()))
    }

    /// Every animation of an attack that state machines ask for by number, with
    /// those numbers. Empty when it has none of them.
    pub fn numbered_attacks(&self) -> BTreeMap<u32, Vec<u32>> {
        if !self.scripts.iter().any(|script| script.states.is_some()) {
            return BTreeMap::new();
        }
        let hits = |id| self.blows.is_empty() || self.blows.contains_key(&u64::from(id));
        let animations = self.tae.iter().flat_map(|tae| &tae.animations);
        let empty: BTreeSet<u64> = (animations.filter(|a| a.events.is_empty()))
            .map(|a| a.id)
            .collect();
        let mut out = self.moves().harmful(hits);
        // Some are only listed, without a motion.
        out.retain(|id, _| !empty.contains(&u64::from(*id)));
        out
    }

    /// The fight in the state machine `script`, or in the first other one that
    /// has one: some bosses come with a script that never gets to an attack.
    pub fn state_fight(&self, script: usize) -> Option<Tree> {
        let moves = self.moves();
        let others = (0..self.scripts.len()).filter(|other| *other != script);
        std::iter::once(script)
            .chain(others)
            .filter_map(|index| self.scripts.get(index))
            .filter(|script| script.picks_in_states())
            .find_map(|script| tree(script.states.as_deref()?, &moves))
    }
}
