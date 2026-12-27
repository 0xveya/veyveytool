//! When and how the hits of an attack land, read from its animation events.
use crate::{Category, Tae};
use std::collections::BTreeMap;
use veyveytool_params::{Behavior, GameParams};

/// How one hit of an attack lands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Slash,
    Thrust,
    Strike,
    Hit,
    /// Flies at you.
    Shot,
    /// Goes off where it is.
    Blast,
    Grab,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Blow {
    /// Seconds into the animation.
    pub at: f32,
    pub kind: Kind,
}

/// Each attack's hits in order, by animation.
pub type Blows = BTreeMap<u64, Vec<Blow>>;

/// Hits this close together are one to a player: one per phase, or for the
/// hilt and the blade.
const TOGETHER: f32 = 0.08;
/// A blast this soon after a hit is what the hit sets off.
const SET_OFF: f32 = 0.35;
/// Slower than this, a bullet stays where it is.
const FLIES: f32 = 5.;

impl Kind {
    fn of_attack(params: &GameParams, atk: i32) -> Option<Self> {
        if params.throws(atk) {
            return Some(Self::Grab);
        }
        params.atk_element(atk)?;
        Some(match params.blow(atk) {
            Some(1) => Self::Strike,
            Some(2) => Self::Thrust,
            Some(3) => Self::Slash,
            _ => Self::Hit,
        })
    }
}

/// The hits of every animation of Dark Souls II: when it hits and when it
/// shoots is all its events say.
pub(crate) fn read_plain(tae: &Tae) -> Blows {
    let of = |animation: &veyveytool_tae::Animation, category, kind| {
        let events = animation.events.iter();
        let events = events.filter(|event| veyveytool_tae::category(event, tae.flavor) == category);
        let blow = |event: &veyveytool_tae::Event| Blow {
            at: event.start,
            kind,
        };
        let mut blows: Vec<Blow> = events.map(blow).collect();
        blows.sort_by(|a, b| a.at.total_cmp(&b.at));
        merged(&blows)
    };
    let animations = tae.animations.iter().map(|animation| {
        let hits = of(animation, Category::Hitbox, Kind::Hit);
        // What flies off a swing is part of the swing.
        let shots = || of(animation, Category::Projectile, Kind::Shot);
        let blows = if hits.is_empty() { shots() } else { hits };
        (animation.id, blows)
    });
    animations.filter(|(_, blows)| !blows.is_empty()).collect()
}

/// The hits of every animation, for an enemy with this behavior variation.
pub(crate) fn read(tae: &Tae, params: &GameParams, variation: i32) -> Blows {
    let mut out = Blows::new();
    for animation in &tae.animations {
        let mut blows: Vec<Blow> = (animation.events.iter())
            .filter_map(|event| {
                let judge = matches!(event.kind, 1 | 2 | 304).then(|| event.param_i32(2))??;
                let grabs = veyveytool_tae::is_grab(event, tae.flavor);
                let kind = match params.behavior(variation, judge)? {
                    // Pushing you aside is no hit, a grab without damage is one.
                    Behavior::Attack { .. } if grabs => Kind::Grab,
                    Behavior::Attack { atk, .. } => Kind::of_attack(params, atk)?,
                    Behavior::Bullet(bullet) => {
                        let tree = params.bullet_tree(bullet);
                        let mut atks = tree.iter().filter_map(|node| node.atk);
                        atks.find(|atk| params.atk_element(*atk).is_some())?;
                        if tree.iter().any(|node| node.flight.speed > FLIES) {
                            Kind::Shot
                        } else {
                            Kind::Blast
                        }
                    }
                    Behavior::Other(..) => return None,
                };
                Some(Blow {
                    at: event.start,
                    kind,
                })
            })
            .collect();
        blows.sort_by(|a, b| a.at.total_cmp(&b.at));
        let blows = merged(&blows);
        if !blows.is_empty() {
            out.insert(animation.id, blows);
        }
    }
    out
}

/// One blow for what a player feels as one.
fn merged(blows: &[Blow]) -> Vec<Blow> {
    let mut out: Vec<Blow> = Vec::new();
    for blow in blows {
        let Some(last) = out.last_mut() else {
            out.push(*blow);
            continue;
        };
        let after = blow.at - last.at;
        let set_off = blow.kind == Kind::Blast && last.kind != Kind::Blast && after < SET_OFF;
        if set_off {
            continue;
        }
        if after >= TOGETHER {
            out.push(*blow);
            continue;
        }
        if blow.kind == Kind::Grab {
            last.kind = Kind::Grab;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Blow, Kind, merged};

    fn blow(at: f32, kind: Kind) -> Blow {
        Blow { at, kind }
    }

    #[test]
    fn hits_at_the_same_time_are_one() {
        use Kind::{Blast, Grab, Slash, Strike};
        // One hit for each phase.
        let phases = [blow(0.9, Slash), blow(0.9, Slash)];
        assert_eq!(merged(&phases), [blow(0.9, Slash)]);
        // A hammer and the burst it leaves, then a burst by itself.
        let hammer = [blow(1.9, Strike), blow(2., Blast), blow(3., Blast)];
        assert_eq!(merged(&hammer), [hammer[0], hammer[2]]);
        let grab = [blow(1., Strike), blow(1.02, Grab)];
        assert_eq!(merged(&grab), [blow(1., Grab)]);
    }
}
