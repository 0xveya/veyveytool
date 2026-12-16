use {
    crate::aob_scanner::{AobScanner, ScanLocation, scan_error::ScanError},
    std::sync::atomic::{AtomicU64, Ordering},
};

// Fits inside `veyveytool_arena::scratch_small`'s initial 64 KiB chunk while staying page-aligned.
const CHUNK_SIZE: usize = 0xF000;

impl AobScanner {
    pub fn scan(&self) -> Result<u64, ScanError> {
        if self.exhaustive {
            self.scan_ensure_unique()
        } else {
            self.scan_first()
        }
    }

    pub fn scan_all(&self) -> Result<Vec<u64>, ScanError> {
        let pat_len = self.pattern.len();
        let range_len = self.constraints.end.saturating_sub(self.constraints.start);
        if range_len < pat_len as u64 {
            return Ok(Vec::new());
        }

        let buf_len = self.buffer_len(range_len);
        let max_start = self.constraints.end - pat_len as u64;
        let mut found = Vec::new();

        veyveytool_arena::scratch_small(|arena| -> Result<(), ScanError> {
            let buf = arena.alloc_slice_zeroed::<u8>(buf_len);
            let mut offset = self.constraints.start;

            while offset <= max_start {
                let read_len = (self.constraints.end - offset).min(buf.len() as u64) as usize;
                let chunk = &mut buf[..read_len];
                self.read_bytes(offset, chunk)?;

                self.pattern.for_each_match_in(chunk, |i| {
                    found.push(self.resolve_address(offset + i as u64)?);
                    Ok::<(), ScanError>(())
                })?;

                let Some(next) = offset.checked_add((read_len - pat_len + 1) as u64) else {
                    break;
                };
                offset = next;
            }

            Ok(())
        })?;

        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    pub fn scan_ensure_unique(&self) -> Result<u64, ScanError> {
        let found = self.scan_all()?;

        match found.as_slice() {
            [] => Err(ScanError::NotFound {
                scan_name: self.scan.name,
            }),
            [single] => Ok(*single),
            _ => Err(ScanError::FoundDuplicates {
                scan_name: self.scan.name,
                locations: found,
            }),
        }
    }

    pub fn scan_first(&self) -> Result<u64, ScanError> {
        let pat_len = self.pattern.len();
        let range_len = self.constraints.end.saturating_sub(self.constraints.start);
        if range_len < pat_len as u64 {
            return Err(ScanError::NotFound {
                scan_name: self.scan.name,
            });
        }

        let max_start = self.constraints.end - pat_len as u64;
        let right_start = self
            .constraints
            .origin
            .clamp(self.constraints.start, max_start + 1);
        let found = AtomicU64::new(u64::MAX);

        if right_start == self.constraints.start {
            self.scan_right(right_start, max_start, &found)?;
        } else if right_start > max_start {
            self.scan_left(right_start, &found)?;
        } else {
            let (left, right) = rayon::join(
                || self.scan_left(right_start, &found),
                || self.scan_right(right_start, max_start, &found),
            );
            left?;
            right?;
        }

        let found = found.load(Ordering::Relaxed);
        if found != u64::MAX {
            self.resolve_address(found)
        } else {
            Err(ScanError::NotFound {
                scan_name: self.scan.name,
            })
        }
    }

    fn scan_left(&self, mut hi: u64, found: &AtomicU64) -> Result<(), ScanError> {
        let pat_len = self.pattern.len();
        let total_bytes = (hi - self.constraints.start) + (pat_len - 1) as u64;
        let buf_len = self.buffer_len(total_bytes);

        veyveytool_arena::scratch_small(|arena| {
            let buf = arena.alloc_slice_zeroed::<u8>(buf_len);
            let max_starts = (buf.len() - pat_len + 1) as u64;

            while found.load(Ordering::Relaxed) == u64::MAX && hi > self.constraints.start {
                let chunk_start = hi.saturating_sub(max_starts).max(self.constraints.start);
                let chunk_end = hi + (pat_len - 1) as u64;
                let read_len = (chunk_end - chunk_start) as usize;
                let chunk = &mut buf[..read_len];

                self.read_bytes(chunk_start, chunk)?;

                if let Some(i) = self.pattern.find_last_in(chunk) {
                    let _ = found.compare_exchange(
                        u64::MAX,
                        chunk_start + i as u64,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    );
                    break;
                }

                hi = chunk_start;
            }
            Ok(())
        })
    }

    fn scan_right(
        &self,
        mut offset: u64,
        max_start: u64,
        found: &AtomicU64,
    ) -> Result<(), ScanError> {
        let pat_len = self.pattern.len();
        let buf_len = self.buffer_len(self.constraints.end - offset);

        veyveytool_arena::scratch_small(|arena| {
            let buf = arena.alloc_slice_zeroed::<u8>(buf_len);

            while found.load(Ordering::Relaxed) == u64::MAX && offset <= max_start {
                let read_len = (self.constraints.end - offset).min(buf.len() as u64) as usize;
                let chunk = &mut buf[..read_len];

                self.read_bytes(offset, chunk)?;

                if let Some(i) = self.pattern.find_first_in(chunk) {
                    let _ = found.compare_exchange(
                        u64::MAX,
                        offset + i as u64,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    );
                    break;
                }

                let Some(next) = offset.checked_add((read_len - pat_len + 1) as u64) else {
                    break;
                };
                offset = next;
            }
            Ok(())
        })
    }

    fn buffer_len(&self, max_bytes: u64) -> usize {
        let min_buf = CHUNK_SIZE.max(self.pattern.len().saturating_mul(2));
        (min_buf as u64).min(max_bytes) as usize
    }

    pub(crate) fn read_bytes(&self, offset: u64, buf: &mut [u8]) -> Result<(), ScanError> {
        match &self.location {
            ScanLocation::Disk(f) => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::FileExt;
                    let mut pos = offset;
                    let mut dst = buf;
                    while !dst.is_empty() {
                        let n = f.file.seek_read(dst, pos)?;
                        if n == 0 {
                            return Err(
                                std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into(),
                            );
                        }
                        pos += n as u64;
                        dst = &mut dst[n..];
                    }
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::FileExt;
                    f.file.read_exact_at(buf, offset)?;
                }
                Ok(())
            }
            ScanLocation::Memory => {
                crate::sys::read_bytes(offset, buf)?;
                Ok(())
            }
        }
    }
}
