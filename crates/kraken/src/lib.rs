#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod bits;
mod entropy;
mod huffman;
mod lz;
mod simple;
mod store;
mod tans;

use std::fmt;
pub use store::{patch, store};

/// The data isn't what a Kraken packer writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Damaged(&'static str);

impl fmt::Display for Damaged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Kraken data is damaged: {}", self.0)
    }
}

impl std::error::Error for Damaged {}

type Result<T, E = Damaged> = std::result::Result<T, E>;

fn ensure(holds: bool, what: &'static str) -> Result<()> {
    if holds { Ok(()) } else { Err(Damaged(what)) }
}

/// `src` from `at` on.
fn from(src: &[u8], at: usize) -> Result<&[u8]> {
    src.get(at..).ok_or(Damaged("it ends too soon"))
}

fn first<const N: usize>(src: &[u8]) -> Result<[u8; N]> {
    let bytes = src.first_chunk().copied();
    bytes.ok_or(Damaged("it ends too soon"))
}

/// Packed on their own, but for looking back at the ones before.
pub const BLOCK: usize = 0x40000;
const CHUNK: usize = BLOCK / 2;

/// A block's packed data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block<'a> {
    /// Nothing before it is looked back at.
    pub is_first: bool,
    kind: Kind<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind<'a> {
    Stored(&'a [u8]),
    /// One byte over and over.
    Filled(u8),
    Packed(&'a [u8]),
    Simple {
        src: &'a [u8],
        has_checksums: bool,
    },
}

impl<'a> Block<'a> {
    /// The first block of `src`, which unpacks to `size` bytes, and what
    /// comes after it.
    pub fn split(src: &'a [u8], size: usize) -> Result<(Self, &'a [u8])> {
        let [head, decoder] = first(src)?;
        ensure(head & 0x3F == 0x0C, "no block begins here")?;
        let has_checksums = decoder & 0x80 != 0;
        let is_simple = match decoder & 0x7F {
            2 => true,
            6 => false,
            _ => return Err(Damaged("it isn't Kraken")),
        };
        let is_first = head & 0x80 != 0;
        let src = from(src, 2)?;
        let short = Damaged("it ends too soon");
        let (kind, rest) = if head & 0x40 != 0 {
            let (stored, rest) = src.split_at_checked(size).ok_or(short)?;
            (Kind::Stored(stored), rest)
        } else if is_simple {
            let len = simple::len(src, size, has_checksums)?;
            let (src, rest) = src.split_at(len);
            (Kind::Simple { src, has_checksums }, rest)
        } else {
            let [a, b, c] = first(src)?;
            let head = u32::from_be_bytes([0, a, b, c]);
            match head & 0x3FFFF {
                0x3FFFF => {
                    ensure(head >> 18 == 1, "a block of an unknown kind")?;
                    let [_, _, _, byte] = first(src)?;
                    (Kind::Filled(byte), from(src, 4)?)
                }
                packed => {
                    let checksum = if has_checksums { 3 } else { 0 };
                    let src = from(src, 3 + checksum)?;
                    let split = src.split_at_checked(packed as usize + 1);
                    let (packed, rest) = split.ok_or(short)?;
                    (Kind::Packed(packed), rest)
                }
            }
        };
        Ok((Self { is_first, kind }, rest))
    }
}

/// Unpacks. Keeps its buffers for the next time.
#[derive(Default)]
pub struct Kraken {
    streams: lz::Streams,
}

impl Kraken {
    /// Fills `out` with what's packed in `src`.
    pub fn unpack(&mut self, mut src: &[u8], out: &mut [u8]) -> Result<()> {
        let (mut at, mut start) = (0, 0);
        while at < out.len() {
            let end = out.len().min(at + BLOCK);
            let (block, rest) = Block::split(src, end - at)?;
            if block.is_first {
                start = at;
            }
            self.block(block, &mut out[start..end], at - start)?;
            (src, at) = (rest, end);
        }
        Ok(())
    }

    /// Fills `out` from `at` on. Before that is what the block looks back at.
    pub fn block(&mut self, block: Block, out: &mut [u8], mut at: usize) -> Result<()> {
        let mut src = match block.kind {
            Kind::Stored(stored) => {
                let out = &mut out[at..];
                ensure(stored.len() == out.len(), "a block has another size")?;
                out.copy_from_slice(stored);
                return Ok(());
            }
            Kind::Filled(byte) => {
                out[at..].fill(byte);
                return Ok(());
            }
            Kind::Simple { src, has_checksums } => {
                return simple::unpack(src, out, at, has_checksums);
            }
            Kind::Packed(src) => src,
        };
        while at < out.len() {
            let end = out.len().min(at + CHUNK);
            let size = end - at;
            let [a, b, c] = first(src)?;
            let head = u32::from_be_bytes([0, a, b, c]);
            let used = if head & 0x80_0000 == 0 {
                let (used, unpacked) = entropy::unpack(src, &mut out[at..end], 0)?;
                ensure(unpacked == size, "a chunk has another size")?;
                used
            } else {
                let packed = (head & 0x7_FFFF) as usize;
                let mode = head >> 19 & 0xF;
                let src = from(src, 3)?.get(..packed);
                let src = src.ok_or(Damaged("it ends too soon"))?;
                if packed == size && mode == 0 {
                    out[at..end].copy_from_slice(src);
                } else {
                    ensure(packed < size && mode < 2, "a chunk of an unknown kind")?;
                    self.streams.read(src, size, at == 0)?;
                    self.streams.run(out, at, end, mode == 0)?;
                }
                3 + packed
            };
            src = from(src, used)?;
            at = end;
        }
        ensure(src.is_empty(), "a block goes on after its end")
    }
}
