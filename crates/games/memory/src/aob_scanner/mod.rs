pub mod pattern;
mod resolve;
mod scan;
pub mod scan_error;

use {
    crate::{
        aob_scanner::{pattern::AobScan, scan_error::ScanError},
        attached,
        pe::PeParser,
    },
    memchr::{
        arch::all::packedpair::HeuristicFrequencyRank,
        memmem::{Finder, FinderBuilder},
    },
};

/// Finds a signature in the attached game's main module.
pub struct AobScanner {
    scan: &'static AobScan,
    constraints: ScanConstraints,
    pattern: CompiledPattern,
}

struct ScanConstraints {
    start: u64,
    end: u64,
    origin: u64,
}

struct BinaryByteRank;

impl HeuristicFrequencyRank for BinaryByteRank {
    #[inline]
    fn rank(&self, byte: u8) -> u8 {
        match byte {
            0x00 => 200,
            0xFF | 0xCC | 0x90 => 180,
            0x48 | 0x4C | 0x8B | 0x89 | 0x24 | 0x83 | 0xE8 | 0x0F => 140,
            0x01 | 0x02 | 0x04 | 0x08 | 0x10 | 0x20 | 0x40 => 100,
            _ => 20,
        }
    }
}

struct Anchor {
    offset: usize,
    len: usize,
    finder: Finder<'static>,
}

struct CompiledPattern {
    len: usize,
    anchor: Option<Anchor>,
    check_bytes: Vec<u8>,
    /// `(pattern_offset, check_bytes_start, check_bytes_end)` for non-anchor literal runs.
    checks: Vec<(usize, usize, usize)>,
}

impl CompiledPattern {
    fn parse(ida_pattern: &'static str) -> Result<Self, ScanError> {
        let mut len = 0usize;
        let mut runs: Vec<(usize, Vec<u8>)> = Vec::new();
        let mut current: Option<(usize, Vec<u8>)> = None;

        for byte in ida_pattern.split_whitespace() {
            if byte == "?" || byte == "??" {
                if let Some(run) = current.take() {
                    runs.push(run);
                }
            } else {
                let b = u8::from_str_radix(byte, 16)
                    .map_err(|_| ScanError::ParsePattern { failed_byte: byte })?;
                match &mut current {
                    Some((_, bytes)) => bytes.push(b),
                    None => current = Some((len, vec![b])),
                }
            }
            len += 1;
        }
        if let Some(run) = current.take() {
            runs.push(run);
        }

        if len == 0 {
            return Err(ScanError::ParsePattern {
                failed_byte: ida_pattern,
            });
        }

        if runs.is_empty() {
            return Ok(Self {
                len,
                anchor: None,
                check_bytes: Vec::new(),
                checks: Vec::new(),
            });
        }

        let best_idx = runs
            .iter()
            .enumerate()
            .max_by_key(|(_, (_, bytes))| {
                let score: usize = bytes
                    .iter()
                    .map(|&b| usize::from(255 - BinaryByteRank.rank(b)))
                    .sum();
                (score, bytes.len())
            })
            .map(|(idx, _)| idx)
            .unwrap();

        let (anchor_offset, anchor_bytes) = runs.swap_remove(best_idx);
        let anchor_len = anchor_bytes.len();
        let finder =
            FinderBuilder::new().build_forward_with_ranker_owned(BinaryByteRank, anchor_bytes);

        let mut check_bytes = Vec::new();
        let mut checks = Vec::with_capacity(runs.len());
        for (offset, bytes) in runs {
            let start = check_bytes.len();
            check_bytes.extend_from_slice(&bytes);
            checks.push((offset, start, check_bytes.len()));
        }

        Ok(Self {
            len,
            anchor: Some(Anchor {
                offset: anchor_offset,
                len: anchor_len,
                finder,
            }),
            check_bytes,
            checks,
        })
    }

    #[inline]
    fn len(&self) -> usize {
        self.len
    }

    #[inline]
    fn matches_at(&self, chunk: &[u8], pos: usize) -> bool {
        let window = &chunk[pos..pos + self.len];
        for &(offset, start, end) in &self.checks {
            if window[offset..offset + (end - start)] != self.check_bytes[start..end] {
                return false;
            }
        }
        true
    }

    fn find_first_in(&self, chunk: &[u8]) -> Option<usize> {
        if chunk.len() < self.len {
            return None;
        }
        let Some(anchor) = &self.anchor else {
            return Some(0);
        };
        let haystack_end = chunk.len() - self.len + anchor.offset + anchor.len;
        let haystack = &chunk[anchor.offset..haystack_end];
        let mut cursor = 0;
        while let Some(rel) = anchor.finder.find(&haystack[cursor..]) {
            let pos = cursor + rel;
            if self.matches_at(chunk, pos) {
                return Some(pos);
            }
            cursor = pos + 1;
        }
        None
    }

    fn find_last_in(&self, chunk: &[u8]) -> Option<usize> {
        if chunk.len() < self.len {
            return None;
        }
        let Some(anchor) = &self.anchor else {
            return Some(chunk.len() - self.len);
        };
        let haystack_end = chunk.len() - self.len + anchor.offset + anchor.len;
        let haystack = &chunk[anchor.offset..haystack_end];
        let mut last = None;
        let mut cursor = 0;
        while let Some(rel) = anchor.finder.find(&haystack[cursor..]) {
            let pos = cursor + rel;
            if self.matches_at(chunk, pos) {
                last = Some(pos);
            }
            cursor = pos + 1;
        }
        last
    }
}

impl AobScanner {
    pub fn memory(scan: &'static AobScan) -> Result<Self, ScanError> {
        let pattern = CompiledPattern::parse(scan.pattern)?;
        let start = attached::module_base();
        let image_size = match attached::image_size() {
            0 => PeParser::new(attached::path()?)?.size_of_image()?.into(),
            size => size,
        };
        Ok(Self {
            scan,
            constraints: ScanConstraints {
                start,
                end: start + image_size,
                origin: start.saturating_add(scan.scan_origin),
            },
            pattern,
        })
    }
}

/// Calls `found` with the address and the bytes of everything in the game's own
/// code that looks like `pattern`, in order.
pub fn each_in_code(
    pattern: &'static str,
    mut found: impl FnMut(u64, &[u8]),
) -> Result<(), ScanError> {
    const CHUNK: usize = 1 << 20;
    let pattern = CompiledPattern::parse(pattern)?;
    let code = code_section()?;
    let mut buf = vec![0; CHUNK];
    let mut start = code.start;
    while code.end - start >= pattern.len() as u64 {
        let len = (code.end - start).min(CHUNK as u64) as usize;
        let chunk = &mut buf[..len];
        crate::sys::read_bytes(start, chunk)?;
        let mut at = 0;
        while let Some(hit) = pattern.find_first_in(&chunk[at..]) {
            at += hit;
            found(start + at as u64, &chunk[at..at + pattern.len()]);
            at += 1;
        }
        start += (len - pattern.len() + 1) as u64;
    }
    Ok(())
}

/// Where the running game has its first `.text` section.
fn code_section() -> Result<std::ops::Range<u64>, ScanError> {
    let base = attached::module_base();
    let mut head = [0; 0x1000];
    crate::sys::read_bytes(base, &mut head)?;
    let number = |at: usize, len: usize| -> Option<usize> {
        let mut bytes = [0; 4];
        bytes[..len].copy_from_slice(head.get(at..at.checked_add(len)?)?);
        Some(u32::from_le_bytes(bytes) as usize)
    };
    let find = || {
        let header = number(0x3c, 4)?;
        let sections = header + 0x18 + number(header + 0x14, 2)?;
        (0..number(header + 6, 2)?)
            .map(|i| sections + i * 0x28)
            .find(|&at| head.get(at..at + 8) == Some(b".text\0\0\0"))
            .and_then(|at| {
                let start = base + number(at + 0xc, 4)? as u64;
                Some(start..start + number(at + 8, 4)? as u64)
            })
    };
    find().ok_or(ScanError::NotFound { scan_name: ".text" })
}

/// Module address of `pattern` in the attached game, scanned once per
/// attachment. A signature the game doesn't have is remembered too, so
/// unsupported controls stay cheap.
pub fn cached_scan(pattern: &'static AobScan) -> anyhow::Result<u64> {
    use std::collections::HashMap;
    static SITES: attached::PerAttachment<HashMap<&'static str, Option<u64>>> =
        attached::PerAttachment::new();
    let not_found = || anyhow::anyhow!("{} not found; unsupported game version", pattern.name);
    let owner = attached::generation();
    attached::pid()?;
    let changed = || anyhow::anyhow!("Game changed while resolving {}", pattern.name);
    if let Some(hit) = SITES
        .with_at(owner, |sites| sites.get(pattern.name).copied())
        .ok_or_else(changed)?
    {
        return hit.ok_or_else(not_found);
    }
    // A caller may already hold other addresses. Fail the whole operation
    // instead of retrying just this scan against a different game.
    let scanner = AobScanner::memory(pattern)?;
    let found = match scanner.scan() {
        Ok(rva) => Some(
            scanner
                .constraints
                .start
                .checked_add(rva)
                .ok_or_else(not_found)?,
        ),
        Err(ScanError::NotFound { .. }) => None,
        Err(err) => return Err(anyhow::Error::from(err).context(not_found())),
    };
    SITES
        .with_at(owner, |sites| sites.insert(pattern.name, found))
        .ok_or_else(changed)?;
    found.ok_or_else(not_found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        game_version::{EldenRingVersion, GameVersion},
        testing::FakeGame,
    };

    #[test]
    fn everything_in_the_code_is_found_and_nothing_beside_it() {
        let mut game = FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2));
        let base = 0x1_4000_0000;
        let mut head = [0; 0x1000];
        head[0x3c] = 0x80;
        head[0x86] = 1;
        head[0x94] = 0xf0;
        let text = 0x80 + 0x18 + 0xf0;
        head[text..text + 5].copy_from_slice(b".text");
        // Longer than what's read at once.
        let size = (1 << 20) + 0x1000;
        head[text + 8..text + 12].copy_from_slice(&(size as u32).to_le_bytes());
        head[text + 12..text + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        let mut code = vec![0; size + 0x1000];
        // At the start, across two reads, right behind each other and behind the code.
        for at in [0, (1 << 20) - 2, 0x500, 0x504, size - 4, size] {
            code[at..at + 4].copy_from_slice(&[0xb8, 0xcc, 0xcc, at as u8]);
        }
        game.write(base, &head).write(base + 0x1000, &code);
        game.run(|| {
            let mut all = Vec::new();
            each_in_code("b8 cc cc ?", |at, bytes| {
                all.push((at - base - 0x1000, bytes[3]));
            })
            .unwrap();
            let expected = [0, 0x500, 0x504, (1 << 20) - 2, size as u64 - 4];
            assert_eq!(all, expected.map(|at| (at, at as u8)));
        });
    }
}
