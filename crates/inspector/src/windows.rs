//! When the attacks of an enemy can hit, from its animation events and the
//! game's attack parameters.
use crate::{Catalog, EnemyData, Event};
use rayon::prelude::*;
use std::collections::HashMap;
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
    /// How far from the enemy it can hit, in metres along the ground, at each
    /// [`REACH_RATE`]th of a second after `from`. What is shot flies on after
    /// `until`. Empty when it isn't known.
    pub reach: Vec<f32>,
    /// Whether it is the body or the weapon of the enemy, not something it shot.
    pub is_melee: bool,
}

/// The first time an animation hits with the body or a weapon, or shoots something that can
/// if it never does.
#[derive(Clone, Debug)]
pub struct FirstHit {
    /// Seconds into the animation.
    pub from: f32,
    pub until: f32,
    /// Whether it is the body or the weapon of the enemy, not something it shot.
    pub is_melee: bool,
    /// What begins to hit then.
    pub events: Vec<Event>,
}

impl FirstHit {
    /// Out of the `events` that can hit, each with whether it is melee.
    fn of(events: &[(&Event, bool)]) -> Option<Self> {
        /// The hits of two hands can be a frame apart.
        const TOGETHER: f32 = 0.02;
        let is_melee = events.iter().any(|(_, is_melee)| *is_melee);
        let kind = || events.iter().filter(|one| one.1 == is_melee);
        let from = kind()
            .map(|(event, _)| event.start)
            .min_by(f32::total_cmp)?;
        let first = kind().filter(|(event, _)| event.start <= from + TOGETHER);
        let first: Vec<Event> = first.map(|(event, _)| (*event).clone()).collect();
        Some(Self {
            from,
            until: first.iter().map(|event| event.end).fold(from, f32::max),
            is_melee,
            events: first,
        })
    }
}

/// Entries of [`HitWindow::reach`] in a second.
pub const REACH_RATE: f32 = 30.;

impl EnemyData {
    /// From how many seconds on the enemy can begin another act in each animation
    /// that leads to one. Checked against recorded fights in Elden Ring.
    pub fn next_acts(&self) -> impl Iterator<Item = (u64, f32)> {
        /// What an animation event of the first kind allows while it lasts.
        const ANOTHER_ACT: i32 = 86;
        let animations = self.tae.iter().flat_map(|tae| &tae.animations);
        animations.filter_map(|animation| {
            let allows =
                |event: &&Event| event.kind == 0 && event.param_i32(0) == Some(ANOTHER_ACT);
            let from = animation
                .events
                .iter()
                .filter(allows)
                .map(|event| event.start);
            Some((animation.id, from.min_by(f32::total_cmp)?))
        })
    }
}

impl Catalog {
    /// Whether each animation of an enemy can hit or shoot something that can. `None` when
    /// the game's parameters can't be read.
    pub fn can_hit(&self, data: &EnemyData) -> Option<impl Iterator<Item = (u64, bool)>> {
        let params = self.params()?;
        let variation = data.enemy.behavior_variation?;
        let animations = data.tae.as_ref()?.animations.iter();
        Some(animations.map(move |animation| {
            let mut events = animation.events.iter();
            let hits = events.any(|event| can_hit(&params, variation, event));
            (animation.id, hits)
        }))
    }

    /// The events of an animation that can hit or shoot something that can. Empty when the
    /// game's parameters can't be read.
    pub fn hits(&self, data: &EnemyData, animation: u64) -> Vec<Event> {
        let params = self.params().zip(data.enemy.behavior_variation);
        let Some((params, variation)) = params else {
            return Vec::new();
        };
        let mut animations = data.tae.iter().flat_map(|tae| &tae.animations);
        let events = animations.find(|one| one.id == animation);
        let events = events.iter().flat_map(|one| &one.events);
        events
            .filter(|event| can_hit(&params, variation, event))
            .cloned()
            .collect()
    }

    /// The first hit of each animation of an enemy that can hit. `None` when the game's
    /// parameters can't be read.
    pub fn first_hits(&self, data: &EnemyData) -> Option<HashMap<u64, FirstHit>> {
        let params = self.params()?;
        let variation = data.enemy.behavior_variation?;
        let animations = data.tae.as_ref()?.animations.iter();
        let first = |animation: &veyveytool_tae::Animation| {
            let events = animation.events.iter();
            let events = events.filter(|event| can_hit(&params, variation, event));
            let events: Vec<_> = events
                .map(|event| (event, is_melee(&params, variation, event)))
                .collect();
            Some((animation.id, FirstHit::of(&events)?))
        };
        Some(animations.filter_map(first).collect())
    }

    /// Every animation of an enemy with its windows, `None` when the game's
    /// parameters can't be read. Contacts that do nothing, such as the push of a
    /// leaping body, are left out. Poses the enemy in every one of them, which can
    /// take a second.
    pub fn hit_windows(&self, data: &EnemyData) -> Option<Vec<(u64, Vec<HitWindow>)>> {
        let params = self.params()?;
        let variation = data.enemy.behavior_variation?;
        #[cfg(feature = "viewer3d")]
        let model = self.bare_model(data.enemy.chr).ok();
        let windows = |animation: &veyveytool_tae::Animation| -> Vec<HitWindow> {
            #[cfg(feature = "viewer3d")]
            let motion = std::cell::LazyCell::new(|| {
                let model = model.as_ref()?;
                Some((model, model.animation(animation.motion).ok()??))
            });
            let window = |event: &Event| {
                let attacks = attacks(&params, variation, event);
                (is_window(event) && !attacks.is_empty()).then(|| HitWindow {
                    from: event.start,
                    until: event.end,
                    is_melee: is_melee(&params, variation, event),
                    attacks,
                    #[cfg(feature = "viewer3d")]
                    reach: motion.as_ref().map_or(Vec::new(), |(model, motion)| {
                        reach(model, motion, event, variation)
                    }),
                    #[cfg(not(feature = "viewer3d"))]
                    reach: Vec::new(),
                })
            };
            animation.events.iter().filter_map(window).collect()
        };
        let animations = &data.tae.as_ref()?.animations;
        Some(
            animations
                .par_iter()
                .map(|animation| (animation.id, windows(animation)))
                .collect(),
        )
    }
}

/// Whether an event lasts from one moment until a later one.
fn is_window(event: &Event) -> bool {
    event.start.is_finite() && event.end >= event.start
}

fn can_hit(params: &GameParams, variation: i32, event: &Event) -> bool {
    is_window(event) && !attacks(params, variation, event).is_empty()
}

/// See [`HitWindow::reach`].
#[cfg(feature = "viewer3d")]
fn reach(
    model: &crate::model::Model,
    motion: &crate::model::Animation,
    event: &Event,
    variation: i32,
) -> Vec<f32> {
    use crate::model::Target;
    use veyveytool_viewport::glam::Vec3Swizzles;
    // Wherever the player is, it is shot at them. It gets the farthest when that is far away.
    let target = Target::Ahead(100.);
    reaches(event.start, |time| {
        let out = model.active_at(
            std::slice::from_ref(event),
            Some(motion),
            time,
            Some(variation),
            target,
            None,
        );
        let bones = std::cell::LazyCell::new(|| model.rig.bones_at(Some(motion), time));
        let body = out.hitboxes.iter().flat_map(|hit| {
            [hit.dmy1, hit.dmy2]
                .into_iter()
                .filter(|dummy| *dummy >= 0)
                .flat_map(|dummy| model.rig.dummies(&bones, dummy % 1000))
                .map(|at| at.xz().length() + hit.radius)
        });
        let shot = out
            .blasts
            .iter()
            .map(|blast| blast.center.xz().length() + blast.radius);
        body.chain(shot).fold(0., f32::max)
    })
}

/// What `at` says about each step from `from` on, until nothing comes anymore. It can pause,
/// such as before something that was left behind erupts. Empty when there never is anything,
/// as then not even the hitboxes could be found.
#[cfg(feature = "viewer3d")]
fn reaches(from: f32, at: impl Fn(f32) -> f32) -> Vec<f32> {
    /// Projectiles that fly on aren't followed any further.
    const LONGEST: f32 = 5.;
    let steps = 0..=(LONGEST * REACH_RATE) as usize;
    let mut reach: Vec<f32> = steps
        .map(|step| at(from + step as f32 / REACH_RATE))
        .collect();
    let last = reach.iter().rposition(|metres| *metres > 0.);
    reach.truncate(last.map_or(0, |last| last + 1));
    reach
}

/// Whether an animation event hits with the enemy's own body or weapon.
fn is_melee(params: &GameParams, variation: i32, event: &Event) -> bool {
    let judge = event.param_i32(2).filter(|_| matches!(event.kind, 1 | 2));
    let behavior = judge.and_then(|judge| params.behavior(variation, judge));
    matches!(behavior, Some(Behavior::Attack { .. }))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "viewer3d")]
    #[test]
    fn what_erupts_after_a_pause_still_reaches_the_player() {
        let erupts = |time: f32| match time {
            1.95..2.15 => 3.,
            _ => 0.,
        };
        let reach = reaches(1., erupts);
        let first = reach.iter().position(|metres| *metres > 0.);
        assert_eq!((first, reach.len()), (Some(29), 35));
        assert!(reaches(1., |_| 0.).is_empty());
    }

    #[test]
    fn a_weapon_is_the_first_hit_even_after_a_shot() {
        let event = |start, end| Event {
            kind: 1,
            start,
            end,
            params: Default::default(),
            place: 0,
        };
        let (shot, left, right, later) = (
            event(0., 0.1),
            event(3.47, 3.57),
            event(3.48, 3.6),
            event(5., 5.1),
        );
        let hit = FirstHit::of(&[
            (&shot, false),
            (&right, true),
            (&left, true),
            (&later, true),
        ]);
        let hit = hit.unwrap();
        assert!(hit.is_melee);
        assert_eq!((hit.from, hit.until, hit.events.len()), (3.47, 3.6, 2));
        // It only shoots.
        let hit = FirstHit::of(&[(&shot, false)]).unwrap();
        assert!(!hit.is_melee);
        assert_eq!((hit.from, hit.until), (0., 0.1));
        assert!(FirstHit::of(&[]).is_none());
    }
}
