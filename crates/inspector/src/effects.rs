//! Elden Ring effects for one enemy: the FXR files its animations and
//! bullets start, the effects those reference and the textures they draw
//! with. They are in the enemy's own sfx binder and in
//! [`crate::common_effects`].
use crate::common_effects::CommonEffects;
use crate::{Catalog, Title};
use anyhow::Result;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use veyveytool_formats::{bnd, dcx};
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

/// The largest width and height of an effect's texture.
pub(crate) const TEXTURE_SIDE: u32 = 256;

/// A binder entry without its own compression, if it has any.
pub(crate) fn unpacked<'a>(
    entry: &bnd::BinderEntry<'a>,
    arena: &'a veyveytool_arena::Arena,
) -> Result<dcx::MaybeArena<'a>> {
    if entry.is_compressed() {
        dcx::decompress_in(entry.raw_data, arena)
    } else {
        Ok(dcx::MaybeArena::Borrowed(entry.raw_data))
    }
}

/// Zero-alloc parser for `fNNNNNNNNN.fxr` from raw binder entry names.
#[inline]
pub(crate) fn parse_fxr_id(raw: bnd::RawName<'_>) -> Option<i32> {
    if !raw.ends_with_ascii_ci(b".fxr") {
        return None;
    }
    let name = raw.decode();
    let base = name.rsplit(['\\', '/']).next().unwrap_or(&name);
    let stem = base.strip_prefix('f').or_else(|| base.strip_prefix('F'))?;
    let digits = stem
        .strip_suffix(".fxr")
        .or_else(|| stem.strip_suffix(".FXR"))?;
    digits.parse::<i32>().ok()
}

/// Zero-alloc-filtered parser for `sNNNNN_a.tpf` from raw binder entry names.
#[inline]
pub(crate) fn parse_tpf_tex_id(raw: bnd::RawName<'_>) -> Option<i32> {
    if !raw.ends_with_ascii_ci(b"_a.tpf") {
        return None;
    }
    let name = raw.decode();
    let base = name.rsplit(['\\', '/']).next().unwrap_or(&name);
    let stem = base.strip_prefix('s').or_else(|| base.strip_prefix('S'))?;
    let digits = stem.get(..stem.len().checked_sub(6)?)?;
    digits.parse::<i32>().ok()
}

/// Gives single-channel effect masks, which are stored opaque, their brightness as alpha.
fn apply_luma_alpha_if_opaque(rgba: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 was just detected.
        return unsafe { luma_alpha_avx2(rgba) };
    }
    luma_alpha(rgba);
}

fn luma_alpha(rgba: &mut [u8]) {
    let pixels = rgba.as_chunks_mut::<4>().0;
    if pixels.iter().all(|p| p[3] == 255) {
        for [r, g, b, a] in pixels {
            *a = (*r).max(*g).max(*b);
        }
    }
}

/// [`luma_alpha`], 6x as fast.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn luma_alpha_avx2(rgba: &mut [u8]) {
    use std::arch::x86_64::*;
    let alpha = _mm256_set1_epi32(0xFF00_0000u32 as i32);
    let (blocks, rest) = rgba.as_chunks_mut::<32>();
    for block in blocks.iter() {
        // SAFETY: `block` is 32 readable bytes.
        let pixels = unsafe { _mm256_loadu_si256(block.as_ptr().cast()) };
        let opaque = _mm256_cmpeq_epi32(_mm256_and_si256(pixels, alpha), alpha);
        if _mm256_movemask_epi8(opaque) != -1 {
            return;
        }
    }
    if rest.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
        return;
    }
    for block in blocks {
        // SAFETY: `block` is 32 readable bytes.
        let pixels = unsafe { _mm256_loadu_si256(block.as_ptr().cast()) };
        // Each channel in turn, moved to where alpha is.
        let r = _mm256_slli_epi32::<24>(pixels);
        let g = _mm256_slli_epi32::<16>(pixels);
        let b = _mm256_slli_epi32::<8>(pixels);
        let brightest = _mm256_max_epu8(_mm256_max_epu8(r, g), b);
        let out = _mm256_blendv_epi8(pixels, brightest, alpha);
        // SAFETY: `block` is 32 writable bytes.
        unsafe { _mm256_storeu_si256(block.as_mut_ptr().cast(), out) };
    }
    luma_alpha(rest);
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
    fn common_effects(&self) -> &CommonEffects {
        self.common_effects.get_or_init(|| {
            CommonEffects::open(
                self.source(),
                crate::catalog::cache_key(self.title, &self.dir),
                veyveytool_folders::cache_dir().map(|dir| dir.join("veyveytool/effects")),
            )
        })
    }

    /// Read effects `ids` and everything they need. Elden Ring only; other
    /// games give an empty set.
    pub fn effects(&self, chr: u32, ids: &BTreeSet<i32>) -> Result<Effects> {
        let mut out = Effects::default();
        if self.title != Title::EldenRing || ids.is_empty() {
            return Ok(out);
        }
        let src = self.source();
        let common = self.common_effects();
        out.notes.extend(common.notes().iter().cloned());

        // Read enemy's own sfx binder into a scratch arena (usually small) and index lazily.
        let chr_path = format!("/sfx/sfxbnd_c{chr:04}.ffxbnd.dcx");
        let chr_raw = src.read(&chr_path).ok();

        veyveytool_arena::scratch_streaming(|arena| {
            let mut chr_fxr: FxHashMap<i32, bnd::BinderEntry<'_>> = FxHashMap::default();
            let mut chr_tpf: FxHashMap<i32, bnd::BinderEntry<'_>> = FxHashMap::default();
            let chr_decomp;
            if let Some(raw) = chr_raw.as_deref() {
                match dcx::decompress_in(raw, arena) {
                    Ok(dec) => {
                        chr_decomp = dec;
                        match bnd::BinderView::parse_in(&chr_decomp, arena) {
                            Ok(entries) => {
                                for e in entries {
                                    if let Some(id) = parse_fxr_id(e.raw_name) {
                                        chr_fxr.entry(id).or_insert(e);
                                    } else if let Some(id) = parse_tpf_tex_id(e.raw_name) {
                                        chr_tpf.entry(id).or_insert(e);
                                    }
                                }
                            }
                            Err(e) => out.notes.push(format!("{chr_path}: {e:#}")),
                        }
                    }
                    Err(e) => out.notes.push(format!("{chr_path}: {e:#}")),
                }
            }

            let mut queue: Vec<i32> = ids.iter().copied().collect();
            let mut textures = BTreeSet::new();
            while let Some(id) = queue.pop() {
                if out.fxr.contains_key(&id) || out.fxr.len() > 400 {
                    continue;
                }
                let read = match chr_fxr.get(&id) {
                    Some(entry) => veyveytool_arena::scratch_small(|arena| {
                        veyveytool_fxr::read(&unpacked(entry, arena)?)
                    }),
                    None => match common.fxr(id) {
                        Some(data) => data.and_then(|data| veyveytool_fxr::read(&data)),
                        None => continue,
                    },
                };
                match read {
                    Ok(fxr) => {
                        let (tex, refs) = veyveytool_sfx::resources(&fxr);
                        textures.extend(tex);
                        queue.extend(refs);
                        out.fxr.insert(id, Arc::new(fxr));
                    }
                    Err(e) => out.notes.push(format!("effect {id}: {e:#}")),
                }
            }

            let decoded: HashMap<i32, Texture> = textures
                .into_par_iter()
                .filter_map(|id| {
                    let mut texture = match chr_tpf.get(&id) {
                        Some(entry) => veyveytool_arena::scratch_streaming(|arena| {
                            let data = unpacked(entry, arena).ok()?;
                            let (name, dds) = veyveytool_textures::tpf_first(&data).ok()??;
                            veyveytool_textures::decode_dds(&name, &dds, TEXTURE_SIDE).ok()
                        })?,
                        None => {
                            let dds = common.texture(id)?.ok()?;
                            let name = format!("s{id:05}_a");
                            veyveytool_textures::decode_dds(&name, &dds, TEXTURE_SIDE).ok()?
                        }
                    };
                    apply_luma_alpha_if_opaque(&mut texture.rgba);
                    Some((id, texture))
                })
                .collect();

            out.textures = Arc::new(decoded);
        });
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_luma_alpha_if_opaque, luma_alpha};

    #[test]
    fn only_opaque_masks_get_alpha_from_brightness() {
        // 13 pixels: one vector block and a tail.
        let mut mask: Vec<u8> = (0..13u8)
            .flat_map(|i| [i * 3, 200 - i, i * 17, 255])
            .collect();
        let mut expected = mask.clone();
        luma_alpha(&mut expected);
        apply_luma_alpha_if_opaque(&mut mask);
        assert_eq!(mask, expected);
        assert_eq!(mask[..4], [0, 200, 0, 200]);
        assert_eq!(mask[12 * 4..], [36, 188, 204, 204]);

        for at in [3, 12 * 4 + 3] {
            let mut translucent = vec![255; 13 * 4];
            translucent[0] = 9;
            translucent[at] = 254;
            let before = translucent.clone();
            apply_luma_alpha_if_opaque(&mut translucent);
            assert_eq!(translucent, before);
        }
    }
}
