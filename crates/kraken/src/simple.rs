//! What tiny files are packed with instead (LZB16): bytes as they are and
//! copies, in turn, and no codes.
use crate::{Damaged, Result, ensure, first, from};

/// Packed on their own, but for looking back at the ones before.
const PIECE: usize = 0x4000;

enum Piece<'a> {
    Stored(&'a [u8]),
    /// One byte over and over.
    Filled(u8),
    Packed(&'a [u8]),
}

/// Takes the piece that `src` begins with and that unpacks to `size` bytes.
fn split<'a>(src: &mut &'a [u8], size: usize, has_checksums: bool) -> Result<Piece<'a>> {
    let head = u16::from_be_bytes(first(src)?);
    let (skip, len) = match (head & 0x3FFF, head >> 14) {
        (0x3FFF, 1) => (2, 1),
        (0x3FFF, 2) => (2, size),
        (0x3FFF, _) => return Err(Damaged("a piece of an unknown kind")),
        (len, _) => (if has_checksums { 5 } else { 2 }, usize::from(len) + 1),
    };
    let split = from(src, skip)?.split_at_checked(len);
    let (data, rest) = split.ok_or(Damaged("it ends too soon"))?;
    *src = rest;
    Ok(match (head & 0x3FFF, head >> 14) {
        (0x3FFF, 1) => Piece::Filled(data[0]),
        (0x3FFF, _) => Piece::Stored(data),
        _ => Piece::Packed(data),
    })
}

/// How much of `src` a block of `size` bytes is.
pub fn len(src: &[u8], size: usize, has_checksums: bool) -> Result<usize> {
    let mut rest = src;
    for at in (0..size).step_by(PIECE) {
        split(&mut rest, PIECE.min(size - at), has_checksums)?;
    }
    Ok(src.len() - rest.len())
}

/// Fills `out` from `at` on. Before that is what may be looked back at.
pub fn unpack(mut src: &[u8], out: &mut [u8], mut at: usize, has_checksums: bool) -> Result<()> {
    while at < out.len() {
        let end = out.len().min(at + PIECE);
        match split(&mut src, end - at, has_checksums)? {
            Piece::Stored(stored) => out[at..end].copy_from_slice(stored),
            Piece::Filled(byte) => out[at..end].fill(byte),
            Piece::Packed(src) => commands(src, &mut out[..end], at)?,
        }
        at = end;
    }
    ensure(src.is_empty(), "a block goes on after its end")
}

fn take<const N: usize>(src: &mut &[u8]) -> Result<[u8; N]> {
    let bytes = first(src)?;
    *src = &src[N..];
    Ok(bytes)
}

/// What a length has on top when it doesn't fit.
fn more(src: &mut &[u8]) -> Result<usize> {
    let [head] = take(src)?;
    if head < 0xC0 {
        return Ok(head.into());
    }
    let [low] = take(src)?;
    Ok(usize::from(head & 0x3F) << 8 | usize::from(low))
}

fn commands(mut src: &[u8], out: &mut [u8], mut at: usize) -> Result<()> {
    const LONG: Damaged = Damaged("a piece is too long");
    let far = |src: &mut &[u8]| Ok(u16::from_le_bytes(take(src)?).into());
    while at < out.len() {
        let [command] = take(&mut src)?;
        let mut count = usize::from(command & 15);
        if count == 15 {
            count += more(&mut src)?;
        }
        // The last ones may say more than there's room for.
        let count = count.min(out.len() - at);
        let split = src.split_at_checked(count);
        let (fresh, rest) = split.ok_or(Damaged("it ends too soon"))?;
        out[at..at + count].copy_from_slice(fresh);
        (src, at) = (rest, at + count);
        if at == out.len() {
            break;
        }

        let (count, back): (usize, usize) = match command >> 4 {
            15 => match take(&mut src)? {
                [near] if near >= 0x80 => {
                    let mut count = usize::from(near >> 3 & 15) + 4;
                    if count == 19 {
                        count += more(&mut src)?;
                    }
                    (count, usize::from(near & 7))
                }
                [long] => {
                    let back = far(&mut src)?;
                    let longer = if long == 127 { more(&mut src)? } else { 0 };
                    (19 + usize::from(long) + longer, back)
                }
            },
            short => (usize::from(short) + 4, far(&mut src)?),
        };
        let start = at.checked_sub(back).filter(|_| back > 0);
        let start = start.ok_or(Damaged("a copy from before the start"))?;
        let end = Some(at + count).filter(|end| *end <= out.len());
        let end = end.ok_or(LONG)?;
        if back >= count {
            out.copy_within(start..start + count, at);
        } else {
            // It repeats what it wrote itself.
            for to in at..end {
                out[to] = out[to - back];
            }
        }
        at = end;
    }
    ensure(src.is_empty(), "a piece goes on after its end")
}

#[cfg(test)]
mod tests {
    use crate::Kraken;

    fn unpacked(commands: &[u8], size: usize) -> Option<Vec<u8>> {
        let [high, low] = (commands.len() as u16 - 1).to_be_bytes();
        let block = [&[0x8C, 2, high, low], commands].concat();
        let mut out = vec![0; size];
        let done = Kraken::default().unpack(&block, &mut out);
        done.ok().map(|()| out)
    }

    #[test]
    fn copies_near_and_far() {
        // Five from two before.
        assert_eq!(unpacked(b"\x13abc\x02\0", 8).unwrap(), b"abcbcbcb");
        // Six from right before, then the last three as they are.
        assert_eq!(unpacked(b"\xF1a\x91\x03xyz", 10).unwrap(), b"aaaaaaaxyz");
        // 19 + 3 from two before.
        assert_eq!(unpacked(b"\xF2ab\x03\x02\0", 24).unwrap(), b"ab".repeat(12));
        // 19 + 127 + 6 from two before.
        assert_eq!(
            unpacked(b"\xF2ab\x7F\x02\0\x06", 154).unwrap(),
            b"ab".repeat(77)
        );
        // 19 + 0x102 from one before.
        assert_eq!(unpacked(b"\xF1a\xF9\xC1\x02", 278).unwrap(), [b'a'; 278]);
        // 15 + 1 as they are.
        assert_eq!(
            unpacked(b"\x0F\x010123456789abcdef", 16).unwrap(),
            b"0123456789abcdef"
        );
    }

    #[test]
    fn more_than_one_piece() {
        // 7 over and over, then four from the end of it and one as it is.
        let block = b"\x8C\x02\x7F\xFF\x07\0\x04\0\x04\0\x01x";
        let mut out = vec![0; super::PIECE + 5];
        Kraken::default().unpack(block, &mut out).unwrap();
        assert_eq!(out.pop(), Some(b'x'));
        assert!(out.iter().all(|byte| *byte == 7));
    }

    #[test]
    fn damaged_ones() {
        for (commands, size) in [
            (b"\x03abc\x09\0".as_slice(), 8), // from before the start
            (b"\x03abc\0\0", 8),              // from nowhere
            (b"\x23abc\x02\0", 8),            // too long
            (b"\x13abc\x02", 8),              // too short
            (b"\x03ab", 3),
            (b"\x03abcd", 3),
        ] {
            assert_eq!(unpacked(commands, size), None, "{commands:?}");
        }
    }
}
