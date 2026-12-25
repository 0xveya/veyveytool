//! What an attack is, in words: "Slash", "2 fire shots", "Slash → holy
//! strike". Read from its hits, since the games don't name their attacks.
use crate::{Category, Tae};
use std::collections::BTreeMap;
use veyveytool_params::{Behavior, Element, GameParams};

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
    /// `None` for physical damage, or when it is one thing in one phase and
    /// another in the next.
    pub element: Option<Element>,
}

/// How far an attack takes the enemy, in meters.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Travel {
    /// Forward until the first hit, or in all when it doesn't hit.
    pub forward: f32,
    /// Back after the last hit, or in all.
    pub back: f32,
    pub sideways: f32,
    /// Degrees it turns in all.
    pub turn: f32,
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
    fn word(self) -> &'static str {
        match self {
            Self::Slash => "slash",
            Self::Thrust => "thrust",
            Self::Strike => "strike",
            Self::Hit => "hit",
            Self::Shot => "shot",
            Self::Blast => "blast",
            Self::Grab => "grab",
        }
    }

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

fn element_word(element: Element) -> Option<&'static str> {
    Some(match element {
        Element::Physical => return None,
        Element::Magic => "magic",
        Element::Fire => "fire",
        Element::Lightning => "lightning",
        Element::Holy => "holy",
    })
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
            element: None,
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
                let (kind, atk) = match params.behavior(variation, judge)? {
                    // Pushing you aside is no hit, a grab without damage is one.
                    Behavior::Attack { atk, .. } if grabs => (Kind::Grab, atk),
                    Behavior::Attack { atk, .. } => (Kind::of_attack(params, atk)?, atk),
                    Behavior::Bullet(bullet) => {
                        let tree = params.bullet_tree(bullet);
                        let flies = tree.iter().any(|node| node.flight.speed > FLIES);
                        let hits = |node: &veyveytool_params::BulletNode| {
                            node.atk.filter(|atk| params.atk_element(*atk).is_some())
                        };
                        let kind = if flies { Kind::Shot } else { Kind::Blast };
                        (kind, tree.iter().find_map(hits)?)
                    }
                    Behavior::Other(..) => return None,
                };
                let element = params.atk_element(atk);
                Some(Blow {
                    at: event.start,
                    kind,
                    element: element.filter(|element| *element != Element::Physical),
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
        if last.element != blow.element {
            last.element = None;
        }
    }
    out
}

/// Moving this far makes a dash of a step, and a leap of a recovery.
const DASH: f32 = 7.;
const LEAP: f32 = 4.;
/// Less than this is no step.
const STEP: f32 = 1.5;

/// What an attack that doesn't hit does with the enemy.
fn moves(travel: Travel) -> Option<&'static str> {
    Some(if travel.forward >= DASH {
        "Dashes"
    } else if travel.forward >= STEP {
        "Steps forward"
    } else if travel.back >= LEAP + 2. {
        "Leaps back"
    } else if travel.back >= STEP {
        "Steps back"
    } else if travel.sideways >= STEP {
        "Steps aside"
    } else if travel.turn >= 80. {
        "Turns around"
    } else {
        return None;
    })
}

/// An attack in a few words, with how the enemy moves in it: "Dash slash",
/// "Slash, leaps back".
pub fn describe<'a>(
    blows: impl IntoIterator<Item = &'a Blow>,
    (first, last): (Travel, Travel),
) -> Option<String> {
    let Some(hits) = words(blows) else {
        return moves(first).map(str::to_owned);
    };
    let mut text = hits;
    if first.forward >= DASH {
        let single = text.starts_with(|c: char| c.is_ascii_alphabetic()) && !text.contains('→');
        text = if single {
            format!("Dash {}", text.to_lowercase())
        } else {
            format!("Dash → {}", text.to_lowercase())
        };
    }
    if last.back >= LEAP {
        text.push_str(", leaps back");
    }
    Some(text)
}

/// More kinds of hits in a row than this are only counted.
const MAX_PARTS: usize = 2;

/// An attack's hits in a few words.
pub fn words<'a>(blows: impl IntoIterator<Item = &'a Blow>) -> Option<String> {
    let mut parts: Vec<(Kind, Option<Element>, usize)> = Vec::new();
    let mut hits = 0;
    for blow in blows {
        hits += 1;
        match parts.last_mut() {
            Some((kind, element, count)) if *kind == blow.kind => {
                *count += 1;
                if *element != blow.element {
                    *element = None;
                }
            }
            _ => parts.push((blow.kind, blow.element, 1)),
        }
    }
    if parts.iter().any(|(kind, ..)| *kind == Kind::Grab) {
        return Some("Grab".into());
    }
    let mut text = if parts.len() > MAX_PARTS {
        format!("{hits} hits")
    } else {
        let parts: Vec<String> = (parts.iter())
            .map(|(kind, element, count)| {
                let element = element.and_then(element_word);
                let kind = match (kind.word(), count) {
                    (word, 1) => word.to_owned(),
                    ("slash", _) => "slashes".into(),
                    (word, _) => format!("{word}s"),
                };
                let count = (*count > 1).then(|| count.to_string());
                (count.into_iter())
                    .chain(element.map(str::to_owned))
                    .chain([kind])
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        parts.join(" → ")
    };
    text.get_mut(0..1)?.make_ascii_uppercase();
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::{Blow, Element, Kind, Travel, describe, merged, words};

    fn blow(at: f32, kind: Kind, element: Option<Element>) -> Blow {
        Blow { at, kind, element }
    }

    #[test]
    fn attacks_are_told_by_their_hits() {
        use Kind::{Blast, Grab, Shot, Slash, Strike, Thrust};
        let holy = Some(Element::Holy);
        let said = |blows: &[(Kind, Option<Element>)]| {
            let blows: Vec<Blow> = (blows.iter().zip(0u8..))
                .map(|((kind, element), at)| blow(at.into(), *kind, *element))
                .collect();
            words(&blows).unwrap_or_default()
        };
        assert_eq!(said(&[(Slash, None)]), "Slash");
        assert_eq!(
            said(&[(Slash, None), (Strike, holy)]),
            "Slash → holy strike"
        );
        assert_eq!(said(&[(Shot, holy), (Shot, holy)]), "2 holy shots");
        assert_eq!(said(&[(Slash, None), (Slash, holy)]), "2 slashes");
        assert_eq!(
            said(&[(Slash, None), (Strike, None), (Thrust, None)]),
            "3 hits"
        );
        assert_eq!(said(&[(Slash, None), (Grab, None)]), "Grab");
        assert_eq!(said(&[(Blast, None)]), "Blast");
        assert_eq!(said(&[]), "");
    }

    #[test]
    fn moving_far_is_part_of_the_attack() {
        let travel = |forward, back, sideways| Travel {
            forward,
            back,
            sideways,
            turn: 0.,
        };
        let still = Travel::default();
        let (dash, away) = (travel(9., 0., 0.), travel(0., 6., 0.));
        let slash = blow(1., Kind::Slash, None);
        let two = [slash, blow(2., Kind::Slash, None)];
        let said = |blows: &[Blow], ends| describe(blows, ends).unwrap_or_default();
        assert_eq!(said(&[slash], (still, still)), "Slash");
        assert_eq!(said(&[slash], (dash, still)), "Dash slash");
        assert_eq!(said(&two, (dash, away)), "Dash → 2 slashes, leaps back");
        assert_eq!(said(&[], (dash, still)), "Dashes");
        assert_eq!(said(&[], (travel(0., 0., 7.), still)), "Steps aside");
        assert_eq!(said(&[], (still, still)), "");
    }

    #[test]
    fn hits_at_the_same_time_are_one() {
        use Kind::{Blast, Grab, Slash, Strike};
        let holy = Some(Element::Holy);
        // One hit for each phase.
        let phases = [blow(0.9, Slash, None), blow(0.9, Slash, holy)];
        assert_eq!(merged(&phases), [blow(0.9, Slash, None)]);
        // A hammer and the burst it leaves, then a burst by itself.
        let hammer = [
            blow(1.9, Strike, holy),
            blow(2., Blast, holy),
            blow(3., Blast, holy),
        ];
        assert_eq!(merged(&hammer), [hammer[0], hammer[2]]);
        let grab = [blow(1., Strike, None), blow(1.02, Grab, None)];
        assert_eq!(merged(&grab), [blow(1., Grab, None)]);
    }
}
