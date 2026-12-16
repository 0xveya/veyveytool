mod macros;
pub mod pattern;
mod resolve;
mod scan;
pub mod scan_error;

use {
    crate::{
        aob_scanner::{pattern::AobScan, resolve::DiskPeInfo, scan_error::ScanError},
        attached,
        pe::PeParser,
    },
    memchr::{
        arch::all::packedpair::HeuristicFrequencyRank,
        memmem::{Finder, FinderBuilder},
    },
    std::{path::PathBuf, sync::OnceLock},
};

pub struct AobScanner {
    scan: &'static AobScan,
    location: ScanLocation,
    constraints: ScanConstraints,
    pattern: CompiledPattern,
    exhaustive: bool,
}

pub enum ScanLocation {
    Disk(FileWithPath),
    Memory,
}

pub struct FileWithPath {
    path: PathBuf,
    file: std::fs::File,
    pe: OnceLock<DiskPeInfo>,
}

struct ScanConstraints {
    start: u64,
    end: u64,
    origin: u64,
}

#[derive(Clone, Copy)]
pub enum ScanStrategy<'a> {
    Mem,
    MemExhaustive,
    Disk(&'a PathBuf),
    DiskExhaustive(&'a PathBuf),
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
        let finder = FinderBuilder::new()
            .build_forward_with_ranker_owned(BinaryByteRank, anchor_bytes);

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

    fn for_each_match_in<E>(
        &self,
        chunk: &[u8],
        mut on_match: impl FnMut(usize) -> Result<(), E>,
    ) -> Result<(), E> {
        if chunk.len() < self.len {
            return Ok(());
        }
        let Some(anchor) = &self.anchor else {
            for pos in 0..=chunk.len() - self.len {
                on_match(pos)?;
            }
            return Ok(());
        };
        let haystack_end = chunk.len() - self.len + anchor.offset + anchor.len;
        let haystack = &chunk[anchor.offset..haystack_end];
        let mut cursor = 0;
        while let Some(rel) = anchor.finder.find(&haystack[cursor..]) {
            let pos = cursor + rel;
            if self.matches_at(chunk, pos) {
                on_match(pos)?;
            }
            cursor = pos + 1;
        }
        Ok(())
    }

    fn find_last_in(&self, chunk: &[u8]) -> Option<usize> {
        if self.anchor.is_none() {
            return chunk.len().checked_sub(self.len);
        }
        let mut last = None;
        let _ = self.for_each_match_in::<std::convert::Infallible>(chunk, |pos| {
            last = Some(pos);
            Ok(())
        });
        last
    }
}

impl AobScanner {
    pub fn memory(scan: &'static AobScan) -> Result<Self, ScanError> {
        let pattern = CompiledPattern::parse(scan.pattern)?;
        let location = ScanLocation::Memory;
        let constraints = make_scan_constraints(&location, scan)?;
        Ok(Self {
            scan,
            location,
            constraints,
            pattern,
            exhaustive: false,
        })
    }

    pub fn disk<T>(scan: &'static AobScan, path: T) -> Result<Self, ScanError>
    where
        T: Into<PathBuf>,
    {
        let pattern = CompiledPattern::parse(scan.pattern)?;
        let path = path.into();
        let file = std::fs::File::open(&path)?;
        let file_with_path = FileWithPath {
            file,
            path,
            pe: OnceLock::new(),
        };
        let location = ScanLocation::Disk(file_with_path);
        let constraints = make_scan_constraints(&location, scan)?;
        Ok(Self {
            scan,
            location,
            constraints,
            pattern,
            exhaustive: false,
        })
    }

    pub fn from_strategy(
        scan: &'static AobScan,
        strategy: ScanStrategy,
    ) -> Result<Self, ScanError> {
        match strategy {
            ScanStrategy::Disk(path) => Self::disk(scan, path),
            ScanStrategy::DiskExhaustive(path) => Ok(Self::disk(scan, path)?.make_exhaustive()),
            ScanStrategy::Mem => Self::memory(scan),
            ScanStrategy::MemExhaustive => Ok(Self::memory(scan)?.make_exhaustive()),
        }
    }

    pub fn make_exhaustive(mut self) -> Self {
        self.exhaustive = true;
        self
    }
}

fn make_scan_constraints(
    location: &ScanLocation,
    scan: &AobScan,
) -> Result<ScanConstraints, ScanError> {
    let start = match location {
        ScanLocation::Disk(_) => 0x0,
        ScanLocation::Memory => attached::module_base(),
    };

    let end = match location {
        ScanLocation::Disk(f) => f.file.metadata()?.len(),
        ScanLocation::Memory => {
            let path = attached::path()?;
            let image_size = PeParser::new(path)?.size_of_image()?;
            attached::module_base() + image_size as u64
        }
    };

    let origin = match location {
        ScanLocation::Disk(_) => scan.scan_origin,
        ScanLocation::Memory => attached::module_base().saturating_add(scan.scan_origin),
    };

    Ok(ScanConstraints { start, end, origin })
}
