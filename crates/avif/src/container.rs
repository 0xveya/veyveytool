//! Where a file has its pictures. Only what 7TV and the usual converters
//! write is read: one picture or one track of them, each with its alpha.
use crate::{
    MAX_BYTES, MAX_FRAMES,
    boxes::Reader,
    color::Colors,
    frames::{Frame, Frames},
};
use anyhow::{Context, Result, bail, ensure};
use std::{ops::Range, sync::Arc, time::Duration};
use veyveytool_arena::{Arena, ArenaVec, scratch_small};

/// How long a frame without a time is shown, as in browsers.
const NO_TIME: Duration = Duration::from_millis(100);
/// No screen shows more than this, and decoding shouldn't try to.
const SHORTEST: Duration = Duration::from_millis(10);

/// One picture, as places in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sample {
    pub(crate) color: Range<usize>,
    pub(crate) alpha: Option<Range<usize>>,
    pub(crate) lasts: Duration,
}

/// A file that was read but not decoded, so it's as small as on the disk.
#[derive(Clone)]
pub struct Avif {
    pub(crate) file: Arc<[u8]>,
    pub(crate) samples: Arc<[Sample]>,
    /// What the file says about its colors, which counts before what the
    /// pictures say.
    pub(crate) colors: Option<Colors>,
}

impl Avif {
    /// Finds the pictures in a file.
    pub fn read(file: impl Into<Arc<[u8]>>) -> Result<Self> {
        let file = file.into();
        ensure!(is_avif(&file), "It has to be an AVIF picture");
        ensure!(file.len() <= MAX_BYTES, "The picture is too big");
        let (samples, colors) = pictures(&file).context("This AVIF can't be read")?;
        Ok(Self {
            file,
            samples,
            colors,
        })
    }

    pub fn moves(&self) -> bool {
        self.count() > 1
    }

    /// How many frames it has.
    pub fn count(&self) -> usize {
        self.samples.len()
    }

    /// How many bytes the file has.
    pub fn bytes(&self) -> usize {
        self.file.len()
    }

    /// Decodes one frame after the other, scaled down to `height`.
    pub fn frames(&self, height: u32) -> Result<Frames> {
        Frames::new(self.clone(), height)
    }

    /// The first frame.
    pub fn still(&self, height: u32) -> Result<Frame> {
        Frames::still(self.clone(), height)
    }

    /// Decodes every frame once, to find out now if one of them is damaged.
    pub fn check(&self) -> Result<()> {
        let mut frames = self.frames(1)?;
        let mut pixels = Vec::new();
        for _ in 0..self.samples.len() {
            frames.next_into(&mut pixels)?;
        }
        Ok(())
    }
}

fn brands(file: &[u8]) -> impl Iterator<Item = &[u8; 4]> {
    let inside = match Reader(file).boxes().next() {
        Some(Ok((kind, inside))) if kind == *b"ftyp" => inside.0,
        _ => &[],
    };
    // The second one is a version.
    let brands = inside.as_chunks().0.iter().enumerate();
    brands.filter_map(|(at, brand)| (at != 1).then_some(brand))
}

fn is_avif(file: &[u8]) -> bool {
    brands(file).any(|brand| brand == b"avif" || brand == b"avis")
}

fn pictures(file: &[u8]) -> Result<(Arc<[Sample]>, Option<Colors>)> {
    let whole = Reader(file);
    let (samples, colors) = scratch_small(|arena| match whole.find(b"moov")? {
        Some(movie) if brands(file).any(|brand| brand == b"avis") => movie_of(movie, arena),
        _ => still_of(whole.need(b"meta")?, arena),
    })?;
    ensure!(!samples.is_empty(), "it has no pictures");
    for sample in samples.iter() {
        let fits = |range: &Range<usize>| !range.is_empty() && file.get(range.clone()).is_some();
        let alpha_fits = sample.alpha.as_ref().is_none_or(fits);
        ensure!(fits(&sample.color) && alpha_fits, "it's cut off");
    }
    Ok((samples, colors))
}

/// `length` bytes from `start` on.
fn range(start: u64, length: u64) -> Result<Range<usize>> {
    let end = start.checked_add(length).context("a picture has no end")?;
    Ok(usize::try_from(start)?..usize::try_from(end)?)
}

struct Track<'a, 'arena> {
    id: u32,
    /// The tracks this one is the alpha of.
    alpha_of: ArenaVec<'arena, u32>,
    media: Reader<'a>,
}

fn movie_of(movie: Reader<'_>, arena: &Arena) -> Result<(Arc<[Sample]>, Option<Colors>)> {
    let mut tracks = arena.vec();
    for next in movie.boxes() {
        let (kind, inside) = next?;
        if kind == *b"trak" {
            ensure!(tracks.len() < 8, "it has too many tracks");
            tracks.push(track(inside, arena)?);
        }
    }
    let color = (tracks.iter())
        .find(|track| track.alpha_of.is_empty())
        .context("it has no track of pictures")?;
    let alpha = (tracks.iter()).find(|track| track.alpha_of.contains(&color.id));
    let (places, times, colors) = samples_of(color.media, arena)?;
    let alphas = match alpha {
        Some(alpha) => {
            let (alphas, ..) = samples_of(alpha.media, arena)?;
            ensure!(alphas.len() == places.len(), "its alpha has other frames");
            Some(alphas)
        }
        None => None,
    };
    let samples: Arc<[Sample]> = match alphas {
        Some(alphas) => places
            .into_iter()
            .zip(alphas)
            .zip(times)
            .map(|((color, alpha), lasts)| Sample {
                color,
                alpha: Some(alpha),
                lasts,
            })
            .collect(),
        None => places
            .into_iter()
            .zip(times)
            .map(|(color, lasts)| Sample {
                color,
                alpha: None,
                lasts,
            })
            .collect(),
    };
    Ok((samples, colors))
}

fn track<'a, 'arena>(track: Reader<'a>, arena: &'arena Arena) -> Result<Track<'a, 'arena>> {
    let mut header = track.need(b"tkhd")?;
    let (version, _) = header.version()?;
    header.skip(if version == 1 { 16 } else { 8 })?;
    let mut alpha_of = arena.vec();
    if let Some(references) = track.find(b"tref")? {
        for next in references.boxes() {
            let (kind, mut ids) = next?;
            ensure!(kind != *b"prem", "its colors are premultiplied");
            while kind == *b"auxl" && !ids.0.is_empty() {
                alpha_of.push(ids.u32()?);
            }
        }
    }
    Ok(Track {
        id: header.u32()?,
        alpha_of,
        media: track.need(b"mdia")?,
    })
}

type Samples<'arena> = (
    ArenaVec<'arena, Range<usize>>,
    ArenaVec<'arena, Duration>,
    Option<Colors>,
);

/// Where the pictures of a track are, and how long each is shown.
fn samples_of<'arena>(media: Reader<'_>, arena: &'arena Arena) -> Result<Samples<'arena>> {
    let mut header = media.need(b"mdhd")?;
    let (version, _) = header.version()?;
    header.skip(if version == 1 { 16 } else { 8 })?;
    let per_second = header.u32()?.max(1);
    let table = media.need(b"minf")?.need(b"stbl")?;

    let mut entries = table.need(b"stsd")?;
    entries.skip(8)?;
    let mut entry = entries.need(b"av01").context("it isn't AV1")?;
    // The fields of a picture's entry; its boxes come after them.
    entry.skip(78)?;
    let colors = colors(entry.boxes())?;

    let mut sizes = table.need(b"stsz")?;
    sizes.skip(4)?;
    let (same, count) = (sizes.u32()?, sizes.u32()? as usize);
    ensure!(count <= MAX_FRAMES, "it's too long");

    let (mut offsets, wide) = match table.find(b"stco")? {
        Some(offsets) => (offsets, 4),
        None => (table.need(b"co64")?, 8),
    };
    offsets.skip(4)?;
    let chunks = offsets.u32()?;
    // Runs of chunks with as many pictures each, by the first chunk of a run.
    let mut runs = table.need(b"stsc")?;
    runs.skip(8)?;
    let run = |runs: &mut Reader| -> Result<Option<(u32, u32)>> {
        if runs.0.is_empty() {
            return Ok(None);
        }
        let run = (runs.u32()?, runs.u32()?);
        runs.skip(4)?;
        Ok(Some(run))
    };
    let (mut in_chunk, mut next) = (0, run(&mut runs)?);
    let mut places = arena.vec_with_capacity(count);
    for chunk in 1..=chunks {
        if let Some((_, pictures)) = next.filter(|(first, _)| *first == chunk) {
            in_chunk = pictures;
            next = run(&mut runs)?;
        }
        let mut at = offsets.number(wide)?;
        for _ in 0..in_chunk {
            if places.len() == count {
                break;
            }
            let size = if same == 0 { sizes.u32()? } else { same };
            places.push(range(at, size.into())?);
            at += u64::from(size);
        }
    }
    ensure!(places.len() == count, "some of its pictures have no place");

    let mut times = table.need(b"stts")?;
    times.skip(8)?;
    let mut lasts = arena.vec_with_capacity(count);
    while lasts.len() < count {
        let (frames, time) = (times.u32()? as usize, times.u32()?);
        let time = match time {
            0 => NO_TIME,
            time => Duration::from_secs_f64(f64::from(time) / f64::from(per_second)),
        };
        let frames = frames.min(count - lasts.len());
        lasts.extend(std::iter::repeat_n(time.max(SHORTEST), frames));
    }
    Ok((places, lasts, colors))
}

/// The first color box among a picture's properties.
fn colors<'a>(
    boxes: impl Iterator<Item = Result<([u8; 4], Reader<'a>)>>,
) -> Result<Option<Colors>> {
    let mut colors = None;
    for next in boxes {
        let (kind, mut inside) = next?;
        match &kind {
            // An ICC profile isn't needed to tell what the numbers mean.
            b"colr" if inside.kind()? == *b"nclx" => {
                // The primaries and the transfer: everything is shown as sRGB.
                inside.skip(4)?;
                let matrix = inside.u16()?;
                let is_full = inside.u8()? & 0x80 != 0;
                colors.get_or_insert(Colors { matrix, is_full });
            }
            b"irot" | b"imir" | b"clap" => bail!("it's turned or cropped"),
            _ => {}
        }
    }
    Ok(colors)
}

fn still_of(mut meta: Reader<'_>, arena: &Arena) -> Result<(Arc<[Sample]>, Option<Colors>)> {
    meta.skip(4)?;
    let mut primary = meta.need(b"pitm")?;
    let (version, _) = primary.version()?;
    let color = primary.number(if version == 0 { 2 } else { 4 })?;
    ensure!(
        is_av1(meta, color)?,
        "it's put together from several pictures"
    );
    let alpha = alpha_of(meta, color, arena)?;
    let colors = colors(properties(meta, color, arena)?.into_iter().map(Ok))?;
    let sample = Sample {
        color: place_of(meta, color)?,
        alpha: alpha.map(|alpha| place_of(meta, alpha)).transpose()?,
        lasts: NO_TIME,
    };
    Ok((Arc::from([sample]), colors))
}

fn is_av1(meta: Reader, item: u64) -> Result<bool> {
    let mut items = meta.need(b"iinf")?;
    let (version, _) = items.version()?;
    items.skip(if version == 0 { 2 } else { 4 })?;
    for next in items.boxes() {
        let (_, mut entry) = next?;
        let (version, _) = entry.version()?;
        ensure!(version >= 2, "its pictures have no kind");
        let id = entry.number(if version == 2 { 2 } else { 4 })?;
        entry.skip(2)?;
        if id == item {
            return Ok(entry.kind()? == *b"av01");
        }
    }
    Ok(false)
}

/// The item that says how opaque this one is.
fn alpha_of(meta: Reader<'_>, item: u64, arena: &Arena) -> Result<Option<u64>> {
    let Some(mut references) = meta.find(b"iref")? else {
        return Ok(None);
    };
    let (version, _) = references.version()?;
    let id = if version == 0 { 2 } else { 4 };
    // Each one that's looked at takes a while in a file made for that.
    let mut left = 8;
    for next in references.boxes() {
        let (kind, mut inside) = next?;
        let from = inside.number(id)?;
        ensure!(kind != *b"prem", "its colors are premultiplied");
        for _ in 0..inside.u16()? {
            if inside.number(id)? != item || kind != *b"auxl" {
                continue;
            }
            if is_alpha(meta, from, arena)? {
                return Ok(Some(from));
            }
            left -= 1;
            ensure!(left > 0, "too much belongs to its picture");
        }
    }
    Ok(None)
}

fn is_alpha(meta: Reader<'_>, item: u64, arena: &Arena) -> Result<bool> {
    let is_alpha = |(kind, inside): &([u8; 4], Reader)| {
        *kind == *b"auxC"
            && (inside.0.get(4..)).is_some_and(|name| {
                name.starts_with(b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha\0")
                    || name.starts_with(b"urn:mpeg:hevc:2015:auxid:1\0")
            })
    };
    Ok(is_av1(meta, item)? && properties(meta, item, arena)?.iter().any(is_alpha))
}

/// The boxes about an item.
fn properties<'a, 'arena>(
    meta: Reader<'a>,
    item: u64,
    arena: &'arena Arena,
) -> Result<ArenaVec<'arena, ([u8; 4], Reader<'a>)>> {
    let about = meta.need(b"iprp")?;
    let mut all = arena.vec();
    for next in about.need(b"ipco")?.boxes() {
        all.push(next?);
    }
    let mut links = about.need(b"ipma")?;
    let (version, flags) = links.version()?;
    let entry_bytes = if flags & 1 == 0 { 1 } else { 2 };
    for _ in 0..links.u32()? {
        let id = links.number(if version == 0 { 2 } else { 4 })?;
        let count = usize::from(links.u8()?);
        if id != item {
            links.skip(count * entry_bytes)?;
            continue;
        }
        let mut mine = arena.vec_with_capacity(count);
        for _ in 0..count {
            // The highest bit says whether it has to be understood.
            let index = if flags & 1 == 0 {
                usize::from(links.u8()? & 0x7f)
            } else {
                usize::from(links.u16()? & 0x7fff)
            };
            // They count from 1.
            mine.extend(index.checked_sub(1).and_then(|index| all.get(index)));
        }
        return Ok(mine);
    }
    Ok(arena.vec())
}

fn place_of(meta: Reader, item: u64) -> Result<Range<usize>> {
    let mut places = meta.need(b"iloc")?;
    let (version, _) = places.version()?;
    let sizes = places.u16()?;
    let size = |shift: u16| usize::from(sizes >> shift & 15);
    let (offset, length, base) = (size(12), size(8), size(4));
    let index = if version == 0 { 0 } else { size(0) };
    ensure!(
        [offset, length, base, index].iter().all(|size| *size <= 8),
        "its places are damaged"
    );
    let id_size = if version < 2 { 2 } else { 4 };
    for _ in 0..places.number(id_size)? {
        let id = places.number(id_size)?;
        let from = if version == 0 { 0 } else { places.u16()? & 15 };
        places.skip(2)?;
        let base = places.number(base)?;
        let parts = places.u16()?;
        if id != item {
            places.skip(usize::from(parts) * (index + offset + length))?;
            continue;
        }
        ensure!(from == 0 && parts == 1, "its picture is in parts");
        places.skip(index)?;
        let start = (base.checked_add(places.number(offset)?)).context("it has no start")?;
        return range(start, places.number(length)?);
    }
    bail!("its picture has no place")
}
