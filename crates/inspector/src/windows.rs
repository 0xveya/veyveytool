//! When the attacks of an enemy can hit, from its animation events and the
//! game's attack parameters.
use crate::{Catalog, EnemyData, Event};
use veyveytool_params::{Behavior, GameParams};

/// A stretch of an animation in which it can hit, or in which it shoots
/// something that can.
#[derive(Clone, Debug, PartialEq)]
pub struct HitWindow {
    /// Seconds into the animation.
    pub from: f32,
    pub until: f32,
    /// Rows of AtkParam_Npc, with those of what is shot.
    pub attacks: Vec<i32>,
}

impl Catalog {
    /// Every animation of an enemy with its windows, `None` when the game's
    /// parameters can't be read. Contacts that do nothing, such as the push of a
    /// leaping body, are left out.
    pub fn hit_windows(&self, data: &EnemyData) -> Option<Vec<(u64, Vec<HitWindow>)>> {
        let params = self.params()?;
        let variation = data.enemy.behavior_variation?;
        let window = |event: &Event| {
            let attacks = attacks(&params, variation, event);
            let long = event.start.is_finite() && event.end >= event.start;
            (long && !attacks.is_empty()).then_some(HitWindow {
                from: event.start,
                until: event.end,
                attacks,
            })
        };
        let animations = data.tae.as_ref()?.animations.iter();
        Some(
            animations
                .map(|animation| {
                    let windows = animation.events.iter().filter_map(window).collect();
                    (animation.id, windows)
                })
                .collect(),
        )
    }
}

/// What an animation event can hit the player with.
fn attacks(params: &GameParams, variation: i32, event: &Event) -> Vec<i32> {
    let behavior = match event.kind {
        1 | 2 => event
            .param_i32(2)
            .and_then(|judge| params.behavior(variation, judge)),
        5 => event
            .param_i32(1)
            .and_then(|judge| params.common_behavior(variation, judge)),
        _ => None,
    };
    let mut attacks: Vec<i32> = match behavior {
        Some(Behavior::Attack { atk, .. }) => vec![atk],
        Some(Behavior::Bullet(bullet)) => {
            let bullets = params.bullet_tree(bullet);
            bullets.into_iter().filter_map(|node| node.atk).collect()
        }
        _ => Vec::new(),
    };
    attacks.retain(|&atk| params.can_hurt(atk));
    attacks
}
