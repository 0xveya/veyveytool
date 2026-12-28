//! Bytes with codes of up to 11 bits: those that come often have short ones.
use crate::{
    Damaged, Result,
    bits::{High, Low},
    ensure, first, from,
};

const LONGEST: usize = 11;
const CODES: usize = 1 << LONGEST;
/// Codes in the bits that are always there after a refill.
const AT_ONCE: usize = 56 / LONGEST;

/// How long the code of each byte is, in the order they get their codes.
struct Lengths {
    bytes: [(u8, u8); 256],
    len: usize,
}

impl Lengths {
    fn new() -> Self {
        Self {
            bytes: [(0, 0); 256],
            len: 0,
        }
    }

    fn push(&mut self, byte: usize, length: i32) -> Result<()> {
        ensure((1..=LONGEST as i32).contains(&length), "a code is too long")?;
        let slot = self.bytes.get_mut(self.len);
        *slot.ok_or(Damaged("too many codes"))? = (byte as u8, length as u8);
        self.len += 1;
        Ok(())
    }

    fn read(bits: &mut High<false>) -> Result<Self> {
        match (bits.read(1), bits.read(1)) {
            (0, 0) => Self::read_few(bits),
            (0, _) => Self::read_all(bits),
            (_, 0) => Self::read_ranges(bits),
            _ => Err(Damaged("codes of an unknown kind")),
        }
    }

    /// A few bytes with their lengths.
    fn read_few(bits: &mut High<false>) -> Result<Self> {
        let mut out = Self::new();
        let count = bits.read(8);
        ensure(count > 0, "no codes")?;
        if count == 1 {
            out.push(bits.read(8) as usize, 1)?;
            return Ok(out);
        }
        let width = bits.read(3);
        ensure(width <= 4, "a code is too long")?;
        for _ in 0..count {
            bits.refill();
            let byte = bits.read(8) as usize;
            out.push(byte, bits.read(width) as i32 + 1)?;
        }
        Ok(out)
    }

    /// Bytes that are there and that aren't in turn.
    fn read_all(bits: &mut High<false>) -> Result<Self> {
        // One more than as many bits as the zeros before them say.
        fn run(bits: &mut High<false>) -> Result<usize> {
            bits.refill();
            let zeros = bits.zeros();
            ensure(zeros < 8, "a run is too long")?;
            Ok(bits.read(2 * (zeros + 1)) as usize - 1)
        }
        let mut out = Self::new();
        let fixed = bits.read(2);
        let mut average = 32;
        let mut skips = bits.read(1) == 0;
        let mut byte = 0;
        while byte < 256 {
            if skips {
                byte += run(bits)?;
                if byte >= 256 {
                    break;
                }
            }
            skips = true;
            let count = run(bits)?;
            ensure(byte + count <= 256, "too many codes")?;
            for byte in byte..byte + count {
                bits.refill();
                let zeros = bits.zeros();
                ensure(zeros <= 20 >> fixed, "a code is too long")?;
                let value = bits.read(zeros + fixed + 1) as i32;
                let value = value + ((zeros as i32 - 1) << fixed);
                let length = (-(value & 1) ^ (value >> 1)) + ((average + 2) >> 2);
                out.push(byte, length)?;
                average = length + ((3 * average + 2) >> 2);
            }
            byte += count;
        }
        ensure(byte == 256 && out.len > 1, "too few codes")?;
        Ok(out)
    }

    /// The lengths of all, then which bytes they are for.
    fn read_ranges(bits: &mut High<false>) -> Result<Self> {
        let fixed = bits.read(2);
        let count = bits.read(8) as usize + 1;
        let extra = read_extra(bits, count);
        let mut values = [0; 512];
        let values = &mut values[..count + extra];
        for value in &mut *values {
            *value = bits.unary().ok_or(Damaged("codes end too soon"))?;
        }
        let mut sum = 0x1E;
        for value in &mut values[..count] {
            bits.refill();
            ensure(*value < 32, "a code is too long")?;
            let read = (*value << fixed | bits.read(fixed)) as i32;
            let change = -(read & 1) ^ (read >> 1);
            *value = (change + (sum >> 2) + 1) as u32;
            sum += change;
        }
        bits.refill();
        let mut out = Self::new();
        let (lengths, extra) = values.split_at(count);
        let mut lengths = lengths.iter();
        ranges(bits, count, extra, |byte| {
            let length = lengths.next().copied().unwrap_or_default();
            out.push(byte, length as i32)
        })?;
        Ok(out)
    }
}

/// How many numbers say which of the bytes `count` lengths are for.
pub fn read_extra(bits: &mut High<false>, count: usize) -> usize {
    if count == 256 {
        return 0;
    }
    let most = 2 * count.min(257 - count) as u32;
    let width = (most - 1).ilog2() + 1;
    let spare = (1 << width) - most;
    let value = bits.peek() >> (32 - width);
    if value >> 1 >= spare {
        bits.skip(width);
        (value - spare) as usize
    } else {
        bits.skip(width - 1);
        (value >> 1) as usize
    }
}

/// Goes through the `count` bytes that there are, in order. `extra` says how
/// many bits the lengths of the ranges with and without have.
pub fn ranges(
    bits: &mut High<false>,
    count: usize,
    extra: &[u32],
    mut each: impl FnMut(usize) -> Result<()>,
) -> Result<()> {
    let gap = |bits: &mut High<false>, width: u32| {
        ensure(width < 8, "a range is too long")?;
        bits.refill();
        Ok(bits.read(width + 1) as usize + (1 << (width + 1)) - 1)
    };
    let (start, pairs) = extra.split_at(extra.len() % 2);
    let mut byte = match start {
        [width] => gap(bits, *width)?,
        _ => 0,
    };
    let mut found = [(0usize, 0usize); 256];
    let mut found_len = 0usize;
    let mut left = count;
    for &[there, not] in pairs.as_chunks().0 {
        ensure(there < 9, "a range is too long")?;
        bits.refill();
        let length = bits.read(there) as usize + (1 << there);
        ensure(length < left, "a range is too long")?;
        ensure(found_len < found.len(), "a range is too long")?;
        found[found_len] = (byte, length);
        found_len += 1;
        left -= length;
        byte += length + gap(bits, not)?;
    }
    ensure(found_len < found.len(), "a range is too long")?;
    found[found_len] = (byte, left);
    found_len += 1;
    ensure(byte + left <= 256, "a range is too long")?;
    for &(byte, length) in &found[..found_len] {
        (byte..byte + length).try_for_each(&mut each)?;
    }
    Ok(())
}

/// For the next bits, the lowest first: the byte, and above it the length of
/// its code.
type Table = [u16; CODES];

fn table(codes: &Lengths) -> Result<Table> {
    let codes = &codes.bytes[..codes.len];
    let mut counts = [0u16; LONGEST + 1];
    for &(_, len) in codes {
        counts[usize::from(len)] += 1;
    }
    let mut offsets = [0u16; LONGEST + 2];
    for len in 1..=LONGEST {
        offsets[len + 1] = offsets[len] + counts[len];
    }
    let mut by_len = [0u8; 256];
    let mut cursor = offsets;
    for &(byte, len) in codes {
        let slot = usize::from(cursor[usize::from(len)]);
        by_len[slot] = byte;
        cursor[usize::from(len)] += 1;
    }
    let mut out = [0u16; CODES];
    let mut at = 0usize;
    for length in 1..=LONGEST {
        let step = CODES >> length;
        let inc = 1usize << length;
        let start = usize::from(offsets[length]);
        let end = usize::from(offsets[length + 1]);
        let len_hi = (length as u16) << 8;
        for &byte in &by_len[start..end] {
            // The code's first bit is the lowest of what's read.
            let mut idx = ((at as u32).reverse_bits() >> (32 - LONGEST)) as usize;
            let entry = len_hi | u16::from(byte);
            while idx < CODES {
                out[idx] = entry;
                idx += inc;
            }
            at += step;
            ensure(at <= CODES, "too many codes")?;
        }
    }
    ensure(at == CODES, "too few codes")?;
    Ok(out)
}

/// `is_split`: each half on its own.
pub fn unpack(src: &[u8], out: &mut [u8], is_split: bool) -> Result<()> {
    let mut bits = High::new(src);
    let codes = Lengths::read(&mut bits)?;
    if let [(byte, length)] = codes.bytes[..codes.len] {
        ensure(length == 1, "too few codes")?;
        out.fill(byte);
        return Ok(());
    }
    let src = from(src, bits.used())?;
    let table = table(&codes)?;
    if !is_split {
        return three(src, out, &table);
    }
    let [a, b, c] = first(src)?;
    let half = u32::from_le_bytes([a, b, c, 0]) as usize;
    let halves = from(src, 3)?.split_at_checked(half);
    let (one, other) = halves.ok_or(Damaged("a stream ends too soon"))?;
    let (first, second) = out.split_at_mut(out.len().div_ceil(2));
    three(one, first, &table)?;
    three(other, second, &table)
}

/// Three streams that take turns: the first from the start, the second from
/// the end, the third from the middle.
fn three(src: &[u8], out: &mut [u8], table: &Table) -> Result<()> {
    let middle = usize::from(u16::from_le_bytes(first(src)?));
    let parts = from(src, 2)?.split_at_checked(middle);
    let (one, rest) = parts.ok_or(Damaged("a stream ends too soon"))?;
    let mut a = Low::<false>::new(one);
    let mut b = Low::<true>::new(rest);
    let mut c = Low::<false>::new(rest);
    #[inline(always)]
    fn next<const BACK: bool>(bits: &mut Low<BACK>, table: &Table) -> u8 {
        let entry = table[bits.peek() as usize % CODES];
        bits.skip(u32::from(entry >> 8));
        entry as u8
    }
    let (turns, left) = out.as_chunks_mut::<{ 3 * AT_ONCE }>();
    for turn in turns {
        a.refill();
        b.refill();
        c.refill();
        for three in turn.as_chunks_mut::<3>().0 {
            three[0] = next(&mut a, table);
            three[1] = next(&mut b, table);
            three[2] = next(&mut c, table);
        }
    }
    a.refill();
    b.refill();
    c.refill();
    for three in left.chunks_mut(3) {
        three[0] = next(&mut a, table);
        if let Some(byte) = three.get_mut(1) {
            *byte = next(&mut b, table);
        }
        if let Some(byte) = three.get_mut(2) {
            *byte = next(&mut c, table);
        }
    }
    ensure(
        a.used() == one.len() && b.used().wrapping_add(c.used()) == rest.len(),
        "a stream has another size",
    )
}
