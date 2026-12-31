//! FromSoftware message tables (`.fmg`): localized game text indexed by
//! numeric entry id (versions 0 = DeS, 1 = DS1/DS2, 2 = DS3/SDT/ER/AC6).
//!
//! Binary layout follows SoulsFormats (GPL-3.0).
use crate::dcx;
use crate::reader::Reader;
use anyhow::{Result, ensure};

/// One text entry in an FMG table. `text: None` preserves explicit null slots
/// inside a contiguous id range so unedited repacks stay byte-identical.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FmgEntry {
    pub id: i32,
    pub text: Option<String>,
}

/// Parsed FMG message table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmg {
    /// Format version: `0` (DeS), `1` (DS1/DSR/DS2), `2` (DS3/Sekiro/ER/AC6).
    pub version: u8,
    pub big_endian: bool,
    /// Trailing zero padding bytes after the last string in the original file.
    pub trailing_zeros: usize,
    pub entries: Vec<FmgEntry>,
}

impl Fmg {
    /// Parse an FMG from raw or DCX-compressed bytes.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let raw = dcx::decompress_cow(data)?;
        parse_raw(&raw)
    }

    /// Serialize this FMG back into uncompressed binary bytes.
    pub fn write(&self) -> Vec<u8> {
        write_raw(self)
    }
}

fn parse_raw(data: &[u8]) -> Result<Fmg> {
    ensure!(data.len() >= 0x1C, "FMG too short ({} bytes)", data.len());
    ensure!(data[0] == 0 && data[3] == 0, "not an FMG header");
    let big_endian = data[1] != 0;
    let version = data[2];
    ensure!(version <= 2, "unsupported FMG version {version}");
    let mut r = if big_endian {
        Reader::big(data)
    } else {
        Reader::new(data)
    };
    let wide = version == 2;
    let header_len = if wide { 0x28 } else { 0x1C };
    ensure!(data.len() >= header_len, "truncated FMG v{version} header");
    r.seek(0x04)?;
    let _file_size = r.u32()?;
    ensure!(r.u8()? == 1, "bad FMG header marker");
    r.skip(3)?;
    let group_count = r.u32()? as usize;
    let string_count = r.u32()? as usize;
    if wide {
        r.skip(4)?; // 0xFF
    }
    let offsets_at = r.varint(wide)? as usize;
    r.skip(if wide { 8 } else { 4 })?;

    let group_stride = if wide { 16 } else { 12 };
    let group_count = r.table(header_len, group_count, group_stride)?;
    let offset_stride = if wide { 8 } else { 4 };
    let string_count = r.table(offsets_at, string_count, offset_stride)?;

    let mut groups = Vec::with_capacity(group_count);
    for _ in 0..group_count {
        let offset_index = r.i32()?;
        let first_id = r.i32()?;
        let last_id = r.i32()?;
        if wide {
            r.skip(4)?;
        }
        ensure!(
            first_id <= last_id,
            "invalid FMG id range {first_id}..={last_id}"
        );
        groups.push((offset_index, first_id, last_id));
    }

    let mut entries = Vec::with_capacity(string_count);
    let mut strings_end = offsets_at + string_count * offset_stride;
    for (offset_index, first_id, last_id) in groups {
        let count = (last_id as i64 - first_id as i64 + 1) as usize;
        ensure!(
            offset_index >= 0 && (offset_index as usize).saturating_add(count) <= string_count,
            "FMG group offset index out of bounds"
        );
        for i in 0..count {
            let slot = offsets_at + (offset_index as usize + i) * offset_stride;
            let str_off = if wide {
                r.u64_at(slot)? as usize
            } else {
                r.u32_at(slot)? as usize
            };
            let text = if str_off == 0 {
                None
            } else {
                let s = r.utf16_at(str_off)?;
                let byte_len = (s.encode_utf16().count() + 1) * 2;
                strings_end = strings_end.max(str_off + byte_len);
                Some(s)
            };
            entries.push(FmgEntry {
                id: first_id + i as i32,
                text,
            });
        }
    }
    let trailing_zeros = if strings_end <= data.len() && data[strings_end..].iter().all(|&b| b == 0)
    {
        data.len() - strings_end
    } else {
        0
    };

    Ok(Fmg {
        version,
        big_endian,
        trailing_zeros,
        entries,
    })
}

fn push_u32(out: &mut Vec<u8>, v: u32, big_endian: bool) {
    out.extend_from_slice(&if big_endian {
        v.to_be_bytes()
    } else {
        v.to_le_bytes()
    });
}

fn push_i32(out: &mut Vec<u8>, v: i32, big_endian: bool) {
    out.extend_from_slice(&if big_endian {
        v.to_be_bytes()
    } else {
        v.to_le_bytes()
    });
}

fn push_u64(out: &mut Vec<u8>, v: u64, big_endian: bool) {
    out.extend_from_slice(&if big_endian {
        v.to_be_bytes()
    } else {
        v.to_le_bytes()
    });
}

fn write_raw(fmg: &Fmg) -> Vec<u8> {
    let wide = fmg.version == 2;
    let be = fmg.big_endian;
    let mut entries = fmg.entries.clone();
    entries.sort_by_key(|e| e.id);

    // Group contiguous entry IDs into `(offset_index, first_id, last_id)`.
    let mut groups: Vec<(i32, i32, i32)> = Vec::new();
    let mut i = 0;
    while i < entries.len() {
        let start = i;
        let first_id = entries[i].id;
        let mut last_id = first_id;
        while i + 1 < entries.len() && entries[i + 1].id == last_id + 1 {
            i += 1;
            last_id = entries[i].id;
        }
        groups.push((start as i32, first_id, last_id));
        i += 1;
    }

    let header_len = if wide { 0x28 } else { 0x1C };
    let group_stride = if wide { 16 } else { 12 };
    let offset_stride = if wide { 8 } else { 4 };
    let offsets_at = header_len + groups.len() * group_stride;
    let strings_at = offsets_at + entries.len() * offset_stride;

    let mut string_offsets = Vec::with_capacity(entries.len());
    let mut strings_buf = Vec::new();
    for entry in &entries {
        match &entry.text {
            None => string_offsets.push(0u64),
            Some(text) => {
                string_offsets.push((strings_at + strings_buf.len()) as u64);
                for u in text.encode_utf16() {
                    strings_buf.extend_from_slice(&if be {
                        u.to_be_bytes()
                    } else {
                        u.to_le_bytes()
                    });
                }
                strings_buf.extend_from_slice(&[0, 0]);
            }
        }
    }

    let mut out = Vec::with_capacity(strings_at + strings_buf.len() + 4);
    out.extend_from_slice(&[0, u8::from(be), fmg.version, 0]);
    let file_size_pos = out.len();
    push_u32(&mut out, 0, be); // patched at the end
    out.extend_from_slice(&[1, if fmg.version == 0 { 0xFF } else { 0 }, 0, 0]);
    push_u32(&mut out, groups.len() as u32, be);
    push_u32(&mut out, entries.len() as u32, be);
    if wide {
        push_u32(&mut out, 0xFF, be);
        push_u64(&mut out, offsets_at as u64, be);
        push_u64(&mut out, 0, be);
    } else {
        push_u32(&mut out, offsets_at as u32, be);
        push_u32(&mut out, 0, be);
    }

    for (offset_index, first_id, last_id) in groups {
        push_i32(&mut out, offset_index, be);
        push_i32(&mut out, first_id, be);
        push_i32(&mut out, last_id, be);
        if wide {
            push_u32(&mut out, 0, be);
        }
    }

    for off in string_offsets {
        if wide {
            push_u64(&mut out, off, be);
        } else {
            push_u32(&mut out, off as u32, be);
        }
    }

    out.extend_from_slice(&strings_buf);
    if fmg.trailing_zeros > 0 {
        out.resize(out.len() + fmg.trailing_zeros, 0);
    }
    let len = out.len() as u32;
    let size_bytes = if be {
        len.to_be_bytes()
    } else {
        len.to_le_bytes()
    };
    out[file_size_pos..file_size_pos + 4].copy_from_slice(&size_bytes);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_v1_and_v2_fmg_byte_identically() {
        for (version, big_endian) in [(0, true), (1, false), (2, false)] {
            let fmg = Fmg {
                version,
                big_endian,
                trailing_zeros: 0,
                entries: vec![
                    FmgEntry {
                        id: 100,
                        text: Some("Longsword".into()),
                    },
                    FmgEntry {
                        id: 101,
                        text: None,
                    },
                    FmgEntry {
                        id: 102,
                        text: Some("ロングソード\nTwo lines".into()),
                    },
                    FmgEntry {
                        id: 500,
                        text: Some(String::new()),
                    },
                ],
            };
            let bytes = fmg.write();
            let parsed = Fmg::parse(&bytes).unwrap();
            assert_eq!(parsed, fmg, "v{version}");
            assert_eq!(parsed.write(), bytes, "byte-identical v{version}");
        }
    }
}
