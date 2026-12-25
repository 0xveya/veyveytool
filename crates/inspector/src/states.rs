//! The fight in Dark Souls II's state machines, which have no acts to weigh.
use crate::{EnemyData, Script};
use veyveytool_fight::Tree;
use veyveytool_statefight::{Moves, picks_attacks, tree};

impl Script {
    /// Whether it is a state machine that picks attacks, not one that only
    /// says when to change how it fights.
    pub fn picks_in_states(&self) -> bool {
        self.states.as_deref().is_some_and(picks_attacks)
    }
}

impl EnemyData {
    /// The fight in the state machine `script`, or in the first other one that
    /// has one: some bosses come with a script that never gets to an attack.
    pub fn state_fight(&self, script: usize) -> Option<Tree> {
        let animations = self.tae.iter().flat_map(|tae| &tae.animations);
        let moves = Moves::new(animations.map(|animation| (animation.id, animation.motion)));
        let others = (0..self.scripts.len()).filter(|other| *other != script);
        std::iter::once(script)
            .chain(others)
            .filter_map(|index| self.scripts.get(index))
            .filter(|script| script.picks_in_states())
            .find_map(|script| tree(script.states.as_deref()?, &moves))
    }
}
