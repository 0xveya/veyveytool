use serde::{Deserialize, Serialize};

#[allow(non_snake_case)]
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(default)]
pub struct ErAttachConfig {
    pub NoDeath: bool,
    pub NoDamage: bool,
    pub InfinitePoise: bool,
    pub OneShot: bool,
    pub RuneArc: bool,
    pub SetRfbsOnLoad: bool,
    pub NoRuneLossOnDeath: bool,
    pub NoTimePassOnDeath: bool,
    pub Hidden: bool,
    pub Silent: bool,
    pub InfiniteStamina: bool,
    pub InfiniteFp: bool,
    pub InfiniteConsumables: bool,
    pub InfiniteArrows: bool,
    pub TorrentAnywhere: bool,
    pub TorrentNoDeath: bool,
    pub FpsCap: Option<f32>,
    pub GameSpeed: Option<f32>,
    pub DisableLogos: bool,
    pub MuteMusic: bool,
    pub DisableAreaWelcomeMessage: bool,
    pub StutterFix: bool,
    pub EffectsFpsFix: bool,
    pub DisableAchievements: bool,
    pub MapInCombat: bool,
    pub TravelInDungeons: bool,
    pub DrawHitboxes: bool,
    pub ShowAllGraces: bool,
    pub ShowAllMaps: bool,
    pub DisableRoll: bool,
    pub DisableJump: bool,
    pub DisableBackstep: bool,
}

impl Default for ErAttachConfig {
    fn default() -> Self {
        Self {
            // Nothing in the game changes but its frame rate.
            EffectsFpsFix: true,
            NoDeath: false,
            NoDamage: false,
            InfinitePoise: false,
            OneShot: false,
            RuneArc: false,
            SetRfbsOnLoad: false,
            NoRuneLossOnDeath: false,
            NoTimePassOnDeath: false,
            Hidden: false,
            Silent: false,
            InfiniteStamina: false,
            InfiniteFp: false,
            InfiniteConsumables: false,
            InfiniteArrows: false,
            TorrentAnywhere: false,
            TorrentNoDeath: false,
            FpsCap: None,
            GameSpeed: None,
            DisableLogos: false,
            MuteMusic: false,
            DisableAreaWelcomeMessage: false,
            StutterFix: false,
            DisableAchievements: false,
            MapInCombat: false,
            TravelInDungeons: false,
            DrawHitboxes: false,
            ShowAllGraces: false,
            ShowAllMaps: false,
            DisableRoll: false,
            DisableJump: false,
            DisableBackstep: false,
        }
    }
}
