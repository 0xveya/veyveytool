use serde::{Deserialize, Serialize};

#[allow(non_snake_case)]
#[derive(Serialize, Deserialize, Debug, Default, Clone)]
#[serde(default)]
pub struct Ds3AttachConfig {
    pub NoDeath: bool,
    pub NoDamage: bool,
    pub NoHit: bool,
    pub InfinitePoise: bool,
    pub OneShot: bool,
    pub Hidden: bool,
    pub Silent: bool,
    pub InfiniteStamina: bool,
    pub InfiniteFp: bool,
    pub InfiniteConsumables: bool,
    pub InfiniteArrows: bool,
    pub InfiniteDurability: bool,
    pub DisableRoll: bool,
    pub GuaranteedDrop: bool,
    pub FpsCap: Option<f32>,
    pub GameSpeed: Option<f32>,
    pub AccessFullShops: bool,
    pub StutterFix: bool,
}
