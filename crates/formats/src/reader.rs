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
        let Some(rest) = self.data.get(at..) else {
            return Err(err_oob(at, 2, self.data.len()));
        };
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

/// Encodes a UTF-8 string into Shift-JIS bytes with an ASCII fast path.
#[inline]
pub fn encode_shift_jis(text: &str) -> Cow<'_, [u8]> {
    if text.is_ascii() {
        return Cow::Borrowed(text.as_bytes());
    }
    let (bytes, _, _) = encoding_rs::SHIFT_JIS.encode(text);
    bytes
}

/// Byte offset of the first aligned UTF-16 NUL in `bytes`.
pub fn find_utf16_nul(bytes: &[u8]) -> Option<usize> {
    let (start, rest) = skip_without_nul(bytes);
    let units = rest.as_chunks::<2>().0;
    let nul = units.iter().position(|unit| *unit == [0, 0])?;
    Some(start + nul * 2)
}

/// Splits off the leading blocks that hold no NUL.
#[cfg(target_arch = "x86_64")]
fn skip_without_nul(bytes: &[u8]) -> (usize, &[u8]) {
    use std::arch::x86_64::*;
    let blocks = bytes.as_chunks::<16>().0;
    let holds_nul = |block: &[u8; 16]| {
        // SAFETY: `block` is 16 readable bytes, and every x86-64 CPU has SSE2.
        unsafe {
            let units = _mm_loadu_si128(block.as_ptr().cast());
            _mm_movemask_epi8(_mm_cmpeq_epi16(units, _mm_setzero_si128())) != 0
        }
    };
    let clean = blocks.iter().position(holds_nul).unwrap_or(blocks.len());
    (clean * 16, &bytes[clean * 16..])
}

#[cfg(not(target_arch = "x86_64"))]
fn skip_without_nul(bytes: &[u8]) -> (usize, &[u8]) {
    (0, bytes)
}

/// Decodes little-endian UTF-16 without its trailing NUL.
pub fn decode_utf16le(raw: &[u8]) -> String {
    ascii_utf16le(raw).unwrap_or_else(|| decode_utf16(raw, u16::from_le_bytes))
}

/// Almost every name in the game files is ASCII, which the compiler narrows
/// many units at a time.
fn ascii_utf16le(raw: &[u8]) -> Option<String> {
    let units = raw.as_chunks::<2>().0;
    let mut text = vec![0u8; units.len()];
    let mut seen = 0;
    for (byte, unit) in text.iter_mut().zip(units) {
        seen |= u16::from_le_bytes(*unit);
        *byte = unit[0];
    }
    if seen < 0x80 {
        String::from_utf8(text).ok()
    } else {
        None
    }
}

/// Decodes big-endian UTF-16 without its trailing NUL.
pub fn decode_utf16be(raw: &[u8]) -> String {
    decode_utf16(raw, u16::from_be_bytes)
}

fn decode_utf16(raw: &[u8], unit: impl Fn([u8; 2]) -> u16) -> String {
    let units = raw.as_chunks::<2>().0;
    let mut text = String::with_capacity(units.len());
    text.extend(
        char::decode_utf16(units.iter().map(|&bytes| unit(bytes)))
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)),
    );
    text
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
    fn utf16le_ascii_and_unicode() {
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
        // Shift-JIS "テスト"
        buf = vec![0x83, 0x65, 0x83, 0x58, 0x83, 0x67, 0x00];
        let r2 = Reader::new(&buf);
        assert_eq!(r2.sjis_at(0).unwrap(), "テスト");
    }

    #[test]
    fn text_past_the_end_is_an_error() {
        let r = Reader::new(b"a\0b\0");
        for at in [0, 4, 5, usize::MAX] {
            assert!(r.utf16_bytes_at(at).is_err(), "{at}");
            assert!(at == 0 || r.cstr_bytes_at(at).is_err(), "{at}");
        }
    }
}
