//! What `veyveytool-simulation` needs to know about a boss and the player, from the files
//! of Elden Ring.
use crate::{
    Catalog, EnemyData, Event,
    model::{Behavior, GameParams, Hit, Model},
    tae,
};
use anyhow::{Context, Result};
use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    sync::Arc,
};
use veyveytool_havok::LookAt;
use veyveytool_simulation::{
    body::{self, PARTS},
    capsule::Capsule,
    swings::{Files, Strike},
    turning,
    turning::{Chain, Does, Modifier, Turn, Turning},
};
use veyveytool_viewport::{Animation, BoneTurn, Posing, glam::Mat4};

/// The model of the Beast Clergyman and Maliketh, the only one known to move its bones
/// straight from place to place between two frames. Nothing in the files says so.
const MIXES_PLACES: u32 = 2110;
/// The model of the Fire Giant, who leans with the ground. One of the modifiers that should
/// turn him has no effect in recorded fights.
const LEANS: u32 = 4760;
const WITHOUT_EFFECT: i32 = 0;

/// The numbers of animations are the same in every phase, below this.
const IN_A_SET: u32 = 1_000_000;

/// The animations of a model, each read when it is needed first.
struct Animations {
    model: Model,
    /// The motion that each animation plays, where that is another one's.
    motions: HashMap<u64, u64>,
    read: RefCell<HashMap<u32, Option<Arc<Animation>>>>,
}

impl Animations {
    fn get(&self, id: u32) -> Option<Arc<Animation>> {
        let read = || {
            let (own, usual) = (u64::from(id), u64::from(id % IN_A_SET));
            let motion = |id| self.motions.get(&id).copied();
            let tries = [motion(own), Some(own), motion(usual), Some(usual)];
            let mut tries = tries.into_iter().flatten();
            tries.find_map(|id| self.model.animation(id).ok().flatten())
        };
        let mut animations = self.read.borrow_mut();
        animations
            .entry(id)
            .or_insert_with(|| read().map(Arc::new))
            .clone()
    }
}

/// How the player's body is posed in their animations.
pub struct Player {
    animations: Animations,
    /// The bones of the model that carry [`PARTS`].
    bones: [usize; PARTS.len()],
}

/// What a boss hits with, and how it is posed in its animations.
pub struct Boss {
    animations: Animations,
    chr: u32,
    /// Those of each animation, with their shapes.
    strikes: HashMap<u32, (Vec<Strike>, Vec<Vec<Hit>>)>,
    turning: HashMap<u32, Vec<turning::Event>>,
    modifiers: Vec<Modifier>,
    pose: RefCell<Option<Pose>>,
}

/// How a boss was posed last. All its strikes of one moment share it.
struct Pose {
    animation: u32,
    time: f32,
    turns: Vec<Turn>,
    bones: Arc<Vec<Mat4>>,
}

/// Both, as they fight each other.
pub struct Fighters<'a> {
    pub boss: &'a Boss,
    pub player: &'a Player,
}

impl Catalog {
    /// The body of the player.
    pub fn simulated_player(&self) -> Result<Player> {
        const MODEL: u32 = 0;
        const FILE: &str = "/chr/c0000.anibnd.dcx";
        let model = self.bare_model(MODEL)?;
        let mut motions = HashMap::new();
        let raw = self.source().read(FILE)?;
        veyveytool_formats::bnd::with_entries(&raw, |entries| {
            for entry in entries {
                let name = entry.name();
                let name = name.rsplit(['\\', '/']).next().unwrap_or_default();
                let set = name
                    .strip_prefix('a')
                    .and_then(|name| name.strip_suffix(".tae"));
                let Some(set) = set.and_then(|set| set.parse::<u64>().ok()) else {
                    continue;
                };
                let tae = tae::parse(&entry.data_cow()?).with_context(|| format!("Read {name}"))?;
                let own = tae.animations.iter().map(|one| {
                    let id = set * u64::from(IN_A_SET) + one.id;
                    (id, one.motion)
                });
                motions.extend(own.filter(|(id, motion)| id != motion));
            }
            Ok(())
        })?;
        let mut bones = [0; PARTS.len()];
        for (bone, part) in bones.iter_mut().zip(&PARTS) {
            let mut all = model.rig.flver.bones.iter();
            *bone = (all.position(|bone| bone.name.eq_ignore_ascii_case(part.bone)))
                .with_context(|| format!("The player has no bone {}", part.bone))?;
        }
        Ok(Player {
            animations: Animations {
                model,
                motions,
                read: RefCell::default(),
            },
            bones,
        })
    }

    /// How a boss hits.
    pub fn simulated_boss(&self, data: &EnemyData) -> Result<Boss> {
        let chr = data.enemy.chr;
        let params = self
            .params()
            .context("The game's parameters can't be read")?;
        let own = data.enemy.behavior_variation;
        let variation = own.unwrap_or_else(|| params.behavior_variation(chr));
        let all = || data.tae.iter().flat_map(|tae| &tae.animations);
        let numbered = || all().filter_map(|one| Some((u32::try_from(one.id).ok()?, one)));
        let strikes = numbered()
            .filter(|(id, _)| (3000..4000).contains(&(id % IN_A_SET)))
            .map(|(id, one)| (id, strikes(&one.events, &params, variation)));
        let turning = numbered().map(|(id, one)| (id, turns(&one.events)));
        let modifiers = self.look_ats(chr)?.into_iter().filter_map(modifier);
        Ok(Boss {
            chr,
            strikes: strikes.collect(),
            turning: turning.filter(|(_, events)| !events.is_empty()).collect(),
            modifiers: modifiers
                .filter(|one| (chr, one.id) != (LEANS, WITHOUT_EFFECT))
                .collect(),
            animations: Animations {
                model: self.bare_model(chr)?,
                motions: all().map(|one| (one.id, one.motion)).collect(),
                read: RefCell::default(),
            },
            pose: RefCell::default(),
        })
    }

    /// What lets a model turn towards its target.
    fn look_ats(&self, chr: u32) -> Result<Vec<LookAt>> {
        let path = format!("/chr/c{chr:04}.behbnd.dcx");
        if !self.source().exists(&path) {
            return Ok(Vec::new());
        }
        let raw = self.source().read(&path)?;
        veyveytool_formats::bnd::with_entries(&raw, |entries| {
            let types = entries
                .iter()
                .find(|one| one.ends_with_ascii_ci(b".compendium"));
            let types = types.map(|types| veyveytool_havok::parse_compendium(&types.data_cow()?));
            let types = types.transpose().with_context(|| format!("Read {path}"))?;
            let files = entries.iter().filter(|one| one.ends_with_ascii_ci(b".hkx"));
            let files = files
                .map(|file| file.data_cow())
                .collect::<Result<Vec<_>>>()?;
            let files = files.iter().map(|file| &**file);
            Ok(veyveytool_havok::look_ats(files, types.as_ref()))
        })
    }
}

/// `None` for one that the game leaves out because a part of it has no bones.
fn modifier(look: LookAt) -> Option<Modifier> {
    let chains = look.chains.iter().map(|chain| {
        Some(Chain {
            first: usize::try_from(chain.first).ok()?,
            last: usize::try_from(chain.last).ok()?,
            share: chain.share,
            gains: chain.gains,
        })
    });
    Some(Modifier {
        id: look.id,
        is_sideways_first: look.is_sideways_first,
        most: look.most,
        least: look.least,
        senses: look.senses,
        chains: chains.collect::<Option<_>>()?,
    })
}

/// The strikes of an animation with their shapes. One that takes a slot without hurting
/// anyone has none.
fn strikes(events: &[Event], params: &GameParams, variation: i32) -> (Vec<Strike>, Vec<Vec<Hit>>) {
    const WITH_SLOT: i32 = 1;
    const WITHOUT: i32 = 2;
    let strikes = events.iter().filter_map(|event| {
        let slot = match event.kind {
            WITH_SLOT => event.param_i32(1).filter(|slot| *slot >= 0),
            WITHOUT => None,
            _ => return None,
        };
        let behavior = params.behavior(variation, event.param_i32(2)?);
        let (attack, mut hits) = match behavior {
            Some(Behavior::Attack { atk, hits }) if params.can_hurt(atk) => (atk, hits),
            _ if slot.is_some() => (0, Vec::new()),
            _ => return None,
        };
        hits.retain(|hit| hit.dmy1 >= 0 && hit.radius > 0.);
        let strike = Strike {
            from: event.start,
            until: event.end,
            slot,
            state: (event.param_i32(3).unwrap_or(0) as u32 >> 16) as u16,
            attack: u32::try_from(attack).ok()?,
            ignores_dodges: params.ignores_dodges(attack),
            spares_jumps: params.spares_jumps(attack),
        };
        Some((strike, hits))
    });
    strikes.unzip()
}

/// The events of an animation that turn who plays it.
fn turns(events: &[Event]) -> Vec<turning::Event> {
    const HOLD: i32 = 703;
    let events = events.iter().filter_map(|event| {
        let does = match event.kind {
            tae::TURN => {
                // Below 0 it leaves them to the modifier.
                let side = |place| event.param_f32(place).filter(|angle| *angle >= 0.);
                Does::SwitchesOn {
                    modifier: event.param_i32(4)?,
                    priority: event.param_i32(5)?.to_le_bytes()[1],
                    most: [0, 1, 2, 3].map(side),
                    least: [6, 7, 8, 9].map(side),
                }
            }
            HOLD if event.param_i32(0)?.to_le_bytes()[0] != 0 => Does::Holds,
            _ => return None,
        };
        Some(turning::Event {
            from: event.start,
            until: event.end,
            does,
        })
    });
    events.collect()
}

impl Boss {
    /// Its body before the fight.
    pub fn at_rest(&self) -> Turning {
        Turning::new(self.modifiers.iter().cloned())
    }

    /// What is known about an animation, which another phase can share.
    fn about<T>(all: &HashMap<u32, T>, animation: u32) -> Option<&T> {
        all.get(&animation)
            .or_else(|| all.get(&(animation % IN_A_SET)))
    }

    /// `None` when its motion can't be read.
    fn bones(&self, animation: u32, time: f32, turns: &[Turn]) -> Option<Arc<Vec<Mat4>>> {
        if let Some(pose) = &*self.pose.borrow()
            && (pose.animation, pose.time, &*pose.turns) == (animation, time, turns)
        {
            return Some(Arc::clone(&pose.bones));
        }
        let motion = self.animations.get(animation)?;
        let turned = turns.iter().map(|turn| BoneTurn {
            first: turn.first,
            last: turn.last,
            axis: turn.axis,
            angle: turn.angle,
        });
        let posing = Posing {
            turns: &turned.collect::<Vec<_>>(),
            mixes_places: self.chr == MIXES_PLACES,
        };
        let rig = &self.animations.model.rig;
        let bones = Arc::new(rig.bones_posed(Some(&motion), time, posing));
        self.pose.replace(Some(Pose {
            animation,
            time,
            turns: turns.to_vec(),
            bones: Arc::clone(&bones),
        }));
        Some(bones)
    }
}

impl Files for Fighters<'_> {
    fn strikes(&self, animation: u32) -> &[Strike] {
        Boss::about(&self.boss.strikes, animation).map_or(&[], |(strikes, _)| strikes)
    }

    fn turning(&self, animation: u32) -> &[turning::Event] {
        Boss::about(&self.boss.turning, animation).map_or(&[], Vec::as_slice)
    }

    fn leans(&self) -> bool {
        self.boss.chr == LEANS
    }

    fn hitboxes(&self, animation: u32, strike: usize, time: f32, turns: &[Turn]) -> Vec<Capsule> {
        /// The most places of the model that one shape is at.
        const PLACES: usize = 8;
        let hits =
            Boss::about(&self.boss.strikes, animation).and_then(|(_, hits)| hits.get(strike));
        let bones = OnceCell::new();
        let rig = &self.boss.animations.model.rig;
        let mut capsules = Vec::new();
        for hit in hits.into_iter().flatten() {
            let bones = bones.get_or_init(|| self.boss.bones(animation, time, turns));
            let Some(bones) = bones else { break };
            let places = |dummy: i16| match dummy {
                0.. => rig.dummies(bones, dummy % 1000),
                _ => Vec::new(),
            };
            let (starts, ends) = (places(hit.dmy1), places(hit.dmy2));
            for (place, start) in starts.into_iter().enumerate().take(PLACES) {
                let end = ends.get(place).or(ends.first()).copied();
                capsules.push(Capsule {
                    ends: [start, end.unwrap_or(start)],
                    radius: hit.radius,
                });
            }
        }
        capsules
    }

    fn body(&self, animation: u32, time: f32) -> [Capsule; PARTS.len()] {
        let motion = self.player.animations.get(animation);
        let rig = &self.player.animations.model.rig;
        let bones = rig.bones_at(motion.as_deref(), time);
        body::placed(&self.player.bones.map(|bone| bones[bone]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: i32, params: [i32; 10]) -> Event {
        Event {
            kind,
            start: 0.5,
            end: 1.,
            params: params.iter().flat_map(|one| one.to_le_bytes()).collect(),
        }
    }

    #[test]
    fn an_event_can_leave_limits_to_the_modifier() {
        let angles = |angles: [f32; 4]| angles.map(|angle| angle.to_bits() as i32);
        let [up, down, right, left] = angles([10., -1., 30., 0.]);
        let [a, b, c, d] = angles([-1., 5., -1., -1.]);
        // The priority is the second byte.
        let turn = event(tae::TURN, [up, down, right, left, 7, 0x0302, a, b, c, d]);
        let does = Does::SwitchesOn {
            modifier: 7,
            priority: 3,
            most: [Some(10.), None, Some(30.), Some(0.)],
            least: [None, Some(5.), None, None],
        };
        let holds = |on| event(703, [on, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let found = turns(&[turn, holds(0), holds(1)]);
        let found: Vec<Does> = found.into_iter().map(|event| event.does).collect();
        assert_eq!(found, [does, Does::Holds]);
    }
}
