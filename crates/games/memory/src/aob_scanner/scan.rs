use {
    crate::aob_scanner::{AobScanner, scan_error::ScanError},
    std::sync::atomic::{AtomicU64, Ordering},
};

// Fits inside `veyveytool_arena::scratch_small`'s initial 64 KiB chunk while staying page-aligned.
const CHUNK_SIZE: usize = 0xF000;

impl AobScanner {
    /// The match nearest the scan origin.
    pub fn scan(&self) -> Result<u64, ScanError> {
        self.scan_first()
    }

    fn scan_first(&self) -> Result<u64, ScanError> {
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
        // Each side keeps its own nearest match and gives up once the other
        // side already has one at least as close as anything it could still find.
        let left = AtomicU64::new(u64::MAX);
        let right = AtomicU64::new(u64::MAX);

        if right_start == self.constraints.start {
            self.scan_right(right_start, max_start, &right, &left)?;
        } else if right_start > max_start {
            self.scan_left(right_start, &left, &right)?;
        } else {
            let scan_left = || self.scan_left(right_start, &left, &right);
            let scan_right = || self.scan_right(right_start, max_start, &right, &left);
            // FakeGame installs its process on this thread only.
            #[cfg(any(test, feature = "testing"))]
            let local = crate::testing::generation().is_some();
            #[cfg(not(any(test, feature = "testing")))]
            let local = false;
            let (l, r) = if local {
                (scan_left(), scan_right())
            } else {
                rayon::join(scan_left, scan_right)
            };
            l?;
            r?;
        }

        let (left, right) = (left.load(Ordering::Acquire), right.load(Ordering::Acquire));
        let found = match (left, right) {
            (u64::MAX, u64::MAX) => {
                return Err(ScanError::NotFound {
                    scan_name: self.scan.name,
                });
            }
            (u64::MAX, r) => r,
            (l, u64::MAX) => l,
            (l, r) if right_start - l < r - right_start => l,
            (_, r) => r,
        };
        self.resolve_address(found)
    }

    fn scan_left(
        &self,
        mut hi: u64,
        found: &AtomicU64,
        other: &AtomicU64,
    ) -> Result<(), ScanError> {
        let origin = hi;
        let pat_len = self.pattern.len();
        let total_bytes = (hi - self.constraints.start) + (pat_len - 1) as u64;
        let buf_len = self.buffer_len(total_bytes);

        veyveytool_arena::scratch_small(|arena| {
            let buf = arena.alloc_slice_zeroed::<u8>(buf_len);
            let max_starts = (buf.len() - pat_len + 1) as u64;

            while hi > self.constraints.start {
                // Everything left of `hi` is at least `origin - hi` away.
                let theirs = other.load(Ordering::Acquire);
                if theirs != u64::MAX && theirs - origin <= origin - hi {
                    break;
                }
                let chunk_start = hi.saturating_sub(max_starts).max(self.constraints.start);
                let chunk_end = hi + (pat_len - 1) as u64;
                let read_len = (chunk_end - chunk_start) as usize;
                let chunk = &mut buf[..read_len];

                self.read_bytes(chunk_start, chunk)?;

                if let Some(i) = self.pattern.find_last_in(chunk) {
                    found.store(chunk_start + i as u64, Ordering::Release);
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
        other: &AtomicU64,
    ) -> Result<(), ScanError> {
        let origin = offset;
        let pat_len = self.pattern.len();
        let buf_len = self.buffer_len(self.constraints.end - offset);

        veyveytool_arena::scratch_small(|arena| {
            let buf = arena.alloc_slice_zeroed::<u8>(buf_len);

            while offset <= max_start {
                // Everything from `offset` on is at least `offset - origin` away.
                let theirs = other.load(Ordering::Acquire);
                if theirs != u64::MAX && origin - theirs <= offset - origin {
                    break;
                }
                let read_len = (self.constraints.end - offset).min(buf.len() as u64) as usize;
                let chunk = &mut buf[..read_len];

                self.read_bytes(offset, chunk)?;

                if let Some(i) = self.pattern.find_first_in(chunk) {
                    found.store(offset + i as u64, Ordering::Release);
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
        Ok(crate::sys::read_bytes(offset, buf)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        aob_scanner::pattern::{AddressingMode, AobScan},
        game_version::{DarkSouls3Version, GameVersion},
        testing::FakeGame,
    };
    #[test]
    fn both_scan_directions_stay_in_the_fake_process() {
        static PATTERN: AobScan = AobScan {
            name: "test-bidirectional",
            pattern: "12 34",
            scan_origin: 0x1000,
            offset: 0,
            scan_mode: AddressingMode::Absolute,
        };
        let mut game = FakeGame::new(GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2));
        let base = 0x1_4000_0000;
        game.write(base, &[0; CHUNK_SIZE + 0x1000]);
        game.write(base + 0x800, &[0x12, 0x34]);
        game.write(base + 0x1004, &[0x12, 0x34]);
        game.run(|| {
            assert_eq!(
                AobScanner::memory(&PATTERN).unwrap().scan().unwrap(),
                0x1004
            )
        });
    }
}
