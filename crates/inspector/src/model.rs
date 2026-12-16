//! The enemy's 3D model and its animations, read on demand: the FLVER from
//! the chrbnd, the Havok skeleton and per-animation HKX files from the anibnd
//! (Elden Ring splits animations into `_divNN` binders, each with its own
//! type compendium). Dark Souls II uses morpheme: the rig from the network
//! (`.nmb`) and compressed clips (`.nsa`) from `/morpheme4/chr/`.
use crate::{Catalog, Title};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use veyveytool_formats::bnd;
pub use veyveytool_viewport::glam::{Mat4, Vec3};
pub use veyveytool_viewport::{
    Animation, Camera, Overlay, Renderer, Rig, View, player_polar, player_position, root_motion,
};

/// Maximum decoded albedo mip size, independent of the frame resolution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextureQuality {
    Low,
    #[default]
    High,
    Full,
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
use std::collections::HashMap;
pub use veyveytool_params::{Behavior, GameParams, Hit};
use veyveytool_viewport::glam::Quat;
pub use veyveytool_viewport::{Blast, GroundZone, HitShape, SpriteTextures};

pub struct Model {
    pub rig: Rig,
    /// Mask groups shown by default: NpcParam's display mask, else a guess.
    pub default_masks: Vec<u8>,
    /// Attack params of the game and this model's behavior variation.
    pub params: Option<(std::sync::Arc<GameParams>, i32)>,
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

fn binder(data: Vec<u8>) -> Result<Vec<bnd::BinderFile>> {
    bnd::read(&data)
}

impl Model {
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
    /// their dummy poly at the moment of the event, then flying, fanning out,
    /// leaving bullets along the way and exploding where they land, each as
    /// big and as long as its BulletParam says.
    pub fn active_at(
        &self,
        events: &[veyveytool_tae::Event],
        animation: Option<&Animation>,
        time: f32,
        variation: Option<i32>,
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
        let shape = |h: &Hit, color| HitShape {
            radius: h.radius,
            dmy1: h.dmy1,
            dmy2: h.dmy2,
            color,
            launch: 0.0,
        };
        // Where the model stands now, relative to the clip's start.
        let now = root_motion(animation, time).inverse();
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
                        // Hits that name their own dummy polys (explosions
                        // on the body).
                        for node in &tree {
                            out.hitboxes.extend(
                                node.hits
                                    .iter()
                                    .filter(|h| h.dmy1 > 0)
                                    .map(|h| shape(h, AMBER)),
                            );
                        }
                    }
                    if spawn < 0 || tree.is_empty() {
                        continue;
                    }
                    // Fired from the dummy as it was at the event, in the
                    // clip's space (the ground is y = 0 there).
                    let bones = self.rig.bones_at(animation, e.start);
                    let then = root_motion(animation, e.start);
                    for (p, dir) in self.rig.dummy_frames(&bones, spawn % 1000) {
                        let p = then.transform_point3(p);
                        let dir = then.transform_vector3(dir).normalize_or(Vec3::Z);
                        let mut shots = Vec::new();
                        let facing = then.transform_vector3(Vec3::NEG_Z);
                        let dir = Aim { dir, facing };
                        fly(&tree, 0, p, dir, time - e.start, 0, &mut shots);
                        for (i, shot) in shots.into_iter().enumerate() {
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
        out
    }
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

mod bullets;
use bullets::{AMBER, Aim, bullet_labels, fly};

impl Catalog {
    /// Elden Ring's material definitions (`allmaterial*.matbinbnd.dcx`): matbin base
    /// name -> albedo texture base name. Read once in parallel with zero-copy binder views.
    pub fn matbins(&self) -> &std::collections::HashMap<String, String> {
        use rayon::prelude::*;
        self.matbins.get_or_init(|| {
            let paths = [
                "/material/allmaterial.matbinbnd.dcx",
                "/material/allmaterial_dlc01.matbinbnd.dcx",
                "/material/allmaterial_dlc02.matbinbnd.dcx",
            ];
            let batches: Vec<Vec<(String, String)>> = paths
                .par_iter()
                .filter_map(|p| {
                    let raw = self.source().read(p).ok()?;
                    let mut pairs = Vec::new();
                    let _ = bnd::with_entries(&raw, |entries| {
                        pairs.reserve(entries.len());
                        for e in entries {
                            if !e.ends_with_ascii_ci(b".matbin") {
                                continue;
                            }
                            let Ok(bytes) = e.data_cow() else { continue };
                            if let Some(albedo) = veyveytool_textures::matbin_albedo(&bytes) {
                                let name = e.name();
                                let base = name
                                    .rsplit(['\\', '/'])
                                    .next()
                                    .unwrap_or(&name)
                                    .to_lowercase();
                                if let Some(stem) = base.strip_suffix(".matbin") {
                                    pairs.push((stem.to_owned(), albedo));
                                }
                            }
                        }
                        Ok(())
                    });
                    Some(pairs)
                })
                .collect();
            let total: usize = batches.iter().map(Vec::len).sum();
            let mut out = std::collections::HashMap::with_capacity(total);
            for batch in batches {
                for (k, v) in batch {
                    out.insert(k, v);
                }
            }
            out
        })
    }
}

/// TPFs of a model: in its binder, and DS1's split `.chrtpfbhd`/`.chrtpfbdt`.
fn texture_packs(src: &dyn crate::Source, model: &str, files: &[bnd::BinderFile]) -> Vec<Vec<u8>> {
    let mut packs: Vec<Vec<u8>> = files
        .iter()
        .filter(|f| f.name.to_lowercase().contains(".tpf"))
        .map(|f| f.data.clone())
        .collect();
    if let Some(header) = files
        .iter()
        .find(|f| f.name.to_lowercase().ends_with(".chrtpfbhd"))
        && let Ok(body) = src.read(&format!("/chr/{model}.chrtpfbdt"))
        && let Ok(split) = bnd::read_split(&header.data, &body)
    {
        packs.extend(
            split
                .into_iter()
                .filter(|f| f.name.to_lowercase().contains(".tpf"))
                .map(|f| f.data),
        );
    }
    packs
}

/// Textures named in `wanted` from the maps' split archives
/// (`/map/mNN/mNN_000N.tpfbhd` + `.tpfbdt`): headers are searched by name
/// first, so only archives that have them are read.
fn map_textures(src: &dyn crate::Source, wanted: &[String]) -> Vec<(String, Vec<u8>)> {
    let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let needles: Vec<Vec<u8>> = wanted.iter().map(|w| utf16(w)).collect();
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for header_path in src
        .list("/map/")
        .into_iter()
        .filter(|p| p.ends_with(".tpfbhd"))
    {
        if out.len() >= wanted.len() {
            break;
        }
        let Ok(header) = src.read(&header_path) else {
            continue;
        };
        let lower: Vec<u8> = header.iter().map(u8::to_ascii_lowercase).collect();
        if !needles
            .iter()
            .any(|n| memchr::memmem::find(&lower, n).is_some())
        {
            continue;
        }
        let body_path = header_path.replace(".tpfbhd", ".tpfbdt");
        let Ok(body) = src.read(&body_path) else {
            continue;
        };
        let _ = bnd::with_split_entries(&header, &body, |entries| {
            for e in entries {
                let entry = e.name().to_lowercase();
                if !wanted.iter().any(|w| entry.contains(w.as_str())) {
                    continue;
                }
                let Ok(data) = e.data_cow() else { continue };
                if let Ok(list) = veyveytool_textures::tpf(&data) {
                    for (n, bytes) in list {
                        let n = n.to_lowercase();
                        if wanted.contains(&n) && !out.iter().any(|(k, _)| *k == n) {
                            out.push((n, bytes));
                        }
                    }
                }
            }
            Ok(())
        });
    }
    out
}

impl Catalog {
    /// Load the model of `c{chr}` with its skeleton and animation index.
    pub fn model(&self, chr: u32) -> Result<Model> {
        self.model_with_quality(chr, TextureQuality::default())
    }

    /// Load a model with a separate cap for decoded texture mips.
    pub fn model_with_quality(&self, chr: u32, quality: TextureQuality) -> Result<Model> {
        let src = self.source();
        let name = format!("c{chr:04}");
        let mut notes = Vec::new();
        let (flver_path, texture_binders) = if self.title == Title::DarkSouls2Scholar {
            (
                format!("/model/chr/{name}.bnd"),
                vec![format!("/model/chr/{name}.texbnd")],
            )
        } else {
            (
                format!("/chr/{name}.chrbnd.dcx"),
                vec![
                    format!("/chr/{name}.texbnd.dcx"),
                    format!("/chr/{name}_h.texbnd.dcx"),
                    format!("/chr/{name}_l.texbnd.dcx"),
                ],
            )
        };
        let model_raw = src
            .read(&flver_path)
            .with_context(|| format!("read {flver_path}"))?;
        let (flver, mut packs) = bnd::with_entries(&model_raw, |entries| {
            let mut flver = None;
            let mut packs = Vec::new();
            let mut chrtpfbhd: Option<Vec<u8>> = None;
            for e in entries {
                if flver.is_none()
                    && (e.ends_with_ascii_ci(b".flver") || e.ends_with_ascii_ci(b".flv"))
                {
                    let data = e.data_cow()?;
                    if veyveytool_viewport::Flver::is(&data) {
                        flver = Some(veyveytool_viewport::Flver::parse(&data)?);
                        continue;
                    }
                }
                if e.ends_with_ascii_ci(b".chrtpfbhd") {
                    chrtpfbhd = Some(e.data_vec()?);
                } else {
                    let n = e.name().to_lowercase();
                    if n.contains(".tpf") {
                        packs.push(e.data_vec()?);
                    }
                }
            }
            if let Some(header) = chrtpfbhd
                && let Ok(body) = src.read(&format!("/chr/{name}.chrtpfbdt"))
            {
                let _ = bnd::with_split_entries(&header, &body, |split| {
                    for e in split {
                        if e.name().to_lowercase().contains(".tpf")
                            && let Ok(bytes) = e.data_vec()
                        {
                            packs.push(bytes);
                        }
                    }
                    Ok(())
                });
            }
            let flver = flver.context("no FLVER in the model binder")?;
            Ok((flver, packs))
        })?;
        // Textures: packs in the model binder, then the first texture binder.
        let mut dds = std::collections::HashMap::new();
        // Models that borrow another model's textures (DSR's Asylum Demon
        // uses c2239's): load that model's packs too.
        let mut borrowed: Vec<String> = Vec::new();
        for mesh in &flver.meshes {
            for (_, path) in &mesh.textures {
                let lower = path.to_lowercase().replace('\\', "/");
                if let Some(rest) = lower.split("/chr/").nth(1) {
                    let other = rest.split('/').next().unwrap_or("");
                    if other.len() == 5
                        && other.starts_with('c')
                        && other != name
                        && !borrowed.contains(&other.to_owned())
                    {
                        borrowed.push(other.to_owned());
                    }
                }
            }
        }
        for other in borrowed {
            let path = format!("/chr/{other}.chrbnd.dcx");
            if let Ok(files) = src.read(&path).and_then(binder) {
                packs.extend(texture_packs(src, &other, &files));
            }
            // Texture-only models (DS3's c5019 for the Nameless King).
            for suffix in ["", "_h", "_l"] {
                let path = format!("/chr/{other}{suffix}.texbnd.dcx");
                if let Ok(files) = src.read(&path).and_then(binder) {
                    packs.extend(
                        files
                            .into_iter()
                            .filter(|f| f.name.to_lowercase().contains(".tpf"))
                            .map(|f| f.data),
                    );
                    break;
                }
            }
        }
        // Variants (c2031) often use their base model's (c2030) textures.
        let mut texture_binders = texture_binders;
        if !chr.is_multiple_of(10) && self.title != Title::DarkSouls2Scholar {
            let base = format!("c{:04}", chr - chr % 10);
            texture_binders.extend([
                format!("/chr/{base}.texbnd.dcx"),
                format!("/chr/{base}_h.texbnd.dcx"),
                format!("/chr/{base}_l.texbnd.dcx"),
            ]);
        }
        if let Some(path) = texture_binders.iter().find(|p| src.exists(p)) {
            match src.read(path).and_then(binder) {
                Ok(files) => packs.extend(
                    files
                        .into_iter()
                        .filter(|f| f.name.to_lowercase().contains(".tpf"))
                        .map(|f| f.data),
                ),
                Err(e) => notes.push(format!("Textures: {e:#}")),
            }
        }
        for pack in &packs {
            match veyveytool_textures::tpf(pack) {
                Ok(list) => {
                    for (n, bytes) in list {
                        let n = n.to_lowercase();
                        let n = n.strip_suffix("_l").map(str::to_owned).unwrap_or(n);
                        // A base model's textures also answer to the variant's name.
                        if !chr.is_multiple_of(10) {
                            let base = format!("c{:04}", chr - chr % 10);
                            if let Some(rest) = n.strip_prefix(&base) {
                                dds.entry(format!("{name}{rest}"))
                                    .or_insert_with(|| bytes.clone());
                            }
                        }
                        dds.entry(n).or_insert(bytes);
                    }
                }
                Err(e) => notes.push(format!("Textures: {e:#}")),
            }
        }
        // Albedos named after a map object (DS3's Ancient Wyvern uses
        // `o302595_c3140_a`) live in the maps' split texture archives.
        let missing: Vec<String> = flver
            .meshes
            .iter()
            .filter_map(|m| {
                let (_, path) = m.textures.iter().find(|(k, _)| {
                    let k = k.to_lowercase();
                    k.contains("diffuse") || k.contains("albedo")
                })?;
                let base = path
                    .rsplit(['\\', '/'])
                    .next()?
                    .split('.')
                    .next()?
                    .to_lowercase();
                (base.starts_with('o') && !dds.contains_key(&base)).then_some(base)
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if !missing.is_empty() {
            for (n, bytes) in map_textures(src, &missing) {
                dds.entry(n).or_insert(bytes);
            }
        }
        let mut skeleton = None;
        let mut files = BTreeMap::new();
        let mut compendiums = Vec::new();
        let mut morpheme = None;
        if self.title == Title::DarkSouls2Scholar {
            let path = format!("/morpheme4/chr/{name}.anibnd.dcx");
            match src.read(&path).and_then(binder) {
                Ok(entries) => {
                    match entries
                        .iter()
                        .find(|f| f.name.to_lowercase().ends_with(".nmb"))
                    {
                        Some(nmb) => match veyveytool_morpheme::network(&nmb.data) {
                            Ok(net) => {
                                skeleton = Some(net.skeleton.clone());
                                morpheme = Some(net);
                            }
                            Err(e) => notes.push(format!("Morpheme rig: {e:#}")),
                        },
                        None => notes.push(format!("{path} has no morpheme network.")),
                    }
                    for f in entries {
                        if let Some((id, _)) = veyveytool_morpheme::clip_id(&f.name) {
                            files.entry(id).or_insert(AnimFile {
                                data: f.data,
                                compendium: None,
                            });
                        }
                    }
                }
                Err(e) => notes.push(format!("{path}: {e:#}")),
            }
        } else {
            use rayon::prelude::*;
            let mut binders = vec![format!("/chr/{name}.anibnd.dcx")];
            binders.extend(
                src.list(&format!("/chr/{name}_div"))
                    .into_iter()
                    .filter(|p| p.ends_with(".anibnd.dcx")),
            );
            let existing: Vec<String> = binders.into_iter().filter(|p| src.exists(p)).collect();
            struct AniBinderOut {
                compendium: Option<veyveytool_havok::Compendium>,
                skeleton: Option<Vec<u8>>,
                anims: Vec<(u64, Vec<u8>)>,
                note: Option<String>,
            }
            let parsed_binders: Vec<AniBinderOut> = existing
                .into_par_iter()
                .map(|path| {
                    let raw = match src.read(&path) {
                        Ok(r) => r,
                        Err(e) => {
                            return AniBinderOut {
                                compendium: None,
                                skeleton: None,
                                anims: Vec::new(),
                                note: Some(format!("{path}: {e:#}")),
                            };
                        }
                    };
                    let mut compendium = None;
                    let mut skel_data = None;
                    let mut anims = Vec::new();
                    let res = bnd::with_entries(&raw, |entries| {
                        for e in entries {
                            if e.ends_with_ascii_ci(b".compendium") {
                                if let Ok(data) = e.data_cow()
                                    && let Ok(c) = veyveytool_havok::parse_compendium(&data)
                                {
                                    compendium = Some(c);
                                }
                            } else if e.ends_with_ascii_ci(b"skeleton.hkx") {
                                if let Ok(data) = e.data_vec() {
                                    skel_data = Some(data);
                                }
                            } else if e.ends_with_ascii_ci(b".hkx")
                                && let Some(id) = animation_id(&e.name())
                                && let Ok(data) = e.data_vec()
                            {
                                anims.push((id, data));
                            }
                        }
                        Ok(())
                    });
                    AniBinderOut {
                        compendium,
                        skeleton: skel_data,
                        anims,
                        note: res.err().map(|e| format!("{path}: {e:#}")),
                    }
                })
                .collect();

            let mut pending_skeleton = None;
            for b in parsed_binders {
                if let Some(n) = b.note {
                    notes.push(n);
                    continue;
                }
                let comp = b.compendium.map(|c| {
                    compendiums.push(c);
                    compendiums.len() - 1
                });
                if let Some(s) = b.skeleton {
                    pending_skeleton = Some((s, comp));
                }
                for (id, data) in b.anims {
                    files.entry(id).or_insert(AnimFile {
                        data,
                        compendium: comp,
                    });
                }
            }
            if let Some((data, comp)) = pending_skeleton {
                let comp_ref = comp
                    .and_then(|c| compendiums.get(c))
                    .or_else(|| compendiums.first());
                match veyveytool_havok::parse_with_compendium(&data, comp_ref) {
                    Ok(h) => skeleton = h.skeleton,
                    Err(e) => notes.push(format!("Skeleton: {e:#}")),
                }
            }
            if skeleton.is_none() {
                notes.push("No Havok skeleton found; animations cannot play.".into());
            }
        }
        let mut rig = Rig::new(flver, skeleton);
        static EMPTY_HINTS: std::sync::OnceLock<HashMap<String, String>> =
            std::sync::OnceLock::new();
        let hints = if self.title == Title::EldenRing {
            self.matbins()
        } else {
            EMPTY_HINTS.get_or_init(HashMap::new)
        };
        if rig.attach_textures_with(&dds, &name, quality.max_size(), hints) == 0 && !dds.is_empty()
        {
            notes.push("No textures matched the model's materials.".into());
        }
        let params = self.params().map(|p| {
            let variation = p.behavior_variation(chr);
            (p, variation)
        });
        if params.is_none() && self.title != Title::DarkSouls2Scholar {
            notes.push("Attack params could not be read; hitboxes are unavailable.".into());
        }
        let default_masks = params
            .as_ref()
            .and_then(|(p, _)| p.draw_mask(chr))
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| rig.default_masks());
        Ok(Model {
            default_masks,
            params,
            rig,
            source: flver_path,
            files,
            compendiums,
            morpheme,
            notes,
        })
    }
}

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

    fn node(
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
            dir: Vec3::NEG_Z,
            facing: Vec3::NEG_Z,
        };
        let fired = Vec3::new(1.0, 2.0, -1.0);
        let mut out = Vec::new();
        fly(&tree, 0, fired, aim, 0.2, 0, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].blast.radius, 3.5);
        assert!(out[0].blast.center.y.abs() < 1e-4);
        assert!((out[0].blast.center.x - 1.0).abs() < 1e-3);
        assert_eq!(out[0].blast.color, [255, 200, 80]);
        // Gone (and faded) after its life and the linger.
        out.clear();
        fly(&tree, 0, fired, aim, 1.0, 0, &mut out);
        assert!(out.is_empty());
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
        out.clear();
        fly(&ring, 0, Vec3::new(0.0, 1.0, 0.0), aim, 0.5, 0, &mut out);
        assert_eq!(out.len(), 4);
        for shot in &out {
            let flat = Vec3::new(shot.blast.center.x, 0.0, shot.blast.center.z).length();
            assert!((flat - 5.0).abs() < 0.2, "{flat}");
        }
    }
}
