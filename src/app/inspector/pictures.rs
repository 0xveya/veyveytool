//! What the pictures of a fight show, as chosen in the settings.
use super::*;
use crate::app::saver::SaveTarget;
use veyveytool_inspector::fight::Outcome;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(in crate::app) struct Pictures {
    /// Turns, strafes and steps too, not only attacks.
    pub moves: bool,
    /// They play under the mouse.
    pub play: bool,
}

impl Default for Pictures {
    fn default() -> Self {
        Self {
            moves: true,
            play: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::app) enum Setting {
    Look(Look),
    Moves(bool),
    Play(bool),
}

impl Pictures {
    /// What stands for `outcome`: its attacks, or how it moves if that is all.
    pub(super) fn of(self, data: &EnemyData, outcome: &Outcome) -> Vec<u64> {
        if self.moves {
            data.plays(outcome)
        } else {
            data.attack_plays(outcome)
        }
    }

    /// What plays one after another for all of `outcome`.
    pub(super) fn chain(self, data: &EnemyData, outcome: &Outcome) -> Vec<u64> {
        if self.moves {
            data.sequence(outcome)
        } else {
            data.attack_plays(outcome)
        }
    }
}

impl Desktop {
    pub(in crate::app) fn set_pictures(&mut self, setting: Setting, cx: &mut Context<Self>) {
        match setting {
            Setting::Look(look) => self.inspector.look = look,
            Setting::Moves(on) => {
                self.inspector.pictures.moves = on;
                // The charts leave room for the pictures they have.
                self.acts.changes += 1;
            }
            Setting::Play(on) => self.inspector.pictures.play = on,
        }
        self.schedule_save(SaveTarget::Session, cx);
        cx.notify();
    }
}
