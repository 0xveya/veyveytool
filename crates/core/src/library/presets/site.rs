//! One grace or bonfire of a preset.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use veyveytool_games::{
    Game,
    darksouls2::resources::bonfires::{BONFIRES, Bonfire},
    darksouls3::resources::bonfires as ds3,
    eldenring::{
        self as er,
        resources::graces::{GRACES, Grace},
    },
};

/// One grace, as TarnishedTool writes it, or one bonfire of Dark Souls II
/// or III.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Site {
    /// The grace's event flag, or the bonfire's id.
    pub flag_id: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub main_area: String,
    #[serde(default)]
    pub is_dlc: bool,
}

impl From<&Grace> for Site {
    fn from(grace: &Grace) -> Self {
        Self {
            flag_id: grace.flag_id,
            name: grace.name.into(),
            main_area: grace.main_area.into(),
            is_dlc: grace.dlc,
        }
    }
}

impl From<&Bonfire> for Site {
    fn from(bonfire: &Bonfire) -> Self {
        Self {
            flag_id: bonfire.bonfire_id,
            name: bonfire.name.into(),
            main_area: bonfire.map_id.to_string(),
            is_dlc: false,
        }
    }
}

impl From<&ds3::Bonfire> for Site {
    fn from(bonfire: &ds3::Bonfire) -> Self {
        Self {
            flag_id: bonfire.bonfire_id,
            name: bonfire.name.into(),
            main_area: bonfire.main_area.into(),
            is_dlc: bonfire.dlc != 0,
        }
    }
}

impl Site {
    /// The one at this place in the Travel browser.
    pub(super) fn at(game: Game, index: usize) -> Option<Self> {
        match game {
            Game::EldenRing => GRACES.get(index).map(Self::from),
            Game::DarkSouls2 => BONFIRES.get(index).map(Self::from),
            Game::DarkSouls3 => ds3::BONFIRES.get(index).map(Self::from),
            _ => None,
        }
    }

    fn grace(&self) -> Result<&'static Grace> {
        (GRACES.iter().find(|grace| grace.flag_id == self.flag_id))
            .with_context(|| format!("Unknown grace flag {}", self.flag_id))
    }

    fn bonfire(&self) -> Result<&'static Bonfire> {
        (BONFIRES.iter().find(|fire| fire.bonfire_id == self.flag_id))
            .with_context(|| format!("Unknown bonfire {}", self.flag_id))
    }

    fn ds3_bonfire(&self) -> Result<&'static ds3::Bonfire> {
        (ds3::BONFIRES
            .iter()
            .find(|fire| fire.bonfire_id == self.flag_id))
        .with_context(|| format!("Unknown bonfire {}", self.flag_id))
    }

    /// The entry as the game's own list has it.
    pub(super) fn known(&self, game: Game) -> Result<Self> {
        match game {
            Game::EldenRing => self.grace().map(Self::from),
            Game::DarkSouls2 => self.bonfire().map(Self::from),
            Game::DarkSouls3 => self.ds3_bonfire().map(Self::from),
            _ => bail!("{game} has no such presets"),
        }
    }

    /// Whether it could be unlocked: the DLC's graces need the DLC.
    pub(super) fn unlock(&self, game: Game) -> Result<bool> {
        if game == Game::DarkSouls2 {
            return self.bonfire()?.light().map(|()| true);
        }
        if game == Game::DarkSouls3 {
            let bonfire = self.ds3_bonfire()?;
            if !bonfire.is_available() {
                return Ok(false);
            }
            return bonfire.light().map(|()| true);
        }
        let grace = self.grace()?;
        if grace.dlc && !er::is_dlc_available() {
            return Ok(false);
        }
        grace.unlock().map(|()| true)
    }

    pub fn label(&self) -> String {
        format!("{} · {}", self.name, self.main_area)
    }
}
