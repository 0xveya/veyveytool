use serde::{Deserialize, Serialize};

#[allow(non_snake_case)]
#[derive(Serialize, Deserialize, Debug, Default, Clone)]
#[serde(default)]
pub struct Ds2AttachConfig {
    pub NoDeath: bool,
    pub NoDamage: bool,
    pub NoHit: bool,
    pub OneShot: bool,
    pub InfinitePoise: bool,
    pub InfiniteStamina: bool,
    pub InfiniteDurability: bool,
    pub InfiniteConsumables: bool,
    pub InfiniteCasts: bool,
    pub NoHollowing: bool,
    pub NoSoulLoss: bool,
    pub NoSoulGain: bool,
    pub NoSoulMemoryGain: bool,
    pub Hidden: bool,
    pub Silent: bool,
    pub SkipCredits: bool,
    pub GuaranteedDrop: bool,
    pub FastQuitout: bool,
    pub DisableRoll: bool,
    pub DisableBackstep: bool,
    pub NoBabyJumps: bool,
    pub DisableDoubleClick: bool,
    pub SkipIvoryKingGauntlet: bool,
    pub DisableLoyceKnights: bool,
    pub StartEventLogger: bool,
}
