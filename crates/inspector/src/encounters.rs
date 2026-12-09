//! NPC and AI bindings from map placements. Layouts follow SoulsFormats' MSB1/3/E.
use crate::{Source, Title};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;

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
    let mut found = BTreeSet::new();
    let mut errors = Vec::new();
    for path in source
        .list("/map/")
        .into_iter()
        .chain(source.list("/mapstudio/"))
    {
        if !path.ends_with(".msb") && !path.ends_with(".msb.dcx") {
            continue;
        }
        let parsed = source.read(&path).and_then(|bytes| {
            let bytes = if bytes.starts_with(b"DCX") {
                veyveytool_formats::dcx::decompress(&bytes)?
            } else {
                bytes
            };
            parse(&bytes, title)
        });
        match parsed {
            Ok(rows) => found.extend(rows),
            Err(error) => errors.push(format!("{path}: {error:#}")),
        }
    }
    (found, errors)
}

fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        data.get(at..at.checked_add(4).context("MSB offset overflow")?)
            .context("truncated MSB")?
            .try_into()?,
    ))
}
fn offset(data: &[u8], at: usize, wide: bool) -> Result<usize> {
    let value = if wide {
        u64::from_le_bytes(
            data.get(at..at.checked_add(8).context("MSB offset overflow")?)
                .context("truncated MSB")?
                .try_into()?,
        )
    } else {
        u64::from(u32_at(data, at)?)
    };
    let value = usize::try_from(value)?;
    ensure!(value <= data.len(), "MSB offset outside file");
    Ok(value)
}
fn relative(data: &[u8], base: usize, field: usize, wide: bool) -> Result<usize> {
    let value = base
        .checked_add(offset(data, base + field, wide)?)
        .context("MSB relative offset overflow")?;
    ensure!(value < data.len(), "MSB relative offset outside file");
    Ok(value)
}
fn text(data: &[u8], at: usize, wide: bool) -> Result<String> {
    let tail = data.get(at..).context("MSB string outside file")?;
    if wide {
        let words: Vec<_> = tail
            .as_chunks::<2>()
            .0
            .iter()
            .map(|w| u16::from_le_bytes([w[0], w[1]]))
            .take_while(|w| *w != 0)
            .collect();
        ensure!(words.len() < tail.len() / 2, "unterminated MSB string");
        Ok(String::from_utf16_lossy(&words))
    } else {
        let end = tail
            .iter()
            .position(|b| *b == 0)
            .context("unterminated MSB string")?;
        Ok(String::from_utf8_lossy(&tail[..end]).into_owned())
    }
}

fn parse(data: &[u8], title: Title) -> Result<Vec<Placement>> {
    let wide = matches!(title, Title::DarkSouls3 | Title::EldenRing);
    ensure!(!wide || data.starts_with(b"MSB "), "invalid MSB header");
    let width = if wide { 8 } else { 4 };
    let mut table = if wide { 16 } else { 0 };
    let mut models = Vec::new();
    let mut out = Vec::new();
    // Tables form a linked list; bound it so corrupt cycles cannot hang discovery.
    for _ in 0..32 {
        let count = u32_at(data, table + if wide { 4 } else { 8 })? as usize;
        ensure!(count > 0, "empty MSB offset table");
        let name_at = offset(data, table + if wide { 8 } else { 4 }, wide)?;
        let name = text(data, name_at, wide)?;
        let entries = table + if wide { 16 } else { 12 };
        ensure!(
            count <= data.len().saturating_sub(entries) / width,
            "truncated MSB offset table"
        );
        if name == "MODEL_PARAM_ST" || name == "PARTS_PARAM_ST" {
            for i in 0..count - 1 {
                let base = offset(data, entries + i * width, wide)?;
                if name == "MODEL_PARAM_ST" {
                    models.push(text(data, relative(data, base, 0, wide)?, wide)?);
                    continue;
                }
                let er = title == Title::EldenRing;
                let kind = u32_at(
                    data,
                    base + if er {
                        12
                    } else if wide {
                        8
                    } else {
                        4
                    },
                )?;
                if !matches!(kind, 2 | 10) {
                    continue;
                }
                let model = u32_at(
                    data,
                    base + if er {
                        20
                    } else if wide {
                        16
                    } else {
                        12
                    },
                )? as usize;
                let Some(chr) = models
                    .get(model)
                    .and_then(|name| name.strip_prefix('c'))
                    .and_then(|id| id.parse().ok())
                else {
                    continue;
                };
                let field = if er {
                    0x68
                } else if wide {
                    0xB8
                } else {
                    0x5C
                };
                let ty = relative(data, base, field, wide)?;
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
