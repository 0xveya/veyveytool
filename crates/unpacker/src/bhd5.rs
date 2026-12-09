//! BHD5 headers of the BDT ("dvdbnd"/"ebl") archives.
use anyhow::{Result, ensure};
use veyveytool_formats::reader::Reader;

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
    pub ranges: Vec<(i64, i64)>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Header {
    pub format: Format,
    pub big_endian: bool,
    pub salt: String,
    pub buckets: u32,
    pub entries: Vec<Entry>,
}

pub fn parse(data: &[u8], format: Format) -> Result<Header> {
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
    let mut entries = Vec::new();
    for bucket in 0..bucket_count {
        let at = buckets_offset + bucket as usize * 8;
        let count = r.u32_at(at)?;
        let mut cursor = r.u32_at(at + 4)? as usize;
        for index in 0..count {
            let mut e = r.clone();
            e.seek(cursor)?;
            let (hash, padded, size, offset, _sha, aes);
            if format >= Format::EldenRing {
                hash = e.u64()?;
                padded = padded_size(e.i32()?)?;
                size = Some(u64::from(e.u32()?)).filter(|s| *s != 0);
                offset = e.u64()?;
                _sha = e.u64()?;
                aes = e.u64()?;
            } else {
                hash = u64::from(e.u32()?);
                padded = padded_size(e.i32()?)?;
                offset = e.u64()?;
                if format >= Format::DarkSouls2 {
                    _sha = e.u64()?;
                    aes = e.u64()?;
                } else {
                    (_sha, aes) = (0, 0);
                }
                size = if format >= Format::DarkSouls3 {
                    Some(e.u64()?).filter(|s| *s != u64::MAX && *s != 0)
                } else {
                    None
                };
            }
            cursor = e.pos();
            let aes = if aes != 0 {
                let mut k = r.clone();
                k.seek(aes as usize)?;
                let key: [u8; 16] = k.bytes(16)?.try_into().expect("16 bytes");
                let count = k.u32()?;
                ensure!(count < 10_000, "bad AES range count");
                let mut ranges = Vec::with_capacity(count as usize);
                for _ in 0..count {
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
                aes,
            });
        }
    }
    Ok(Header {
        format,
        big_endian,
        salt,
        buckets: bucket_count,
        entries,
    })
}

/// FromSoftware's path hash over a normalised path (see [`normalize`]).
pub fn hash(path: &str, format: Format) -> u64 {
    let path = normalize(path);
    if format >= Format::EldenRing {
        path.bytes()
            .fold(0u64, |a, c| a.wrapping_mul(133).wrapping_add(u64::from(c)))
    } else {
        u64::from(
            path.bytes()
                .fold(0u32, |a, c| a.wrapping_mul(37).wrapping_add(u32::from(c))),
        )
    }
}

/// Strip any `alias:` prefix, lowercase, use `/` and add a leading slash.
pub fn normalize(path: &str) -> String {
    let path = match path.find(':') {
        Some(colon) => &path[colon + 1..],
        None => path,
    };
    let mut path = path.trim().to_lowercase().replace('\\', "/");
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    path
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
}
