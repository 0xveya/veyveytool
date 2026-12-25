//! Streams of bytes, packed in one of several ways.
use crate::{Damaged, Result, bits::High, ensure, first, from, huffman, tans};

/// Streams may be made of streams, but the packer never goes far with it.
const DEEPEST: usize = 8;

/// Packed and unpacked size of a stream and where its data begins.
struct Head {
    kind: u8,
    packed: usize,
    unpacked: usize,
    len: usize,
}

impl Head {
    fn read(src: &[u8]) -> Result<Self> {
        let [a, b] = first(src)?;
        let kind = a >> 4 & 7;
        let short = || Ok(u32::from_be_bytes([0, a, b, first::<3>(src)?[2]]) as usize);
        let (packed, unpacked, len) = match (kind, a >= 0x80) {
            (0, true) => {
                let size = usize::from(u16::from_be_bytes([a, b]) & 0xFFF);
                (size, size, 2)
            }
            (0, false) => (short()?, short()?, 3),
            (_, true) => {
                let short = short()?;
                let packed = short & 0x3FF;
                (packed, packed + (short >> 10 & 0x3FF) + 1, 3)
            }
            (_, false) => {
                let [_, sizes @ ..] = first::<5>(src)?;
                let sizes = u32::from_be_bytes(sizes) as usize;
                let unpacked = (sizes >> 18 | usize::from(a) << 14) & 0x3FFFF;
                ensure(sizes & 0x3FFFF <= unpacked, "a stream grew by packing")?;
                (sizes & 0x3FFFF, unpacked + 1, 5)
            }
        };
        ensure(packed <= 0x3FFFF, "a stream is too long")?;
        Ok(Self {
            kind,
            packed,
            unpacked,
            len,
        })
    }
}

/// Unpacks the stream `src` begins with to the start of `out`. Returns how
/// much of both it was.
pub fn unpack(src: &[u8], out: &mut [u8], depth: usize) -> Result<(usize, usize)> {
    let head = Head::read(src)?;
    let used = head.len + head.packed;
    let src = src.get(head.len..used);
    let src = src.ok_or(Damaged("a stream ends too soon"))?;
    let out = out.get_mut(..head.unpacked);
    let out = out.ok_or(Damaged("a stream is too long"))?;
    match head.kind {
        0 => out.copy_from_slice(src),
        1 => tans::unpack(src, out)?,
        2 => huffman::unpack(src, out, false)?,
        3 => runs(src, out, depth)?,
        4 => huffman::unpack(src, out, true)?,
        5 => parts(src, out, depth)?,
        _ => return Err(Damaged("a stream of an unknown kind")),
    }
    Ok((used, head.unpacked))
}

/// Runs of one byte and bytes as they are. The commands are read from the
/// end, the bytes from the start.
fn runs(src: &[u8], out: &mut [u8], depth: usize) -> Result<()> {
    let (&kind, rest) = src.split_first().ok_or(Damaged("a stream is empty"))?;
    if rest.is_empty() {
        out.fill(kind);
        return Ok(());
    }
    if kind == 0 {
        return run_commands(rest, out);
    }
    ensure(depth < DEEPEST, "streams in streams in streams")?;
    let mut commands = vec![0; Head::read(src)?.unpacked];
    let (used, _) = unpack(src, &mut commands, depth + 1)?;
    commands.extend_from_slice(&src[used..]);
    run_commands(&commands, out)
}

fn run_commands(mut src: &[u8], mut out: &mut [u8]) -> Result<()> {
    const SHORT: Damaged = Damaged("a run ends too soon");
    let mut byte = 0;
    while let Some((&command, rest)) = src.split_last() {
        let long = || {
            let (rest, bytes) = src.split_last_chunk().ok_or(SHORT)?;
            Ok((rest, usize::from(u16::from_le_bytes(*bytes))))
        };
        let (rest, copied, filled) = match command {
            1 => {
                (byte, src) = rest
                    .split_first()
                    .map(|(byte, src)| (*byte, src))
                    .ok_or(SHORT)?;
                continue;
            }
            2..=8 => {
                let (rest, data) = long()?;
                (rest, (data - 0x1FF) * 64, 0)
            }
            9..=0xF => {
                let (rest, data) = long()?;
                (rest, 0, (data - 0x8FF) * 128)
            }
            0x10..=0x2F => {
                let (rest, data) = long()?;
                let data = data - 0x1000;
                (rest, data & 0x3F, data >> 6)
            }
            _ => (rest, usize::from(!command & 0xF), usize::from(command >> 4)),
        };
        let (bytes, rest) = rest.split_at_checked(copied).ok_or(SHORT)?;
        let (copy, left) = out.split_at_mut_checked(copied).ok_or(SHORT)?;
        copy.copy_from_slice(bytes);
        let (fill, left) = left.split_at_mut_checked(filled).ok_or(SHORT)?;
        fill.fill(byte);
        (src, out) = (rest, left);
    }
    ensure(out.is_empty(), "a run ends too soon")
}

/// A stream of streams: one after another, or in pieces.
fn parts(mut src: &[u8], out: &mut [u8], depth: usize) -> Result<()> {
    ensure(depth < DEEPEST, "streams in streams in streams")?;
    let [head] = first(src)?;
    ensure(head & 0x7F >= 2, "a stream of too few")?;
    src = &src[1..];
    let mut at = 0;
    if head & 0x80 == 0 {
        for _ in 0..head {
            let (used, unpacked) = unpack(src, &mut out[at..], depth + 1)?;
            src = from(src, used)?;
            at += unpacked;
        }
        ensure(src.is_empty(), "a stream goes on after its end")?;
        return ensure(at == out.len(), "a stream ends too soon");
    }

    let count = usize::from(head & 0x3F);
    ensure(count > 0, "a stream of too few")?;
    let mut unpacked = Vec::with_capacity(out.len());
    // Where each stream is up to and where it ends.
    let mut left = Vec::with_capacity(count);
    for _ in 0..count {
        let size = Head::read(src)?.unpacked;
        let start = unpacked.len();
        ensure(start + size <= out.len(), "a stream is too long")?;
        unpacked.resize(start + size, 0);
        let (used, _) = unpack(src, &mut unpacked[start..], depth + 1)?;
        src = from(src, used)?;
        left.push((start, start + size));
    }
    ensure(unpacked.len() == out.len(), "a stream ends too soon")?;

    let flags = u16::from_le_bytes(first(src)?);
    src = &src[2..];
    // The pieces in order: which stream they are from, 0 for the end, and how
    // many bits their length has.
    let mut sources = vec![0; Head::read(src)?.unpacked];
    ensure(
        sources.len() <= out.len().max(1),
        "a stream of too many pieces",
    )?;
    let (used, _) = unpack(src, &mut sources, depth + 1)?;
    src = from(src, used)?;
    let mut widths = vec![0; sources.len()];
    let last = sources.len().checked_sub(1);
    let last = last.ok_or(Damaged("a stream of no pieces"))?;
    if flags & 0x8000 != 0 {
        for (source, width) in sources.iter_mut().zip(&mut widths) {
            (*source, *width) = (*source & 0xF, *source >> 4);
        }
    } else {
        let (used, size) = unpack(src, &mut widths[..last], depth + 1)?;
        ensure(size == last, "a stream has too few lengths")?;
        src = from(src, used)?;
        widths.pop();
    }
    ensure(
        src.len() == usize::from(flags & 0x3FFF),
        "a stream has another size",
    )?;
    ensure(
        widths.iter().all(|width| *width <= 16),
        "a piece is too long",
    )?;
    // The lengths are read from both ends in turn.
    let (mut ahead, mut back) = (High::<false>::new(src), High::<true>::new(src));
    let mut lengths = widths.iter().enumerate().map(|(i, &width)| {
        let width = u32::from(width);
        let bits = if i % 2 == 0 {
            ahead.refill();
            ahead.read(width)
        } else {
            back.refill();
            back.read(width)
        };
        (1usize << width) + bits as usize
    });
    ensure(sources[last] == 0, "a stream has no end")?;
    for source in &sources[..last] {
        let from = usize::from(*source).checked_sub(1);
        let from = from.and_then(|from| left.get_mut(from));
        let (start, end) = from.ok_or(Damaged("a piece of no stream"))?;
        let length = lengths.next().unwrap_or_default();
        ensure(length <= *end - *start, "a piece is too long")?;
        let to = out.get_mut(at..at + length);
        let to = to.ok_or(Damaged("a piece is too long"))?;
        to.copy_from_slice(&unpacked[*start..*start + length]);
        *start += length;
        at += length;
    }
    ensure(at == out.len(), "a stream ends too soon")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpacked(src: &[u8], size: usize) -> Result<Vec<u8>> {
        let mut out = vec![0; size];
        let (used, unpacked) = unpack(src, &mut out, 0)?;
        assert_eq!(used, src.len());
        out.truncate(unpacked);
        Ok(out)
    }

    #[test]
    fn stored_streams() {
        assert_eq!(unpacked(&[0x80, 3, 1, 2, 3], 9).unwrap(), [1, 2, 3]);
        assert_eq!(unpacked(&[0, 0, 2, 5, 6], 2).unwrap(), [5, 6]);
        assert!(unpacked(&[0, 0, 2, 5, 6], 1).is_err());
        assert!(unpacked(&[0, 0, 3, 5, 6], 9).is_err());
    }

    /// A stream with sizes in the short form.
    fn stream(kind: u8, unpacked: usize, data: &[u8]) -> Vec<u8> {
        let sizes = (unpacked - data.len() - 1) << 10 | data.len();
        let [_, a, b, c] = (sizes as u32).to_be_bytes();
        [&[0x80 | kind << 4 | a, b, c], data].concat()
    }

    #[test]
    fn runs_of_bytes() {
        assert_eq!(unpacked(&stream(3, 5, &[7]), 5).unwrap(), [7; 5]);
        // From the end: 7 is the byte, 1 as it is and 4 times it, 3 times it.
        let data = [0, 7, 9, 0x3F, 0x4E, 1];
        let expected = [9, 7, 7, 7, 7, 7, 7, 7];
        assert_eq!(unpacked(&stream(3, 8, &data), 8).unwrap(), expected);
        // 64 * 2 + 1 times it at once.
        let data = [0, 7, 9, 0x40, 0x30, 1];
        assert!(unpacked(&stream(3, 8, &data), 8).is_err());
        // 128 times it.
        let data = [0, 7, 0, 9, 1];
        assert_eq!(unpacked(&stream(3, 128, &data), 128).unwrap(), [7; 128]);
    }

    #[test]
    fn streams_after_another() {
        let two = [stream(3, 20, &[1]), stream(3, 5, &[2])].concat();
        let all = [[1; 20].as_slice(), &[2; 5]].concat();
        let after_another = stream(5, 25, &[&[2], &*two].concat());
        assert_eq!(unpacked(&after_another, 25).unwrap(), all);
        assert!(unpacked(&stream(5, 26, &[&[2], &*two].concat()), 26).is_err());
        assert!(unpacked(&stream(5, 25, &[&[3], &*two].concat()), 25).is_err());
    }

    #[test]
    fn streams_in_pieces() {
        let two = [stream(3, 20, &[1]), stream(3, 5, &[2])].concat();
        // The first, the other and the first again. Their lengths are 8, 5
        // and 12: 000 and 100 from the start, 01 from the end.
        let pieces = [2, 0, 0x80, 4, 1, 2, 1, 0, 0x80, 3, 3, 2, 3];
        let bits = [0b0001_0000, 0b0100_0000];
        let data = [&[0x82], &*two, &pieces, &bits].concat();
        let all = [[1; 8].as_slice(), &[2; 5], &[1; 12]].concat();
        let mut out = vec![0; 25];
        parts(&data, &mut out, 0).unwrap();
        assert_eq!(out, all);
        assert!(parts(&data, &mut [0; 24], 0).is_err());
        assert!(parts(&data[..data.len() - 1], &mut out, 0).is_err());
    }
}
