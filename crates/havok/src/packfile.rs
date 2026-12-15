//! Binary Havok packfiles (`0x57E0E057`): Dark Souls PTDE (hk2010, 32-bit)
//! and Dark Souls III / Bloodborne (hk2014, 64-bit). Objects are found through
//! the data section's virtual fixups (object start -> class name) and pointers
//! through its local (same section) and global (other object) fixups. Class
//! layouts follow SoulsAssetPipeline (GPL-3.0).
use crate::Transform;
use anyhow::{Context, Result, ensure};
use glam::Vec4;
use std::borrow::Cow;
use veyveytool_arena::{AHashMap, Arena, ArenaHashMap, ArenaVec, FxBuildHasher};

pub struct Packfile<'a> {
    /// Data section bytes.
    data: &'a [u8],
    pub pointer: usize,
    local: AHashMap<u32, u32, FxBuildHasher>,
    global: AHashMap<u32, u32, FxBuildHasher>,
    pub objects: Vec<(String, usize)>,
}

/// Zero-copy scratch-arena packfile view used internally by `havok::parse`.
pub(crate) struct PackfileView<'a, 'arena> {
    data: &'a [u8],
    pub(crate) pointer: usize,
    local: ArenaHashMap<'arena, u32, u32>,
    global: ArenaHashMap<'arena, u32, u32>,
    objects: ArenaVec<'arena, (Cow<'a, str>, u32)>,
}

#[inline(always)]
fn u32_at(d: &[u8], p: usize) -> Option<u32> {
    let b = d.get(p..p.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

struct ParsedSections<'a> {
    pointer: usize,
    classes: &'a [u8],
    section: &'a [u8],
    data: &'a [u8],
    local_off: usize,
    global_off: usize,
    virtual_off: usize,
    exports_off: usize,
}

fn parse_sections<'a>(file: &'a [u8]) -> Result<ParsedSections<'a>> {
    ensure!(Packfile::is(file), "not a Havok packfile");
    ensure!(file[0x11] == 1, "big-endian packfiles are not supported");
    let version = u32_at(file, 0x0C).context("header")?;
    let pointer = file[0x10] as usize;
    let mut at = if version >= 0x0B {
        0x40 + i16::from_le_bytes([file[0x3E], file[0x3F]]) as usize
    } else {
        0x40
    };
    let header_len = if version >= 0x0B { 0x40 } else { 0x30 };
    let mut sections = [[0usize; 5]; 3];
    for sec in &mut sections {
        ensure!(at + 0x30 <= file.len(), "truncated section header");
        for (i, slot) in sec.iter_mut().enumerate() {
            *slot = u32_at(file, at + 20 + i * 4).unwrap_or(0) as usize;
        }
        at += header_len;
    }
    let [cls_start, cls_len, ..] = sections[0];
    let classes = file
        .get(cls_start..cls_start.saturating_add(cls_len))
        .context("class section")?;
    let [start, local_off, global_off, virtual_off, exports_off] = sections[2];
    let section = file.get(start..).context("data section")?;
    let data = section.get(..local_off).context("data section")?;
    Ok(ParsedSections {
        pointer,
        classes,
        section,
        data,
        local_off,
        global_off,
        virtual_off,
        exports_off,
    })
}

#[inline]
fn scan_local_fixups(bytes: &[u8], mut insert: impl FnMut(u32, u32)) {
    #[cfg(target_arch = "x86_64")]
    if bytes.len() >= 32 && is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 availability verified at runtime.
        unsafe { scan_local_fixups_avx2(bytes, insert) };
        return;
    }
    scan_local_fixups_scalar(bytes, &mut insert);
}

#[inline]
fn scan_local_fixups_scalar(bytes: &[u8], insert: &mut impl FnMut(u32, u32)) {
    for chunk in bytes.as_chunks::<8>().0 {
        let src = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if src != u32::MAX {
            let dst = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            insert(src, dst);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn scan_local_fixups_avx2(bytes: &[u8], mut insert: impl FnMut(u32, u32)) {
    use std::arch::x86_64::*;
    let all_ones = _mm256_set1_epi32(-1);
    let ptr = bytes.as_ptr();
    let len = bytes.len();
    let mut p = 0usize;
    while p + 32 <= len {
        let v = unsafe { _mm256_loadu_si256(ptr.add(p) as *const __m256i) };
        let eq = _mm256_cmpeq_epi32(v, all_ones);
        let mask = _mm256_movemask_epi8(eq) as u32;
        if mask != u32::MAX {
            let src_mask = mask & 0x0F0F_0F0F;
            if src_mask == 0 {
                // All 4 entries are non-padding.
                for k in 0..4 {
                    let off = p + k * 8;
                    let src = u32::from_le_bytes([
                        bytes[off],
                        bytes[off + 1],
                        bytes[off + 2],
                        bytes[off + 3],
                    ]);
                    let dst = u32::from_le_bytes([
                        bytes[off + 4],
                        bytes[off + 5],
                        bytes[off + 6],
                        bytes[off + 7],
                    ]);
                    insert(src, dst);
                }
            } else {
                scan_local_fixups_scalar(&bytes[p..p + 32], &mut insert);
            }
        }
        p += 32;
    }
    scan_local_fixups_scalar(&bytes[p..], &mut insert);
}

#[inline]
fn scan_global_fixups(bytes: &[u8], mut insert: impl FnMut(u32, u32)) {
    #[cfg(target_arch = "x86_64")]
    if bytes.len() >= 36 && is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 availability verified at runtime.
        unsafe { scan_global_fixups_avx2(bytes, insert) };
        return;
    }
    scan_global_fixups_scalar(bytes, &mut insert);
}

#[inline]
fn scan_global_fixups_scalar(bytes: &[u8], insert: &mut impl FnMut(u32, u32)) {
    for chunk in bytes.as_chunks::<12>().0 {
        let src = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if src != u32::MAX {
            let sec = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            if sec == 2 {
                let dst = u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
                insert(src, dst);
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn scan_global_fixups_avx2(bytes: &[u8], mut insert: impl FnMut(u32, u32)) {
    use std::arch::x86_64::*;
    let all_ones = _mm256_set1_epi32(-1);
    let ptr = bytes.as_ptr();
    let len = bytes.len();
    let mut p = 0usize;
    while p + 36 <= len {
        // Two overlapping 32-byte loads cover all 36 bytes (3 global fixups).
        let v0 = unsafe { _mm256_loadu_si256(ptr.add(p) as *const __m256i) };
        let v1 = unsafe { _mm256_loadu_si256(ptr.add(p + 4) as *const __m256i) };
        let both = _mm256_and_si256(v0, v1);
        let eq = _mm256_cmpeq_epi32(both, all_ones);
        if _mm256_movemask_epi8(eq) != -1 {
            scan_global_fixups_scalar(&bytes[p..p + 36], &mut insert);
        }
        p += 36;
    }
    scan_global_fixups_scalar(&bytes[p..], &mut insert);
}

#[inline]
fn scan_virtual_fixups<'a>(
    bytes: &[u8],
    classes: &'a [u8],
    mut emit: impl FnMut(Cow<'a, str>, u32),
) {
    for chunk in bytes.as_chunks::<12>().0 {
        let src = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if src != u32::MAX {
            let name_at = u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as usize;
            let start = name_at.min(classes.len());
            let rest = &classes[start..];
            let len = memchr::memchr(0, rest).unwrap_or(rest.len());
            emit(String::from_utf8_lossy(&rest[..len]), src);
        }
    }
}

#[inline]
fn fixup_slice(section: &[u8], start: usize, end: usize) -> &[u8] {
    let s = start.min(section.len());
    let e = end.min(section.len()).max(s);
    &section[s..e]
}

impl<'a> Packfile<'a> {
    pub fn is(data: &[u8]) -> bool {
        data.len() > 0x40 && data[..4] == [0x57, 0xE0, 0xE0, 0x57]
    }

    pub fn parse(file: &'a [u8]) -> Result<Self> {
        let s = parse_sections(file)?;
        let local_bytes = fixup_slice(s.section, s.local_off, s.global_off);
        let global_bytes = fixup_slice(s.section, s.global_off, s.virtual_off);
        let virtual_bytes = fixup_slice(s.section, s.virtual_off, s.exports_off);

        let mut local = AHashMap::with_capacity_and_hasher(local_bytes.len() / 8, FxBuildHasher);
        scan_local_fixups(local_bytes, |src, dst| {
            local.insert(src, dst);
        });

        let mut global = AHashMap::with_capacity_and_hasher(global_bytes.len() / 12, FxBuildHasher);
        scan_global_fixups(global_bytes, |src, dst| {
            global.insert(src, dst);
        });

        let mut objects = Vec::with_capacity(virtual_bytes.len() / 12);
        scan_virtual_fixups(virtual_bytes, s.classes, |name, src| {
            objects.push((name.into_owned(), src as usize));
        });

        Ok(Self {
            data: s.data,
            pointer: s.pointer,
            local,
            global,
            objects,
        })
    }

    pub fn find(&self, class: &str) -> Option<usize> {
        self.objects
            .iter()
            .find(|(n, _)| n == class)
            .map(|(_, p)| *p)
    }

    #[inline]
    pub fn u32(&self, p: usize) -> Option<u32> {
        u32_at(self.data, p)
    }
    #[inline]
    pub fn i16(&self, p: usize) -> Option<i16> {
        let b = self.data.get(p..p.checked_add(2)?)?;
        Some(i16::from_le_bytes([b[0], b[1]]))
    }
    #[inline]
    pub fn f32(&self, p: usize) -> Option<f32> {
        let b = self.data.get(p..p.checked_add(4)?)?;
        Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn floats(&self, p: usize, n: usize) -> Option<Vec<f32>> {
        let raw = self.data.get(p..p.checked_add(n.checked_mul(4)?)?)?;
        Some(
            raw.as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect(),
        )
    }
    #[inline]
    pub fn vec4(&self, p: usize) -> Option<Vec4> {
        let b = self.data.get(p..p.checked_add(16)?)?;
        Some(Vec4::new(
            f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            f32::from_le_bytes([b[8], b[9], b[10], b[11]]),
            f32::from_le_bytes([b[12], b[13], b[14], b[15]]),
        ))
    }
    #[inline]
    pub fn transform(&self, p: usize) -> Option<Transform> {
        let b: &[u8; 48] = self.data.get(p..p.checked_add(48)?)?.try_into().ok()?;
        Some(Transform::from_bytes_le(b))
    }
    pub fn transforms(&self, p: usize, count: usize) -> Vec<Transform> {
        let Some(avail) = self.data.len().checked_sub(p) else {
            return Vec::new();
        };
        let n = count.min(avail / 48);
        self.data[p..p + n * 48]
            .as_chunks::<48>()
            .0
            .iter()
            .map(Transform::from_bytes_le)
            .collect()
    }
    #[inline]
    pub fn bytes(&self, p: usize, n: usize) -> Option<&'a [u8]> {
        self.data.get(p..p.checked_add(n)?)
    }

    /// Size of an `hkArray` (pointer, size, capacity).
    #[inline]
    pub fn array_len(&self) -> usize {
        self.pointer + 8
    }

    /// `(data start, count)` of the `hkArray` at `p`.
    #[inline]
    pub fn array(&self, p: usize) -> Option<(usize, usize)> {
        let count = self.u32(p + self.pointer)? as usize;
        if count == 0 {
            return Some((0, 0));
        }
        let key = u32::try_from(p).ok()?;
        Some((*self.local.get(&key)? as usize, count))
    }

    /// Target of a pointer to another object.
    #[inline]
    pub fn object_ptr(&self, p: usize) -> Option<usize> {
        let key = u32::try_from(p).ok()?;
        self.global.get(&key).map(|&v| v as usize)
    }

    pub fn cstring(&self, p: usize) -> Option<String> {
        let key = u32::try_from(p).ok()?;
        let at = *self.local.get(&key)? as usize;
        let rest = self.data.get(at..)?;
        let end = memchr::memchr(0, rest)?;
        Some(String::from_utf8_lossy(&rest[..end]).into_owned())
    }
}

impl<'a, 'arena> PackfileView<'a, 'arena> {
    pub(crate) fn parse_in(file: &'a [u8], arena: &'arena Arena) -> Result<Self> {
        let s = parse_sections(file)?;
        let local_bytes = fixup_slice(s.section, s.local_off, s.global_off);
        let global_bytes = fixup_slice(s.section, s.global_off, s.virtual_off);
        let virtual_bytes = fixup_slice(s.section, s.virtual_off, s.exports_off);

        let mut local = arena.map_with_capacity(local_bytes.len() / 8);
        scan_local_fixups(local_bytes, |src, dst| {
            local.insert(src, dst);
        });

        let mut global = arena.map_with_capacity(global_bytes.len() / 12);
        scan_global_fixups(global_bytes, |src, dst| {
            global.insert(src, dst);
        });

        let mut objects = arena.vec_with_capacity(virtual_bytes.len() / 12);
        scan_virtual_fixups(virtual_bytes, s.classes, |name, src| {
            objects.push((name, src));
        });

        Ok(Self {
            data: s.data,
            pointer: s.pointer,
            local,
            global,
            objects,
        })
    }

    #[inline]
    pub(crate) fn find(&self, class: &str) -> Option<usize> {
        self.objects
            .iter()
            .find(|(n, _)| n.as_ref() == class)
            .map(|(_, p)| *p as usize)
    }

    #[inline]
    pub(crate) fn u32(&self, p: usize) -> Option<u32> {
        u32_at(self.data, p)
    }
    #[inline]
    pub(crate) fn i16(&self, p: usize) -> Option<i16> {
        let b = self.data.get(p..p.checked_add(2)?)?;
        Some(i16::from_le_bytes([b[0], b[1]]))
    }
    #[inline]
    pub(crate) fn f32(&self, p: usize) -> Option<f32> {
        let b = self.data.get(p..p.checked_add(4)?)?;
        Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    #[inline]
    pub(crate) fn transform(&self, p: usize) -> Option<Transform> {
        let b: &[u8; 48] = self.data.get(p..p.checked_add(48)?)?.try_into().ok()?;
        Some(Transform::from_bytes_le(b))
    }
    pub(crate) fn transforms(&self, p: usize, count: usize) -> Vec<Transform> {
        let Some(avail) = self.data.len().checked_sub(p) else {
            return Vec::new();
        };
        let n = count.min(avail / 48);
        self.data[p..p + n * 48]
            .as_chunks::<48>()
            .0
            .iter()
            .map(Transform::from_bytes_le)
            .collect()
    }
    pub(crate) fn vec4s(&self, p: usize, count: usize) -> Vec<Vec4> {
        let Some(avail) = self.data.len().checked_sub(p) else {
            return Vec::new();
        };
        let n = count.min(avail / 16);
        self.data[p..p + n * 16]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|b| {
                Vec4::new(
                    f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                    f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
                    f32::from_le_bytes([b[8], b[9], b[10], b[11]]),
                    f32::from_le_bytes([b[12], b[13], b[14], b[15]]),
                )
            })
            .collect()
    }
    pub(crate) fn i16s(&self, p: usize, count: usize) -> Vec<i16> {
        let Some(avail) = self.data.len().checked_sub(p) else {
            return Vec::new();
        };
        let n = count.min(avail / 2);
        self.data[p..p + n * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect()
    }
    pub(crate) fn u32s_in(
        &self,
        p: usize,
        count: usize,
        arena: &'arena Arena,
    ) -> ArenaVec<'arena, u32> {
        let Some(avail) = self.data.len().checked_sub(p) else {
            return arena.vec();
        };
        let n = count.min(avail / 4);
        let mut out = arena.vec_with_capacity(n);
        for b in self.data[p..p + n * 4].as_chunks::<4>().0 {
            out.push(u32::from_le_bytes(*b));
        }
        out
    }
    #[inline]
    pub(crate) fn bytes(&self, p: usize, n: usize) -> Option<&'a [u8]> {
        self.data.get(p..p.checked_add(n)?)
    }
    #[inline]
    pub(crate) fn array_len(&self) -> usize {
        self.pointer + 8
    }
    #[inline]
    pub(crate) fn array(&self, p: usize) -> Option<(usize, usize)> {
        let count = self.u32(p + self.pointer)? as usize;
        if count == 0 {
            return Some((0, 0));
        }
        let key = u32::try_from(p).ok()?;
        Some((*self.local.get(&key)? as usize, count))
    }
    #[inline]
    pub(crate) fn object_ptr(&self, p: usize) -> Option<usize> {
        let key = u32::try_from(p).ok()?;
        self.global.get(&key).map(|&v| v as usize)
    }
    pub(crate) fn cstring(&self, p: usize) -> Option<String> {
        let key = u32::try_from(p).ok()?;
        let at = *self.local.get(&key)? as usize;
        let rest = self.data.get(at..)?;
        let end = memchr::memchr(0, rest)?;
        Some(String::from_utf8_lossy(&rest[..end]).into_owned())
    }
}
