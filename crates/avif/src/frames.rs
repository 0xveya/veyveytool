//! Decoding, one frame at a time.
use crate::{
    Avif, MAX_PIXELS, MAX_SIDE,
    color::{AlphaPlane, Colors, Scaler},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use rav1d::{Decoder, Picture, PlanarImageComponent as Plane, Rav1dError, Settings};
use std::{
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Mutex,
    time::Duration,
};

/// Pooled single-threaded decoders reused across `still`, `check`, and newly
/// started animations so we don't repeatedly allocate and zero ~1 MB contexts.
const POOL_LIMIT: usize = 2;
static DECODER_POOL: Mutex<Vec<Decoder>> = Mutex::new(Vec::new());

fn take_decoder() -> Result<Decoder> {
    if let Ok(mut pool) = DECODER_POOL.lock()
        && let Some(decoder) = pool.pop()
    {
        return Ok(decoder);
    }
    decoder()
}

fn return_decoder(mut decoder: Decoder) {
    decoder.flush();
    if let Ok(mut pool) = DECODER_POOL.lock()
        && pool.len() < POOL_LIMIT
    {
        pool.push(decoder);
    }
}

/// Size and timing of a frame decoded into a caller-supplied pixel buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameInfo {
    pub width: u32,
    pub height: u32,
    /// How long it's shown before the next one.
    pub lasts: Duration,
}

/// A picture at the size it's shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Four bytes per pixel, in BGRA as the GPU takes them. The colors aren't
    /// multiplied with the alpha.
    pub pixels: Vec<u8>,
    /// How long it's shown before the next one.
    pub lasts: Duration,
}

struct Decoders {
    color: Decoder,
    alpha: Option<Decoder>,
}

impl Decoders {
    fn recycle(self) {
        return_decoder(self.color);
        if let Some(alpha) = self.alpha {
            return_decoder(alpha);
        }
    }
}

/// Tracks whether an animation's alpha track is identical across every frame of
/// its first loop so the alpha decoder (~750 KB) can be dropped afterwards.
enum AlphaTrack {
    /// Varying alpha or no alpha track.
    Normal,
    /// First loop: every frame seen so far is completely opaque (all 255).
    TrackingOpaque,
    /// First loop: every frame seen so far matches this packed alpha plane.
    TrackingConstant(Box<[u8]>),
    /// Confirmed over a full loop: every frame is opaque; alpha decoder dropped.
    FixedOpaque,
    /// Confirmed over a full loop: every frame uses this alpha plane; decoder dropped.
    FixedConstant(Box<[u8]>),
}

/// An animation while it plays, over and over. It holds what the decoders need
/// for the next frame, and none of the frames before.
pub struct Frames {
    avif: Avif,
    height: u32,
    next: usize,
    scaler: Option<Scaler>,
    alpha_track: AlphaTrack,
    /// `None` once a frame couldn't be decoded.
    decoders: Option<Decoders>,
}

fn alpha_is_opaque(pic: &Picture) -> bool {
    let (w, h) = (pic.width() as usize, pic.height() as usize);
    let stride = pic.stride(Plane::Y) as usize;
    let plane = pic.plane(Plane::Y);
    (0..h).all(|row| {
        plane[row * stride..row * stride + w]
            .iter()
            .all(|&b| b == 255)
    })
}

fn alpha_copy(pic: &Picture) -> Box<[u8]> {
    let (w, h) = (pic.width() as usize, pic.height() as usize);
    let stride = pic.stride(Plane::Y) as usize;
    let plane = pic.plane(Plane::Y);
    let mut out = Vec::with_capacity(w * h);
    for row in 0..h {
        out.extend_from_slice(&plane[row * stride..row * stride + w]);
    }
    out.into_boxed_slice()
}

fn alpha_matches(pic: &Picture, saved: &[u8]) -> bool {
    let (w, h) = (pic.width() as usize, pic.height() as usize);
    if saved.len() != w * h {
        return false;
    }
    let stride = pic.stride(Plane::Y) as usize;
    let plane = pic.plane(Plane::Y);
    (0..h).all(|row| plane[row * stride..row * stride + w] == saved[row * w..(row + 1) * w])
}

fn decoder() -> Result<Decoder> {
    let mut settings = Settings::new();
    // No threads of its own, and each frame is there right away.
    settings.set_n_threads(1);
    settings.set_max_frame_delay(1);
    settings.set_frame_size_limit(MAX_SIDE * MAX_SIDE);
    // Tiny UI pictures don't need film grain synthesis or scalable layers.
    settings.set_apply_grain(false);
    settings.set_all_layers(false);
    settings.set_operating_point(0);
    Decoder::with_settings(&settings).map_err(|error| anyhow!("{error}"))
}

fn decode(decoder: &mut Decoder, data: &[u8]) -> Result<Picture> {
    let error = |error: Rav1dError| anyhow!("This AVIF is damaged ({error})");
    decoder
        .send_data(data.into(), None, None, None)
        .map_err(error)?;
    let picture = decoder.get_picture().map_err(error)?;
    ensure!(
        picture.bit_depth() == 8,
        "Only AVIF with 8 bits per color works"
    );
    Ok(picture)
}

impl Frames {
    pub(crate) fn new(avif: Avif, height: u32) -> Result<Self> {
        // Stills reuse one decoder for alpha after flushing; animations need
        // separate decoders to keep inter-frame reference state.
        let separate_alpha =
            avif.moves() && avif.samples.iter().any(|sample| sample.alpha.is_some());
        Ok(Self {
            avif,
            height,
            next: 0,
            scaler: None,
            alpha_track: if separate_alpha {
                AlphaTrack::TrackingOpaque
            } else {
                AlphaTrack::Normal
            },
            decoders: Some(Decoders {
                color: take_decoder()?,
                alpha: separate_alpha.then(take_decoder).transpose()?,
            }),
        })
    }

    pub(crate) fn still(avif: Avif, height: u32) -> Result<Frame> {
        let mut frames = Self {
            avif,
            height,
            next: 0,
            scaler: None,
            alpha_track: AlphaTrack::Normal,
            decoders: Some(Decoders {
                color: take_decoder()?,
                alpha: None,
            }),
        };
        frames.next()
    }

    /// Decodes every frame once without scaling, to reject damaged files.
    pub(crate) fn check(avif: Avif) -> Result<()> {
        let mut frames = Self::new(avif, 1)?;
        let count = frames.avif.samples.len();
        let mut expected = None;
        for _ in 0..count {
            let mut decoders = frames.decoders.take().context("This AVIF is damaged")?;
            let step = catch_unwind(AssertUnwindSafe(|| {
                let sample = &frames.avif.samples[frames.next];
                let bytes = |range: &Range<usize>| &frames.avif.file[range.clone()];
                let color = decode(&mut decoders.color, bytes(&sample.color))?;
                let size = (color.width(), color.height());
                ensure!(size.0 > 0 && size.1 > 0, "It has no pixels");
                match expected {
                    None => {
                        let all = u64::from(size.0) * u64::from(size.1) * count as u64;
                        ensure!(all <= MAX_PIXELS, "This animation is too long");
                        expected = Some(size);
                    }
                    Some(prev) => ensure!(size == prev, "Its frames differ in size"),
                }
                let colors = frames.avif.colors.unwrap_or_else(|| Colors::of(&color));
                colors.validate()?;
                if let Some(range) = &sample.alpha {
                    let alpha = match &mut decoders.alpha {
                        Some(decoder) => decode(decoder, bytes(range))?,
                        None => {
                            decoders.color.flush();
                            let picture = decode(&mut decoders.color, bytes(range))?;
                            decoders.color.flush();
                            picture
                        }
                    };
                    ensure!(
                        (alpha.width(), alpha.height()) == size,
                        "Its frames differ in size"
                    );
                }
                Ok(())
            }));
            match step {
                Ok(Ok(())) => {
                    frames.decoders = Some(decoders);
                    frames.next += 1;
                }
                Ok(Err(error)) => return Err(error),
                Err(_) => {
                    let _ = catch_unwind(AssertUnwindSafe(|| drop(decoders)));
                    bail!("This AVIF is damaged");
                }
            }
        }
        Ok(())
    }

    /// The next frame, and the first one again after the last. After an error
    /// there are no more.
    #[expect(clippy::should_implement_trait, reason = "it never ends")]
    pub fn next(&mut self) -> Result<Frame> {
        let mut pixels = Vec::new();
        let info = self.next_into(&mut pixels)?;
        Ok(Frame {
            width: info.width,
            height: info.height,
            pixels,
            lasts: info.lasts,
        })
    }

    /// Decodes the next frame into `pixels` (BGRA, reusing its allocation) and
    /// returns its size and display duration. After an error there are no more.
    pub fn next_into(&mut self, pixels: &mut Vec<u8>) -> Result<FrameInfo> {
        let mut decoders = self.decoders.take().context("This AVIF is damaged")?;
        // The decoder is safe code, but a file it doesn't expect may still
        // make it panic. That's no reason to end the app.
        let frame = catch_unwind(AssertUnwindSafe(|| self.decode(&mut decoders, pixels)));
        match frame {
            Ok(Ok(info)) => {
                self.decoders = Some(decoders);
                self.next = (self.next + 1) % self.avif.samples.len();
                Ok(info)
            }
            Ok(Err(error)) => Err(error),
            Err(_) => {
                let _ = catch_unwind(AssertUnwindSafe(|| drop(decoders)));
                bail!("This AVIF is damaged")
            }
        }
    }

    fn decode(&mut self, decoders: &mut Decoders, pixels: &mut Vec<u8>) -> Result<FrameInfo> {
        let sample = &self.avif.samples[self.next];
        let bytes = |range: &Range<usize>| &self.avif.file[range.clone()];
        let color = decode(&mut decoders.color, bytes(&sample.color))?;
        let decoded_alpha = match (&self.alpha_track, &mut decoders.alpha, &sample.alpha) {
            (AlphaTrack::FixedOpaque | AlphaTrack::FixedConstant(_), _, _) => None,
            (_, Some(decoder), Some(range)) => Some(decode(decoder, bytes(range))?),
            (_, None, Some(range)) => {
                decoders.color.flush();
                let picture = decode(&mut decoders.color, bytes(range))?;
                // Drop alpha references before the next call on a looping still.
                decoders.color.flush();
                Some(picture)
            }
            _ => None,
        };
        let scaler = match &mut self.scaler {
            Some(scaler) => scaler,
            None => {
                let count = u64::from(color.width()) * u64::from(color.height());
                let all = count * self.avif.samples.len() as u64;
                ensure!(all <= MAX_PIXELS, "This animation is too long");
                self.scaler.insert(Scaler::new(&color, self.height)?)
            }
        };
        let colors = self.avif.colors.unwrap_or_else(|| Colors::of(&color));
        let alpha_plane = match (&self.alpha_track, &decoded_alpha) {
            (AlphaTrack::FixedOpaque, _) => None,
            (AlphaTrack::FixedConstant(buf), _) => Some(AlphaPlane::Packed(buf)),
            (_, Some(pic)) => Some(AlphaPlane::Picture(pic)),
            (_, None) => None,
        };
        scaler.pixels_into(&color, alpha_plane, colors, pixels)?;
        let (width, height, lasts) = (scaler.to.0 as u32, scaler.to.1 as u32, sample.lasts);
        self.observe_alpha(decoders, decoded_alpha.as_ref());
        Ok(FrameInfo {
            width,
            height,
            lasts,
        })
    }

    fn observe_alpha(&mut self, decoders: &mut Decoders, alpha: Option<&Picture>) {
        if !matches!(
            self.alpha_track,
            AlphaTrack::TrackingOpaque | AlphaTrack::TrackingConstant(_)
        ) {
            return;
        }
        let Some(pic) = alpha else {
            self.alpha_track = AlphaTrack::Normal;
            return;
        };
        if self.next == 0 {
            if !alpha_is_opaque(pic) {
                self.alpha_track = AlphaTrack::TrackingConstant(alpha_copy(pic));
            }
        } else {
            match &self.alpha_track {
                AlphaTrack::TrackingOpaque if !alpha_is_opaque(pic) => {
                    self.alpha_track = AlphaTrack::Normal;
                }
                AlphaTrack::TrackingConstant(saved) if !alpha_matches(pic, saved) => {
                    self.alpha_track = AlphaTrack::Normal;
                }
                _ => {}
            }
        }
        if self.next + 1 == self.avif.samples.len() {
            match std::mem::replace(&mut self.alpha_track, AlphaTrack::Normal) {
                AlphaTrack::TrackingOpaque => {
                    if let Some(alpha) = decoders.alpha.take() {
                        return_decoder(alpha);
                    }
                    self.alpha_track = AlphaTrack::FixedOpaque;
                }
                AlphaTrack::TrackingConstant(saved) => {
                    if let Some(alpha) = decoders.alpha.take() {
                        return_decoder(alpha);
                    }
                    self.alpha_track = AlphaTrack::FixedConstant(saved);
                }
                other => self.alpha_track = other,
            }
        }
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        if let Some(decoders) = self.decoders.take() {
            decoders.recycle();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decode from scratch on each loop, without the pool or the alpha cache.
    fn compare(file: &[u8]) -> Result<()> {
        let avif = Avif::read(file)?;
        avif.check()?;
        let height = 32;
        let preview = avif.still(height)?;
        let mut frames = avif.frames(height)?;
        for _ in 0..2 {
            let mut color = decoder()?;
            let mut alpha = decoder()?;
            let mut expected = Vec::new();
            for (index, sample) in avif.samples.iter().enumerate() {
                let picture = decode(&mut color, &file[sample.color.clone()])?;
                let mask = sample
                    .alpha
                    .as_ref()
                    .map(|range| decode(&mut alpha, &file[range.clone()]))
                    .transpose()?;
                let scaler = Scaler::new(&picture, height)?;
                scaler.pixels_into(
                    &picture,
                    mask.as_ref().map(AlphaPlane::Picture),
                    avif.colors.unwrap_or_else(|| Colors::of(&picture)),
                    &mut expected,
                )?;
                let frame = frames.next()?;
                assert_eq!((frame.width as usize, frame.height as usize), scaler.to);
                assert_eq!(frame.lasts, sample.lasts);
                assert!(frame.pixels == expected, "pixels differ at frame {index}");
                if index == 0 {
                    assert_eq!(preview, frame);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn playback_matches_fresh_rav1d_decoders() -> Result<()> {
        for file in [
            include_bytes!("../tests/files/still.avif").as_slice(),
            include_bytes!("../tests/files/moving.avif"),
            include_bytes!("../tests/files/limited-420.avif"),
            include_bytes!("../tests/files/rgb.avif"),
        ] {
            compare(file)?;
        }
        if let Some(dir) = std::env::var_os("AVIF_CORPUS_DIR") {
            let mut count = 0;
            for entry in std::fs::read_dir(dir)? {
                let path = entry?.path();
                if path.extension().is_some_and(|ext| ext == "avif") {
                    compare(&std::fs::read(&path)?).with_context(|| path.display().to_string())?;
                    count += 1;
                }
            }
            ensure!(count > 0, "no AVIF files in AVIF_CORPUS_DIR");
        }
        Ok(())
    }

    #[test]
    fn constant_alpha_drops_alpha_decoder_after_first_loop() {
        let still = Avif::read(include_bytes!("../tests/files/still.avif").as_slice()).unwrap();
        let sample = still.samples[0].clone();
        let repeated = Avif {
            file: still.file,
            samples: [sample.clone(), sample].into(),
            colors: still.colors,
        };
        let mut frames = repeated.frames(16).unwrap();
        assert!(frames.decoders.as_ref().unwrap().alpha.is_some());
        let first = frames.next().unwrap();
        let second = frames.next().unwrap();
        assert_eq!(second, first);
        assert!(frames.decoders.as_ref().unwrap().alpha.is_none());
        assert!(matches!(frames.alpha_track, AlphaTrack::FixedConstant(_)));
        assert_eq!(frames.next().unwrap(), first);
        assert_eq!(frames.next().unwrap(), first);
    }

    #[test]
    fn varying_alpha_keeps_alpha_decoder() {
        let moving = Avif::read(include_bytes!("../tests/files/moving.avif").as_slice()).unwrap();
        let mut frames = moving.frames(16).unwrap();
        let loop0 = [
            frames.next().unwrap(),
            frames.next().unwrap(),
            frames.next().unwrap(),
        ];
        assert!(frames.decoders.as_ref().unwrap().alpha.is_some());
        assert!(matches!(frames.alpha_track, AlphaTrack::Normal));
        for expected in loop0 {
            assert_eq!(frames.next().unwrap(), expected);
        }
    }
}
