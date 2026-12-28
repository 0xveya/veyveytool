//! Bytes as they are and copies of what came before, in turn. What to do is in
//! four streams, each packed for itself.
use crate::{CHUNK, Damaged, Result, bits::High, ensure, entropy, first, from};

/// Copies may read and write so much more than asked for.
const SPARE: usize = 16;
/// No copy looks back at less.
const NEAREST: usize = 8;

/// What a chunk is made from.
#[derive(Default)]
pub struct Streams {
    /// Bytes that aren't copied from before, and `SPARE` more.
    fresh: Vec<u8>,
    fresh_len: usize,
    /// How many fresh bytes come next, how many to copy, and from where.
    commands: Vec<u8>,
    commands_len: usize,
    /// How far back to copy from, and one more.
    offsets: Vec<u32>,
    /// What doesn't fit into a command.
    lengths: Vec<u32>,
    packed: Vec<u8>,
    rests: Vec<u8>,
}

/// Unpacks a stream into `out`, which grows to `most` and never shrinks.
fn stream(src: &mut &[u8], out: &mut Vec<u8>, most: usize) -> Result<usize> {
    if out.len() < most + SPARE {
        out.resize(most + SPARE, 0);
    }
    let (used, len) = entropy::unpack(src, &mut out[..most], 0)?;
    *src = from(src, used)?;
    Ok(len)
}

impl Streams {
    /// Reads what makes `size` bytes. The very first ones are kept for
    /// [`Self::run`].
    pub fn read(&mut self, mut src: &[u8], size: usize, is_first: bool) -> Result<()> {
        // Everything is as large as the largest chunk from the start.
        let most = size.max(CHUNK);
        self.fresh.resize(most + NEAREST + SPARE, 0);
        let (start, fresh) = self.fresh.split_at_mut(if is_first { NEAREST } else { 0 });
        start.copy_from_slice(src.get(..start.len()).ok_or(Damaged("it ends too soon"))?);
        src = &src[start.len()..];
        let [head] = first(src)?;
        ensure(head & 0x80 == 0, "a chunk of an unknown kind")?;
        let (used, len) = entropy::unpack(src, &mut fresh[..size], 0)?;
        self.fresh_len = start.len() + len;
        src = from(src, used)?;
        self.commands_len = stream(&mut src, &mut self.commands, size)?;

        // Offsets are in one stream, or as many times a number in one and the
        // rest in another.
        let [head] = first(src)?;
        let times = if head & 0x80 != 0 {
            src = &src[1..];
            Some(u32::from(head) - 127)
        } else {
            None
        };
        let packed = &mut self.packed;
        let count = stream(&mut src, packed, self.commands_len)?;
        self.offsets.clear();
        self.offsets
            .extend(packed[..count].iter().copied().map(u32::from));
        let has_rests = match times {
            Some(times) if times > 1 => {
                let rests = stream(&mut src, packed, count)?;
                ensure(rests == count, "an offset has no rest")?;
                self.rests.clear();
                self.rests.extend_from_slice(&packed[..count]);
                true
            }
            _ => false,
        };
        let long = stream(&mut src, packed, size / 4)?;
        self.lengths.clear();
        self.lengths
            .extend(packed[..long].iter().map(|length| u32::from(*length) + 3));

        // The rest are bits, read from both ends in turn.
        let (mut ahead, mut back) = (High::<false>::new(src), High::<true>::new(src));
        let zeros = back.zeros();
        ensure(zeros <= 18, "too many lengths")?;
        back.skip(zeros);
        let longer = back.read(zeros + 1) as usize - 1;
        ensure(longer <= 512, "too many lengths")?;
        for pair in self.offsets.chunks_mut(2) {
            ahead.refill();
            pair[0] = offset(&mut ahead, pair[0], times)?;
            if let Some(second) = pair.get_mut(1) {
                back.refill();
                *second = offset(&mut back, *second, times)?;
            }
        }
        if let Some(times) = times
            && has_rests
        {
            for (offset, &rest) in self.offsets.iter_mut().zip(&self.rests) {
                *offset = offset.wrapping_mul(times).wrapping_add(rest.into());
            }
        }
        let mut found = 0;
        for length in &mut self.lengths {
            if *length == 255 + 3 {
                *length += if found % 2 == 0 {
                    longer_length(&mut ahead)?
                } else {
                    longer_length(&mut back)?
                };
                found += 1;
            }
        }
        ensure(found == longer, "a chunk has other lengths")?;
        ensure(
            ahead.used().wrapping_add(back.used()) == src.len(),
            "a chunk has another size",
        )?;
        self.offsets.push(0);
        Ok(())
    }

    /// Makes `out[at..end]`. Everything before `at` is there already, and all
    /// after it may be written to. `is_added`: fresh bytes are the difference
    /// to those the last copy would go on with.
    pub fn run(&self, out: &mut [u8], at: usize, end: usize, is_added: bool) -> Result<()> {
        if is_added {
            self.run_as::<true>(out, at, end)
        } else {
            self.run_as::<false>(out, at, end)
        }
    }

    fn run_as<const ADDED: bool>(&self, out: &mut [u8], mut at: usize, end: usize) -> Result<()> {
        const FAR: Damaged = Damaged("a copy from before the start");
        let mut fresh_at = 0;
        if at == 0 {
            out[..NEAREST].copy_from_slice(&self.fresh[..NEAREST]);
            (at, fresh_at) = (NEAREST, NEAREST);
        }
        let fresh = &self.fresh[..self.fresh_len + SPARE];
        let mut lengths = self.lengths.iter();
        let mut offsets = self.offsets.iter();
        let mut length = || {
            let length = lengths
                .next()
                .ok_or(Damaged("a chunk has too few lengths"))?;
            Ok(*length as usize)
        };
        let mut next = offsets.next().copied().unwrap_or_default() as usize;
        // The last three, the newest first.
        let [mut a, mut b, mut c] = [NEAREST; 3];
        for &command in &self.commands[..self.commands_len] {
            let command = usize::from(command);
            // Bytes that aren't copied.
            let mut count = command & 3;
            if count != 0 {
                if count == 3 {
                    count = length()?;
                }
                put::<ADDED>(out, at, fresh, fresh_at, count, a).ok_or(FAR)?;
                at += count;
                fresh_at += count;
            }
            // One of the last offsets, or a new one.
            let which = command >> 6;
            let offset = [a, b, c, next][which];
            c = if which >= 2 { b } else { c };
            b = if which >= 1 { a } else { b };
            a = offset;
            if which == 3 {
                let new = offsets
                    .next()
                    .ok_or(Damaged("a chunk has too few offsets"))?;
                next = *new as usize;
            }
            // Bytes that are.
            let count = match command >> 2 & 15 {
                15 => 14 + length()?,
                short => short + 2,
            };
            repeat(out, at, offset, count).ok_or(FAR)?;
            at += count;
        }
        ensure(
            offsets.next().is_none() && lengths.next().is_none(),
            "a chunk has more than it uses",
        )?;
        let left = end
            .checked_sub(at)
            .zip(self.fresh_len.checked_sub(fresh_at));
        let left = left.filter(|(out, fresh)| out == fresh);
        let (count, _) = left.ok_or(Damaged("a chunk has another size"))?;
        put::<ADDED>(out, at, fresh, fresh_at, count, a).ok_or(FAR)
    }
}

/// How far back a copy goes, from the byte that says how large the number is
/// and the bits with the rest.
#[inline(always)]
fn offset<const BACK: bool>(bits: &mut High<BACK>, code: u32, times: Option<u32>) -> Result<u32> {
    if times.is_some() {
        let width = code >> 3;
        ensure(width <= 26, "an offset is too far")?;
        return Ok(((8 + (code & 7)) << width | bits.read(width)).wrapping_sub(8));
    }
    Ok(if code < 0xF0 {
        let width = (code >> 4) + 4;
        ((1 << width | bits.read(width)) << 4) + (code & 15) - 248
    } else {
        let width = code - 0xF0 + 4;
        let high = 1 << width | bits.read(width);
        0x7F_0000 - 0x100 + (high << 12) + bits.read(12)
    })
}

fn longer_length<const BACK: bool>(bits: &mut High<BACK>) -> Result<u32> {
    bits.refill();
    let zeros = bits.zeros();
    ensure(zeros <= 12, "a length is too long")?;
    bits.skip(zeros);
    Ok(bits.read(zeros + 7) - 64)
}

/// Adds each of eight bytes for itself.
#[inline(always)]
fn add(a: u64, b: u64) -> u64 {
    const LOW: u64 = 0x7F7F_7F7F_7F7F_7F7F;
    ((a & LOW) + (b & LOW)) ^ ((a ^ b) & !LOW)
}

/// Writes `count` bytes of `fresh`. `None` if it's more than there is.
#[inline(always)]
fn put<const ADDED: bool>(
    out: &mut [u8],
    at: usize,
    fresh: &[u8],
    from: usize,
    count: usize,
    back: usize,
) -> Option<()> {
    if count == 0 {
        return Some(());
    }
    if !ADDED {
        if count <= 8 && at + 8 <= out.len() && from + 8 <= fresh.len() {
            out[at..at + 8].copy_from_slice(&fresh[from..from + 8]);
            return Some(());
        }
        if at + count <= out.len() && from + count <= fresh.len() {
            out[at..at + count].copy_from_slice(&fresh[from..from + count]);
            return Some(());
        }
        return None;
    }
    let before = at.checked_sub(back)?;
    if count <= 8 && at + 8 <= out.len() && from + 8 <= fresh.len() {
        let f = u64::from_le_bytes(fresh[from..from + 8].try_into().ok()?);
        let p = u64::from_le_bytes(out[before..before + 8].try_into().ok()?);
        out[at..at + 8].copy_from_slice(&add(f, p).to_le_bytes());
        return Some(());
    }
    if at + count <= out.len() && from + count <= fresh.len() {
        if back >= count {
            let (prev, cur) = out.split_at_mut(at);
            for ((d, &f), &p) in cur[..count]
                .iter_mut()
                .zip(&fresh[from..from + count])
                .zip(&prev[before..before + count])
            {
                *d = f.wrapping_add(p);
            }
            return Some(());
        }
        if at + count + SPARE <= out.len() && from + count + SPARE <= fresh.len() {
            let mut done = 0;
            while done < count {
                let f = u64::from_le_bytes(fresh[from + done..from + done + 8].try_into().ok()?);
                let p = u64::from_le_bytes(out[before + done..before + done + 8].try_into().ok()?);
                out[at + done..at + done + 8].copy_from_slice(&add(f, p).to_le_bytes());
                done += 8;
            }
            return Some(());
        }
    }
    put_exactly::<ADDED>(out, at, fresh, from, count, back)
}

#[cold]
fn put_exactly<const ADDED: bool>(
    out: &mut [u8],
    at: usize,
    fresh: &[u8],
    from: usize,
    count: usize,
    back: usize,
) -> Option<()> {
    let end = fresh.len().checked_sub(SPARE)?;
    let fresh = fresh[..end].get(from..from + count)?;
    for (at, byte) in (at..).zip(fresh) {
        let before = if ADDED { out[at.checked_sub(back)?] } else { 0 };
        *out.get_mut(at)? = byte.wrapping_add(before);
    }
    Some(())
}

/// Copies `count` bytes from `back` bytes before. `None` if there's nothing.
#[inline(always)]
fn repeat(out: &mut [u8], at: usize, back: usize, count: usize) -> Option<()> {
    let from = at.checked_sub(back)?;
    if back < NEAREST || at + count > out.len() {
        return None;
    }
    if back >= count {
        let (prev, cur) = out.split_at_mut(at);
        if count <= 8 && cur.len() >= 8 {
            cur[..8].copy_from_slice(&prev[from..from + 8]);
        } else if count <= 16 && back >= 16 && cur.len() >= 16 {
            cur[..16].copy_from_slice(&prev[from..from + 16]);
        } else {
            cur[..count].copy_from_slice(&prev[from..from + count]);
        }
        return Some(());
    }
    if at + count + SPARE <= out.len() {
        let mut done = 0;
        if back >= 16 {
            while done < count {
                let (prev, cur) = out.split_at_mut(at + done);
                cur[..16].copy_from_slice(&prev[from + done..from + done + 16]);
                done += 16;
            }
        } else {
            while done < count {
                let (prev, cur) = out.split_at_mut(at + done);
                cur[..8].copy_from_slice(&prev[from + done..from + done + 8]);
                done += 8;
            }
        }
        return Some(());
    }
    repeat_exactly(out, at, from, count)
}

#[cold]
fn repeat_exactly(out: &mut [u8], at: usize, from: usize, count: usize) -> Option<()> {
    if at + count > out.len() {
        return None;
    }
    for done in 0..count {
        out[at + done] = out[from + done];
    }
    Some(())
}
