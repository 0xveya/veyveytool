//! What the pictures of a fight show, as chosen in the settings.
use super::*;
use crate::app::saver::SaveTarget;
use veyveytool_inspector::fight::Outcome;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(default)]
pub(crate) struct Pictures {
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

/// How fights are shown, which is kept with the window positions.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(default)]
pub(crate) struct Shown {
    /// The chart of a fight.
    pub(in crate::app) flowchart: Look,
    #[serde(flatten)]
    pub(in crate::app) pictures: Pictures,
}

impl Shown {
    /// What's kept, with what's in Lua.
    pub(crate) fn to_export() -> anyhow::Result<veyveytool_core::settings::Table> {
        let session = veyveytool_storage::session()?;
        let kept = Self {
            flowchart: session.load("fight-look")?.unwrap_or_default(),
            pictures: session.load("fight-pictures")?.unwrap_or_default(),
        };
        let shown = config::layer().over(crate::settings::BOSSES.name(), kept);
        Ok(veyveytool_core::settings::Table::try_from(shown)?)
    }
}

impl Desktop {
    pub(in crate::app) fn fights_shown(&self) -> Shown {
        Shown {
            flowchart: self.inspector.look,
            pictures: self.inspector.pictures,
        }
    }

    /// The same without what `layer` sets, as it's kept.
    pub(in crate::app) fn fights_kept(&mut self, layer: &config::Layer) -> Shown {
        let stored = self.persistence.fights;
        let shown = layer.without("bosses", self.fights_shown(), &stored);
        self.persistence.fights = shown.unwrap_or(stored);
        self.persistence.fights
    }

    pub(in crate::app) fn show_fights(&mut self, shown: Shown) {
        self.inspector.look = shown.flowchart;
        self.inspector.pictures = shown.pictures;
        self.acts.changes += 1;
    }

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
