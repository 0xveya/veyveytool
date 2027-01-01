//! Inter in exactly the sizes that are drawn. Letters that are made smaller
//! or larger afterwards get blurry, so each size has pictures of its own.
use hudhook::{
    RenderContext,
    imgui::{Context, FontConfig, FontGlyphRanges, FontSource, sys},
};

/// What the bundled font has: first and last character of each range, ended
/// by a 0.
const GLYPHS: &[u32] = &[
    0x20, 0x7e, 0xa0, 0x17f, 0x2013, 0x201e, 0x2022, 0x2022, 0x2026, 0x2026, 0x2190, 0x2193,
    0x2212, 0x2212, 0,
];
/// What the panel and messages are written in, in a game that is 1080 pixels
/// high.
const USUAL: [f32; 3] = [14., 17., 20.];
const SIZES: std::ops::RangeInclusive<u32> = 8..=64;
/// The most sizes at once.
const MOST: usize = 10;
/// A size is made once it was drawn in this many pictures in a row. While
/// windows come in, it's another one every time.
const SETTLED: u32 = 5;
/// hudhook can't let go of a texture, and has room for 8 of them in DirectX 12.
const TEXTURES: u32 = 6;
/// All that's likely, for the last texture.
const LIKELY: std::ops::RangeInclusive<u32> = 12..=32;

/// A size that was drawn.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    size: u32,
    /// The last picture with it, and in how many it was up to there.
    last: u32,
    times: u32,
}

#[derive(Default)]
pub struct Fonts {
    /// Which font of the atlas has which size.
    sizes: Vec<u32>,
    drawn: Vec<Drawn>,
    picture: u32,
    textures: u32,
}

/// A font, and the size to draw it in.
#[derive(Clone, Copy)]
pub struct Font {
    pub raw: *mut sys::ImFont,
    pub size: f32,
}

/// Which of these sizes to draw a text in, and how large.
fn nearest(sizes: &[u32], size: f32) -> Option<(usize, f32)> {
    let whole = size.round() as u32;
    if let Some(at) = sizes.iter().position(|has| *has == whole) {
        return Some((at, whole as f32));
    }
    // Smaller looks better than larger.
    let larger = (sizes.iter().enumerate())
        .filter(|(_, has)| **has > whole)
        .min_by_key(|(_, has)| **has);
    let at = larger.or_else(|| sizes.iter().enumerate().max_by_key(|(_, has)| **has));
    at.map(|(at, _)| (at, size))
}

impl Fonts {
    /// The sizes most likely needed in a picture this high.
    pub fn start(&mut self, context: &mut Context) {
        let unit = (context.io().display_size[1] / 1080.).clamp(0.75, 4.);
        *self = Self::default();
        self.sizes = USUAL.map(|size| (size * unit).round() as u32).into();
        self.sizes.retain(|size| SIZES.contains(size));
        self.sizes.dedup();
        self.fill(context);
        // hudhook makes the texture.
        self.textures = 1;
    }

    fn fill(&self, context: &mut Context) {
        let atlas = context.fonts();
        atlas.clear();
        for size in &self.sizes {
            atlas.add_font(&[FontSource::TtfData {
                data: include_bytes!("../fonts/Inter-Medium.ttf"),
                size_pixels: *size as f32,
                config: Some(FontConfig {
                    glyph_ranges: FontGlyphRanges::from_slice(GLYPHS),
                    oversample_h: 1,
                    pixel_snap_h: true,
                    ..Default::default()
                }),
            }]);
        }
    }

    /// Makes the sizes that were drawn lately and aren't there yet. Not while
    /// a picture is drawn.
    pub fn renew(&mut self, context: &mut Context, render: &mut dyn RenderContext) {
        self.picture = self.picture.wrapping_add(1);
        let Some(sizes) = self.wanted() else {
            return;
        };
        let before = std::mem::replace(&mut self.sizes, sizes);
        self.textures += 1;
        self.fill(context);
        let atlas = context.fonts();
        let texture = atlas.build_rgba32_texture();
        match render.load_texture(texture.data, texture.width, texture.height) {
            Ok(id) => atlas.tex_id = id,
            Err(_) => {
                // The old texture fits the old sizes.
                self.textures = TEXTURES;
                let id = atlas.tex_id;
                self.sizes = before;
                self.fill(context);
                let atlas = context.fonts();
                atlas.build_rgba32_texture();
                atlas.tex_id = id;
            }
        }
    }

    /// The sizes to have from now on, if they are others.
    fn wanted(&self) -> Option<Vec<u32>> {
        let is_missing =
            |drawn: &Drawn| drawn.times >= SETTLED && !self.sizes.contains(&drawn.size);
        if self.textures == 0 || self.textures >= TEXTURES || !self.drawn.iter().any(is_missing) {
            return None;
        }
        // Those drawn last first.
        let mut drawn: Vec<_> = self.drawn.iter().filter(|d| d.times >= SETTLED).collect();
        drawn.sort_by_key(|drawn| self.picture.wrapping_sub(drawn.last));
        let mut sizes: Vec<u32> = drawn.iter().map(|drawn| drawn.size).take(MOST).collect();
        if self.textures + 1 == TEXTURES {
            sizes.extend(LIKELY);
        } else {
            let room = MOST - sizes.len();
            sizes.extend(self.sizes.iter().take(room));
        }
        sizes.sort_unstable();
        sizes.dedup();
        Some(sizes)
    }

    /// Remembers that a text of this size is drawn.
    pub fn note(&mut self, size: f32) {
        let size = size.round() as u32;
        if !SIZES.contains(&size) {
            return;
        }
        let picture = self.picture;
        let Some(known) = self.drawn.iter_mut().find(|drawn| drawn.size == size) else {
            self.drawn.retain(|drawn| {
                drawn.times >= SETTLED || picture.wrapping_sub(drawn.last) < SETTLED
            });
            return self.drawn.push(Drawn {
                size,
                last: picture,
                times: 1,
            });
        };
        match picture.wrapping_sub(known.last) {
            0 => return,
            1 => known.times = known.times.saturating_add(1),
            _ => known.times = 1,
        }
        known.last = picture;
    }

    /// What to draw or measure a text of this size with, inside a frame.
    pub fn find(&self, size: f32) -> Font {
        // SAFETY: a frame has a context, and its atlas at least one font.
        unsafe {
            let fonts = &(*(*sys::igGetIO()).Fonts).Fonts;
            match nearest(&self.sizes, size) {
                Some((at, size)) if (at as i32) < fonts.Size => Font {
                    raw: *fonts.Data.add(at),
                    size,
                },
                _ => Font {
                    raw: sys::igGetFont(),
                    size,
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_drawn_in_its_own_size_or_made_smaller() {
        let sizes = [14, 17, 20];
        assert_eq!(nearest(&sizes, 17.3), Some((1, 17.)));
        assert_eq!(nearest(&sizes, 15.6), Some((1, 15.6)));
        assert_eq!(nearest(&sizes, 40.), Some((2, 40.)));
        assert_eq!(nearest(&[], 17.), None);
    }

    #[test]
    fn only_sizes_that_stay_are_made() {
        let mut fonts = Fonts {
            sizes: vec![14, 17],
            textures: 1,
            ..Default::default()
        };
        let mut draw = |sizes: &[f32]| {
            fonts.picture += 1;
            sizes.iter().for_each(|size| fonts.note(*size));
            fonts.wanted()
        };
        // A window on its way.
        for step in 0..20 {
            assert_eq!(draw(&[18. + step as f32]), None);
        }
        for _ in 1..SETTLED {
            assert_eq!(draw(&[22.7, 17.]), None);
        }
        assert_eq!(draw(&[22.7, 17.]), Some(vec![14, 17, 23]));
        // The last one has all that may come.
        fonts.textures = TEXTURES - 1;
        let last = fonts.wanted().unwrap();
        assert!(LIKELY.into_iter().all(|size| last.contains(&size)));
        fonts.textures = TEXTURES;
        assert_eq!(fonts.wanted(), None);
    }
}
