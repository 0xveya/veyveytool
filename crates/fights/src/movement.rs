//! Where everyone was in each frame of an attempt, in a file that only grows.
//!
//! The file starts with [`MAGIC`] and the number of words a row has, as a
//! `u16`. After that come chunks of about two seconds. Each is compressed on
//! its own, so whatever was written before a crash stays readable:
//!
//! | Bytes | |
//! |---|---|
//! | 4 | [`CHUNK`] |
//! | 4 | length of the compressed data |
//! | 4 | length of the data |
//! | 4 | CRC-32 of both lengths and the compressed data |
//! | … | the data, compressed with zlib |
//!
//! The data holds one column after another, because neighbouring values of a
//! column are alike. Numbers are stored as the difference to the one before,
//! with all lowest bytes first, then all second lowest, and so on. Everything
//! is little endian and comes back bit for bit.
use anyhow::{Context, Result, ensure};
use flate2::{Compression, Crc, read::ZlibDecoder, write::ZlibEncoder};
use std::io::{Read, Write};

const MAGIC: [u8; 8] = *b"VVMOVE1\n";
const CHUNK: [u8; 4] = *b"CHNK";
const HEAD: usize = 16;
/// Far more than two seconds need. A length above it is damage.
const LONGEST: usize = 64 << 20;

/// What a row holds, by its place in [`Row::words`]. New ones go to the end:
/// files say how many they have, and missing ones read as 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Field {
    /// The map block the position is relative to.
    Block,
    /// `f32`, like the next three.
    X,
    Y,
    Z,
    /// Radians.
    Angle,
    Hp,
    Stamina,
    /// `f32`
    Poise,
    /// `f32`
    Stance,
    Animation,
    /// `f32`, seconds into the animation.
    AnimationTime,
    /// The game's action flags, such as dodging and invincible.
    ActionLow,
    ActionHigh,
}
pub const FIELDS: usize = Field::ActionHigh as usize + 1;

/// One character or projectile in one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Whose it is, as numbered in the attempt's events.
    pub thing: u32,
    pub words: [u32; FIELDS],
}

impl Row {
    pub fn new(thing: u32) -> Self {
        Self {
            thing,
            words: [0; FIELDS],
        }
    }
    pub fn set(&mut self, field: Field, value: u32) {
        self.words[field as usize] = value;
    }
    pub fn set_f32(&mut self, field: Field, value: f32) {
        self.set(field, value.to_bits());
    }
    pub fn get(&self, field: Field) -> u32 {
        self.words[field as usize]
    }
    pub fn get_f32(&self, field: Field) -> f32 {
        f32::from_bits(self.get(field))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// In the attempt's clock, see [`crate::Ticks`].
    pub at: u64,
    /// Frames of the game right before this one that weren't seen.
    pub skipped: u32,
    /// At most one per thing.
    pub rows: Vec<Row>,
}

/// Writes frames in chunks. Call [`flush`](Self::flush) at the end: frames
/// that aren't in a chunk yet are lost otherwise.
pub struct Writer<W: Write> {
    out: W,
    frames: Vec<Frame>,
    per_chunk: usize,
}

impl<W: Write> Writer<W> {
    /// Starts a file whose chunks have `per_chunk` frames.
    pub fn new(mut out: W, per_chunk: usize) -> Result<Self> {
        out.write_all(&MAGIC)?;
        out.write_all(&(FIELDS as u16).to_le_bytes())?;
        Ok(Self {
            out,
            frames: Vec::with_capacity(per_chunk),
            per_chunk: per_chunk.max(1),
        })
    }

    pub fn push(&mut self, frame: Frame) -> Result<()> {
        // A chunk has room for some minutes between two frames, and keeps where
        // it starts. After a computer slept, the next frame needs a new one.
        if self
            .frames
            .last()
            .is_some_and(|last| frame.at.saturating_sub(last.at) > u64::from(u32::MAX))
        {
            self.flush()?;
        }
        self.frames.push(frame);
        if self.frames.len() >= self.per_chunk {
            self.flush()?;
        }
        Ok(())
    }

    /// Writes what is waiting, as a chunk of its own.
    pub fn flush(&mut self) -> Result<()> {
        if !self.frames.is_empty() {
            // In one call, so a full disk is less likely to cut it.
            self.out.write_all(&encode(&self.frames)?)?;
            self.frames.clear();
        }
        Ok(self.out.flush()?)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Movement {
    pub frames: Vec<Frame>,
    /// Chunks that were damaged and left out.
    pub damaged: usize,
    /// The file ends in the middle of a chunk, or in something else.
    pub cut_off: bool,
}

/// Reads all that is intact.
pub fn read(bytes: &[u8]) -> Result<Movement> {
    let rest = bytes
        .strip_prefix(&MAGIC)
        .context("Not a movement file of this version")?;
    let (fields, mut rest) = rest
        .split_first_chunk()
        .context("The movement file ends in its header")?;
    let fields = usize::from(u16::from_le_bytes(*fields));
    let mut movement = Movement::default();
    while !rest.is_empty() {
        let Some((head, data)) = rest.split_first_chunk::<HEAD>() else {
            movement.cut_off = true;
            break;
        };
        let number = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
        let (packed, unpacked) = (number(4) as usize, number(8) as usize);
        if head[..4] != CHUNK || packed > data.len() {
            movement.cut_off = true;
            break;
        }
        let (data, after) = data.split_at(packed);
        let intact = checksum(&head[4..12], data) == number(12);
        match intact.then(|| decode(data, unpacked, fields)) {
            Some(Ok(frames)) => movement.frames.extend(frames),
            _ => movement.damaged += 1,
        }
        rest = after;
    }
    Ok(movement)
}

fn checksum(lengths: &[u8], data: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(lengths);
    crc.update(data);
    crc.sum()
}

/// The things of a chunk, in the order they first appear.
fn things(owners: &[u32]) -> Vec<u32> {
    let mut seen = std::collections::HashSet::new();
    owners
        .iter()
        .copied()
        .filter(|&owner| seen.insert(owner))
        .collect()
}

fn encode(frames: &[Frame]) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.extend((frames.len() as u32).to_le_bytes());
    data.extend(frames[0].at.to_le_bytes());
    let mut steps = Vec::with_capacity(frames.len());
    let mut before = frames[0].at;
    for frame in frames {
        let step = frame.at.checked_sub(before).map(u32::try_from);
        let Some(Ok(step)) = step else {
            anyhow::bail!("Frames out of order or too far apart");
        };
        steps.push(step);
        before = frame.at;
    }
    column(&mut data, &steps);
    column(&mut data, &values(frames, |frame| frame.skipped));
    column(&mut data, &values(frames, |frame| frame.rows.len() as u32));
    let rows: Vec<&Row> = frames.iter().flat_map(|frame| &frame.rows).collect();
    let owners: Vec<u32> = rows.iter().map(|row| row.thing).collect();
    column(&mut data, &owners);
    for thing in things(&owners) {
        for field in 0..FIELDS {
            let own = rows.iter().filter(|row| row.thing == thing);
            column(
                &mut data,
                &own.map(|row| row.words[field]).collect::<Vec<_>>(),
            );
        }
    }
    ensure!(data.len() <= LONGEST, "Too much movement for one chunk");
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());
    packed.write_all(&data)?;
    let packed = packed.finish()?;
    let mut lengths = [0; 8];
    lengths[..4].copy_from_slice(&(packed.len() as u32).to_le_bytes());
    lengths[4..].copy_from_slice(&(data.len() as u32).to_le_bytes());
    let mut chunk = Vec::with_capacity(HEAD + packed.len());
    chunk.extend(CHUNK);
    chunk.extend(lengths);
    chunk.extend(checksum(&lengths, &packed).to_le_bytes());
    chunk.extend(packed);
    Ok(chunk)
}

fn values(frames: &[Frame], value: impl Fn(&Frame) -> u32) -> Vec<u32> {
    frames.iter().map(value).collect()
}

fn column(data: &mut Vec<u8>, values: &[u32]) {
    let mut before = 0;
    let steps: Vec<u32> = values
        .iter()
        .map(|&value| value.wrapping_sub(std::mem::replace(&mut before, value)))
        .collect();
    for byte in 0..4 {
        data.extend(steps.iter().map(|step| step.to_le_bytes()[byte]));
    }
}

/// Reads columns off the front of a chunk's data.
struct Columns<'a>(&'a [u8]);

impl<'a> Columns<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length).context("Too short")?;
        self.0 = rest;
        Ok(taken)
    }

    fn column(&mut self, length: usize) -> Result<Vec<u32>> {
        let bytes = self.take(length.checked_mul(4).context("Too long")?)?;
        let mut value = 0u32;
        Ok((0..length)
            .map(|i| {
                let step = [0, 1, 2, 3].map(|byte| bytes[byte * length + i]);
                value = value.wrapping_add(u32::from_le_bytes(step));
                value
            })
            .collect())
    }
}

fn decode(packed: &[u8], length: usize, fields: usize) -> Result<Vec<Frame>> {
    ensure!(length <= LONGEST, "Too long");
    let mut data = Vec::new();
    ZlibDecoder::new(packed)
        .take(length as u64 + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() == length, "Not as long as it says");
    let mut columns = Columns(&data);
    let count = u32::from_le_bytes(columns.take(4)?.try_into()?) as usize;
    let mut at = u64::from_le_bytes(columns.take(8)?.try_into()?);
    let steps = columns.column(count)?;
    let skipped = columns.column(count)?;
    let sizes = columns.column(count)?;
    let total = sizes
        .iter()
        .try_fold(0usize, |sum, &size| sum.checked_add(size as usize))
        .context("Too many rows")?;
    let owners = columns.column(total)?;
    let mut rows: Vec<Row> = owners.iter().map(|&thing| Row::new(thing)).collect();
    for thing in things(&owners) {
        let own: Vec<usize> = (0..total).filter(|&row| owners[row] == thing).collect();
        for field in 0..fields {
            let values = columns.column(own.len())?;
            for (&row, value) in own.iter().zip(values) {
                // A later version's files may have fields this one doesn't know.
                if let Some(word) = rows[row].words.get_mut(field) {
                    *word = value;
                }
            }
        }
    }
    let mut rows = rows.into_iter();
    Ok((0..count)
        .map(|i| {
            at = at.wrapping_add(steps[i].into());
            Frame {
                at,
                skipped: skipped[i],
                rows: rows.by_ref().take(sizes[i] as usize).collect(),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A player throughout, a boss that leaves and comes back, and values that
    /// a lossy format would change.
    fn frames(count: u64) -> Vec<Frame> {
        let mut random = fastrand::Rng::with_seed(7);
        (0..count)
            .map(|i| {
                let things = if i % 50 < 30 { vec![2, 1] } else { vec![1] };
                let rows = things.into_iter().map(|thing| {
                    let mut row = Row::new(thing);
                    row.set_f32(Field::X, -0.1 * i as f32);
                    row.set_f32(Field::Y, f32::NAN);
                    row.set(Field::Hp, -(i as i32) as u32);
                    row.set(Field::ActionHigh, random.u32(..));
                    row
                });
                Frame {
                    at: 5_000_000_000 + i * 166_667,
                    skipped: u32::from(i == 9),
                    rows: rows.collect(),
                }
            })
            .collect()
    }

    fn file(frames: &[Frame]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut writer = Writer::new(&mut out, 120).unwrap();
        for frame in frames {
            writer.push(frame.clone()).unwrap();
        }
        writer.flush().unwrap();
        out
    }

    #[test]
    fn every_bit_comes_back() {
        // The last chunk isn't full, and one frame is empty.
        let mut frames = frames(301);
        frames[200].rows.clear();
        let read = read(&file(&frames)).unwrap();
        assert_eq!(read.frames, frames);
        assert_eq!((read.damaged, read.cut_off), (0, false));
    }

    #[test]
    fn a_long_pause_keeps_the_frames_around_it() {
        let mut frames = frames(4);
        for late in &mut frames[2..] {
            late.at += 3_600 * 10_000_000;
        }
        assert_eq!(read(&file(&frames)).unwrap().frames, frames);
    }

    #[test]
    fn a_file_cut_anywhere_keeps_its_whole_chunks() {
        let frames = frames(360);
        let whole = file(&frames);
        let first = file(&frames[..120]).len();
        let second = file(&frames[..240]).len();
        for (length, kept) in [
            (first, 120),
            (first + 5, 120),
            (second - 1, 120),
            (second, 240),
            (whole.len() - 1, 240),
        ] {
            let read = read(&whole[..length]).unwrap();
            assert_eq!(read.frames, frames[..kept], "cut at {length}");
            assert_eq!(read.cut_off, length != first && length != second);
        }
    }

    #[test]
    fn a_damaged_chunk_does_not_take_the_others_with_it() {
        let frames = frames(360);
        let mut bytes = file(&frames);
        let first = file(&frames[..120]).len();
        bytes[first + HEAD + 40] ^= 1;
        let read = read(&bytes).unwrap();
        assert_eq!(read.damaged, 1);
        assert_eq!(read.frames, [&frames[..120], &frames[240..]].concat());
    }
}
