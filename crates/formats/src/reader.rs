//! A bounds-checked byte cursor with SIMD string scanning/decoding for
//! FromSoftware's little- and big-endian binary formats.
use anyhow::{Result, ensure};
use std::borrow::Cow;

#[derive(Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    pub big_endian: bool,
}

#[cold]
#[inline(never)]
fn err_oob(at: usize, len: usize, total: usize) -> anyhow::Error {
    anyhow::anyhow!("read of {len} bytes at {at:#x} is past the end ({total:#x})")
}

#[cold]
#[inline(never)]
fn err_seek(pos: usize, total: usize) -> anyhow::Error {
    anyhow::anyhow!("offset {pos:#x} is past the end ({total:#x})")
}

#[cold]
#[inline(never)]
fn err_skip(pos: usize, count: usize) -> anyhow::Error {
    anyhow::anyhow!("skip of {count} bytes at {pos:#x} overflows")
}

#[cold]
#[inline(never)]
fn err_table(at: usize, count: usize, stride: usize, total: usize) -> anyhow::Error {
    anyhow::anyhow!("table of {count} x {stride} bytes at {at:#x} is past the end ({total:#x})")
}

#[cold]
#[inline(never)]
fn err_magic(expected: &[u8], found: &[u8]) -> anyhow::Error {
    anyhow::anyhow!(
        "expected magic {:?}, found {:?}",
        String::from_utf8_lossy(expected),
        String::from_utf8_lossy(found)
    )
}

macro_rules! read_num {
    ($name:ident, $at:ident, $ty:ty) => {
        #[inline(always)]
        pub fn $name(&mut self) -> Result<$ty> {
            let value = self.$at(self.pos)?;
            self.pos += std::mem::size_of::<$ty>();
            Ok(value)
        }
        #[inline(always)]
        pub fn $at(&self, at: usize) -> Result<$ty> {
            const N: usize = std::mem::size_of::<$ty>();
            let Some(end) = at.checked_add(N) else {
                return Err(err_oob(at, N, self.data.len()));
            };
            if end > self.data.len() {
                return Err(err_oob(at, N, self.data.len()));
            }
            // SAFETY: `at..at+N` was just verified within `self.data`.
            let array = unsafe { *(self.data.as_ptr().add(at) as *const [u8; N]) };
            Ok(if self.big_endian {
                <$ty>::from_be_bytes(array)
            } else {
                <$ty>::from_le_bytes(array)
            })
        }
    };
}

impl<'a> Reader<'a> {
    #[inline(always)]
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            big_endian: false,
        }
    }
    #[inline(always)]
    pub fn big(data: &'a [u8]) -> Self {
        Self {
            big_endian: true,
            ..Self::new(data)
        }
    }
    #[inline(always)]
    pub fn data(&self) -> &'a [u8] {
        self.data
    }
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.data.len()
    }
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    #[inline(always)]
    pub fn pos(&self) -> usize {
        self.pos
    }
    #[inline(always)]
    pub fn seek(&mut self, pos: usize) -> Result<()> {
        if pos <= self.data.len() {
            self.pos = pos;
            Ok(())
        } else {
            Err(err_seek(pos, self.data.len()))
        }
    }
    #[inline(always)]
    pub fn skip(&mut self, count: usize) -> Result<()> {
        match self.pos.checked_add(count) {
            Some(pos) => self.seek(pos),
            None => Err(err_skip(self.pos, count)),
        }
    }
    /// Checks that `count` records of `stride` bytes starting at `at` lie inside
    /// the data and returns `count`. Use it before allocating from a file-supplied count.
    #[inline]
    pub fn table(&self, at: usize, count: usize, stride: usize) -> Result<usize> {
        let fits = count
            .checked_mul(stride)
            .and_then(|len| at.checked_add(len))
            .is_some_and(|end| end <= self.data.len());
        if fits {
            Ok(count)
        } else {
            Err(err_table(at, count, stride, self.data.len()))
        }
    }
    #[inline(always)]
    pub fn slice(&self, at: usize, len: usize) -> Result<&'a [u8]> {
        match at.checked_add(len) {
            Some(end) if end <= self.data.len() => Ok(&self.data[at..end]),
            _ => Err(err_oob(at, len, self.data.len())),
        }
    }
    #[inline(always)]
    pub fn bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let slice = self.slice(self.pos, len)?;
        self.pos += len;
        Ok(slice)
    }
    #[inline]
    pub fn magic(&mut self, expected: &[u8]) -> Result<()> {
        let found = self.bytes(expected.len())?;
        if found == expected {
            Ok(())
        } else {
            Err(err_magic(expected, found))
        }
    }
    #[inline(always)]
    pub fn u8(&mut self) -> Result<u8> {
        let b = self.u8_at(self.pos)?;
        self.pos += 1;
        Ok(b)
    }
    #[inline(always)]
    pub fn u8_at(&self, at: usize) -> Result<u8> {
        self.data
            .get(at)
            .copied()
            .ok_or_else(|| err_oob(at, 1, self.data.len()))
    }
    read_num!(u16, u16_at, u16);
    read_num!(i16, i16_at, i16);
    read_num!(u32, u32_at, u32);
    read_num!(i32, i32_at, i32);
    read_num!(u64, u64_at, u64);
    read_num!(i64, i64_at, i64);
    read_num!(f32, f32_at, f32);
    read_num!(f64, f64_at, f64);

    /// A 32- or 64-bit offset/count, as chosen by the format.
    #[inline(always)]
    pub fn varint(&mut self, wide: bool) -> Result<u64> {
        if wide {
            self.u64()
        } else {
            Ok(u64::from(self.u32()?))
        }
    }

    /// Raw byte slice of a null-terminated UTF-16 string at `at` (excluding the 2-byte NUL).
    /// Fails if no 2-byte NUL terminator exists before the end of the buffer.
    #[inline]
    pub fn utf16_bytes_at(&self, at: usize) -> Result<&'a [u8]> {
        if at + 2 > self.data.len() {
            return Err(err_oob(at, 2, self.data.len()));
        }
        let rest = &self.data[at..];
        let Some(byte_len) = find_utf16_nul(rest) else {
            return Err(err_oob(at + rest.len(), 2, self.data.len()));
        };
        Ok(&rest[..byte_len])
    }

    /// Raw byte slice of a null-terminated single-byte string (ASCII / Shift-JIS) at `at`.
    #[inline]
    pub fn cstr_bytes_at(&self, at: usize) -> Result<&'a [u8]> {
        ensure!(
            at < self.data.len(),
            "string offset {at:#x} is past the end"
        );
        let rest = &self.data[at..];
        let end = memchr::memchr(0, rest).unwrap_or(rest.len());
        Ok(&rest[..end])
    }

    /// A null-terminated UTF-16 string at `at`, using SIMD NUL scanning and
    /// an ASCII fast path (zero intermediate `Vec<u16>`).
    #[inline]
    pub fn utf16_at(&self, at: usize) -> Result<String> {
        let raw = self.utf16_bytes_at(at)?;
        if self.big_endian {
            Ok(decode_utf16be(raw))
        } else {
            Ok(decode_utf16le(raw))
        }
    }

    /// A null-terminated Shift-JIS string at `at`, using SIMD `memchr` and an
    /// ASCII fast path.
    #[inline]
    pub fn sjis_at(&self, at: usize) -> Result<String> {
        let raw = self.cstr_bytes_at(at)?;
        Ok(shift_jis(raw))
    }

    /// Zero-copy Shift-JIS/ASCII borrow when the string is pure ASCII.
    #[inline]
    pub fn sjis_cow_at(&self, at: usize) -> Result<Cow<'a, str>> {
        let raw = self.cstr_bytes_at(at)?;
        Ok(shift_jis_cow(raw))
    }
}

/// Decodes Shift-JIS bytes with an ASCII fast path (borrows without allocating when ASCII).
#[inline]
pub fn shift_jis_cow(bytes: &[u8]) -> Cow<'_, str> {
    if bytes.is_ascii() {
        // SAFETY: `is_ascii()` guarantees every byte is `< 0x80`, which is valid UTF-8.
        return Cow::Borrowed(unsafe { std::str::from_utf8_unchecked(bytes) });
    }
    let (text, _, _) = encoding_rs::SHIFT_JIS.decode(bytes);
    text
}

/// Decodes Shift-JIS bytes into an owned `String` with an ASCII fast path.
#[inline]
pub fn shift_jis(bytes: &[u8]) -> String {
    if bytes.is_ascii() {
        // SAFETY: `is_ascii()` guarantees every byte is valid UTF-8.
        return unsafe { String::from_utf8_unchecked(bytes.to_vec()) };
    }
    let (text, _, _) = encoding_rs::SHIFT_JIS.decode(bytes);
    text.into_owned()
}

/// Finds the byte offset of the first 2-byte aligned `0x0000` NUL code unit in `bytes`.
/// Uses compile-time or runtime AVX-512BW (32 code units / 64 B), AVX2 (16), or SSE2 (8).
#[inline]
pub fn find_utf16_nul(bytes: &[u8]) -> Option<usize> {
    let even_len = bytes.len() & !1;
    let slice = &bytes[..even_len];

    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    ))]
    {
        // SAFETY: AVX-512BW+VL enabled at compile time.
        unsafe { find_utf16_nul_avx512(slice) }
    }

    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl")),
        target_feature = "avx2"
    ))]
    {
        if is_x86_feature_detected!("avx512bw") && is_x86_feature_detected!("avx512vl") {
            // SAFETY: AVX-512BW+VL verified at runtime.
            return unsafe { find_utf16_nul_avx512(slice) };
        }
        // SAFETY: AVX2 enabled at compile time.
        unsafe { find_utf16_nul_avx2(slice) }
    }

    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl")),
        not(target_feature = "avx2")
    ))]
    {
        if slice.len() >= 64
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
        {
            // SAFETY: AVX-512BW+VL verified at runtime.
            return unsafe { find_utf16_nul_avx512(slice) };
        }
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 availability verified at runtime.
            return unsafe { find_utf16_nul_avx2(slice) };
        }
        // SAFETY: SSE2 is baseline on all x86_64 targets.
        unsafe { find_utf16_nul_sse2(slice) }
    }

    #[cfg(not(target_arch = "x86_64"))]
    find_utf16_nul_scalar(slice)
}

#[inline]
fn find_utf16_nul_scalar(slice: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i + 2 <= slice.len() {
        if slice[i] == 0 && slice[i + 1] == 0 {
            return Some(i);
        }
        i += 2;
    }
    None
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn find_utf16_nul_sse2(slice: &[u8]) -> Option<usize> {
    use std::arch::x86_64::*;
    let zero = _mm_setzero_si128();
    let ptr = slice.as_ptr();
    let len = slice.len();
    let mut i = 0usize;
    while i + 16 <= len {
        let v = unsafe { _mm_loadu_si128(ptr.add(i) as *const __m128i) };
        let eq = _mm_cmpeq_epi16(v, zero);
        let mask = _mm_movemask_epi8(eq) as u32;
        if mask != 0 {
            return Some(i + mask.trailing_zeros() as usize);
        }
        i += 16;
    }
    find_utf16_nul_scalar(&slice[i..]).map(|off| i + off)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512bw,avx512vl")]
unsafe fn find_utf16_nul_avx512(slice: &[u8]) -> Option<usize> {
    use std::arch::x86_64::*;
    let zero = _mm512_setzero_si512();
    let ptr = slice.as_ptr();
    let len = slice.len();
    let mut i = 0usize;
    while i + 64 <= len {
        let v = unsafe { _mm512_loadu_si512(ptr.add(i) as *const __m512i) };
        let mask = _mm512_cmpeq_epi16_mask(v, zero);
        if mask != 0 {
            return Some(i + (mask.trailing_zeros() as usize) * 2);
        }
        i += 64;
    }
    unsafe { find_utf16_nul_avx2(&slice[i..]) }.map(|off| i + off)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn find_utf16_nul_avx2(slice: &[u8]) -> Option<usize> {
    use std::arch::x86_64::*;
    let zero = _mm256_setzero_si256();
    let ptr = slice.as_ptr();
    let len = slice.len();
    let mut i = 0usize;
    while i + 32 <= len {
        let v = unsafe { _mm256_loadu_si256(ptr.add(i) as *const __m256i) };
        let eq = _mm256_cmpeq_epi16(v, zero);
        let mask = _mm256_movemask_epi8(eq) as u32;
        if mask != 0 {
            return Some(i + mask.trailing_zeros() as usize);
        }
        i += 32;
    }
    unsafe { find_utf16_nul_sse2(&slice[i..]) }.map(|off| i + off)
}

/// Decodes a little-endian UTF-16 byte slice (even length, without trailing NUL) into `String`.
/// Uses SIMD ASCII narrowing on x86_64 when all code units are `< 0x80` (zero temp `Vec<u16>`).
#[inline]
pub fn decode_utf16le(raw: &[u8]) -> String {
    let even_len = raw.len() & !1;
    let slice = &raw[..even_len];
    if slice.is_empty() {
        return String::new();
    }
    let units = even_len / 2;
    let mut out = Vec::with_capacity(units);
    if try_narrow_utf16le_ascii(slice, &mut out) {
        // SAFETY: `try_narrow_utf16le_ascii` verified every byte written is `< 0x80`.
        return unsafe { String::from_utf8_unchecked(out) };
    }
    out.clear();
    let mut s = String::with_capacity(units);
    let iter = slice
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c));
    for ch in char::decode_utf16(iter) {
        s.push(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    s
}

/// Decodes a big-endian UTF-16 byte slice (without trailing NUL) into `String` without temp `Vec<u16>`.
#[inline]
pub fn decode_utf16be(raw: &[u8]) -> String {
    let even_len = raw.len() & !1;
    let mut s = String::with_capacity(even_len / 2);
    let iter = raw[..even_len]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_be_bytes(c));
    for ch in char::decode_utf16(iter) {
        s.push(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    s
}

/// Attempts to narrow pure-ASCII UTF-16LE bytes (`u < 0x80`) directly into `out`.
/// Returns `true` if all code units were ASCII, `false` if any non-ASCII unit was encountered.
#[inline]
fn try_narrow_utf16le_ascii(slice: &[u8], out: &mut Vec<u8>) -> bool {
    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    ))]
    {
        // SAFETY: AVX-512BW+VL enabled at compile time.
        unsafe { narrow_utf16le_ascii_avx512(slice, out) }
    }

    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl")),
        target_feature = "avx2"
    ))]
    {
        if slice.len() >= 64
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
        {
            // SAFETY: AVX-512BW+VL verified at runtime.
            return unsafe { narrow_utf16le_ascii_avx512(slice, out) };
        }
        // SAFETY: AVX2 enabled at compile time.
        unsafe { narrow_utf16le_ascii_avx2(slice, out) }
    }

    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl")),
        not(target_feature = "avx2")
    ))]
    {
        if slice.len() >= 64
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
        {
            // SAFETY: AVX-512BW+VL verified at runtime.
            return unsafe { narrow_utf16le_ascii_avx512(slice, out) };
        }
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 availability verified at runtime.
            return unsafe { narrow_utf16le_ascii_avx2(slice, out) };
        }
        // SAFETY: SSE2 is baseline on x86_64.
        unsafe { narrow_utf16le_ascii_sse2(slice, out) }
    }

    #[cfg(not(target_arch = "x86_64"))]
    narrow_utf16le_ascii_scalar(slice, out)
}

#[inline]
fn narrow_utf16le_ascii_scalar(slice: &[u8], out: &mut Vec<u8>) -> bool {
    let mut i = 0;
    while i + 2 <= slice.len() {
        let lo = slice[i];
        let hi = slice[i + 1];
        if (lo & 0x80) != 0 || hi != 0 {
            return false;
        }
        out.push(lo);
        i += 2;
    }
    true
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn narrow_utf16le_ascii_sse2(slice: &[u8], out: &mut Vec<u8>) -> bool {
    use std::arch::x86_64::*;
    let non_ascii_mask = _mm_set1_epi16(0xFF80u16 as i16);
    let ptr = slice.as_ptr();
    let len = slice.len();
    let mut i = 0usize;
    let base_len = out.len();
    out.reserve(len / 2);
    let mut dst = unsafe { out.as_mut_ptr().add(base_len) };
    let mut written = 0usize;
    while i + 16 <= len {
        let v = unsafe { _mm_loadu_si128(ptr.add(i) as *const __m128i) };
        let bad = _mm_and_si128(v, non_ascii_mask);
        if _mm_movemask_epi8(_mm_cmpeq_epi16(bad, _mm_setzero_si128())) != 0xFFFF {
            return false;
        }
        let packed = _mm_packus_epi16(v, v);
        unsafe {
            std::ptr::write_unaligned(
                dst.add(written) as *mut u64,
                _mm_cvtsi128_si64(packed) as u64,
            )
        };
        written += 8;
        i += 16;
    }
    // SAFETY: `written` bytes were initialized inside the reserved buffer.
    unsafe { out.set_len(base_len + written) };
    let _ = &mut dst;
    narrow_utf16le_ascii_scalar(&slice[i..], out)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512bw,avx512vl")]
unsafe fn narrow_utf16le_ascii_avx512(slice: &[u8], out: &mut Vec<u8>) -> bool {
    use std::arch::x86_64::*;
    let non_ascii_mask = _mm512_set1_epi16(0xFF80u16 as i16);
    let ptr = slice.as_ptr();
    let len = slice.len();
    let mut i = 0usize;
    let base_len = out.len();
    out.reserve(len / 2);
    let dst = unsafe { out.as_mut_ptr().add(base_len) };
    let mut written = 0usize;
    while i + 64 <= len {
        let v = unsafe { _mm512_loadu_si512(ptr.add(i) as *const __m512i) };
        if _mm512_test_epi16_mask(v, non_ascii_mask) != 0 {
            return false;
        }
        // Single-instruction 32x u16 -> 32x u8 narrowing!
        let packed = _mm512_cvtepi16_epi8(v);
        unsafe { _mm256_storeu_si256(dst.add(written) as *mut __m256i, packed) };
        written += 32;
        i += 64;
    }
    // SAFETY: `written` bytes were initialized inside the reserved buffer.
    unsafe { out.set_len(base_len + written) };
    unsafe { narrow_utf16le_ascii_avx2(&slice[i..], out) }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn narrow_utf16le_ascii_avx2(slice: &[u8], out: &mut Vec<u8>) -> bool {
    use std::arch::x86_64::*;
    let non_ascii_mask = _mm256_set1_epi16(0xFF80u16 as i16);
    let ptr = slice.as_ptr();
    let len = slice.len();
    let mut i = 0usize;
    let base_len = out.len();
    out.reserve(len / 2);
    let dst = unsafe { out.as_mut_ptr().add(base_len) };
    let mut written = 0usize;
    while i + 32 <= len {
        let v = unsafe { _mm256_loadu_si256(ptr.add(i) as *const __m256i) };
        let bad = _mm256_and_si256(v, non_ascii_mask);
        if _mm256_testz_si256(bad, bad) == 0 {
            return false;
        }
        // Pack low and high 128-bit lanes together into 16 contiguous ASCII bytes.
        let lo = _mm256_castsi256_si128(v);
        let hi = _mm256_extracti128_si256::<1>(v);
        let packed = _mm_packus_epi16(lo, hi);
        unsafe { _mm_storeu_si128(dst.add(written) as *mut __m128i, packed) };
        written += 16;
        i += 32;
    }
    // SAFETY: `written` bytes were initialized inside the reserved buffer.
    unsafe { out.set_len(base_len + written) };
    unsafe { narrow_utf16le_ascii_sse2(&slice[i..], out) }
}

/// Checks whether a raw UTF-16LE byte slice (no NUL) ends with `suffix` (ASCII, case-insensitive)
/// without allocating.
#[inline]
pub fn utf16le_ends_with_ascii_ci(raw: &[u8], suffix: &[u8]) -> bool {
    let need = suffix.len() * 2;
    if raw.len() < need {
        return false;
    }
    let tail = &raw[raw.len() - need..];
    for (pair, &exp) in tail.as_chunks::<2>().0.iter().zip(suffix) {
        if pair[1] != 0 || !pair[0].eq_ignore_ascii_case(&exp) {
            return false;
        }
    }
    true
}

/// Checks whether a raw UTF-16LE byte slice (no NUL) contains an ASCII needle (case-sensitive)
/// without allocating.
#[inline]
pub fn utf16le_contains_ascii(raw: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    let need = needle.len() * 2;
    if raw.len() < need {
        return false;
    }
    let first = needle[0];
    let mut i = 0;
    let limit = raw.len() - need;
    while i <= limit {
        if raw[i] == first && raw[i + 1] == 0 {
            let mut ok = true;
            for k in 1..needle.len() {
                if raw[i + k * 2] != needle[k] || raw[i + k * 2 + 1] != 0 {
                    ok = false;
                    break;
                }
            }
            if ok {
                return true;
            }
        }
        i += 2;
    }
    false
}

/// Zero-alloc case-insensitive ASCII check on the last path component of a raw UTF-16LE path.
#[inline]
pub fn utf16le_file_name_eq_ascii_ci(raw: &[u8], target: &[u8]) -> bool {
    let start = raw
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .rev()
        .find(|&(_, c)| c[1] == 0 && (c[0] == b'\\' || c[0] == b'/'))
        .map_or(0, |(idx, _)| (idx + 1) * 2);
    let name = &raw[start..];
    if name.len() != target.len() * 2 {
        return false;
    }
    name.as_chunks::<2>()
        .0
        .iter()
        .zip(target)
        .all(|(c, &t)| c[1] == 0 && c[0].eq_ignore_ascii_case(&t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16le_simd_ascii_and_unicode() {
        // Long ASCII (> 32 bytes to exercise AVX2, SSE2, and scalar tail)
        let ascii = "N:\\FRPG\\data\\INTERROOT_win64\\chr\\c2240\\c2240.flver";
        let mut buf: Vec<u8> = ascii.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        buf.extend_from_slice(&[0, 0, 9, 9]);
        let r = Reader::new(&buf);
        assert_eq!(r.utf16_at(0).unwrap(), ascii);
        assert!(utf16le_ends_with_ascii_ci(
            r.utf16_bytes_at(0).unwrap(),
            b".FLVER"
        ));
        assert!(utf16le_file_name_eq_ascii_ci(
            r.utf16_bytes_at(0).unwrap(),
            b"C2240.FLVER"
        ));
        assert!(utf16le_contains_ascii(
            r.utf16_bytes_at(0).unwrap(),
            b"INTERROOT"
        ));

        // Non-ASCII Japanese string
        let jp = "テスト_c2240_アルトリウス";
        let mut jp_buf: Vec<u8> = jp.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        jp_buf.extend_from_slice(&[0, 0]);
        let r2 = Reader::new(&jp_buf);
        assert_eq!(r2.utf16_at(0).unwrap(), jp);
    }

    #[test]
    fn sjis_ascii_and_japanese() {
        let mut buf = b"hello_world_1234567890_abcdef\0extra".to_vec();
        let r = Reader::new(&buf);
        assert_eq!(r.sjis_at(0).unwrap(), "hello_world_1234567890_abcdef");
        assert!(matches!(r.sjis_cow_at(0).unwrap(), Cow::Borrowed(_)));
        // Shift-JIS "テスト"
        buf = vec![0x83, 0x65, 0x83, 0x58, 0x83, 0x67, 0x00];
        let r2 = Reader::new(&buf);
        assert_eq!(r2.sjis_at(0).unwrap(), "テスト");
    }
}
