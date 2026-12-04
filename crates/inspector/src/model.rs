//! The enemy's 3D model and its animations, read on demand: the FLVER from
//! the chrbnd, the Havok skeleton and per-animation HKX files from the anibnd
//! (Elden Ring splits animations into `_divNN` binders, each with its own
//! type compendium). Dark Souls II uses morpheme animations, so it gets the
//! model in its bind pose only.
use crate::{Catalog, Title};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use veyveytool_formats::bnd;
pub use veyveytool_viewport::glam::{Mat4, Vec3};
pub use veyveytool_viewport::{
    Animation, Camera, Overlay, Renderer, Rig, View, player_polar, player_position, root_motion,
};

struct AnimFile {
    data: Vec<u8>,
    compendium: Option<usize>,
}

pub use veyveytool_params::{Behavior, GameParams, Hit};
pub use veyveytool_viewport::HitShape;

pub struct Model {
    pub rig: Rig,
    /// Attack params of the game and this model's behavior variation.
    pub params: Option<(std::sync::Arc<GameParams>, i32)>,
    pub source: String,
    files: BTreeMap<u64, AnimFile>,
    compendiums: Vec<Vec<u8>>,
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
}

impl Catalog {
    /// The game's attack params (DSR GameParam, DS3 Data0.bdt, Elden Ring
    /// regulation.bin), read once.
    pub fn params(&self) -> Option<std::sync::Arc<GameParams>> {
        use veyveytool_params::{Layout, decrypt_regulation};
        self.params
            .get_or_init(|| {
                let load = || -> Result<GameParams> {
                    match self.title {
                        Title::DarkSoulsRemastered | Title::DarkSoulsPtde => {
                            let data = self
                                .source()
                                .read("/param/GameParam/GameParam.parambnd.dcx")?;
                            GameParams::from_binder(&data, Layout::Ds1)
                        }
                        Title::DarkSouls3 => {
                            let raw = std::fs::read(self.dir.join("Data0.bdt"))?;
                            GameParams::from_binder(
                                &decrypt_regulation(&raw, Layout::Ds3)?,
                                Layout::Ds3,
                            )
                        }
                        Title::EldenRing => {
                            let raw = std::fs::read(self.dir.join("regulation.bin"))?;
                            GameParams::from_binder(
                                &decrypt_regulation(&raw, Layout::Er)?,
                                Layout::Er,
                            )
                        }
                        _ => anyhow::bail!("no attack params for {}", self.title.label()),
                    }
                };
                load().ok().map(std::sync::Arc::new)
            })
            .clone()
    }
}

impl Catalog {
    /// Load the model of `c{chr}` with its skeleton and animation index.
    pub fn model(&self, chr: u32) -> Result<Model> {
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
        let mut packs: Vec<Vec<u8>> = model_files
            .iter()
            .filter(|f| f.name.to_lowercase().ends_with(".tpf"))
            .map(|f| f.data.clone())
            .collect();
        if let Some(path) = texture_binders.iter().find(|p| src.exists(p)) {
            match src.read(path).and_then(binder) {
                Ok(files) => packs.extend(
                    files
                        .into_iter()
                        .filter(|f| f.name.to_lowercase().ends_with(".tpf"))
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
                        dds.entry(n).or_insert(bytes);
                    }
                }
                Err(e) => notes.push(format!("Textures: {e:#}")),
            }
        }
        let mut skeleton = None;
        let mut files = BTreeMap::new();
        let mut compendiums = Vec::new();
        if self.title == Title::DarkSouls2Scholar {
            notes.push(
                "Dark Souls II animations are morpheme files; the model is shown in its bind pose."
                    .into(),
            );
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
        if rig.attach_textures(&dds, &name, 512) == 0 && !dds.is_empty() {
            notes.push("No textures matched the model's materials.".into());
        }
        let params = self.params().map(|p| {
            let variation = p.behavior_variation(chr);
            (p, variation)
        });
        if params.is_none() && self.title != Title::DarkSouls2Scholar {
            notes.push("Attack params could not be read; hitboxes are unavailable.".into());
        }
        Ok(Model {
            params,
            rig,
            source: flver_path,
            files,
            compendiums,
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
