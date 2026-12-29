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
use veyveytool_fights::uses::attack;
use veyveytool_formats::pwv::{self, Body, State};
use veyveytool_havok::LookAt;
use veyveytool_simulation::{
    body::{self, PARTS},
    boss::Build,
    capsule::Capsule,
    courses,
    moving::{During, Lunge, Moves, Room},
    player::{Clip, Kind, Turns},
    swings::{Files, Strike},
    touch::{self, Throw},
    turning,
    turning::{Chain, Does, Modifier, Turn, Turning},
};
use veyveytool_viewport::{
    Animation, BoneTurn, Posing,
    glam::{Mat4, Vec3},
};

/// The model of the Beast Clergyman and Maliketh, the only one known to move its bones
/// straight from place to place between two frames. Nothing in the files says so.
const MIXES_PLACES: u32 = 2110;
/// The model of the Fire Giant, who leans with the ground. One of the modifiers that should
/// turn him has no effect in recorded fights.
const LEANS: u32 = 4760;
const WITHOUT_EFFECT: i32 = 0;

/// The Beast Clergyman, Malenia and the Fire Giant's first phase, by their numbers among all
/// enemies without the last three digits. In recorded fights, hits on them don't push the
/// player back as those on others do. Nothing in the files says so.
const NEVER_PUSH_BACK: [i32; 3] = [21_100, 21_200, 47_600];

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
    /// What the events of each animation say about the player's way, without the motion.
    clips: HashMap<u32, Clip>,
    /// The same with the motion, once it was needed.
    moving: RefCell<HashMap<u32, Arc<Clip>>>,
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
    build: Build,
    /// What the events of each animation say about its way, without the motion.
    moves: HashMap<u32, Moves>,
    /// The same with the motion, once it was needed.
    moving: RefCell<HashMap<u32, Arc<Moves>>>,
    limbs: Vec<Limb>,
    /// How the events of each animation change groups of limbs.
    changes: HashMap<u32, Vec<During<Change>>>,
    params: Arc<GameParams>,
    /// Whether its hits push the player back who made them.
    pushes_back: bool,
}

/// A part of a boss that others touch.
struct Limb {
    /// Its bone in the model, and its shape in the space of the bone.
    bone: usize,
    shape: Capsule,
    body: Body,
}

/// What an event does to a group of limbs.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Change {
    group: u8,
    /// `None` for the one that they begin with.
    state: Option<State>,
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
        let mut clips = HashMap::new();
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
                // One without events goes by the one of all weapons and weights.
                let own = tae.animations.iter().filter(|one| !one.events.is_empty());
                clips.extend(own.filter_map(|one| {
                    let id = u32::try_from(set * u64::from(IN_A_SET) + one.id).ok()?;
                    Some((id, Ways::new(&one.events).of_player(id)))
                }));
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
            clips,
            moving: RefCell::default(),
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
            .filter(|(id, _)| i32::try_from(*id).is_ok_and(|id| attack(id).is_some()))
            .map(|(id, one)| (id, strikes(&one.events, &params, variation)));
        let turning = numbered().map(|(id, one)| (id, turns(&one.events)));
        let modifiers = self.look_ats(chr)?.into_iter().filter_map(modifier);
        let stature = data.enemy.npc_param.and_then(|npc| params.stature(npc));
        let stature = stature.unwrap_or_default();
        let model = self.bare_model(chr)?;
        let shown = data
            .enemy
            .npc_param
            .and_then(|npc| params.draw_mask_of(npc));
        let limbs = match stature.is_one_body {
            true => Vec::new(),
            false => self.limbs(chr, &model, shown.as_deref())?,
        };
        Ok(Boss {
            chr,
            limbs,
            changes: numbered()
                .map(|(id, one)| (id, changes(&one.events)))
                .filter(|(_, changes)| !changes.is_empty())
                .collect(),
            pushes_back: !(data.enemy.npc_param)
                .is_some_and(|npc| NEVER_PUSH_BACK.contains(&(npc / 1000))),
            build: Build {
                turns: stature.turns,
                room: Room {
                    radius: stature.radius,
                    height: stature.height,
                },
                is_one_body: stature.is_one_body,
            },
            moves: numbered()
                .map(|(id, one)| (id, Ways::new(&one.events).of_boss(id)))
                .collect(),
            moving: RefCell::default(),
            strikes: strikes.collect(),
            turning: turning.filter(|(_, events)| !events.is_empty()).collect(),
            modifiers: modifiers
                .filter(|one| (chr, one.id) != (LEANS, WITHOUT_EFFECT))
                .collect(),
            animations: Animations {
                model,
                motions: all().map(|one| (one.id, one.motion)).collect(),
                read: RefCell::default(),
            },
            pose: RefCell::default(),
            params,
        })
    }

    /// The parts of an enemy that others touch.
    fn limbs(&self, chr: u32, model: &Model, shown: Option<&[u8]>) -> Result<Vec<Limb>> {
        /// The game turns these towards the player, which their animations don't show.
        const TURNED: [&str; 2] = ["Head", "Neck"];
        let path = format!("/chr/c{chr:04}.chrbnd.dcx");
        let raw = self.source().read(&path)?;
        veyveytool_formats::bnd::with_entries(&raw, |entries| {
            let file = |extension: &str| {
                let name = format!("c{chr:04}.{extension}");
                let mut entries = entries.iter();
                let file = entries.find(|one| one.file_name_eq_ascii_ci(name.as_bytes()));
                let file = file.with_context(|| format!("No {name} in {path}"))?;
                file.data_cow()
            };
            let limbs = veyveytool_havok::ragdoll(&file("hkx")?)?;
            let bodies = pwv::read(&file("hkxpwv")?)?;
            let limbs = limbs.into_iter().zip(bodies).filter_map(|(limb, body)| {
                let limb = limb.filter(|limb| !TURNED.contains(&limb.bone.as_str()))?;
                let is_shown = |part| shown.is_none_or(|shown| shown.contains(&part));
                let mut bones = model.rig.flver.bones.iter();
                Some(Limb {
                    bone: bones.position(|bone| bone.name.eq_ignore_ascii_case(&limb.bone))?,
                    shape: Capsule {
                        ends: limb.ends,
                        radius: limb.radius,
                    },
                    body: Some(body).filter(|body| body.part.is_none_or(is_shown))?,
                })
            });
            Ok(limbs.collect())
        })
        .with_context(|| format!("Read {path}"))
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

/// The events of an animation that change what limbs do when others touch them.
fn changes(events: &[Event]) -> Vec<During<Change>> {
    const CHANGES: i32 = 500;
    /// The value that stands for 0, which itself changes nothing.
    const FIRST: u8 = 4;
    let changes = events.iter().filter(|event| event.kind == CHANGES);
    let changes = changes.filter_map(|event| {
        let [group, state, ..] = event.param_i32(0)?.to_le_bytes();
        let state = match state {
            0 => None,
            FIRST => Some(State(0)),
            state => Some(State(state)),
        };
        Some(during(event, Change { group, state }))
    });
    changes.collect()
}

/// The events of an animation that say how whoever plays it goes, in the order of the file.
struct Ways<'a>(Vec<&'a Event>);

fn during<T>(event: &Event, does: T) -> During<T> {
    During {
        from: event.start,
        until: event.end,
        does,
    }
}

impl<'a> Ways<'a> {
    const DOES: i32 = 0;
    const FADES_IN: i32 = 16;
    const TURNS: i32 = 224;
    const AIMS: i32 = 705;
    const IGNORES: i32 = 706;

    fn new(events: &'a [Event]) -> Self {
        let mut events: Vec<&Event> = events.iter().collect();
        events.sort_unstable_by_key(|event| event.place);
        Self(events)
    }

    fn of(&self, kind: i32) -> impl Iterator<Item = &'a Event> {
        let events = self.0.iter().copied();
        events.filter(move |event| event.kind == kind)
    }

    /// Those that say a number, with it.
    fn numbers(&self, kind: i32) -> Vec<During<f32>> {
        let numbers = (self.of(kind)).filter_map(|event| Some(during(event, event.param_f32(0)?)));
        numbers.collect()
    }

    /// The events that do one of some things.
    fn does(&self, things: &[i32]) -> Vec<During<()>> {
        let does = self.of(Self::DOES).filter(|event| {
            let does = event.param_i32(0);
            does.is_some_and(|does| things.contains(&does))
        });
        does.map(|event| during(event, ())).collect()
    }

    /// Those of everyone. How long it fades in and whether it repeats isn't in it.
    fn moves(&self) -> Moves {
        /// These let others through.
        const PASSES: [i32; 2] = [39, 50];
        /// `None` for one without all of its parameters.
        fn lunge(event: &Event) -> Option<Lunge> {
            let number = |place| event.param_f32(place);
            Some(Lunge {
                usual: number(1)?,
                least: number(2)?,
                most: number(3)?,
                side: number(4)?,
                short_of: number(5)?,
            })
        }
        let lunges = self.of(tae::LUNGE);
        let lunges = lunges.filter_map(|event| Some(during(event, lunge(event)?)));
        Moves {
            turns: self.numbers(Self::TURNS),
            aims: self.numbers(Self::AIMS),
            lunges: lunges.collect(),
            passes: self.does(&PASSES),
            ..Moves::default()
        }
    }

    fn of_boss(&self, animation: u32) -> Moves {
        /// Animations below this are for standing and walking.
        const REPEATS_BELOW: u32 = 3000;
        let fades_in = self.of(Self::FADES_IN).next();
        Moves {
            repeats: animation % IN_A_SET < REPEATS_BELOW,
            fades_in: fades_in.map_or(0., |event| event.end),
            ..self.moves()
        }
    }

    fn of_player(&self, animation: u32) -> Clip {
        const HOLDS: i32 = 7;
        const WALKS: i32 = 11;
        const LEAVES_STICK: i32 = 110;
        const RECOILS: i32 = 72;
        const SHARE: i32 = 226;
        /// The kinds of events that put an effect on someone, and the effect with which they
        /// can walk on early.
        const EFFECTS: [i32; 5] = [66, 67, 302, 331, 401];
        const WALKS_EARLY: i32 = 102_051;
        let turns = self.of(Self::TURNS).filter_map(|event| {
            let [only_locked_on, priority, ..] = event.param_i32(1)?.to_le_bytes();
            let turns = Turns {
                speed: event.param_f32(0)?,
                only_locked_on: only_locked_on != 0,
                priority: priority as i8,
            };
            Some(during(event, turns))
        });
        let early = self.0.iter().filter(|event| {
            EFFECTS.contains(&event.kind) && event.param_i32(0) == Some(WALKS_EARLY)
        });
        let recoils = self.of(Self::DOES).filter_map(|event| {
            let seconds = event.param_f32(1).filter(|seconds| *seconds > 0.);
            let seconds = seconds.filter(|_| event.param_i32(0) == Some(RECOILS))?;
            Some(during(event, seconds))
        });
        let shares = self.of(SHARE).filter_map(|event| {
            let [percent, ..] = event.param_i32(0)?.to_le_bytes();
            Some(during(event, f32::from(percent) / 100.))
        });
        let fades_in = self.of(Self::FADES_IN).map(|event| event.end - event.start);
        Clip {
            animation,
            moves: Arc::new(Moves {
                repeats: Kind::of(animation).repeats(),
                fades_in: fades_in.fold(0., f32::max),
                ..self.moves()
            }),
            turns: turns.collect(),
            ignores: self.numbers(Self::IGNORES),
            holds: self.does(&[HOLDS]),
            leaves_stick: self.does(&[LEAVES_STICK]),
            walks: self.does(&[WALKS]),
            walks_early: early.map(|event| during(event, ())).collect(),
            recoils: recoils.collect(),
            shares: shares.collect(),
        }
    }
}

/// The motion of an animation, with what its events say.
fn moving(animations: &Animations, animation: u32, moves: &Moves) -> Arc<Moves> {
    let motion = animations.get(animation);
    Arc::new(Moves {
        motion: motion.and_then(|motion| motion.root_motion.clone()),
        ..moves.clone()
    })
}

impl Player {
    /// How an animation moves the player. `None` for one that the game's files don't have.
    pub fn clip(&self, animation: u32) -> Option<Arc<Clip>> {
        if let Some(clip) = self.moving.borrow().get(&animation) {
            return Some(Arc::clone(clip));
        }
        let clip = self.clips.get(&animation);
        let clip = clip.or_else(|| self.clips.get(&(animation % IN_A_SET)))?;
        let clip = Arc::new(Clip {
            animation,
            moves: moving(&self.animations, animation, &clip.moves),
            ..clip.clone()
        });
        let mut moving = self.moving.borrow_mut();
        moving.insert(animation, Arc::clone(&clip));
        Some(clip)
    }
}

impl Boss {
    /// How an animation moves it. `None` for one that the game's files don't have.
    pub fn moves(&self, animation: u32) -> Option<Arc<Moves>> {
        if let Some(moves) = self.moving.borrow().get(&animation) {
            return Some(Arc::clone(moves));
        }
        let moves = moving(
            &self.animations,
            animation,
            Self::about(&self.moves, animation)?,
        );
        let mut moving = self.moving.borrow_mut();
        moving.insert(animation, Arc::clone(&moves));
        Some(moves)
    }

    /// Its body before the fight.
    pub fn at_rest(&self) -> Turning {
        Turning::new(self.modifiers.iter().cloned())
    }

    /// What is known about an animation, which another phase can share.
    fn about<T>(all: &HashMap<u32, T>, animation: u32) -> Option<&T> {
        all.get(&animation)
            .or_else(|| all.get(&(animation % IN_A_SET)))
    }

    /// Its bones at some time of an animation, in the space of its model. `None` when its
    /// motion can't be read.
    pub fn bones(&self, animation: u32, time: f32, turns: &[Turn]) -> Option<Arc<Vec<Mat4>>> {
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

impl courses::Files for Fighters<'_> {
    fn build(&self) -> Build {
        self.boss.build
    }

    fn boss(&self, animation: u32) -> Option<Arc<Moves>> {
        self.boss.moves(animation)
    }

    fn player(&self, animation: u32) -> Option<Arc<Clip>> {
        self.player.clip(animation)
    }

    fn lock_point(&self, animation: u32, time: f32) -> Vec3 {
        /// The number of the point in the models.
        const POINT: i16 = 220;
        let bones = self.boss.bones(animation, time, &[]);
        let rig = &self.boss.animations.model.rig;
        let point = bones.and_then(|bones| rig.dummies(&bones, POINT).first().copied());
        point.unwrap_or_default()
    }

    fn limbs(&self, animation: u32, time: f32) -> Vec<touch::Limb> {
        if self.boss.limbs.is_empty() {
            return Vec::new();
        }
        let Some(bones) = self.boss.bones(animation, time, &[]) else {
            return Vec::new();
        };
        let changes = Boss::about(&self.boss.changes, animation);
        let limbs = self.boss.limbs.iter().map(|limb| {
            let changes = changes.into_iter().flatten().rev();
            let mut changes = changes.filter(|change| {
                change.does.group == limb.body.group && change.from <= time && time <= change.until
            });
            let changed = changes.next().and_then(|change| change.does.state);
            touch::Limb {
                shape: limb.shape.placed(&bones[limb.bone]),
                blocks: changed.unwrap_or(limb.body.state).blocks(),
            }
        });
        limbs.collect()
    }

    fn throw(&self, attack: u32) -> Option<Throw> {
        let knockback = self.boss.params.knockback(i32::try_from(attack).ok()?)?;
        Some(Throw {
            distance: knockback.distance,
            holds: knockback.holds,
            slows: knockback.slows,
        })
    }

    fn recoil(&self, attack: u32) -> Option<f32> {
        let attack = i32::try_from(attack)
            .ok()
            .filter(|_| self.boss.pushes_back)?;
        self.boss.params.own_knockback(attack)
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
            place: 0,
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

    #[test]
    fn an_event_can_make_limbs_block_again() {
        let change = |state| {
            event(
                500,
                [
                    i32::from_le_bytes([6, state, 0, 0]),
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
            )
        };
        let found = changes(&[change(1), change(0), change(4)]);
        let found = found
            .into_iter()
            .map(|change| (change.does.group, change.does.state));
        // 0 leaves them as they are, and 4 stands for the state 0.
        let expected = [Some(State(1)), None, Some(State(0))];
        assert_eq!(found.collect::<Vec<_>>(), expected.map(|state| (6, state)));
    }
}
