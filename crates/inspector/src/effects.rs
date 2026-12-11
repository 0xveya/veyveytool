//! Elden Ring effects for one enemy: the FXR files its animations and
//! bullets start, the effects those reference and the textures they draw
//! with, read once from the sfx binders (the common binder is ~370 MB
//! unpacked, so only what the enemy uses is kept).
use crate::{Catalog, Title};
use anyhow::Result;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use veyveytool_formats::bnd;
use veyveytool_fxr::Fxr;
pub use veyveytool_sfx::{Blend, Sprite};
use veyveytool_viewport::Texture;
use veyveytool_viewport::glam::Mat4;

/// TAE event that attaches an effect to a dummy poly (Elden Ring).
pub const SPAWN_EFFECT: i32 = 96;

#[derive(Clone, Debug, Default)]
pub struct Effects {
    pub fxr: HashMap<i32, Arc<Fxr>>,
    /// By texture id (`s{id:05}_a`).
    pub textures: Arc<HashMap<i32, Texture>>,
    /// What could not be read, for the diagnostics.
    pub notes: Vec<String>,
}

impl Effects {
    pub fn is_empty(&self) -> bool {
        self.fxr.is_empty()
    }

    /// The sprites of effect `id`, `age` seconds after it started, placed by
    /// `transform` (where it is `t` seconds after it started). Its emitters
    /// stop at `stop` seconds (the event's end), if given.
    pub fn play(
        &self,
        id: i32,
        age: f32,
        stop: Option<f32>,
        transform: &dyn Fn(f32) -> Mat4,
        seed: u32,
        out: &mut Vec<Sprite>,
    ) {
        let Some(fxr) = self.fxr.get(&id) else {
            return;
        };
        let resolve = |id: i32| self.fxr.get(&id).cloned();
        let ctx = veyveytool_sfx::Context {
            resolve: &resolve,
            transform,
            stop: stop.unwrap_or(f32::INFINITY),
            limit: 6000,
        };
        veyveytool_sfx::play(fxr, age, &ctx, seed, out);
    }
}

/// The effects attached by events (`SPAWN_EFFECT`: effect id, dummy poly).
pub fn event_effects(events: &[veyveytool_tae::Event]) -> impl Iterator<Item = (i32, i16)> + '_ {
    events
        .iter()
        .filter(|e| e.kind == SPAWN_EFFECT)
        .filter_map(|e| Some((e.param_i32(0)?, e.param_i32(1)? as i16)))
        .filter(|(id, _)| *id > 0)
}

impl Catalog {
    /// Read effects `ids` and everything they need. Elden Ring only; other
    /// games give an empty set.
    pub fn effects(&self, chr: u32, ids: &BTreeSet<i32>) -> Result<Effects> {
        let mut out = Effects::default();
        if self.title != Title::EldenRing || ids.is_empty() {
            return Ok(out);
        }
        let src = self.source();
        let binders = [
            format!("/sfx/sfxbnd_c{chr:04}.ffxbnd.dcx"),
            "/sfx/sfxbnd_commoneffects.ffxbnd.dcx".to_owned(),
            "/sfx/sfxbnd_commoneffects_dlc02.ffxbnd.dcx".to_owned(),
        ];
        let mut files: HashMap<String, Arc<bnd::BinderFile>> = HashMap::new();
        for path in &binders {
            let Ok(data) = src.read(path) else { continue };
            match bnd::read(&data) {
                Ok(list) => {
                    for f in list {
                        let name = f
                            .name
                            .rsplit(['\\', '/'])
                            .next()
                            .unwrap_or(&f.name)
                            .to_lowercase();
                        // The model's own binder comes first and wins.
                        files.entry(name).or_insert_with(|| Arc::new(f));
                    }
                }
                Err(e) => out.notes.push(format!("{path}: {e:#}")),
            }
        }
        let mut queue: Vec<i32> = ids.iter().copied().collect();
        let mut textures = BTreeSet::new();
        while let Some(id) = queue.pop() {
            if out.fxr.contains_key(&id) || out.fxr.len() > 400 {
                continue;
            }
            let Some(file) = files.get(&format!("f{id:09}.fxr")) else {
                continue;
            };
            match veyveytool_fxr::read(&file.data) {
                Ok(fxr) => {
                    let (tex, refs) = veyveytool_sfx::resources(&fxr);
                    textures.extend(tex);
                    queue.extend(refs);
                    out.fxr.insert(id, Arc::new(fxr));
                }
                Err(e) => out.notes.push(format!("effect {id}: {e:#}")),
            }
        }
        let mut decoded = HashMap::new();
        for id in textures {
            let name = format!("s{id:05}_a");
            let Some(file) = files.get(&format!("{name}.tpf")) else {
                continue;
            };
            let Ok(entries) = veyveytool_textures::tpf(&file.data) else {
                continue;
            };
            if let Some((tex_name, dds)) = entries.first()
                && let Ok(mut texture) = veyveytool_textures::decode_dds(tex_name, dds, 256)
            {
                // Single-channel masks decode opaque: their brightness is
                // the coverage.
                if texture.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255) {
                    for p in texture.rgba.as_chunks_mut::<4>().0 {
                        p[3] = p[0].max(p[1]).max(p[2]);
                    }
                }
                decoded.insert(id, texture);
            }
        }
        out.textures = Arc::new(decoded);
        Ok(out)
    }
}
