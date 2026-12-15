//! PARAM tables from a game's parameter binder, and the three fields an
//! attack hitbox needs: NPC behavior variation (NpcParam), the behavior that
//! an animation event invokes (BehaviorParam) and the attack's hit spheres
//! and capsules (AtkParam_Npc).
//!
//! - Dark Souls Remastered: `/param/GameParam/GameParam.parambnd.dcx`.
//! - Dark Souls III: `Data0.bdt`, and Elden Ring: `regulation.bin`, both
//!   AES-256-CBC encrypted regulations ([`decrypt_regulation`]).
//!
//! PARAM layout, regulation keys and field offsets follow SoulsFormats and
//! DSAnimStudio (GPL-3.0).
use aes::Aes256;
use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
use anyhow::{Context, Result, bail, ensure};
use rustc_hash::FxHashMap;
use veyveytool_arena::ArenaVec;
use veyveytool_formats::reader::{Reader, decode_utf16le, find_utf16_nul, shift_jis};
use veyveytool_formats::{bnd, dcx};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Dark Souls / Remastered: 4 hits per attack.
    Ds1,
    /// Dark Souls III: 16 hits.
    Ds3,
    /// Elden Ring: 16 hits, NpcParam rows start with 4 padding bytes.
    Er,
}

pub struct Param {
    rows: FxHashMap<i32, usize>,
    ids: Vec<i32>,
    size: usize,
    data: Vec<u8>,
    names: FxHashMap<i32, String>,
}

impl Param {
    pub fn parse(data: Vec<u8>) -> Result<Self> {
        Self::parse_inner(data, true)
    }

    fn parse_inner(data: Vec<u8>, load_names: bool) -> Result<Self> {
        ensure!(data.len() > 0x40, "PARAM too short");
        ensure!(data[0x2C] == 0, "big-endian PARAMs are not supported");
        let f2d = data[0x2D];
        let unicode = data[0x2E] != 0;
        let long = f2d & 0x04 != 0;
        let int_data = f2d & 0x01 != 0 && f2d & 0x02 != 0;
        let count = u16::from_le_bytes([data[0x0A], data[0x0B]]) as usize;
        let at = if long || int_data { 0x40 } else { 0x30 };
        let width = if long { 24 } else { 12 };
        ensure!(
            count <= data.len().saturating_sub(at) / width,
            "truncated PARAM row table"
        );
        let table_end = at + count * width;
        let mut rows = FxHashMap::with_capacity_and_hasher(count, Default::default());
        let mut ids = Vec::with_capacity(count);
        let mut names = if load_names {
            FxHashMap::with_capacity_and_hasher(count, Default::default())
        } else {
            FxHashMap::default()
        };
        let mut first_offset = 0usize;
        let mut second_offset = 0usize;
        let mut max_offset = 0usize;
        let mut single_name_at: Option<usize> = None;
        let reader = Reader::new(&data);

        let mut handle_row = |idx: usize, id: i32, offset: usize, name_at: usize| -> Result<()> {
            if offset < table_end {
                bail!("PARAM row at {offset:#x} overlaps the row table (ends {table_end:#x})");
            }
            if idx == 0 {
                first_offset = offset;
                if count == 1 && name_at > 0 {
                    single_name_at = Some(name_at);
                }
            } else if idx == 1 {
                second_offset = offset;
            }
            if offset > max_offset {
                max_offset = offset;
            }
            if load_names
                && name_at > 0
                && let Some(bytes) = data.get(name_at..)
            {
                if unicode {
                    let end = find_utf16_nul(bytes).unwrap_or(bytes.len() & !1);
                    if end > 0 {
                        let name = decode_utf16le(&bytes[..end]);
                        if !name.trim().is_empty() {
                            names.insert(id, name);
                        }
                    }
                } else if let Ok(raw) = reader.cstr_bytes_at(name_at)
                    && !raw.is_empty()
                {
                    let name = shift_jis(raw);
                    if !name.trim().is_empty() {
                        names.insert(id, name);
                    }
                }
            }
            rows.insert(id, offset);
            ids.push(id);
            Ok(())
        };

        let table = &data[at..table_end];
        if long {
            for (idx, chunk) in table.as_chunks::<24>().0.iter().enumerate() {
                let id = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let offset = u64::from_le_bytes([
                    chunk[8], chunk[9], chunk[10], chunk[11], chunk[12], chunk[13], chunk[14],
                    chunk[15],
                ]) as usize;
                let name_at = u64::from_le_bytes([
                    chunk[16], chunk[17], chunk[18], chunk[19], chunk[20], chunk[21], chunk[22],
                    chunk[23],
                ]) as usize;
                handle_row(idx, id, offset, name_at)?;
            }
        } else {
            for (idx, chunk) in table.as_chunks::<12>().0.iter().enumerate() {
                let id = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let offset = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as usize;
                let name_at =
                    u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as usize;
                handle_row(idx, id, offset, name_at)?;
            }
        }

        // Row data sits between the row table and the names that follow it.
        let size = match count {
            0 => 0,
            1 => {
                // Trailing strings: row name, the header's strings offset and, with
                // OffsetParamType, the param type string.
                let strings = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
                let type_offset = (f2d & 0x80 != 0)
                    .then(|| u64::from_le_bytes(data[0x10..0x18].try_into().unwrap_or_default()))
                    .and_then(|o| usize::try_from(o).ok());
                single_name_at
                    .into_iter()
                    .chain([strings])
                    .chain(type_offset)
                    .filter(|&n| n > first_offset && n <= data.len())
                    .min()
                    .unwrap_or(data.len())
                    .saturating_sub(first_offset)
            }
            _ => second_offset.saturating_sub(first_offset),
        };
        ensure!(
            count == 0 || size > 0,
            "PARAM row stride is zero (rows at {first_offset:#x} and {:#x})",
            if count >= 2 {
                second_offset
            } else {
                first_offset
            }
        );
        if count > 0
            && max_offset
                .checked_add(size)
                .is_none_or(|end| end > data.len())
        {
            bail!(
                "PARAM row at {max_offset:#x} (stride {size:#x}) is past the end ({:#x})",
                data.len()
            );
        }
        Ok(Self {
            rows,
            ids,
            size,
            data,
            names,
        })
    }

    pub fn ids(&self) -> &[i32] {
        &self.ids
    }

    pub fn row(&self, id: i32) -> Option<&[u8]> {
        let at = *self.rows.get(&id)?;
        self.data.get(at..at.checked_add(self.size)?)
    }
}

fn f32_at(row: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(row.get(at..at + 4)?.try_into().ok()?))
}
fn i32_at(row: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(row.get(at..at + 4)?.try_into().ok()?))
}
fn i16_at(row: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(row.get(at..at + 2)?.try_into().ok()?))
}

const DS3_KEY: &[u8; 32] = b"ds3#jn/8_7(rsY9pg55GFN7VFL#+3n/)";
const ER_KEY: [u8; 32] = [
    0x99, 0xBF, 0xFC, 0x36, 0x6A, 0x6B, 0xC8, 0xC6, 0xF5, 0x82, 0x7D, 0x09, 0x36, 0x02, 0xD6, 0x76,
    0xC4, 0x28, 0x92, 0xA0, 0x1C, 0x20, 0x7F, 0xB0, 0x24, 0xD3, 0xAF, 0x4E, 0x49, 0x3F, 0xEF, 0x99,
];

#[inline]
fn xor_in_place_scalar(dst: &mut [u8], src: &[u8]) {
    let (dst8, dst_rem) = dst.as_chunks_mut::<8>();
    let (src8, src_rem) = src.as_chunks::<8>();
    for (d, s) in dst8.iter_mut().zip(src8) {
        let v = u64::from_ne_bytes(*d) ^ u64::from_ne_bytes(*s);
        *d = v.to_ne_bytes();
    }
    for (d, &s) in dst_rem.iter_mut().zip(src_rem) {
        *d ^= s;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn xor_in_place_sse2(dst: &mut [u8], src: &[u8]) {
    use std::arch::x86_64::*;
    let len = dst.len();
    let dptr = dst.as_mut_ptr();
    let sptr = src.as_ptr();
    let mut i = 0usize;
    while i + 16 <= len {
        // SAFETY: `i + 16 <= len` and both slices have length `len`.
        unsafe {
            let a = _mm_loadu_si128(dptr.add(i) as *const __m128i);
            let b = _mm_loadu_si128(sptr.add(i) as *const __m128i);
            _mm_storeu_si128(dptr.add(i) as *mut __m128i, _mm_xor_si128(a, b));
        }
        i += 16;
    }
    xor_in_place_scalar(&mut dst[i..], &src[i..]);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
unsafe fn xor_in_place_avx512(dst: &mut [u8], src: &[u8]) {
    use std::arch::x86_64::*;
    let len = dst.len();
    let dptr = dst.as_mut_ptr();
    let sptr = src.as_ptr();
    let mut i = 0usize;
    while i + 64 <= len {
        // SAFETY: `i + 64 <= len` and both slices have length `len`.
        unsafe {
            let a = _mm512_loadu_si512(dptr.add(i) as *const __m512i);
            let b = _mm512_loadu_si512(sptr.add(i) as *const __m512i);
            _mm512_storeu_si512(dptr.add(i) as *mut __m512i, _mm512_xor_si512(a, b));
        }
        i += 64;
    }
    // SAFETY: AVX-512F implies AVX2 on x86_64, but fall through cleanly via SSE2 tail.
    unsafe { xor_in_place_sse2(&mut dst[i..], &src[i..]) };
}

#[cfg(all(target_arch = "x86_64", not(target_feature = "avx512f")))]
#[target_feature(enable = "avx2")]
unsafe fn xor_in_place_avx2(dst: &mut [u8], src: &[u8]) {
    use std::arch::x86_64::*;
    let len = dst.len();
    let dptr = dst.as_mut_ptr();
    let sptr = src.as_ptr();
    let mut i = 0usize;
    while i + 32 <= len {
        // SAFETY: `i + 32 <= len` and both slices have length `len`.
        unsafe {
            let a = _mm256_loadu_si256(dptr.add(i) as *const __m256i);
            let b = _mm256_loadu_si256(sptr.add(i) as *const __m256i);
            _mm256_storeu_si256(dptr.add(i) as *mut __m256i, _mm256_xor_si256(a, b));
        }
        i += 32;
    }
    // SAFETY: SSE2 is baseline on all x86_64 targets.
    unsafe { xor_in_place_sse2(&mut dst[i..], &src[i..]) };
}

/// Decrypt an AES-256-CBC slice using 8-way pipelined `decrypt_blocks` + SIMD XOR.
/// `prev_ct[i]` is the preceding ciphertext block (`IV` for block 0, `ct[i-1]` otherwise).
fn decrypt_cbc_chunk(cipher: &Aes256, ct: &[u8], prev_ct: &[u8], out: &mut [u8]) {
    debug_assert_eq!(ct.len(), out.len());
    debug_assert_eq!(ct.len(), prev_ct.len());
    debug_assert!(ct.len().is_multiple_of(16));

    #[cfg(all(target_arch = "x86_64", not(target_feature = "avx512f")))]
    let has_avx512 = is_x86_feature_detected!("avx512f");
    #[cfg(all(
        target_arch = "x86_64",
        not(target_feature = "avx512f"),
        not(target_feature = "avx2")
    ))]
    let has_avx2 = is_x86_feature_detected!("avx2");

    let xor_chunk = |dst: &mut [u8], src: &[u8]| {
        #[cfg(all(target_arch = "x86_64", target_feature = "avx512f"))]
        {
            // SAFETY: AVX-512F enabled at compile time.
            unsafe { xor_in_place_avx512(dst, src) };
        }
        #[cfg(all(
            target_arch = "x86_64",
            not(target_feature = "avx512f"),
            target_feature = "avx2"
        ))]
        {
            if has_avx512 {
                // SAFETY: AVX-512F verified at runtime.
                unsafe { xor_in_place_avx512(dst, src) };
            } else {
                // SAFETY: AVX2 enabled at compile time.
                unsafe { xor_in_place_avx2(dst, src) };
            }
        }
        #[cfg(all(
            target_arch = "x86_64",
            not(target_feature = "avx512f"),
            not(target_feature = "avx2")
        ))]
        {
            if has_avx512 {
                // SAFETY: AVX-512F verified at runtime.
                unsafe { xor_in_place_avx512(dst, src) };
            } else if has_avx2 {
                // SAFETY: AVX2 availability verified above.
                unsafe { xor_in_place_avx2(dst, src) };
            } else {
                // SAFETY: SSE2 is baseline on all x86_64 targets.
                unsafe { xor_in_place_sse2(dst, src) };
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        xor_in_place_scalar(dst, src);
    };

    let mut blocks = [aes::Block::default(); 8];
    let (ct_chunks8, ct_rem) = ct.as_chunks::<128>();
    let (prev_chunks8, prev_rem) = prev_ct.as_chunks::<128>();
    let (out_chunks8, out_rem) = out.as_chunks_mut::<128>();
    for ((src, prev), dst) in ct_chunks8
        .iter()
        .zip(prev_chunks8)
        .zip(out_chunks8.iter_mut())
    {
        for (b, s) in blocks.iter_mut().zip(src.as_chunks::<16>().0) {
            b.copy_from_slice(s);
        }
        cipher.decrypt_blocks(&mut blocks);
        for (d, b) in dst.as_chunks_mut::<16>().0.iter_mut().zip(&blocks) {
            d.copy_from_slice(b);
        }
        xor_chunk(dst, prev);
    }
    let rem_ct = ct_rem.as_chunks::<16>().0;
    let rem_out = out_rem.as_chunks_mut::<16>().0;
    if !rem_ct.is_empty() {
        let n = rem_ct.len();
        for (b, s) in blocks[..n].iter_mut().zip(rem_ct) {
            b.copy_from_slice(s);
        }
        cipher.decrypt_blocks(&mut blocks[..n]);
        for (d, b) in rem_out.iter_mut().zip(&blocks[..n]) {
            d.copy_from_slice(b);
        }
        xor_chunk(out_rem, prev_rem);
    }
}

/// Decrypt a regulation (IV in the first 16 bytes, AES-256-CBC, no padding)
/// and undo its DCX compression.
pub fn decrypt_regulation(data: &[u8], layout: Layout) -> Result<Vec<u8>> {
    let key = match layout {
        Layout::Ds3 => DS3_KEY,
        Layout::Er => &ER_KEY,
        Layout::Ds1 => bail!("Dark Souls has no encrypted regulation"),
    };
    ensure!(
        data.len() > 32 && data.len().is_multiple_of(16),
        "regulation size is not a multiple of 16"
    );
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let ct = &data[16..];
    let prev = &data[..ct.len()];
    veyveytool_arena::scratch_streaming(|arena| {
        let mut plain = ArenaVec::with_capacity_in(ct.len(), arena);
        plain.resize(ct.len(), 0);
        // Single-threaded 8-way pipelined AES-NI + AVX2 XOR decrypts 2 MiB in <0.5 ms
        // (avoids OS thread spawn overhead); only fan out on huge >16 MiB buffers.
        if ct.len() >= 16 << 20 {
            let threads = std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(8);
            let blocks_per = (ct.len() / 16).div_ceil(threads);
            let chunk_bytes = blocks_per * 16;
            std::thread::scope(|scope| {
                for ((ct_chunk, prev_chunk), out_chunk) in ct
                    .chunks(chunk_bytes)
                    .zip(prev.chunks(chunk_bytes))
                    .zip(plain.chunks_mut(chunk_bytes))
                {
                    scope.spawn(|| decrypt_cbc_chunk(&cipher, ct_chunk, prev_chunk, out_chunk));
                }
            });
        } else {
            decrypt_cbc_chunk(&cipher, ct, prev, &mut plain);
        }
        if plain.starts_with(b"DCX") {
            dcx::decompress(&plain)
        } else {
            Ok(plain.to_vec())
        }
    })
}

/// How a child bullet comes from its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulletChild {
    /// Spawned where the parent hits or expires (explosions).
    OnHit,
    /// Spawned repeatedly along the parent's flight.
    Along,
}

/// One bullet of a [`GameParams::bullet_tree`].
#[derive(Clone, Debug)]
pub struct BulletNode {
    pub bullet: i32,
    /// How it was reached; `None` for the bullet the animation fires.
    pub via: Option<BulletChild>,
    /// Index of the bullet that created it in the same tree.
    pub parent: Option<usize>,
    pub atk: Option<i32>,
    pub hits: Vec<Hit>,
    /// The bullet's own hit radius and the radius it grows to (Elden Ring:
    /// BulletParam `hitRadius` / `hitRadiusMax`; 0 when unknown).
    pub radius: f32,
    pub radius_max: f32,
    pub flight: Flight,
    /// What its attack mostly deals; `None` for bullets that deal nothing.
    pub element: Option<Element>,
}

/// The damage type an attack mostly deals (any magic, fire, lightning or
/// holy counts over physical: that is what the effect looks like).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Physical,
    Magic,
    Fire,
    Lightning,
    Holy,
}

/// How a bullet moves and lasts (Elden Ring BulletParam; defaults elsewhere).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    /// Seconds it exists (`life`); 0 when unknown.
    pub life: f32,
    /// Meters before it ends (`dist`); 0 = no limit.
    pub dist: f32,
    /// `initVellocity` and `maxVellocity` (m/s), reached over `accel_time` s.
    pub speed: f32,
    pub speed_max: f32,
    pub accel_time: f32,
    /// Seconds to grow from `radius` to `radius_max` (`spreadTime`).
    pub spread_time: f32,
    /// Bullets fired at once (`numShoot`), fanned `angle + i * angle_step`
    /// degrees around the vertical.
    pub count: u16,
    pub angle: f32,
    pub angle_step: f32,
    /// Degrees up from level it is fired at (`shootAngleXZ`, negative is
    /// down); 0 keeps the dummy poly's own direction.
    pub pitch: f32,
    /// Seconds between bullets created along the flight (mean of
    /// `intervalCreateTimeMin/Max`); 0 = none.
    pub interval: f32,
    /// The effect it shows while it exists (`sfxId_Bullet`); 0 = none.
    pub sfx: i32,
}

impl Default for Flight {
    fn default() -> Self {
        Self {
            life: 0.0,
            dist: 0.0,
            speed: 0.0,
            speed_max: 0.0,
            accel_time: 0.0,
            spread_time: 0.0,
            count: 1,
            angle: 0.0,
            angle_step: 0.0,
            pitch: 0.0,
            interval: 0.0,
            sfx: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub radius: f32,
    /// Dummy poly reference ids (`% 1000`); `dmy2 < 0` means a sphere,
    /// otherwise a capsule between the two.
    pub dmy1: i16,
    pub dmy2: i16,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Behavior {
    Attack { atk: i32, hits: Vec<Hit> },
    Bullet(i32),
    Other(u8, i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcBinding {
    pub row: i32,
    pub variation: i32,
    pub think: Option<i32>,
    pub name: Option<String>,
}

pub struct GameParams {
    pub layout: Layout,
    atk: Param,
    behavior: Param,
    npc: Option<Param>,
    bullet: Option<Param>,
    think: Option<Param>,
}

#[inline]
fn matches_param_name(entry: &bnd::BinderEntry<'_>, with_ext: &[u8], bare: &[u8]) -> bool {
    entry.file_name_eq_ascii_ci(with_ext) || entry.file_name_eq_ascii_ci(bare)
}

impl GameParams {
    /// From the parameter binder (`.parambnd` or a decrypted regulation).
    pub fn from_binder(data: &[u8], layout: Layout) -> Result<Self> {
        bnd::with_entries(data, |entries| {
            // A missing table is None; a present table that fails to parse is an error.
            let load = |with_ext: &[u8], bare: &[u8], load_names: bool| -> Result<Option<Param>> {
                let Some(entry) = entries
                    .iter()
                    .find(|e| matches_param_name(e, with_ext, bare))
                else {
                    return Ok(None);
                };
                Param::parse_inner(entry.data_vec()?, load_names)
                    .map(Some)
                    .with_context(|| format!("read {}", entry.name()))
            };
            Ok(Self {
                layout,
                atk: load(b"atkparam_npc.param", b"atkparam_npc", false)?
                    .context("no AtkParam_Npc in the parameters")?,
                behavior: load(b"behaviorparam.param", b"behaviorparam", false)?
                    .context("no BehaviorParam in the parameters")?,
                npc: load(b"npcparam.param", b"npcparam", true)?,
                // Elden Ring names it Bullet.param; the older games BulletParam.param.
                bullet: match load(b"bulletparam.param", b"bulletparam", false)? {
                    Some(bullet) => Some(bullet),
                    None => load(b"bullet.param", b"bullet", false)?,
                },
                think: load(b"npcthinkparam.param", b"npcthinkparam", false)?,
            })
        })
    }

    /// NPC rows, including their explicit combat binding. A model may have many.
    pub fn npcs(&self) -> impl Iterator<Item = NpcBinding> + '_ {
        self.npc
            .iter()
            .flat_map(|npc| npc.ids().iter().filter_map(|id| self.npc(*id)))
    }

    pub fn npc(&self, id: i32) -> Option<NpcBinding> {
        let npc = self.npc.as_ref()?;
        let row = npc.row(id)?;
        let start = if self.layout == Layout::Er { 4 } else { 0 };
        Some(NpcBinding {
            row: id,
            variation: i32_at(row, start)?,
            // Later games repurposed this field; MSB supplies the think id.
            think: (self.layout == Layout::Ds1)
                .then(|| i32_at(row, 4))
                .flatten()
                .filter(|id| *id >= 0),
            name: npc.names.get(&id).cloned(),
        })
    }

    pub fn battle_id(&self, think: i32) -> Option<u32> {
        let start = if self.layout == Layout::Er { 4 } else { 0 };
        let row = self.think.as_ref()?.row(think)?;
        u32::try_from(i32_at(row, start + 4)?)
            .ok()
            .filter(|id| *id > 0)
    }

    pub fn npc_variation(&self, row: i32) -> Option<i32> {
        self.npc(row).map(|npc| npc.variation)
    }

    /// The behavior variation of a model's first NpcParam row (falls back
    /// to the model id, which most enemies use).
    pub fn behavior_variation(&self, chr: u32) -> i32 {
        let Some(npc) = &self.npc else {
            return chr as i32;
        };
        let (div, at) = match self.layout {
            Layout::Er => (10_000, 4),
            _ => (100, 0),
        };
        npc.ids()
            .iter()
            .copied()
            .filter(|id| *id as u32 / div == chr)
            .min()
            .and_then(|id| npc.row(id))
            .and_then(|row| i32_at(row, at))
            .filter(|v| *v > 0)
            .unwrap_or(chr as i32)
    }

    /// Model mask groups shown by default (NpcParam modelDispMask bits of
    /// the model's first row): 16 in DS1, 32 in DS3/ER.
    pub fn draw_mask(&self, chr: u32) -> Option<Vec<u8>> {
        let npc = self.npc.as_ref()?;
        let (div, start) = match self.layout {
            Layout::Er => (10_000, 4),
            _ => (100, 0),
        };
        let first = npc
            .ids()
            .iter()
            .copied()
            .filter(|id| *id as u32 / div == chr)
            .min()?;
        let row = npc.row(first)?;
        // Two mask bytes in Dark Souls, four later.
        let mut bytes = [0u8; 4];
        let mut len = 2;
        bytes[0] = *row.get(start + 0x146)?;
        bytes[1] = *row.get(start + 0x147)?;
        if self.layout != Layout::Ds1 {
            bytes[2] = *row.get(start + 0x14A)?;
            bytes[3] = *row.get(start + 0x14B)?;
            len = 4;
        }
        Some(
            (0..len * 8)
                .filter(|i| bytes[i / 8] & (1 << (i % 8)) != 0)
                .map(|i| i as u8)
                .collect(),
        )
    }

    /// What an animation's attack/bullet event invokes:
    /// BehaviorParam `200000000 + variation * 1000 + judge` for NPCs.
    pub fn behavior(&self, variation: i32, judge: i32) -> Option<Behavior> {
        let id = 200_000_000 + variation * 1000 + judge;
        let row = self
            .behavior
            .row(id)
            // Variants often reuse the base variation's behaviors.
            .or_else(|| {
                self.behavior
                    .row(200_000_000 + (variation / 100 * 100) * 1000 + judge)
            })?;
        let ref_type = *row.get(9)?;
        let ref_id = i32_at(row, 12)?;
        Some(match ref_type {
            0 => Behavior::Attack {
                atk: ref_id,
                hits: self.hits(ref_id),
            },
            1 => Behavior::Bullet(ref_id),
            other => Behavior::Other(other, ref_id),
        })
    }

    /// The AtkParam_Npc row a bullet hits with (BulletParam's first field)
    /// and its hits; bullet hits usually have no dummy polys of their own.
    pub fn bullet_hits(&self, bullet: i32) -> (Option<i32>, Vec<Hit>) {
        let Some(row) = self.bullet.as_ref().and_then(|b| b.row(bullet)) else {
            return (None, Vec::new());
        };
        let atk = i32_at(row, 0).filter(|a| *a > 0);
        let hits = atk.map(|a| self.hits_any(a)).unwrap_or_default();
        (atk, hits)
    }

    /// BulletParam row ids, for diagnostics.
    pub fn bullet_ids(&self) -> Vec<i32> {
        self.bullet
            .as_ref()
            .map(|b| b.ids().to_vec())
            .unwrap_or_default()
    }

    /// The [`Element`] an AtkParam_Npc row deals (Elden Ring: `atkPhys`,
    /// `atkMag`, `atkFire`, `atkThun` and `atkDark`); `None` when it deals no
    /// damage or the layout is unknown.
    pub fn atk_element(&self, atk: i32) -> Option<Element> {
        if self.layout != Layout::Er {
            return None;
        }
        let row = self.atk.row(atk).filter(|r| r.len() == 456)?;
        let at = |o| i16_at(row, o).unwrap_or(0).max(0);
        let (element, most) = [
            (Element::Magic, at(0x52)),
            (Element::Fire, at(0x54)),
            (Element::Lightning, at(0x56)),
            (Element::Holy, at(0x188)),
        ]
        .into_iter()
        .max_by_key(|(_, v)| *v)?;
        if most > 0 {
            Some(element)
        } else {
            (at(0x50) > 0).then_some(Element::Physical)
        }
    }

    /// A raw AtkParam_Npc row, for diagnostics.
    pub fn atk_row(&self, atk: i32) -> Option<&[u8]> {
        self.atk.row(atk)
    }

    /// A BulletParam row's raw bytes, for diagnostics.
    pub fn bullet_row(&self, bullet: i32) -> Option<&[u8]> {
        self.bullet.as_ref().and_then(|b| b.row(bullet))
    }

    /// Bullets this bullet creates (Elden Ring only, where the offsets are
    /// checked against Paramdex's `BULLET_PARAM_ST`, row size 0x110):
    /// `HitBulletID` (spawned where it hits or runs out, usually the
    /// explosion) and `intervalCreateBulletId` (spawned along its flight).
    pub fn bullet_children(&self, bullet: i32) -> Vec<(BulletChild, i32)> {
        const HIT_BULLET: usize = 0x68;
        const INTERVAL_BULLET: usize = 0xAC;
        const ROW_SIZE: usize = 0x110;
        if self.layout != Layout::Er {
            return Vec::new();
        }
        let Some(row) = self.bullet.as_ref().and_then(|b| b.row(bullet)) else {
            return Vec::new();
        };
        if row.len() != ROW_SIZE {
            return Vec::new();
        }
        [
            (BulletChild::OnHit, HIT_BULLET),
            (BulletChild::Along, INTERVAL_BULLET),
        ]
        .into_iter()
        .filter_map(|(kind, at)| {
            i32_at(row, at)
                .filter(|id| *id > 0 && *id != bullet)
                .map(|id| (kind, id))
        })
        .collect()
    }

    /// A bullet's own `hitRadius` and `hitRadiusMax` (Elden Ring, same
    /// checked layout as [`Self::bullet_children`]); zeros elsewhere.
    pub fn bullet_radius(&self, bullet: i32) -> (f32, f32) {
        if self.layout != Layout::Er {
            return (0.0, 0.0);
        }
        let Some(row) = self.bullet_row(bullet).filter(|r| r.len() == 0x110) else {
            return (0.0, 0.0);
        };
        let get = |at| {
            f32_at(row, at)
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0)
        };
        (get(0x44), get(0x48))
    }

    /// A bullet's [`Flight`] (Elden Ring, same checked layout as
    /// [`Self::bullet_children`]); defaults elsewhere.
    pub fn bullet_flight(&self, bullet: i32) -> Flight {
        if self.layout != Layout::Er {
            return Flight::default();
        }
        let Some(row) = self.bullet_row(bullet).filter(|r| r.len() == 0x110) else {
            return Flight::default();
        };
        let get = |at| {
            f32_at(row, at)
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0)
        };
        let angle = |at| i16_at(row, at).unwrap_or(0) as f32;
        let dist = get(0x14);
        Flight {
            life: get(0x10),
            dist: if dist >= 999.0 { 0.0 } else { dist },
            speed: get(0x28),
            speed_max: get(0x34),
            accel_time: get(0x3C),
            spread_time: get(0x4C),
            count: (i16_at(row, 0x80).unwrap_or(1) as u16).clamp(1, 64),
            angle: angle(0x84),
            angle_step: angle(0x86),
            pitch: row.get(0x90).map_or(0.0, |b| *b as i8 as f32),
            interval: (get(0xB0) + get(0xB4)) / 2.0,
            sfx: i32_at(row, 0x04).filter(|id| *id > 0).unwrap_or(0),
        }
    }

    /// A bullet and everything it leads to (child bullets, a few levels
    /// deep), each with the attack it hits with and that attack's hits.
    pub fn bullet_tree(&self, bullet: i32) -> Vec<BulletNode> {
        let mut out = Vec::new();
        let mut queue = vec![(None, None, bullet, 0usize)];
        while let Some((via, parent, id, depth)) = queue.pop() {
            if out.iter().any(|n: &BulletNode| n.bullet == id) || out.len() >= 16 {
                continue;
            }
            let (atk, hits) = self.bullet_hits(id);
            let (radius, radius_max) = self.bullet_radius(id);
            out.push(BulletNode {
                bullet: id,
                via,
                parent,
                atk,
                hits,
                radius,
                radius_max,
                flight: self.bullet_flight(id),
                element: atk.and_then(|atk| self.atk_element(atk)),
            });
            if depth < 4 {
                let index = out.len() - 1;
                for (kind, child) in self.bullet_children(id) {
                    queue.push((Some(kind), Some(index), child, depth + 1));
                }
            }
        }
        out
    }

    /// Hits of an AtkParam_Npc row including those without dummy polys.
    fn hits_any(&self, atk: i32) -> Vec<Hit> {
        let Some(row) = self.atk.row(atk) else {
            return Vec::new();
        };
        let n = if self.layout == Layout::Ds1 { 4 } else { 16 };
        (0..n)
            .filter_map(|i| {
                let (r, d1, d2) = if i < 4 {
                    (
                        f32_at(row, i * 4)?,
                        i16_at(row, 0x2C + i * 2)?,
                        i16_at(row, 0x34 + i * 2)?,
                    )
                } else {
                    let j = i - 4;
                    (
                        f32_at(row, 0x108 + j * 4)?,
                        i16_at(row, 0x138 + j * 2)?,
                        i16_at(row, 0x150 + j * 2)?,
                    )
                };
                (r > 0.0).then_some(Hit {
                    radius: r,
                    dmy1: d1,
                    dmy2: d2,
                })
            })
            .collect()
    }

    /// A common behavior (TAE event 5): the variation's row, else the
    /// shared one (variation 0).
    pub fn common_behavior(&self, variation: i32, judge: i32) -> Option<Behavior> {
        self.behavior(variation, judge)
            .or_else(|| self.behavior(0, judge))
    }

    /// Hit spheres/capsules of an AtkParam_Npc row.
    pub fn hits(&self, atk: i32) -> Vec<Hit> {
        let Some(row) = self.atk.row(atk) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut push = |radius: Option<f32>, d1: Option<i16>, d2: Option<i16>| {
            if let (Some(radius), Some(dmy1), Some(dmy2)) = (radius, d1, d2)
                && radius > 0.0
                && dmy1 >= 0
            {
                out.push(Hit { radius, dmy1, dmy2 });
            }
        };
        for i in 0..4 {
            push(
                f32_at(row, i * 4),
                i16_at(row, 0x2C + i * 2),
                i16_at(row, 0x34 + i * 2),
            );
        }
        if self.layout != Layout::Ds1 {
            for i in 0..12 {
                push(
                    f32_at(row, 0x108 + i * 4),
                    i16_at(row, 0x138 + i * 2),
                    i16_at(row, 0x150 + i * 2),
                );
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::BlockEncrypt;

    /// A short-format PARAM with `rows` (id, offset) and `len` total bytes.
    fn param(rows: &[(i32, u32)], len: usize) -> Vec<u8> {
        let mut data = vec![0u8; len.max(0x30 + rows.len() * 12 + 1)];
        data[0x0A..0x0C].copy_from_slice(&(rows.len() as u16).to_le_bytes());
        for (i, (id, offset)) in rows.iter().enumerate() {
            let at = 0x30 + i * 12;
            data[at..at + 4].copy_from_slice(&id.to_le_bytes());
            data[at + 4..at + 8].copy_from_slice(&offset.to_le_bytes());
        }
        data
    }

    fn encrypt_cbc(plaintext: &[u8], key: &[u8; 32], iv: [u8; 16]) -> Vec<u8> {
        assert!(plaintext.len().is_multiple_of(16));
        let cipher = Aes256::new(GenericArray::from_slice(key));
        let mut out = Vec::with_capacity(16 + plaintext.len());
        out.extend_from_slice(&iv);
        let mut prev = iv;
        for chunk in plaintext.as_chunks::<16>().0 {
            let mut block = [0u8; 16];
            for i in 0..16 {
                block[i] = chunk[i] ^ prev[i];
            }
            let mut ga = GenericArray::clone_from_slice(&block);
            cipher.encrypt_block(&mut ga);
            prev.copy_from_slice(&ga);
            out.extend_from_slice(&ga);
        }
        out
    }

    #[test]
    fn rows_are_read() {
        let data = param(&[(10, 0x60), (20, 0x70)], 0x80);
        let p = Param::parse(data).unwrap();
        assert_eq!(p.ids(), &[10, 20]);
        assert_eq!(p.row(20).unwrap().len(), 0x10);
    }

    #[test]
    fn rows_past_the_end_are_rejected() {
        assert!(Param::parse(param(&[(1, 0x60), (2, 0x7FFF_FFF0)], 0x80)).is_err());
        assert!(Param::parse(param(&[(1, 0x60), (2, 0x60)], 0x80)).is_err());
        // A row offset pointing into the header/row table.
        assert!(Param::parse(param(&[(1, 0x10), (2, 0x60)], 0x80)).is_err());
    }

    #[test]
    fn truncated_row_table_is_rejected() {
        let mut data = param(&[(1, 0x60)], 0x41);
        data[0x0A..0x0C].copy_from_slice(&500u16.to_le_bytes());
        assert!(Param::parse(data).is_err());
    }

    #[test]
    fn regulation_aes256_cbc_round_trip() {
        // Test both small (< 64 KiB, single-thread) and large (>= 64 KiB, parallel) + DCX payloads.
        let iv = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0xFE, 0xDC, 0xBA, 0x98, 0x76, 0x54,
            0x32, 0x10,
        ];
        // Small non-multiple-of-8-blocks raw payload (11 blocks = 176 bytes).
        let small: Vec<u8> = (0..176).map(|i| (i * 29 + 7) as u8).collect();
        let enc_small = encrypt_cbc(&small, DS3_KEY, iv);
        assert_eq!(decrypt_regulation(&enc_small, Layout::Ds3).unwrap(), small);

        // Large payload (> 128 KiB, non-multiple of 128 bytes: 8195 * 16 = 131120 bytes) exercising parallel path.
        let large: Vec<u8> = (0..(8195 * 16)).map(|i| (i * 131 + 17) as u8).collect();
        let enc_large = encrypt_cbc(&large, &ER_KEY, iv);
        assert_eq!(decrypt_regulation(&enc_large, Layout::Er).unwrap(), large);

        // DCX-compressed payload padded to 16-byte AES boundary.
        let original = b"BND4 synthetic regulation payload ".repeat(5000);
        let mut packed = dcx::compress_dflt(&original);
        let rem = packed.len() % 16;
        if rem != 0 {
            packed.resize(packed.len() + (16 - rem), 0);
        }
        let enc_dcx = encrypt_cbc(&packed, &ER_KEY, iv);
        assert_eq!(decrypt_regulation(&enc_dcx, Layout::Er).unwrap(), original);
    }
}
