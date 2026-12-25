//! NPC and AI bindings from map placements. Layouts follow SoulsFormats' MSB1/3/E.
use crate::msb::{offset, raw_eq_ascii, raw_text, u32_at};
use crate::{Source, Title};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use veyveytool_formats::budget::Budget;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Placement {
    pub chr: u32,
    pub npc: i32,
    pub think: i32,
}

/// An enemy of a map, and the number the game's events know it by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    pub placement: Placement,
    pub entity: u32,
    pub position: [f32; 3],
}

/// The enemies of every map, and the maps that couldn't be read.
pub(crate) fn maps(source: &dyn Source, title: Title) -> (Vec<Placed>, Vec<String>) {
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

    let results: Vec<(String, Result<Vec<Placed>>)> = paths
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

    let mut found = Vec::new();
    let mut errors = Vec::new();
    for (path, parsed) in results {
        match parsed {
            Ok(rows) => found.extend(rows),
            Err(error) => errors.push(format!("{path}: {error:#}")),
        }
    }
    (found, errors)
}

/// A boss fight. The entity numbers of the enemies in one are `…08xx`, with
/// a new start at 0, 30, 50 or 60 for each fight of the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Arena(u32);

impl Placed {
    pub fn arena(&self) -> Option<Arena> {
        let number = self.entity % 100;
        let starts = [60, 50, 30, 0].into_iter().find(|start| number >= *start)?;
        (self.entity / 100 % 100 == 8).then_some(Arena(self.entity - number + starts))
    }

    /// Whether they fight you together. Dark Souls numbers the fights of a
    /// map one after another, so there they also have to stand close.
    pub fn fights_with(&self, other: &Self, title: Title) -> bool {
        const APART: f32 = 36.;
        const FLOOR: f32 = 14.;
        let tight = matches!(title, Title::DarkSoulsRemastered | Title::DarkSoulsPtde);
        let [x, y, z] = std::array::from_fn(|axis| self.position[axis] - other.position[axis]);
        let close = x.hypot(z) < APART && y.abs() < FLOOR;
        self.arena().is_some()
            && self.arena() == other.arena()
            && (!tight || close || self.placement.chr == other.placement.chr)
    }

    /// The first enemy of its fight: the boss, not somebody it calls.
    pub fn leads(&self) -> bool {
        self.arena() == Some(Arena(self.entity))
    }
}

#[inline(always)]
fn relative(data: &[u8], base: usize, field: usize, wide: bool) -> Result<usize> {
    let value = base
        .checked_add(offset(data, base + field, wide)?)
        .context("MSB relative offset overflow")?;
    ensure!(value < data.len(), "MSB relative offset outside file");
    Ok(value)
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

/// What the entries of a map may take; the largest map has a tenth of that.
const MAX_ENTRIES: usize = 64 << 20;
const ENTRY: usize = 16;

fn parse(data: &[u8], title: Title) -> Result<Vec<Placed>> {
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
    let position_off = if wide { 0x20 } else { 0x14 };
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
        let budget = Budget::new(MAX_ENTRIES);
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
                models.reserve((count - 1).min(budget.left() / ENTRY));
                for i in 0..count - 1 {
                    let base = offset(data, entries + i * width, wide)?;
                    let raw = raw_text(data, relative(data, base, 0, wide)?, wide)?;
                    budget.take(ENTRY + raw.len())?;
                    models.push(parse_chr_model_id(raw, wide));
                }
            } else if is_parts {
                for i in 0..count - 1 {
                    let base = offset(data, entries + i * width, wide)?;
                    budget.take(ENTRY)?;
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
                        // What events know a part by comes right before its type.
                        let known_by = relative(data, base, field_off - width, wide)?;
                        let entity = u32_at(data, known_by)?;
                        let mut position = [0.; 3];
                        for (axis, value) in position.iter_mut().enumerate() {
                            *value = f32::from_bits(u32_at(data, base + position_off + axis * 4)?);
                        }
                        out.push(Placed {
                            placement: Placement { chr, npc, think },
                            entity,
                            position,
                        });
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
        let entity = 384
            + if er {
                0x60
            } else if wide {
                0xB0
            } else {
                0x58
            };
        word(&mut data, entity, 272);
        word(&mut data, 384 + 272, 11000800);
        let position = 384 + if wide { 0x20 } else { 0x14 };
        for (axis, value) in [1f32, 2., 3.].into_iter().enumerate() {
            word(&mut data, position + axis * 4, value.to_bits());
        }
        data
    }

    #[test]
    fn a_fight_is_a_run_of_entity_numbers() {
        let placed = |entity| Placed {
            placement: Placement {
                chr: 5270,
                npc: 1,
                think: 1,
            },
            entity,
            position: [0.; 3],
        };
        let arena = |entity| placed(entity).arena();
        // Ornstein and Smough, then Gundyr and what he comes back as.
        assert_eq!(arena(1510800), arena(1510811));
        assert_ne!(arena(4000800), arena(4000830));
        assert_ne!(arena(1510800), arena(1410800));
        assert!(placed(1510800).leads() && placed(4000830).leads());
        assert!(!placed(1510811).leads());
        assert_eq!(arena(1510300), None);
        assert!(!placed(0).leads());

        // Sif and the Butterfly have numbers next to each other.
        let sif = placed(1200800);
        let mut butterfly = placed(1200801);
        butterfly.placement.chr = 3230;
        assert!(sif.fights_with(&butterfly, Title::DarkSoulsRemastered));
        butterfly.position = [0., 0., 300.];
        assert!(!sif.fights_with(&butterfly, Title::DarkSoulsRemastered));
        assert!(sif.fights_with(&butterfly, Title::EldenRing));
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
                [Placed {
                    placement: Placement {
                        chr: 2130,
                        npc: 21300014,
                        think: 213000
                    },
                    entity: 11000800,
                    position: [1., 2., 3.],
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
