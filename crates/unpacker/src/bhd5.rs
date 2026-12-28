//! BHD5 headers of the BDT ("dvdbnd"/"ebl") archives.
use anyhow::{Result, ensure};
use smallvec::SmallVec;
use veyveytool_arena::{Arena, ArenaString};
use veyveytool_formats::{budget::Budget, reader::Reader};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum Format {
    DarkSouls1,
    DarkSouls2,
    DarkSouls3,
    EldenRing,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Entry {
    pub bucket: u32,
    pub index: u32,
    pub hash: u64,
    pub padded_size: u64,
    /// Exact size after decryption when the header records it (DS3+).
    pub size: Option<u64>,
    pub offset: u64,
    /// Byte offset of this entry's AES block in the plaintext BHD5 header (0 if none).
    #[serde(skip)]
    pub aes_offset: u64,
    #[serde(skip)]
    pub aes: Option<AesInfo>,
}

impl Entry {
    pub fn encrypted(&self) -> bool {
        self.aes.as_ref().is_some_and(|aes| !aes.ranges.is_empty())
    }
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> u64 {
        self.size.unwrap_or(self.padded_size)
    }
}

#[derive(Clone, Debug)]
pub struct AesInfo {
    pub key: [u8; 16],
    pub ranges: SmallVec<[(i64, i64); 2]>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Header {
    pub format: Format,
    pub big_endian: bool,
    pub salt: String,
    pub buckets: u32,
    pub entries: Vec<Entry>,
    /// Start index in `entries` for each bucket (`buckets + 1` elements when populated).
    #[serde(skip)]
    pub(crate) bucket_offsets: Vec<u32>,
    /// True when every entry sits in bucket `hash % buckets` (all standard archives).
    #[serde(skip)]
    pub(crate) bucket_indexed: bool,
}

/// How many times over a header may be read: entries can share the keys that
/// others have, and buckets their entries.
const UNFOLD: usize = 4;

/// Fixed header metadata parsed from the start of a BHD5 file before reading
/// bucket and entry tables.
#[derive(Clone, Debug)]
pub(crate) struct HeaderMeta {
    pub big_endian: bool,
    pub bucket_count: u32,
    pub buckets_offset: usize,
    pub buckets_end: usize,
}

/// Minimum plaintext bytes needed to parse the fixed header prefix before `salt`.
pub(crate) const HEADER_PREFIX_LEN: usize = 28;

/// Parse the fixed header fields and validate the bucket table bounds against `plain_len`.
pub(crate) fn parse_header_meta(
    data: &[u8],
    format: Format,
    plain_len: usize,
) -> Result<HeaderMeta> {
    let mut r = Reader::new(data);
    r.magic(b"BHD5")?;
    let big_endian = r.u8()? == 0;
    r.big_endian = big_endian;
    r.skip(3)?;
    ensure!(r.i32()? == 1, "unexpected BHD5 version");
    r.i32()?; // file size
    let bucket_count = r.u32()?;
    let buckets_offset = r.u32()? as usize;
    let salt_end = if format >= Format::DarkSouls2 {
        let len = r.u32()? as usize;
        r.pos()
            .checked_add(len)
            .filter(|&end| end <= plain_len)
            .ok_or_else(|| anyhow::anyhow!("BHD5 salt length {len} is out of bounds"))?
    } else {
        r.pos()
    };
    ensure!(bucket_count < 10_000_000, "bad bucket count {bucket_count}");
    let table_bytes = (bucket_count as usize)
        .checked_mul(8)
        .ok_or_else(|| anyhow::anyhow!("BHD5 bucket table size overflow"))?;
    let buckets_end = buckets_offset
        .checked_add(table_bytes)
        .filter(|&end| end <= plain_len)
        .ok_or_else(|| anyhow::anyhow!("BHD5 bucket table is out of bounds"))?
        .max(salt_end);
    Ok(HeaderMeta {
        big_endian,
        bucket_count,
        buckets_offset,
        buckets_end,
    })
}

/// Scan the decrypted bucket table and return the highest plaintext byte offset
/// required to parse every entry record (excluding trailing SHA/AES tables).
pub(crate) fn scan_entries_end(
    data: &[u8],
    meta: &HeaderMeta,
    format: Format,
    plain_len: usize,
) -> Result<usize> {
    let mut r = Reader::new(data);
    r.big_endian = meta.big_endian;
    let entry_size = match format {
        Format::DarkSouls1 => 16usize,
        Format::DarkSouls2 => 32,
        Format::DarkSouls3 | Format::EldenRing => 40,
    };
    let budget = Budget::new(plain_len.saturating_mul(UNFOLD));
    let mut max_end = meta.buckets_end;
    for bucket in 0..meta.bucket_count as usize {
        let at = meta.buckets_offset + bucket * 8;
        let count = r.u32_at(at)? as usize;
        let cursor = r.u32_at(at + 4)? as usize;
        if count == 0 {
            continue;
        }
        let bytes = count
            .checked_mul(entry_size)
            .ok_or_else(|| anyhow::anyhow!("BHD5 bucket entry size overflow"))?;
        budget.take(bytes)?;
        let end = cursor
            .checked_add(bytes)
            .filter(|&end| end <= plain_len)
            .ok_or_else(|| anyhow::anyhow!("BHD5 bucket {bucket} entries out of bounds"))?;
        if end > max_end {
            max_end = end;
        }
    }
    Ok(max_end)
}

/// Parse only the header, buckets, and entry records (leaving `Entry::aes` as
/// `None` and recording `Entry::aes_offset` for lazy on-demand resolution).
pub(crate) fn parse_tree(data: &[u8], format: Format, plain_len: usize) -> Result<Header> {
    parse_inner(data, format, plain_len, false)
}

/// Parse a single AES struct from `bytes` (starting at `aes_offset` in the header).
pub(crate) fn parse_aes_ranges(
    key: [u8; 16],
    range_bytes: &[u8],
    range_count: usize,
    big_endian: bool,
    format: Format,
    padded_size: u64,
) -> Result<Option<AesInfo>> {
    let mut r = Reader::new(range_bytes);
    r.big_endian = big_endian;
    let mut ranges = SmallVec::with_capacity(range_count);
    for _ in 0..range_count {
        ranges.push((r.i64()?, r.i64()?));
    }
    if format == Format::EldenRing {
        // SoulsFormats and its writer disagree on Elden Ring's SHA/AES order;
        // ignore implausible range tables just like eager parsing does.
        let plausible = ranges
            .iter()
            .all(|&(s, e)| (s == -1 && e == -1) || (0 <= s && s <= e && e as u64 <= padded_size));
        if !plausible {
            return Ok(None);
        }
    }
    Ok(Some(AesInfo { key, ranges }))
}

pub fn parse(data: &[u8], format: Format) -> Result<Header> {
    parse_inner(data, format, data.len(), true)
}

fn parse_inner(data: &[u8], format: Format, plain_len: usize, parse_aes: bool) -> Result<Header> {
    let mut r = Reader::new(data);
    r.magic(b"BHD5")?;
    let big_endian = r.u8()? == 0;
    r.big_endian = big_endian;
    r.skip(3)?;
    ensure!(r.i32()? == 1, "unexpected BHD5 version");
    r.i32()?; // file size
    let bucket_count = r.u32()?;
    let buckets_offset = r.u32()? as usize;
    let salt = if format >= Format::DarkSouls2 {
        let len = r.u32()? as usize;
        String::from_utf8_lossy(r.bytes(len)?).into_owned()
    } else {
        String::new()
    };
    ensure!(bucket_count < 10_000_000, "bad bucket count {bucket_count}");
    r.table(buckets_offset, bucket_count as usize, 8)?;
    let mut total_entries = 0usize;
    for bucket in 0..bucket_count as usize {
        let at = buckets_offset + bucket * 8;
        total_entries = total_entries.saturating_add(r.u32_at(at)? as usize);
    }
    let entry_size = match format {
        Format::DarkSouls1 => 16,
        Format::DarkSouls2 => 32,
        Format::DarkSouls3 | Format::EldenRing => 40,
    };
    let budget = Budget::new(plain_len.saturating_mul(UNFOLD));
    // Each entry is at least 16 bytes; cap pre-allocation on corrupt headers.
    let mut entries = Vec::with_capacity(total_entries.min(plain_len / 16));
    let mut bucket_offsets = Vec::with_capacity(bucket_count as usize + 1);
    let mut bucket_indexed = bucket_count > 0;
    let bucket_mod = u64::from(bucket_count.max(1));
    let mut e = r.clone();
    let mut k = r.clone();
    for bucket in 0..bucket_count {
        bucket_offsets.push(entries.len() as u32);
        let at = buckets_offset + bucket as usize * 8;
        let count = r.u32_at(at)?;
        let cursor = r.u32_at(at + 4)? as usize;
        if count == 0 {
            continue;
        }
        e.seek(cursor)?;
        budget.take((count as usize).saturating_mul(entry_size))?;
        for index in 0..count {
            let (hash, padded, size, offset, _sha, aes_offset);
            if format >= Format::EldenRing {
                hash = e.u64()?;
                padded = padded_size(e.i32()?)?;
                size = Some(u64::from(e.u32()?)).filter(|s| *s != 0);
                offset = e.u64()?;
                _sha = e.u64()?;
                aes_offset = e.u64()?;
            } else {
                hash = u64::from(e.u32()?);
                padded = padded_size(e.i32()?)?;
                offset = e.u64()?;
                if format >= Format::DarkSouls2 {
                    _sha = e.u64()?;
                    aes_offset = e.u64()?;
                } else {
                    (_sha, aes_offset) = (0, 0);
                }
                size = if format >= Format::DarkSouls3 {
                    Some(e.u64()?).filter(|s| *s != u64::MAX && *s != 0)
                } else {
                    None
                };
            }
            if bucket_indexed && hash % bucket_mod != u64::from(bucket) {
                bucket_indexed = false;
            }
            let aes = if parse_aes && aes_offset != 0 {
                k.seek(aes_offset as usize)?;
                let key: [u8; 16] = k.bytes(16)?.try_into().expect("16 bytes");
                let range_count = k.u32()?;
                ensure!(range_count < 10_000, "bad AES range count");
                budget.take(20 + range_count as usize * 16)?;
                let mut ranges = SmallVec::with_capacity(range_count as usize);
                for _ in 0..range_count {
                    ranges.push((k.i64()?, k.i64()?));
                }
                Some(AesInfo { key, ranges })
            } else {
                None
            };
            entries.push(Entry {
                bucket,
                index,
                hash,
                padded_size: padded,
                size,
                offset,
                aes_offset,
                aes,
            });
        }
    }
    bucket_offsets.push(entries.len() as u32);
    Ok(Header {
        format,
        big_endian,
        salt,
        buckets: bucket_count,
        entries,
        bucket_offsets,
        bucket_indexed,
    })
}

/// Hash an already-normalized path directly (no trimming, stripping, or case folding).
#[inline]
pub(crate) fn hash_normalized(normalized: &str, format: Format) -> u64 {
    if format >= Format::EldenRing {
        normalized
            .bytes()
            .fold(0u64, |a, c| a.wrapping_mul(133).wrapping_add(u64::from(c)))
    } else {
        u64::from(
            normalized
                .bytes()
                .fold(0u32, |a, c| a.wrapping_mul(37).wrapping_add(u32::from(c))),
        )
    }
}

/// FromSoftware's path hash over a normalised path (see [`normalize`]), computed
/// in a single zero-allocation streaming pass.
#[inline]
pub fn hash(path: &str, format: Format) -> u64 {
    let path = match memchr::memchr(b':', path.as_bytes()) {
        Some(colon) => &path[colon + 1..],
        None => path,
    };
    let trimmed = path.trim();
    let bytes = trimmed.as_bytes();
    let needs_slash = !matches!(bytes.first(), Some(b'/' | b'\\'));
    if format >= Format::EldenRing {
        let mut h: u64 = if needs_slash { u64::from(b'/') } else { 0 };
        if trimmed.is_ascii() {
            for &b in bytes {
                let c = if b == b'\\' {
                    b'/'
                } else {
                    b.to_ascii_lowercase()
                };
                h = h.wrapping_mul(133).wrapping_add(u64::from(c));
            }
        } else {
            let mut utf8 = [0u8; 4];
            for ch in trimmed.chars() {
                if ch == '\\' {
                    h = h.wrapping_mul(133).wrapping_add(u64::from(b'/'));
                } else {
                    for lc in ch.to_lowercase() {
                        for &b in lc.encode_utf8(&mut utf8).as_bytes() {
                            h = h.wrapping_mul(133).wrapping_add(u64::from(b));
                        }
                    }
                }
            }
        }
        h
    } else {
        let mut h: u32 = if needs_slash { u32::from(b'/') } else { 0 };
        if trimmed.is_ascii() {
            for &b in bytes {
                let c = if b == b'\\' {
                    b'/'
                } else {
                    b.to_ascii_lowercase()
                };
                h = h.wrapping_mul(37).wrapping_add(u32::from(c));
            }
        } else {
            let mut utf8 = [0u8; 4];
            for ch in trimmed.chars() {
                if ch == '\\' {
                    h = h.wrapping_mul(37).wrapping_add(u32::from(b'/'));
                } else {
                    for lc in ch.to_lowercase() {
                        for &b in lc.encode_utf8(&mut utf8).as_bytes() {
                            h = h.wrapping_mul(37).wrapping_add(u32::from(b));
                        }
                    }
                }
            }
        }
        u64::from(h)
    }
}

/// Strip any `alias:` prefix, lowercase, use `/` and add a leading slash in a single allocation.
#[inline]
pub fn normalize(path: &str) -> String {
    let path = match memchr::memchr(b':', path.as_bytes()) {
        Some(colon) => &path[colon + 1..],
        None => path,
    };
    let trimmed = path.trim();
    let bytes = trimmed.as_bytes();
    let needs_slash = !matches!(bytes.first(), Some(b'/' | b'\\'));
    if trimmed.is_ascii() {
        let mut out = Vec::with_capacity(trimmed.len() + usize::from(needs_slash));
        if needs_slash {
            out.push(b'/');
        }
        for &b in bytes {
            out.push(if b == b'\\' {
                b'/'
            } else {
                b.to_ascii_lowercase()
            });
        }
        // SAFETY: every input byte is ASCII and mapped to ASCII.
        return unsafe { String::from_utf8_unchecked(out) };
    }
    let mut out = String::with_capacity(trimmed.len() + usize::from(needs_slash));
    if needs_slash {
        out.push('/');
    }
    for ch in trimmed.chars() {
        if ch == '\\' {
            out.push('/');
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

/// Same as [`normalize`], writing into a scratch [`ArenaString`] (zero global heap allocation).
#[inline]
pub(crate) fn normalize_in<'a>(path: &str, arena: &'a Arena) -> ArenaString<'a> {
    let path = match memchr::memchr(b':', path.as_bytes()) {
        Some(colon) => &path[colon + 1..],
        None => path,
    };
    let trimmed = path.trim();
    let bytes = trimmed.as_bytes();
    let needs_slash = !matches!(bytes.first(), Some(b'/' | b'\\'));
    let mut out = arena.string_with_capacity(trimmed.len() + usize::from(needs_slash));
    if needs_slash {
        out.push('/');
    }
    if trimmed.is_ascii() {
        for &b in bytes {
            let c = if b == b'\\' {
                b'/'
            } else {
                b.to_ascii_lowercase()
            };
            out.push(c as char);
        }
    } else {
        for ch in trimmed.chars() {
            if ch == '\\' {
                out.push('/');
            } else {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

/// BHD5 stores the padded size as a signed 32-bit value; a negative one is corrupt.
fn padded_size(value: i32) -> Result<u64> {
    u64::try_from(value).map_err(|_| anyhow::anyhow!("negative BHD5 entry size {value}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_paths() {
        assert_eq!(
            normalize("data1:\\Chr\\C1000.chrbnd.dcx"),
            "/chr/c1000.chrbnd.dcx"
        );
        assert_eq!(normalize("/chr/x"), "/chr/x");
    }

    #[test]
    fn hashes_match_known_values() {
        // h = h*37 + c over "/a" = 47*37 + 97.
        assert_eq!(hash("a", Format::DarkSouls3), 47 * 37 + 97);
        assert_eq!(hash("a", Format::EldenRing), 47 * 133 + 97);
    }

    #[test]
    fn zero_alloc_hash_matches_normalize_reference() {
        let samples = [
            "",
            "   ",
            "/",
            "\\",
            "a",
            "A",
            "/chr/c1000.chrbnd.dcx",
            "data1:\\Chr\\C1000.chrbnd.dcx",
            "  data0:  \\Param\\GameParam\\GameParam.parambnd.dcx  \r\n",
            "alias:foo\\BAR\\Baz.DCX",
            "alias:/already/slashed",
            "alias:\\backslash\\leading",
            "no:colon:twice\\PATH",
            "map/m10_00_00_00/m10_00_00_00.msb.dcx",
            "  data2:\\Ünicode\\ÄÖÜ\\テスト.bin  ",
            "Σ/Straße\\File.txt",
        ];
        for sample in samples {
            let norm = normalize(sample);
            // Reference: original multi-alloc implementation
            let expected_norm = {
                let p = match sample.find(':') {
                    Some(c) => &sample[c + 1..],
                    None => sample,
                };
                let mut p = p.trim().to_lowercase().replace('\\', "/");
                if !p.starts_with('/') {
                    p.insert(0, '/');
                }
                p
            };
            assert_eq!(norm, expected_norm, "normalize mismatch for {sample:?}");
            for fmt in [
                Format::DarkSouls1,
                Format::DarkSouls2,
                Format::DarkSouls3,
                Format::EldenRing,
            ] {
                let via_norm = hash_normalized(&norm, fmt);
                assert_eq!(
                    hash(sample, fmt),
                    via_norm,
                    "hash mismatch for {sample:?} ({fmt:?})"
                );
            }
        }
    }

    /// `buckets` that all have the same `entries`, which all have the same
    /// key for `ranges` parts of their files.
    fn shared(format: Format, buckets: u32, entries: u32, ranges: u32) -> Vec<u8> {
        let salted = format >= Format::DarkSouls2;
        let entry_size = if salted { 40 } else { 16 };
        let table = if salted { 28 } else { 24 };
        let first = table + buckets * 8;
        let key = first + entries * entry_size;
        let mut file = b"BHD5\x01\0\0\0".to_vec();
        for field in [1, 0, buckets, table, 0]
            .iter()
            .take(table as usize / 4 - 2)
        {
            file.extend(field.to_le_bytes());
        }
        for _ in 0..buckets {
            file.extend(
                [entries, first]
                    .iter()
                    .flat_map(|field| field.to_le_bytes()),
            );
        }
        file.resize(key as usize, 0);
        if salted {
            for entry in 0..entries {
                let at = (first + entry * entry_size + 24) as usize;
                file[at..at + 8].copy_from_slice(&u64::from(key).to_le_bytes());
            }
            file.extend([0; 16]);
            file.extend(ranges.to_le_bytes());
            file.resize(file.len() + ranges as usize * 16, 0);
        }
        file
    }

    #[test]
    fn a_small_header_never_unfolds_into_a_huge_one() {
        let one = parse(&shared(Format::DarkSouls1, 1, 100, 0), Format::DarkSouls1).unwrap();
        assert_eq!(one.entries.len(), 100);
        assert!(parse(&shared(Format::DarkSouls1, 100, 100, 0), Format::DarkSouls1).is_err());
        let one = parse(&shared(Format::DarkSouls3, 1, 1, 1000), Format::DarkSouls3).unwrap();
        assert_eq!(one.entries[0].aes.as_ref().unwrap().ranges.len(), 1000);
        assert!(
            parse(
                &shared(Format::DarkSouls3, 1, 100, 1000),
                Format::DarkSouls3
            )
            .is_err()
        );
    }
}
