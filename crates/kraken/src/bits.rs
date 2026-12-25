//! Reading bits from either end of a slice, 56 or more at a time. Past the
//! end there are only zeros; what was really used is checked afterwards.

/// The eight bytes from `at` on.
#[inline(always)]
fn eight(src: &[u8], at: usize) -> [u8; 8] {
    match src.get(at..).and_then(|rest| rest.first_chunk()) {
        Some(bytes) => *bytes,
        None => last(src, at),
    }
}

/// The eight bytes before `at` bytes from the end, the last one first.
#[inline(always)]
fn eight_back(src: &[u8], at: usize) -> [u8; 8] {
    let end = src.len().saturating_sub(at);
    match src[..end].last_chunk::<8>() {
        Some(bytes) => u64::from_be_bytes(*bytes).to_le_bytes(),
        None => {
            let mut bytes = [0; 8];
            bytes[..end].copy_from_slice(&src[..end]);
            bytes[..end].reverse();
            bytes
        }
    }
}

#[cold]
fn last(src: &[u8], at: usize) -> [u8; 8] {
    let mut bytes = [0; 8];
    let rest = src.get(at..).unwrap_or_default();
    bytes[..rest.len()].copy_from_slice(rest);
    bytes
}

/// Takes the lowest bits of each byte first. `BACK` begins at the last byte.
#[derive(Clone, Copy)]
pub struct Low<'a, const BACK: bool> {
    src: &'a [u8],
    at: usize,
    bits: u64,
    count: u32,
}

impl<'a, const BACK: bool> Low<'a, BACK> {
    pub fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            at: 0,
            bits: 0,
            count: 0,
        }
    }

    /// Makes sure that there are 56 bits.
    #[inline(always)]
    pub fn refill(&mut self) {
        let bytes = if BACK {
            eight_back(self.src, self.at)
        } else {
            eight(self.src, self.at)
        };
        self.bits |= u64::from_le_bytes(bytes) << self.count;
        self.at += ((63 - self.count) >> 3) as usize;
        self.count |= 56;
    }

    #[inline(always)]
    pub fn peek(&self) -> u64 {
        self.bits
    }

    #[inline(always)]
    pub fn skip(&mut self, count: u32) {
        self.bits >>= count & 63;
        self.count = self.count.wrapping_sub(count);
    }

    #[inline(always)]
    pub fn read(&mut self, count: u32) -> u32 {
        let value = self.bits & ((1 << (count & 63)) - 1);
        self.skip(count);
        value as u32
    }

    /// How many bytes were used, the last one maybe in part.
    pub fn used(&self) -> usize {
        self.at.wrapping_sub((self.count >> 3) as usize)
    }
}

/// Takes the highest bits of each byte first. `BACK` begins at the last byte.
#[derive(Clone, Copy)]
pub struct High<'a, const BACK: bool> {
    src: &'a [u8],
    at: usize,
    bits: u64,
    count: u32,
}

impl<'a, const BACK: bool> High<'a, BACK> {
    pub fn new(src: &'a [u8]) -> Self {
        let mut new = Self {
            src,
            at: 0,
            bits: 0,
            count: 0,
        };
        new.refill();
        new
    }

    /// Makes sure that there are 56 bits.
    #[inline(always)]
    pub fn refill(&mut self) {
        let bytes = if BACK {
            eight_back(self.src, self.at)
        } else {
            eight(self.src, self.at)
        };
        self.bits |= u64::from_be_bytes(bytes) >> self.count;
        self.at += ((63 - self.count) >> 3) as usize;
        self.count |= 56;
    }

    #[inline(always)]
    pub fn skip(&mut self, count: u32) {
        self.bits <<= count & 63;
        self.count = self.count.wrapping_sub(count);
    }

    /// `count` may be 0 to 32.
    #[inline(always)]
    pub fn read(&mut self, count: u32) -> u32 {
        let value = self.bits >> 1 >> (63 - (count & 63));
        self.skip(count);
        value as u32
    }

    #[inline(always)]
    pub fn zeros(&self) -> u32 {
        self.bits.leading_zeros()
    }

    /// The next 32 bits.
    pub fn peek(&self) -> u32 {
        (self.bits >> 32) as u32
    }

    /// Zeros up to the next one, which is taken too.
    pub fn unary(&mut self) -> Option<u32> {
        let mut zeros = 0;
        loop {
            self.refill();
            let more = self.zeros();
            if more < 56 {
                self.skip(more + 1);
                return Some(zeros + more);
            }
            if self.at > self.src.len() + 8 {
                return None;
            }
            self.skip(56);
            zeros += 56;
        }
    }

    /// How many bytes were used, the last one maybe in part.
    pub fn used(&self) -> usize {
        self.at.wrapping_sub((self.count >> 3) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ends_give_the_same_bits() {
        let there: Vec<u8> = (0..40).map(|i| (i * 37) as u8).collect();
        let back: Vec<u8> = there.iter().rev().copied().collect();
        let (mut a, mut b) = (High::<false>::new(&there), High::<true>::new(&back));
        let (mut c, mut d) = (Low::<false>::new(&there), Low::<true>::new(&back));
        let mut bits = 0;
        for count in (0..20).cycle().take(30) {
            a.refill();
            b.refill();
            c.refill();
            d.refill();
            assert_eq!(a.read(count), b.read(count));
            assert_eq!(c.read(count), d.read(count));
            bits += count as usize;
            for used in [a.used(), b.used(), c.used(), d.used()] {
                assert_eq!(used, bits.div_ceil(8));
            }
        }
    }

    #[test]
    fn bits_come_in_their_order() {
        let mut high = High::<false>::new(&[0b1010_0000, 0b0000_0001]);
        assert_eq!(high.read(3), 0b101);
        assert_eq!(high.unary(), Some(12));
        assert_eq!(high.unary(), None);
        let mut low = Low::<false>::new(&[0b1010_0011, 1]);
        low.refill();
        assert_eq!(low.read(3), 0b011);
        assert_eq!(low.read(6), 0b110100);
    }
}
