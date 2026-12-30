//! Lines of text: shaped once, broken where they are too wide, and drawn glyph
//! by glyph.
use crate::element::SharedString;
use std::collections::BTreeMap;
use std::rc::Rc;
use veyveytool_line_breaks::line_breaks;
use veyveytool_pane_canvas::{Mask, snap};
use veyveytool_pane_system::{Fonts, Glyph, Letters as _, Line};

/// The height of a line, as a share of the size of its text.
pub(crate) const GOLDEN: f32 = std::f32::consts::GOLDEN_RATIO;

/// Text of an element, in pixels before the display's scale.
pub(crate) struct Block {
    pub text: SharedString,
    pub size: f32,
    pub weight: f32,
    pub line_height: f32,
    /// How wide it may be, as it was last asked for, and how large it is then.
    fitted: Option<(Option<f32>, (f32, f32))>,
    lines: Vec<(Rc<Line>, Vec<usize>)>,
}

impl Block {
    pub fn new(text: SharedString, size: f32, weight: f32, line_height: f32) -> Self {
        Self {
            text,
            size,
            weight,
            line_height,
            fitted: None,
            lines: Vec::new(),
        }
    }
}

/// One glyph where it is on the display.
pub(crate) struct Placed {
    pub mask: Rc<Mask>,
    pub at: (i32, i32),
}

type Shaped = (SharedString, f32, f32, Rc<Line>);

pub(crate) struct Text {
    fonts: Fonts,
    /// The lines of the last two frames.
    lines: [Vec<Shaped>; 2],
    /// By font, glyph, size, and how far it is right of a whole pixel.
    masks: BTreeMap<(u16, u16, u32, u8), Rc<Mask>>,
}

/// Glyphs are drawn at a quarter of a pixel.
const PLACES: f32 = 4.;

impl Text {
    pub fn new() -> Self {
        Self {
            fonts: Fonts::new(),
            lines: Default::default(),
            masks: BTreeMap::new(),
        }
    }

    /// Forgets lines that weren't used in the frame that is done.
    pub fn next_frame(&mut self) {
        self.lines.swap(0, 1);
        self.lines[0].clear();
    }

    fn line(&mut self, text: &str, size: f32, weight: f32) -> Rc<Line> {
        let is_it = |known: &&Shaped| (&*known.0, known.1, known.2) == (text, size, weight);
        if let Some(known) = self.lines[0].iter().find(is_it) {
            return known.3.clone();
        }
        let line = match self.lines[1].iter().find(is_it) {
            Some(known) => known.3.clone(),
            None => Rc::new(self.fonts.shape(text, size, weight)),
        };
        let shaped = (text.into(), size, weight, line.clone());
        self.lines[0].push(shaped);
        line
    }

    /// How large the text is if it may be `width` wide.
    pub fn fit(&mut self, block: &mut Block, width: Option<f32>) -> (f32, f32) {
        if let Some((fitted, size)) = block.fitted
            && (width.is_none() || width == fitted)
        {
            return size;
        }
        block.lines.clear();
        let mut size = (0f32, 0.);
        for text in block.text.split('\n') {
            let line = self.line(text, block.size, block.weight);
            let breaks = width.map_or_else(Vec::new, |width| breaks(&line, text, width));
            let shown = width.map_or(line.width, |width| line.width.min(width));
            size.0 = size.0.max(shown.ceil());
            size.1 += block.line_height * (breaks.len() + 1) as f32;
            block.lines.push((line, breaks));
        }
        block.fitted = Some((width, size));
        size
    }

    /// Calls `draw` with every glyph of a block at `(x, y)` that is `width` wide.
    pub fn place(
        &mut self,
        block: &Block,
        (x, mut y): (f32, f32),
        width: Option<f32>,
        scale: f32,
        mut draw: impl FnMut(Placed),
    ) {
        for (line, breaks) in &block.lines {
            let above = (block.line_height - line.ascent - line.descent) / 2. + line.ascent;
            let mut start = 0;
            let ends = breaks.iter().copied().chain([line.glyphs.len()]);
            for end in ends {
                let glyphs = &line.glyphs[start..end];
                let from = glyphs.first().map_or(0., |glyph| glyph.x);
                let to = line.glyphs.get(end).map_or(line.width, |glyph| glyph.x);
                // In the middle, if it has to be.
                let left = width.map_or(x, |width| (x * 2. + width - (to - from)) / 2.);
                for glyph in glyphs {
                    let at = (left + glyph.x - from, y + above - glyph.y);
                    let at = (snap(at.0 * scale * PLACES) / PLACES, snap(at.1 * scale));
                    let whole = at.0.trunc();
                    let place = ((at.0 - whole) * PLACES) as u8;
                    let mask = self.mask(glyph, block.size, scale, place);
                    if mask.width > 0 {
                        let at = (whole as i32 + mask.left, at.1 as i32 + mask.top);
                        draw(Placed { mask, at });
                    }
                }
                start = end;
                y += block.line_height;
            }
        }
    }

    fn mask(&mut self, glyph: &Glyph, size: f32, scale: f32, place: u8) -> Rc<Mask> {
        let key = (glyph.font, glyph.id, (size * scale).to_bits(), place);
        let fonts = &mut self.fonts;
        let mask = self.masks.entry(key).or_insert_with(|| {
            // GPUI takes the scale into account twice, but not on Windows.
            let twice = if cfg!(windows) { 1. } else { scale };
            let right = f32::from(place) / PLACES / twice;
            Rc::new(fonts.mask(glyph.font, glyph.id, size * scale, right))
        });
        mask.clone()
    }
}

/// The glyphs that start another line, so that none is wider than `width`.
/// A word that doesn't fit on a line of its own is broken anywhere.
fn breaks(line: &Line, text: &str, width: f32) -> Vec<usize> {
    if line.width <= width {
        return Vec::new();
    }
    // Not inside of what became one glyph.
    let starts = |index: &usize| line.glyphs.iter().any(|glyph| glyph.index == *index);
    let chances: Vec<usize> = line_breaks(text).filter(starts).collect();
    let mut breaks = Vec::new();
    // The part between two chances it is in.
    let mut part = None;
    let mut chance = None;
    let mut last = (0, 0.);
    let mut previous = None;
    let distinct: Vec<usize> = (0..line.glyphs.len())
        .filter(|&at| previous.replace(line.glyphs[at].index) != Some(line.glyphs[at].index))
        .collect();
    for (place, &at) in distinct.iter().enumerate() {
        let glyph = line.glyphs[at];
        if text.as_bytes()[glyph.index] != b' ' {
            let now = chances.partition_point(|chance| *chance <= glyph.index);
            if part.is_some_and(|part| part != now) {
                chance = Some((at, glyph.x));
            }
            part = Some(now);
        }
        let next = distinct.get(place + 1);
        let end = next.map_or(line.width, |next| line.glyphs[*next].x);
        if end - last.1 > width && at > last.0 {
            last = chance.take().unwrap_or((at, glyph.x));
            breaks.push(last.0);
        }
    }
    breaks
}

#[cfg(test)]
mod tests {
    use super::{Glyph, Line, breaks};

    /// Every letter is one wide.
    fn line(text: &str) -> Line {
        let glyphs = text.char_indices().enumerate();
        let glyphs: Vec<_> = glyphs
            .map(|(place, (index, _))| Glyph {
                index,
                font: 0,
                id: 1,
                x: place as f32,
                y: 0.,
            })
            .collect();
        Line {
            width: glyphs.len() as f32,
            glyphs,
            ascent: 1.,
            descent: 0.,
        }
    }

    fn broken(text: &str, width: f32) -> Vec<String> {
        let line = line(text);
        let mut parts = Vec::new();
        let mut start = 0;
        for end in breaks(&line, text, width) {
            let (from, to) = (line.glyphs[start].index, line.glyphs[end].index);
            parts.push(text[from..to].to_owned());
            start = end;
        }
        parts.push(text[line.glyphs[start].index..].to_owned());
        parts
    }

    #[test]
    fn lines_break_between_words() {
        assert_eq!(broken("one two three", 20.), ["one two three"]);
        assert_eq!(broken("one two three", 8.), ["one two ", "three"]);
        // As with GPUI, the space at the end has to fit too.
        assert_eq!(broken("one two three", 7.), ["one ", "two ", "three"]);
        assert_eq!(broken("one two three", 5.), ["one ", "two ", "three"]);
    }

    #[test]
    fn long_words_break_anywhere() {
        assert_eq!(broken("a verylongword", 5.), ["a ", "veryl", "ongwo", "rd"]);
        assert_eq!(broken("/home/me/games", 8.), ["/home/", "me/games"]);
    }

    /// With the fonts of this computer, which Windows can't get at yet.
    #[cfg(not(windows))]
    #[test]
    fn text_has_a_size_and_glyphs() {
        use super::{Block, Text};

        let mut text = Text::new();
        let mut block = Block::new("Bring these along?\nYes".into(), 22., 600., 36.);
        let (width, height) = text.fit(&mut block, None);
        assert!((120. ..300.).contains(&width), "{width}");
        assert_eq!(height, 72.);
        let (narrow, high) = text.fit(&mut block, Some(120.));
        assert!(narrow <= 120. && high >= 108., "{narrow} {high}");
        let mut lowest = i32::MIN;
        let mut count = 0;
        text.place(&block, (10., 10.), Some(120.), 2., |glyph| {
            assert!(glyph.at.0 >= 18 && glyph.at.0 < 264);
            assert_eq!(
                glyph.mask.covered.len(),
                glyph.mask.width * glyph.mask.height()
            );
            lowest = lowest.max(glyph.at.1);
            count += 1;
        });
        assert_eq!(count, 16 + 3, "spaces aren't drawn");
        assert!(lowest > 160);
    }
}
