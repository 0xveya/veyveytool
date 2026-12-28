//! Bytes packed by walking through a table (tANS): often ones take less than
//! a bit.
use crate::{
    Damaged, Result,
    bits::{High, Low},
    ensure, from,
    huffman::{ranges, read_extra},
};

const LARGEST: usize = 1 << 11;
const STATES: usize = 5;

/// How often each byte is in the table. All together fill it.
struct Shares {
    /// The bytes that are in it once.
    once: [u8; 256],
    once_len: usize,
    more: [(u8, u32); 256],
    more_len: usize,
}

impl Shares {
    fn push(&mut self, byte: usize, share: u32) {
        match share {
            1 => {
                self.once[self.once_len] = byte as u8;
                self.once_len += 1;
            }
            _ => {
                self.more[self.more_len] = (byte as u8, share);
                self.more_len += 1;
            }
        }
    }

    fn read(bits: &mut High<false>, log: u32) -> Result<Self> {
        let mut out = Self {
            once: [0; 256],
            once_len: 0,
            more: [(0, 0); 256],
            more_len: 0,
        };
        bits.refill();
        if bits.read(1) == 1 {
            out.read_many(bits, log)?;
        } else {
            out.read_few(bits, log)?;
        }
        Ok(out)
    }

    fn read_many(&mut self, bits: &mut High<false>, log: u32) -> Result<()> {
        let fixed = bits.read(3);
        let count = bits.read(8) as usize + 1;
        ensure(count > 1, "too few codes")?;
        let extra = read_extra(bits, count);
        let mut values = [0; 512];
        let values = &mut values[..count + extra];
        for value in &mut *values {
            *value = bits.unary().ok_or(Damaged("codes end too soon"))?;
        }
        let (widths, extra) = values.split_at(count);
        let mut bytes = [0u8; 256];
        let mut bytes_len = 0usize;
        ranges(bits, count, extra, |byte| {
            bytes[bytes_len] = byte as u8;
            bytes_len += 1;
            Ok(())
        })?;
        let (mut average, mut sum) = (6, 0);
        for (&byte, width) in bytes[..bytes_len].iter().zip(widths) {
            let width = width + fixed;
            ensure(width <= 15, "a share is too large")?;
            bits.refill();
            let mut value = bits.read(width) as i32 + (1 << width) - (1 << fixed);
            let usual = average >> 2;
            let mut limit = 2 * usual;
            if value <= limit {
                value = usual + ((value >> 1) ^ -(value & 1));
            }
            limit = limit.min(value);
            average += limit - usual;
            ensure(value >= 0, "a share is too small")?;
            self.push(usize::from(byte), value as u32 + 1);
            sum += value + 1;
        }
        ensure(sum == 1 << log, "the shares aren't all")
    }

    fn read_few(&mut self, bits: &mut High<false>, log: u32) -> Result<()> {
        let count = bits.read(3) + 1;
        let width = log.ilog2() + 1;
        let width = bits.read(width);
        ensure((1..=log).contains(&width), "a share is too large")?;
        let mut seen = [false; 256];
        let mut is_new = |byte: u32| {
            let seen = std::mem::replace(&mut seen[byte as usize % 256], true);
            ensure(!seen, "a byte has two shares")
        };
        let (mut share, mut sum) = (0, 0);
        for _ in 0..count {
            bits.refill();
            let byte = bits.read(8);
            is_new(byte)?;
            share += bits.read(width);
            ensure(share > 0, "a share is too small")?;
            self.push(byte as usize, share);
            sum += share;
        }
        bits.refill();
        let byte = bits.read(8);
        is_new(byte)?;
        let rest = (1u32 << log).checked_sub(sum);
        let rest = rest.filter(|rest| *rest >= share && *rest > 1);
        self.push(byte as usize, rest.ok_or(Damaged("a share is too large"))?);
        self.once[..self.once_len].sort_unstable();
        self.more[..self.more_len].sort_unstable();
        Ok(())
    }
}

/// What a state stands for and how the next one is made.
#[derive(Clone, Copy, Default)]
struct Entry {
    next: u16,
    bits: u8,
    byte: u8,
}

type Table = [Entry; LARGEST];

fn table(shares: &Shares, log: u32) -> Result<Table> {
    let mut out = [Entry::default(); LARGEST];
    let size = 1usize << log;
    let spread = size.checked_sub(shares.once_len);
    let spread = spread.ok_or(Damaged("the shares are too many"))?;
    for (entry, byte) in out[spread..size]
        .iter_mut()
        .zip(&shares.once[..shares.once_len])
    {
        *entry = Entry {
            next: 0,
            bits: log as u8,
            byte: *byte,
        };
    }
    // The others are dealt out to four parts of the table in turn.
    let mut parts = [0; 4];
    for part in 1..4 {
        parts[part] = parts[part - 1] + (spread + 4 - part) / 4;
    }
    let mut dealt = 0;
    for &(byte, share) in &shares.more[..shares.more_len] {
        // Of the states with this byte the first ones take one bit more.
        let mut state = share;
        let mut deal = |part: &mut usize| {
            let bits = log - state.ilog2();
            let entry = out.get_mut(*part);
            *entry.ok_or(Damaged("the shares are too many"))? = Entry {
                next: ((state << bits) as usize & (size - 1)) as u16,
                bits: bits as u8,
                byte,
            };
            *part += 1;
            state += 1;
            Ok(())
        };
        for (at, part) in parts.iter_mut().enumerate() {
            let before = (at + 4 - dealt % 4) % 4;
            for _ in 0..(share as usize + 3 - before) / 4 {
                deal(part)?;
            }
        }
        dealt += share as usize;
    }
    Ok(out)
}

pub fn unpack(src: &[u8], out: &mut [u8]) -> Result<()> {
    ensure(
        src.len() >= 8 && out.len() >= STATES,
        "a stream is too short",
    )?;
    let mut bits = High::<false>::new(src);
    ensure(bits.read(1) == 0, "codes of an unknown kind")?;
    let log = bits.read(2) + 8;
    let table = table(&Shares::read(&mut bits, log)?, log)?;
    let src = from(src, bits.used())?;

    let (mut ahead, mut back) = (Low::<false>::new(src), Low::<true>::new(src));
    ahead.refill();
    back.refill();
    let mut states = [0; STATES];
    for (at, state) in states.iter_mut().enumerate() {
        *state = if at % 2 == 0 {
            ahead.read(log)
        } else {
            back.read(log)
        };
    }
    #[inline(always)]
    fn next<const BACK: bool>(bits: &mut Low<BACK>, state: &mut u32, table: &Table) -> u8 {
        let entry = table[*state as usize % LARGEST];
        *state = bits.read(u32::from(entry.bits)) + u32::from(entry.next);
        entry.byte
    }
    let (out, end) = out.split_at_mut(out.len() - STATES);
    let (turns, rest) = out.as_chunks_mut::<{ 2 * STATES }>();
    for turn in turns {
        let (one, other) = turn.split_at_mut(STATES);
        ahead.refill();
        for (byte, state) in one.iter_mut().zip(&mut states) {
            *byte = next(&mut ahead, state, &table);
        }
        back.refill();
        for (byte, state) in other.iter_mut().zip(&mut states) {
            *byte = next(&mut back, state, &table);
        }
    }
    let (one, other) = rest.split_at_mut(rest.len().min(STATES));
    ahead.refill();
    for (byte, state) in one.iter_mut().zip(&mut states) {
        *byte = next(&mut ahead, state, &table);
    }
    back.refill();
    for (byte, state) in other.iter_mut().zip(&mut states) {
        *byte = next(&mut back, state, &table);
    }
    // The states left are the last bytes.
    for (byte, state) in end.iter_mut().zip(states) {
        ensure(state < 256, "a stream ends in another way")?;
        *byte = state as u8;
    }
    let used = ahead.used().wrapping_add(back.used());
    ensure(used == src.len(), "a stream has another size")
}
