//! The enemy's 3D model and its animations, read on demand: the FLVER from
//! the chrbnd, the Havok skeleton and per-animation HKX files from the anibnd
//! (Elden Ring splits animations into `_divNN` binders, each with its own
//! type compendium). Dark Souls II uses morpheme: the rig from the network
//! (`.nmb`) and compressed clips (`.nsa`) from `/morpheme4/chr/`.
use anyhow::Result;
use std::{collections::BTreeMap, sync::Arc};
pub use veyveytool_viewport::glam::{Mat4, Vec2, Vec3};
pub use veyveytool_viewport::{
    Animation, Camera, Overlay, Renderer, Rig, View, player_polar, player_position, root_motion,
    shrink,
};

/// Maximum decoded albedo mip size, independent of the frame resolution.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub enum TextureQuality {
    Low,
    #[default]
    High,
    Full,
}

/// Settings of the 3D viewer.
#[derive(
    Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(default)]
pub struct ViewerSettings {
    pub texture_quality: TextureQuality,
}

impl TextureQuality {
    pub const ALL: [Self; 3] = [Self::Low, Self::High, Self::Full];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::High => "High",
            Self::Full => "Full",
        }
    }

    pub fn max_size(self) -> u32 {
        match self {
            Self::Low => 512,
            Self::High => 2048,
            Self::Full => u32::MAX,
        }
    }
}

struct AnimFile {
    data: Vec<u8>,
    compendium: Option<usize>,
}

pub use crate::effects::{Effects, Sprite};
pub use veyveytool_params::{Behavior, GameParams, Hit};
use veyveytool_viewport::glam::Quat;
pub use veyveytool_viewport::{Blast, Figure, Ghost, GroundZone, HitShape, SpriteTextures, Trail};

pub struct Model {
    pub rig: Rig,
    /// Mask groups shown by default: NpcParam's display mask, else a guess.
    pub default_masks: Vec<u8>,
    /// Attack params of the game and this model's behavior variation.
    pub params: Option<(Arc<GameParams>, i32)>,
    pub source: String,
    files: BTreeMap<u64, AnimFile>,
    compendiums: Vec<veyveytool_havok::Compendium>,
    /// Dark Souls II: the morpheme rig its clips decode against.
    morpheme: Option<veyveytool_morpheme::Network>,
    pub notes: Vec<String>,
}

/// `a00_3000.hkx` -> 3000, `a000_003000.hkx` -> 3000, `a001_020000` -> 1020000.
pub fn animation_id(name: &str) -> Option<u64> {
    let base = name.rsplit(['\\', '/']).next()?.to_lowercase();
    let stem = base.strip_suffix(".hkx")?.strip_prefix('a')?;
    let (major, minor) = stem.split_once('_')?;
    let scale = 10u64.checked_pow(minor.len() as u32)?;
    Some(major.parse::<u64>().ok()? * scale + minor.parse::<u64>().ok()?)
}

impl Model {
    /// The mask groups an enemy with this model shows.
    pub fn parts<'a>(&'a self, enemy: &'a crate::EnemyData) -> &'a [u8] {
        (enemy.parts.as_ref())
            .filter(|parts| self.rig.shows(parts))
            .unwrap_or(&self.default_masks)
    }

    pub fn animation_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.files.keys().copied()
    }

    pub fn has_animation(&self, id: u64) -> bool {
        self.files.contains_key(&id)
    }

    pub fn animation(&self, id: u64) -> Result<Option<Animation>> {
        let Some(file) = self.files.get(&id) else {
            return Ok(None);
        };
        if let Some(net) = &self.morpheme {
            return Ok(Some(veyveytool_morpheme::animation(&file.data, net)?));
        }
        let comp = file.compendium.and_then(|c| self.compendiums.get(c));
        Ok(veyveytool_havok::parse_with_compendium(&file.data, comp)?.animation)
    }

    /// What an animation event's behavior judge id invokes (attack hits).
    pub fn behavior(&self, judge: i32) -> Option<Behavior> {
        let (params, variation) = self.params.as_ref()?;
        params.behavior(*variation, judge)
    }

    /// Every effect `events` can show: attached by an event, or carried by
    /// a bullet an event fires (and the bullets it creates).
    pub fn effect_ids<'a>(
        &self,
        events: impl IntoIterator<Item = &'a veyveytool_tae::Event>,
        variation: Option<i32>,
    ) -> std::collections::BTreeSet<i32> {
        let mut out = std::collections::BTreeSet::new();
        let params = self.params.as_ref().map(|(p, _)| p);
        for e in events {
            if e.kind == crate::effects::SPAWN_EFFECT {
                out.extend(crate::effects::event_effects(std::slice::from_ref(e)).map(|x| x.0));
            }
            let (Some(params), Some(variation), true) = (params, variation, e.kind == 2) else {
                continue;
            };
            if let Some(Behavior::Bullet(bullet)) = e
                .param_i32(2)
                .and_then(|judge| params.behavior(variation, judge))
            {
                out.extend(
                    params
                        .bullet_tree(bullet)
                        .iter()
                        .map(|n| n.flight.sfx)
                        .filter(|id| *id > 0),
                );
            }
        }
        out
    }

    /// The effects the animation's events attach to dummy polys, following
    /// them as the model moves; an event's end stops its emitters and what
    /// was emitted plays out.
    fn event_sprites(
        &self,
        events: &[veyveytool_tae::Event],
        animation: Option<&Animation>,
        time: f32,
        effects: &Effects,
        out: &mut Vec<Sprite>,
    ) {
        let now = root_motion(animation, time).inverse();
        let length = animation.map_or(time, |a| a.duration).max(time);
        // Poses are sampled at 30 fps and shared by every particle; cache skeleton FK
        // by frame so multiple dummy polys on the same frame never recompute bones_at.
        let frame_bones: std::cell::RefCell<rustc_hash::FxHashMap<i32, (Mat4, Vec<Mat4>)>> =
            Default::default();
        let poses: std::cell::RefCell<rustc_hash::FxHashMap<(i16, i32), Vec<Mat4>>> =
            Default::default();
        let at_idx = |dmy: i16, clip: f32, k: usize| -> Mat4 {
            let frame = (clip.clamp(0.0, length) * 30.0).round() as i32;
            let mut poses_map = poses.borrow_mut();
            let list = poses_map.entry((dmy, frame)).or_insert_with(|| {
                let mut fb = frame_bones.borrow_mut();
                let (root, bones) = fb.entry(frame).or_insert_with(|| {
                    let t = frame as f32 / 30.0;
                    (
                        now * root_motion(animation, t),
                        self.rig.bones_at(animation, t),
                    )
                });
                let r = *root;
                self.rig
                    .dummy_basis(bones, dmy)
                    .into_iter()
                    .map(|m| r * m)
                    .collect()
            });
            list.get(k).copied().unwrap_or(Mat4::IDENTITY)
        };
        let count_at = |dmy: i16, clip: f32| -> usize {
            let frame = (clip.clamp(0.0, length) * 30.0).round() as i32;
            let mut poses_map = poses.borrow_mut();
            let list = poses_map.entry((dmy, frame)).or_insert_with(|| {
                let mut fb = frame_bones.borrow_mut();
                let (root, bones) = fb.entry(frame).or_insert_with(|| {
                    let t = frame as f32 / 30.0;
                    (
                        now * root_motion(animation, t),
                        self.rig.bones_at(animation, t),
                    )
                });
                let r = *root;
                self.rig
                    .dummy_basis(bones, dmy)
                    .into_iter()
                    .map(|m| r * m)
                    .collect()
            });
            list.len()
        };
        for (n, e) in events
            .iter()
            .filter(|e| e.kind == crate::effects::SPAWN_EFFECT && e.start <= time)
            .enumerate()
        {
            let Some((id, dmy)) = crate::effects::event_effects(std::slice::from_ref(e)).next()
            else {
                continue;
            };
            let dmy = dmy % 1000;
            let age = time - e.start;
            if age > (e.end - e.start).max(0.0) + 6.0 {
                continue;
            }
            for k in 0..count_at(dmy, e.start).min(4) {
                let start = e.start;
                let place = |t: f32| at_idx(dmy, start + t, k);
                effects.play(
                    id,
                    age,
                    Some(e.end - e.start),
                    &place,
                    (n as u32) << 8 | k as u32,
                    out,
                );
            }
        }
    }

    /// Everything an animation has out at `time`: attack hits on the body
    /// (red), common behaviors (violet), and bullets (amber) — fired from
    /// their dummy poly at the moment of the event, many of them at the
    /// `target`, then flying, fanning out, leaving bullets along the way and
    /// exploding where they land, each as big and as long as its BulletParam
    /// says.
    pub fn active_at(
        &self,
        events: &[veyveytool_tae::Event],
        animation: Option<&Animation>,
        time: f32,
        variation: Option<i32>,
        target: Target,
        effects: Option<&Effects>,
    ) -> Active {
        let mut out = Active::default();
        if let Some(effects) = effects.filter(|e| !e.is_empty()) {
            self.event_sprites(events, animation, time, effects, &mut out.sprites);
        }
        let Some((params, _)) = self.params.as_ref() else {
            return out;
        };
        let Some(variation) = variation else {
            out.labels
                .push("Encounter behavior binding unavailable".into());
            return out;
        };
        let pose = |time| {
            let bones = self.rig.bones_at(animation, time);
            (Arc::new(bones), root_motion(animation, time))
        };
        let attacker = Attacker {
            events,
            variation,
            target,
            pose: &pose,
        };
        let now = (time, root_motion(animation, time));
        self.hits_at(params, attacker, now, effects, &mut out);
        out
    }

    /// The bullets that someone who moves in their own way has out at `time`, when `root` moves
    /// the model. They are in the space of the model.
    pub fn shots_at(&self, attacker: Attacker, time: f32, root: Mat4) -> Vec<Blast> {
        let mut out = Active::default();
        if let Some((params, _)) = self.params.as_ref() {
            self.hits_at(params, attacker, (time, root), None, &mut out);
        }
        out.blasts
    }

    fn hits_at(
        &self,
        params: &GameParams,
        attacker: Attacker,
        (time, root): (f32, Mat4),
        effects: Option<&Effects>,
        out: &mut Active,
    ) {
        let Attacker {
            events,
            variation,
            target,
            pose,
        } = attacker;
        let shape = |h: &Hit, color| HitShape {
            radius: h.radius,
            dmy1: h.dmy1,
            dmy2: h.dmy2,
            color,
            launch: 0.0,
        };
        let now = root.inverse();
        for e in events.iter().filter(|e| e.start <= time) {
            let (judge, common) = match e.kind {
                1 | 2 => (e.param_i32(2), false),
                5 => (e.param_i32(1), true),
                _ => continue,
            };
            let Some(judge) = judge else { continue };
            let behavior = if common {
                params.common_behavior(variation, judge)
            } else {
                params.behavior(variation, judge)
            };
            match behavior {
                Some(Behavior::Attack { atk, hits }) if time <= e.end => {
                    let color = if common {
                        [190, 110, 255]
                    } else {
                        [255, 64, 64]
                    };
                    out.labels.push(format!("hit {atk}"));
                    out.hitboxes.extend(hits.iter().map(|h| shape(h, color)));
                }
                Some(Behavior::Bullet(bullet)) => {
                    let tree = params.bullet_tree(bullet);
                    let spawn = e.param_i32(0).unwrap_or(-1) as i16;
                    let firing = time <= e.end.max(e.start + 0.1);
                    if firing {
                        out.labels.extend(bullet_labels(&tree));
                        let hits = tree.iter().flat_map(on_body);
                        out.hitboxes.extend(hits.map(|h| shape(h, AMBER)));
                    }
                    if spawn < 0 || tree.is_empty() {
                        continue;
                    }
                    // Fired from the dummy as it was at the event, in the
                    // clip's space (the ground is y = 0 there).
                    let (bones, then) = pose(e.start);
                    let facing = then.transform_vector3(Vec3::NEG_Z);
                    let target = match target {
                        Target::At(place) => place,
                        Target::Ahead(away) => then.transform_point3(Vec3::NEG_Z * away),
                    };
                    let aim = Aim { facing, target };
                    for (p, dir) in self.rig.dummy_frames(&bones, spawn % 1000) {
                        let p = then.transform_point3(p);
                        let dir = if follows_dummy(e) {
                            then.transform_vector3(dir).normalize_or(facing)
                        } else {
                            facing
                        };
                        let mut volley = Volley::default();
                        let launch = Launch::new(p, dir);
                        fly(&tree, 0, launch, aim, time - e.start, &mut volley);
                        for (i, shot) in volley.shots.into_iter().enumerate() {
                            let mut b = shot.blast;
                            b.center = now.transform_point3(b.center);
                            b.from = b.from.map(|f| now.transform_point3(f));
                            if let Some(effects) = effects
                                && shot.effect > 0
                            {
                                let place = Mat4::from_translation(b.center)
                                    * Mat4::from_quat(Quat::from_rotation_arc(
                                        Vec3::Z,
                                        now.transform_vector3(shot.dir).normalize_or(Vec3::Z),
                                    ));
                                effects.play(
                                    shot.effect,
                                    shot.age,
                                    None,
                                    &|_| place,
                                    i as u32 ^ e.start.to_bits(),
                                    &mut out.sprites,
                                );
                            }
                            if shot.volume {
                                // With the game's effects on screen the
                                // volume only marks the reach.
                                if effects.is_some_and(|e| !e.is_empty()) {
                                    b.alpha *= 0.35;
                                }
                                out.blasts.push(b);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Whether a bullet is fired along its dummy poly instead of where the shooter looks. In Elden
/// Ring these are breaths and the like, which come out of a moving head. No recorded fight has
/// one of them.
fn follows_dummy(event: &veyveytool_tae::Event) -> bool {
    const ALONG_DUMMY: i32 = 2;
    event.kind == 2
        && event
            .param_i32(3)
            .is_some_and(|how| how & 0xff == ALONG_DUMMY)
}

/// An enemy during an animation.
#[derive(Clone, Copy)]
pub struct Attacker<'a> {
    pub events: &'a [veyveytool_tae::Event],
    /// The behavior variation of the enemy, by which its events are looked up.
    pub variation: i32,
    pub target: Target,
    /// Its bones at some time of the animation, and what moves the model then. The ground is
    /// at y = 0.
    pub pose: &'a dyn Fn(f32) -> (Arc<Vec<Mat4>>, Mat4),
}

/// Who an enemy shoots at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// Someone who stands there, from where the enemy was when the animation began.
    At(Vec3),
    /// Someone who always is this many meters straight ahead of it when it shoots.
    Ahead(f32),
}

impl Target {
    /// When nobody knows where they are.
    pub const USUAL: Self = Self::Ahead(8.0);
}

/// What [`Model::active_at`] found.
#[derive(Clone, Debug, Default)]
pub struct Active {
    pub hitboxes: Vec<HitShape>,
    pub blasts: Vec<Blast>,
    /// The game's effects (Elden Ring), when they were loaded.
    pub sprites: Vec<Sprite>,
    pub labels: Vec<String>,
}

/// A simulated bullet: its volume, and the effect it shows.
#[derive(Clone, Copy, Debug)]
struct Shot {
    blast: Blast,
    /// Whether it hits (drawn as a volume) or only places effects/bullets.
    volume: bool,
    effect: i32,
    /// Seconds since it was created.
    age: f32,
    dir: Vec3,
}

mod load;

mod bullets;
pub use bullets::Volume;
use bullets::{AMBER, Aim, Launch, Volley, bullet_labels, fly, on_body};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(animation_id(r"N:\x\hkxx64\a00_3000.hkx"), Some(3000));
        assert_eq!(animation_id("a000_003000.hkx"), Some(3000));
        assert_eq!(animation_id("a001_020000.hkx"), Some(1_020_000));
        assert_eq!(animation_id("Skeleton.HKX"), None);
    }

    pub(super) fn node(
        bullet: i32,
        via: Option<veyveytool_params::BulletChild>,
        parent: Option<usize>,
        radius: f32,
        flight: veyveytool_params::Flight,
    ) -> veyveytool_params::BulletNode {
        veyveytool_params::BulletNode {
            bullet,
            via,
            parent,
            atk: Some(bullet),
            can_hurt: true,
            hits: vec![Hit {
                radius: 0.45,
                dmy1: -1,
                dmy2: -1,
            }],
            radius,
            radius_max: 0.0,
            flight,
            element: Some(veyveytool_params::Element::Holy),
        }
    }

    #[test]
    fn bullets_fly_land_and_explode_where_they_land() {
        use veyveytool_params::{BulletChild, Flight};
        // Fired straight down from 2 m at 150 m/s: lands almost at once and
        // explodes there (3.5 m) for its life.
        let tree = [
            node(
                1,
                None,
                None,
                1.2,
                Flight {
                    life: 8.0,
                    speed: 150.0,
                    pitch: -90.0,
                    ..Flight::default()
                },
            ),
            node(
                2,
                Some(BulletChild::OnHit),
                Some(0),
                3.5,
                Flight {
                    life: 0.5,
                    ..Flight::default()
                },
            ),
        ];
        let aim = Aim {
            facing: Vec3::NEG_Z,
            target: Vec3::ZERO,
        };
        let fired = Launch::new(Vec3::new(1.0, 2.0, -1.0), Vec3::NEG_Z);
        let mut out = Volley::default();
        fly(&tree, 0, fired, aim, 0.2, &mut out);
        assert_eq!(out.shots.len(), 1);
        assert_eq!(out.shots[0].blast.radius, 3.5);
        assert!(out.shots[0].blast.center.y.abs() < 1e-4);
        assert!((out.shots[0].blast.center.x - 1.0).abs() < 1e-3);
        assert_eq!(out.shots[0].blast.color, [255, 200, 80]);
        // Gone (and faded) after its life and the linger.
        out = Volley::default();
        fly(&tree, 0, fired, aim, 1.0, &mut out);
        assert!(out.shots.is_empty());
        // A ring of 4 level bullets at 10 m/s for 0.5 s ends 5 m out.
        let ring = [node(
            3,
            None,
            None,
            0.7,
            Flight {
                life: 0.5,
                speed: 10.0,
                count: 4,
                angle_step: 90.0,
                ..Flight::default()
            },
        )];
        out = Volley::default();
        let fired = Launch::new(Vec3::Y, Vec3::NEG_Z);
        fly(&ring, 0, fired, aim, 0.5, &mut out);
        assert_eq!(out.shots.len(), 4);
        for shot in &out.shots {
            let flat = Vec3::new(shot.blast.center.x, 0.0, shot.blast.center.z).length();
            assert!((flat - 5.0).abs() < 0.2, "{flat}");
        }
    }

    #[test]
    fn only_the_eruption_hits_not_what_carries_it() {
        use veyveytool_params::{BulletChild, Flight};
        // Morgott's bullet 2130197: its attack does nothing, unlike what it leaves behind.
        let lasts = |life| Flight {
            life,
            ..Flight::default()
        };
        let mut tree = [
            node(1, None, None, 0.5, lasts(0.6)),
            node(2, Some(BulletChild::OnHit), Some(0), 1.5, lasts(0.2)),
        ];
        tree[0].can_hurt = false;
        let aim = Aim {
            facing: Vec3::NEG_Z,
            target: Vec3::ZERO,
        };
        let launch = Launch::new(Vec3::Y, Vec3::NEG_Z);
        let hits = |age: f32| -> Vec<f32> {
            let mut out = Volley::default();
            fly(&tree, 0, launch, aim, age, &mut out);
            let shots = out.shots.iter().filter(|shot| shot.volume);
            shots.map(|shot| shot.blast.radius).collect()
        };
        assert!(hits(0.3).is_empty());
        assert_eq!(hits(0.7), [1.5]);
    }

    #[test]
    fn a_bullet_that_drops_others_without_end_stops() {
        use veyveytool_params::{BulletChild, Flight};
        let flight = Flight {
            life: 20.0,
            speed: 1.0,
            count: 64,
            interval: 1e-10,
            ..Flight::default()
        };
        let mut tree = vec![node(1, None, None, 0.0, flight)];
        // Each one drops the next one all along its way.
        for parent in 0..15 {
            let along = Some(BulletChild::Along);
            tree.push(node(2, along, Some(parent), 0.0, flight));
        }
        for node in &mut tree {
            node.hits.clear();
        }
        let aim = Aim {
            facing: Vec3::NEG_Z,
            target: Vec3::ZERO,
        };
        let launch = Launch::new(Vec3::Y, Vec3::NEG_Z);
        let mut out = Volley::default();
        fly(&tree, 0, launch, aim, 15.0, &mut out);
        assert!(out.shots.is_empty() && out.full());
    }
}
