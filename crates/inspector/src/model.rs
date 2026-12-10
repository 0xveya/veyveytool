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

pub use veyveytool_params::{Behavior, GameParams, Hit};
pub use veyveytool_viewport::{GroundZone, HitShape};

pub struct Model {
    pub rig: Rig,
    /// Mask groups shown by default: NpcParam's display mask, else a guess.
    pub default_masks: Vec<u8>,
    /// Attack params of the game and this model's behavior variation.
    pub params: Option<(std::sync::Arc<GameParams>, i32)>,
    pub source: String,
    files: BTreeMap<u64, AnimFile>,
    compendiums: Vec<Vec<u8>>,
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
        let comp = file
            .compendium
            .and_then(|c| self.compendiums.get(c))
            .map(Vec::as_slice);
        Ok(veyveytool_havok::parse(&file.data, comp)?.animation)
    }

    /// What an animation event's behavior judge id invokes (attack hits).
    pub fn behavior(&self, judge: i32) -> Option<Behavior> {
        let (params, variation) = self.params.as_ref()?;
        params.behavior(*variation, judge)
    }

    /// Hit shapes of every behavior event active at `time`: attacks (red),
    /// projectiles at their spawn dummy with their launch direction (amber),
    /// common behaviors (violet). Also returns a short label.
    pub fn active_hits(
        &self,
        events: &[veyveytool_tae::Event],
        time: f32,
    ) -> (Vec<HitShape>, Vec<String>) {
        self.active_hits_for(
            events,
            time,
            self.params.as_ref().map(|(_, variation)| *variation),
        )
    }

    /// Use the selected encounter's combat binding with the shared model assets.
    pub fn active_hits_for(
        &self,
        events: &[veyveytool_tae::Event],
        time: f32,
        variation: Option<i32>,
    ) -> (Vec<HitShape>, Vec<String>) {
        let mut shapes = Vec::new();
        let mut labels = Vec::new();
        let Some((params, _)) = self.params.as_ref() else {
            return (shapes, labels);
        };
        let Some(variation) = variation else {
            labels.push("Encounter behavior binding unavailable".into());
            return (shapes, labels);
        };
        let shape = |h: &Hit, color, launch| HitShape {
            radius: h.radius,
            dmy1: h.dmy1,
            dmy2: h.dmy2,
            color,
            launch,
        };
        // Bullets spawn on a frame or two; keep them in view while in flight.
        const FLIGHT: f32 = 0.6;
        let end = |e: &veyveytool_tae::Event| {
            if e.kind == 2 {
                e.end.max(e.start + FLIGHT)
            } else {
                e.end
            }
        };
        for e in events.iter().filter(|e| e.start <= time && time <= end(e)) {
            let (judge, common) = match e.kind {
                1 => (e.param_i32(2), false),
                2 => (e.param_i32(2), false),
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
                Some(Behavior::Attack { atk, hits }) => {
                    let color = if common {
                        [190, 110, 255]
                    } else {
                        [255, 64, 64]
                    };
                    labels.push(format!("hit {atk}"));
                    shapes.extend(hits.iter().map(|h| shape(h, color, 0.0)));
                }
                Some(Behavior::Bullet(bullet)) => {
                    let spawn = e.param_i32(0).unwrap_or(-1) as i16;
                    // The bullet and the bullets it creates: explosions where
                    // it lands (HitBulletID) and ones along its flight.
                    let tree = params.bullet_tree(bullet);
                    let flight = 1.0 + 12.0 * (time - e.start).max(0.0);
                    for node in &tree {
                        let how = match node.via {
                            None => "bullet",
                            Some(veyveytool_params::BulletChild::OnHit) => "  then on impact",
                            Some(veyveytool_params::BulletChild::Along) => "  along its path",
                        };
                        // The bullet's own volume decides its reach; the
                        // attack row's spheres are often placeholders.
                        let radius = node
                            .radius
                            .max(node.radius_max)
                            .max(node.hits.iter().map(|h| h.radius).fold(0.0f32, f32::max));
                        labels.push(format!(
                            "{how} {}{}{}",
                            node.bullet,
                            node.atk.map(|a| format!(" → {a}")).unwrap_or_default(),
                            if radius > 0.0 {
                                format!(" (r {radius:.1})")
                            } else {
                                String::new()
                            }
                        ));
                        // Hits that name their own dummy polys (explosions on the body).
                        shapes.extend(
                            node.hits
                                .iter()
                                .filter(|h| h.dmy1 > 0)
                                .map(|h| shape(h, [255, 176, 32], 0.0)),
                        );
                        if spawn < 0 {
                            continue;
                        }
                        let color = match node.via {
                            None => [255, 176, 32],
                            // Where it lands depends on the flight; shown at
                            // the bullet's current point (approximate).
                            Some(_) => [255, 110, 40],
                        };
                        if node.via.is_none() || radius > 0.0 {
                            shapes.push(HitShape {
                                radius: radius.max(0.3),
                                dmy1: spawn,
                                dmy2: -1,
                                color,
                                // The line grows as it flies off the spawn point.
                                launch: flight,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        (shapes, labels)
    }
}

impl Catalog {
    /// Elden Ring's material definitions (`allmaterial*.matbinbnd.dcx`): matbin base
    /// name -> albedo texture base name. Read once.
    pub fn matbins(&self) -> &std::collections::HashMap<String, String> {
        self.matbins.get_or_init(|| {
            let mut out = std::collections::HashMap::new();
            let files = [
                "/material/allmaterial.matbinbnd.dcx",
                "/material/allmaterial_dlc01.matbinbnd.dcx",
                "/material/allmaterial_dlc02.matbinbnd.dcx",
            ]
            .iter()
            .filter_map(|p| self.source().read(p).and_then(binder).ok())
            .flatten();
            for f in files {
                let name = f.file_name().to_lowercase();
                let Some(base) = name.strip_suffix(".matbin") else {
                    continue;
                };
                if let Some(albedo) = veyveytool_textures::matbin_albedo(&f.data) {
                    out.insert(base.to_owned(), albedo);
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
            .any(|n| lower.windows(n.len()).any(|w| w == n.as_slice()))
        {
            continue;
        }
        let body_path = header_path.replace(".tpfbhd", ".tpfbdt");
        let Ok(body) = src.read(&body_path) else {
            continue;
        };
        let Ok(files) = bnd::read_split(&header, &body) else {
            continue;
        };
        for f in files {
            let entry = f.name.to_lowercase();
            if !wanted.iter().any(|w| entry.contains(w.as_str())) {
                continue;
            }
            let data = if f.data.starts_with(b"DCX") {
                veyveytool_formats::dcx::decompress(&f.data).unwrap_or_default()
            } else {
                f.data
            };
            if let Ok(list) = veyveytool_textures::tpf(&data) {
                for (n, bytes) in list {
                    let n = n.to_lowercase();
                    if wanted.contains(&n) && !out.iter().any(|(k, _)| *k == n) {
                        out.push((n, bytes));
                    }
                }
            }
        }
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
        let model_files = binder(
            src.read(&flver_path)
                .with_context(|| format!("read {flver_path}"))?,
        )?;
        let flver_data = model_files
            .iter()
            .find(|f| {
                let n = f.name.to_lowercase();
                (n.ends_with(".flver") || n.ends_with(".flv"))
                    && veyveytool_viewport::Flver::is(&f.data)
            })
            .map(|f| f.data.clone())
            .context("no FLVER in the model binder")?;
        let flver = veyveytool_viewport::Flver::parse(&flver_data)?;
        // Textures: packs in the model binder, then the first texture binder.
        let mut dds = std::collections::HashMap::new();
        let mut packs = texture_packs(src, &name, &model_files);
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
            let mut binders = vec![format!("/chr/{name}.anibnd.dcx")];
            binders.extend(
                src.list(&format!("/chr/{name}_div"))
                    .into_iter()
                    .filter(|p| p.ends_with(".anibnd.dcx")),
            );
            let mut pending_skeleton = None;
            for path in binders {
                if !src.exists(&path) {
                    continue;
                }
                let entries = match src.read(&path).and_then(binder) {
                    Ok(e) => e,
                    Err(e) => {
                        notes.push(format!("{path}: {e:#}"));
                        continue;
                    }
                };
                let comp = entries
                    .iter()
                    .find(|f| f.name.to_lowercase().ends_with(".compendium"))
                    .map(|f| {
                        compendiums.push(f.data.clone());
                        compendiums.len() - 1
                    });
                for f in entries {
                    let lower = f.name.to_lowercase();
                    if lower.ends_with("skeleton.hkx") {
                        pending_skeleton = Some((f.data, comp));
                    } else if let Some(id) = animation_id(&lower) {
                        files.entry(id).or_insert(AnimFile {
                            data: f.data,
                            compendium: comp,
                        });
                    }
                }
            }
            if let Some((data, comp)) = pending_skeleton {
                let comp_bytes = comp.and_then(|c| compendiums.get(c)).map(Vec::as_slice);
                // Elden Ring's skeleton sits next to the first compendium.
                let comp_bytes = comp_bytes.or(compendiums.first().map(Vec::as_slice));
                match veyveytool_havok::parse(&data, comp_bytes) {
                    Ok(h) => skeleton = h.skeleton,
                    Err(e) => notes.push(format!("Skeleton: {e:#}")),
                }
            }
            if skeleton.is_none() {
                notes.push("No Havok skeleton found; animations cannot play.".into());
            }
        }
        let mut rig = Rig::new(flver, skeleton);
        let hints = if self.title == Title::EldenRing {
            self.matbins().clone()
        } else {
            Default::default()
        };
        if rig.attach_textures_with(&dds, &name, quality.max_size(), &hints) == 0 && !dds.is_empty()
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
    use super::animation_id;

    #[test]
    fn ids() {
        assert_eq!(animation_id(r"N:\x\hkxx64\a00_3000.hkx"), Some(3000));
        assert_eq!(animation_id("a000_003000.hkx"), Some(3000));
        assert_eq!(animation_id("a001_020000.hkx"), Some(1_020_000));
        assert_eq!(animation_id("Skeleton.HKX"), None);
    }
}
