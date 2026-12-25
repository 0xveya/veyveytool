//! Decoding, one frame at a time.
use crate::{Avif, MAX_PIXELS, MAX_SIDE, color::Colors, color::Scaler};
use anyhow::{Context, Result, anyhow, bail, ensure};
use rav1d::{Decoder, Picture, Rav1dError, Settings};
use std::{
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    time::Duration,
};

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

/// An animation while it plays, over and over. It holds what the decoders need
/// for the next frame, and none of the frames before.
pub struct Frames {
    avif: Avif,
    height: u32,
    next: usize,
    scaler: Option<Scaler>,
    /// `None` once a frame couldn't be decoded.
    decoders: Option<Decoders>,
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
            decoders: Some(Decoders {
                color: decoder()?,
                alpha: separate_alpha.then(decoder).transpose()?,
            }),
        })
    }

    pub(crate) fn still(avif: Avif, height: u32) -> Result<Frame> {
        let mut frames = Self {
            avif,
            height,
            next: 0,
            scaler: None,
            decoders: Some(Decoders {
                color: decoder()?,
                alpha: None,
            }),
        };
        frames.next()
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
        let alpha = match (&mut decoders.alpha, &sample.alpha) {
            (Some(decoder), Some(range)) => Some(decode(decoder, bytes(range))?),
            (None, Some(range)) => {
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
        scaler.pixels_into(&color, alpha.as_ref(), colors, pixels)?;
        Ok(FrameInfo {
            width: scaler.to.0 as u32,
            height: scaler.to.1 as u32,
            lasts: sample.lasts,
        })
    }
}
