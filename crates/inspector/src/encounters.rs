//! NPC and AI bindings from map placements. Layouts follow SoulsFormats' MSB1/3/E.
use crate::{Source, Title};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use std::collections::BTreeSet;
use veyveytool_formats::reader::find_utf16_nul;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Placement {
    pub chr: u32,
    pub npc: i32,
    pub think: i32,
}

pub(crate) fn placements(source: &dyn Source, title: Title) -> (BTreeSet<Placement>, Vec<String>) {
    if !matches!(
        title,
        Title::DarkSoulsRemastered | Title::DarkSoulsPtde | Title::DarkSouls3 | Title::EldenRing
    ) {
        return Default::default();
    }
    let paths: Vec<String> = source
        .list("/map/")
        .into_iter()
        .chain(source.list("/mapstudio/"))
        .filter(|path| path.ends_with(".msb") || path.ends_with(".msb.dcx"))
        .collect();

    let results: Vec<(String, Result<Vec<Placement>>)> = paths
        .into_par_iter()
        .map(|path| {
            let parsed = source.read(&path).and_then(|bytes| {
                veyveytool_arena::scratch_streaming(|arena| {
                    let dec = veyveytool_formats::dcx::decompress_in(&bytes, arena)?;
                    parse(&dec, title)
                })
            });
            (path, parsed)
        })
        .collect();

    let mut found = BTreeSet::new();
    let mut errors = Vec::new();
    for (path, parsed) in results {
        match parsed {
            Ok(rows) => found.extend(rows),
            Err(error) => errors.push(format!("{path}: {error:#}")),
        }
    }
    (found, errors)
}

#[inline(always)]
fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    let end = at.checked_add(4).context("MSB offset overflow")?;
    let bytes = data.get(at..end).context("truncated MSB")?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[inline(always)]
fn offset(data: &[u8], at: usize, wide: bool) -> Result<usize> {
    let value = if wide {
        let end = at.checked_add(8).context("MSB offset overflow")?;
        let bytes = data.get(at..end).context("truncated MSB")?;
        u64::from_le_bytes(bytes.try_into()?)
    } else {
        u64::from(u32_at(data, at)?)
    };
    let value = usize::try_from(value)?;
    ensure!(value <= data.len(), "MSB offset outside file");
    Ok(value)
}

#[inline(always)]
fn relative(data: &[u8], base: usize, field: usize, wide: bool) -> Result<usize> {
    let value = base
        .checked_add(offset(data, base + field, wide)?)
        .context("MSB relative offset overflow")?;
    ensure!(value < data.len(), "MSB relative offset outside file");
    Ok(value)
}

/// Validates null-terminated MSB string and returns raw bytes (excluding terminator) without allocating.
#[inline]
fn raw_text(data: &[u8], at: usize, wide: bool) -> Result<&[u8]> {
    let tail = data.get(at..).context("MSB string outside file")?;
    if wide {
        let byte_len = find_utf16_nul(tail).context("unterminated MSB string")?;
        Ok(&tail[..byte_len])
    } else {
        let end = memchr::memchr(0, tail).context("unterminated MSB string")?;
        Ok(&tail[..end])
    }
}

#[inline]
fn raw_eq_ascii(raw: &[u8], wide: bool, expected: &[u8]) -> bool {
    if wide {
        raw.len() == expected.len() * 2
            && raw
                .as_chunks::<2>()
                .0
                .iter()
                .zip(expected)
                .all(|(c, &e)| c[1] == 0 && c[0] == e)
    } else {
        raw == expected
    }
}

/// Zero-alloc parser for `"cNNNN"` character model names directly from UTF-16LE or ASCII bytes.
#[inline]
fn parse_chr_model_id(raw: &[u8], wide: bool) -> Option<u32> {
    if wide {
        if raw.len() < 4 || raw[0] != b'c' || raw[1] != 0 {
            return None;
        }
        let mut val = 0u32;
        for c in raw[2..].as_chunks::<2>().0 {
            if c[1] != 0 || !c[0].is_ascii_digit() {
                return None;
            }
            val = val.checked_mul(10)?.checked_add(u32::from(c[0] - b'0'))?;
        }
        Some(val)
    } else {
        if raw.len() < 2 || raw[0] != b'c' {
            return None;
        }
        let mut val = 0u32;
        for &b in &raw[1..] {
            if !b.is_ascii_digit() {
                return None;
            }
            val = val.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
        }
        Some(val)
    }
}

fn parse(data: &[u8], title: Title) -> Result<Vec<Placement>> {
    let wide = matches!(title, Title::DarkSouls3 | Title::EldenRing);
    ensure!(!wide || data.starts_with(b"MSB "), "invalid MSB header");
    let width = if wide { 8 } else { 4 };
    let er = title == Title::EldenRing;
    let kind_off = if er {
        12
    } else if wide {
        8
    } else {
        4
    };
    let model_off = if er {
        20
    } else if wide {
        16
    } else {
        12
    };
    let field_off = if er {
        0x68
    } else if wide {
        0xB8
    } else {
        0x5C
    };

    veyveytool_arena::scratch_small(|arena| {
        let mut table = if wide { 16 } else { 0 };
        let mut models = arena.vec::<Option<u32>>();
        let mut out = Vec::new();
        // Tables form a linked list; bound it so corrupt cycles cannot hang discovery.
        for _ in 0..32 {
            let count = u32_at(data, table + if wide { 4 } else { 8 })? as usize;
            ensure!(count > 0, "empty MSB offset table");
            let name_at = offset(data, table + if wide { 8 } else { 4 }, wide)?;
            let name_raw = raw_text(data, name_at, wide)?;
            let entries = table + if wide { 16 } else { 12 };
            ensure!(
                count <= data.len().saturating_sub(entries) / width,
                "truncated MSB offset table"
            );
            let is_models = raw_eq_ascii(name_raw, wide, b"MODEL_PARAM_ST");
            let is_parts = !is_models && raw_eq_ascii(name_raw, wide, b"PARTS_PARAM_ST");
            if is_models {
                models.reserve(count - 1);
                for i in 0..count - 1 {
                    let base = offset(data, entries + i * width, wide)?;
                    let raw = raw_text(data, relative(data, base, 0, wide)?, wide)?;
                    models.push(parse_chr_model_id(raw, wide));
                }
            } else if is_parts {
                for i in 0..count - 1 {
                    let base = offset(data, entries + i * width, wide)?;
                    let kind = u32_at(data, base + kind_off)?;
                    if !matches!(kind, 2 | 10) {
                        continue;
                    }
                    let model = u32_at(data, base + model_off)? as usize;
                    let Some(chr) = models.get(model).copied().flatten() else {
                        continue;
                    };
                    let ty = relative(data, base, field_off, wide)?;
                    let think = u32_at(data, ty + 8)? as i32;
                    let npc = u32_at(data, ty + 12)? as i32;
                    if npc >= 0 {
                        out.push(Placement { chr, npc, think });
                    }
                }
            }
            let next = offset(data, entries + (count - 1) * width, wide)?;
            if next == 0 {
                return Ok(out);
            }
            table = next;
        }
        anyhow::bail!("MSB table cycle or too many tables")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(title: Title) -> Vec<u8> {
        let wide = matches!(title, Title::DarkSouls3 | Title::EldenRing);
        let er = title == Title::EldenRing;
        let mut data = vec![0; 1024];
        let word = |data: &mut [u8], at: usize, value: u32| {
            data[at..at + 4].copy_from_slice(&value.to_le_bytes())
        };
        let string = |data: &mut [u8], at: usize, value: &str| {
            if wide {
                for (index, word) in value.encode_utf16().enumerate() {
                    data[at + index * 2..at + index * 2 + 2].copy_from_slice(&word.to_le_bytes());
                }
            } else {
                data[at..at + value.len()].copy_from_slice(value.as_bytes());
            }
        };
        if wide {
            data[..4].copy_from_slice(b"MSB ");
        }
        let table = if wide { 16 } else { 0 };
        for (start, name, entry, next) in [(table, 128, 256, 64), (64, 176, 384, 0)] {
            word(&mut data, start + if wide { 4 } else { 8 }, 2);
            word(&mut data, start + if wide { 8 } else { 4 }, name);
            let entries = start + if wide { 16 } else { 12 };
            word(&mut data, entries, entry);
            word(&mut data, entries + if wide { 8 } else { 4 }, next);
        }
        string(&mut data, 128, "MODEL_PARAM_ST");
        string(&mut data, 176, "PARTS_PARAM_ST");
        word(&mut data, 256, 32);
        string(&mut data, 288, "c2130");
        word(
            &mut data,
            384 + if er {
                12
            } else if wide {
                8
            } else {
                4
            },
            2,
        );
        word(
            &mut data,
            384 + if er {
                0x68
            } else if wide {
                0xB8
            } else {
                0x5C
            },
            256,
        );
        word(&mut data, 648, 213000);
        word(&mut data, 652, 21300014);
        data
    }

    #[test]
    fn reads_bound_npc_and_think_rows_and_rejects_truncation() {
        for title in [
            Title::DarkSoulsRemastered,
            Title::DarkSouls3,
            Title::EldenRing,
        ] {
            let data = fixture(title);
            assert_eq!(
                parse(&data, title).unwrap(),
                [Placement {
                    chr: 2130,
                    npc: 21300014,
                    think: 213000
                }]
            );
            for end in 0..656 {
                assert!(
                    parse(&data[..end], title).is_err(),
                    "{title:?} accepted truncated input at {end}"
                );
            }
        }
    }
}
