//! Fonts on Linux: fontconfig says which there are, HarfBuzz puts the glyphs of
//! a word together and FreeType draws them. fontconfig needs FreeType itself,
//! so it is there wherever fontconfig is.
//!
//! GPUI leaves this to cosmic-text. Which font a letter comes from and in which
//! order words stand is the same here.
mod bidi;
mod coverage;
mod fallback;
mod fontconfig;
mod freetype;
mod harfbuzz;

use crate::{Glyph, Letters, Line};
use coverage::Coverage;
use fontconfig::Face;
use freetype::FreeType;
use harfbuzz::{HarfBuzz, Shaped};
use std::ops::Range;
use std::path::PathBuf;
use veyveytool_line_breaks::line_breaks;
use veyveytool_pane_canvas::Mask;

/// GPUI's fonts in the order it tries them. It only looks for the weight of a
/// text in the first.
const FAMILIES: [&str; 10] = [
    "IBM Plex Sans",
    "Lilex",
    "Helvetica",
    "Segoe UI",
    "Ubuntu",
    "Adwaita Sans",
    "Cantarell",
    "Noto Sans",
    "DejaVu Sans",
    "Arial",
];

struct Font {
    face: freetype::Face,
    data: &'static [u8],
    /// For HarfBuzz, once by weight.
    shapers: Vec<(u16, harfbuzz::Font)>,
    /// Its place in the list of faces.
    listed: usize,
}

/// A glyph of a word and what it takes to place it, as shares of its size.
#[derive(Clone, Copy)]
struct Part {
    glyph: Glyph,
    advance: f32,
}

pub struct Fonts {
    faces: Vec<Face>,
    freetype: FreeType,
    harfbuzz: Option<HarfBuzz>,
    open: Vec<Font>,
    /// Which font a weight has.
    weights: Vec<(f32, u16)>,
    /// The faces that have a letter the first font doesn't.
    others: Vec<(char, Vec<(PathBuf, u32)>)>,
}

impl Letters for Fonts {
    fn new() -> Self {
        Self {
            faces: fontconfig::installed(),
            freetype: FreeType::new(),
            harfbuzz: HarfBuzz::open(),
            open: Vec::new(),
            weights: Vec::new(),
            others: Vec::new(),
        }
    }

    fn shape(&mut self, text: &str, size: f32, weight: f32) -> Line {
        let mut line = Line::default();
        let Some(font) = self.of_weight(weight) else {
            return line;
        };
        let (own, levels) = bidi::levels(text).unwrap_or_else(|| (0, vec![0; text.len()]));
        // Parts that are read one way, in the order of the text.
        let mut runs: Vec<(u8, Range<usize>)> = Vec::new();
        for (at, level) in levels.iter().enumerate() {
            match runs.last_mut() {
                Some((last, range)) if last == level => range.end = at + 1,
                _ => runs.push((*level, at..at + 1)),
            }
        }
        let levels: Vec<u8> = runs.iter().map(|(level, _)| *level).collect();
        for place in bidi::visual_order(&levels) {
            let (level, range) = runs[place].clone();
            let is_backwards = level % 2 == 1;
            let mut words = self.words(font, text, range);
            if is_backwards {
                words.reverse();
            }
            for word in words {
                self.word(
                    &mut line,
                    font,
                    &text[word.clone()],
                    word.start,
                    size,
                    is_backwards,
                );
            }
        }
        // GPUI looks for places to break a line from where it begins.
        if own == 1 {
            line.glyphs.reverse();
        }
        line
    }

    fn mask(&mut self, font: u16, glyph: u16, size: f32, right: f32) -> Mask {
        /// How far the red, green and blue part of a pixel are from its middle.
        const PARTS: [f32; 3] = [0.3, 0., -0.3];
        let face = &self.open[usize::from(font)].face;
        if let Some(picture) = face.picture(glyph, size) {
            return picture;
        }
        let lines = face.outline(glyph, size);
        let points = lines.iter().flat_map(|(from, to)| [from, to]);
        let far = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let (left, top, end, bottom) = points.fold(far, |(left, top, end, bottom), (x, y)| {
            (left.min(*x), top.min(*y), end.max(*x), bottom.max(*y))
        });
        if left >= end || top >= bottom {
            return Mask::default();
        }
        // What the parts of a pixel bring in from beside it is left out, as GPUI
        // does.
        let (left, top) = ((left + right).floor(), top.floor());
        let width = ((end + right).ceil() - left) as usize;
        let height = (bottom.ceil() - top) as usize;
        let mut covered = vec![[0; 3]; width * height];
        for (part, shift) in PARTS.iter().enumerate() {
            // With a column more on both sides for what is left out.
            let mut coverage = Coverage::new(width + 2, height);
            let at = |(x, y): (f32, f32)| (x + right + shift - left + 1., y - top);
            for (from, to) in &lines {
                coverage.line(at(*from), at(*to));
            }
            let values: Vec<u8> = coverage.values().collect();
            let rows = values.chunks_exact(width + 2);
            let values = rows.flat_map(|row| &row[1..=width]);
            for (pixel, value) in covered.iter_mut().zip(values) {
                pixel[part] = *value;
            }
        }
        Mask {
            left: left as i32,
            top: top as i32,
            width,
            covered,
            colors: Vec::new(),
        }
    }
}

impl Fonts {
    fn open(&mut self, listed: usize) -> Option<u16> {
        if let Some(index) = self.open.iter().position(|font| font.listed == listed) {
            return Some(index as u16);
        }
        let Face { file, index, .. } = self.faces.get(listed)?;
        // Text is drawn until the program ends.
        let data: &'static [u8] = std::fs::read(file).ok()?.leak();
        self.open.push(Font {
            face: self.freetype.open(data, *index)?,
            data,
            shapers: Vec::new(),
            listed,
        });
        Some(self.open.len() as u16 - 1)
    }

    /// The font for text of this weight, or `None` without any font.
    fn of_weight(&mut self, weight: f32) -> Option<u16> {
        if let Some((_, font)) = self.weights.iter().find(|(known, _)| *known == weight) {
            return Some(*font);
        }
        let mut found = None;
        for (place, family) in FAMILIES.iter().enumerate() {
            let wanted = if place == 0 { weight as u16 } else { 400 };
            let faces = self.faces.iter().enumerate();
            let faces = faces.filter(|(_, face)| face.family == *family);
            let mut faces: Vec<_> = faces.map(|(at, face)| (away(face, wanted), at)).collect();
            faces.sort_unstable();
            found = faces.iter().find_map(|(_, at)| self.open_with(*at, 'm'));
            if found.is_some() {
                break;
            }
        }
        // GPUI doesn't start without any of them.
        let font = found.or_else(|| {
            let faces = 0..self.faces.len();
            faces.into_iter().find_map(|at| self.open_with(at, 'm'))
        })?;
        self.weights.push((weight, font));
        Some(font)
    }

    fn open_with(&mut self, listed: usize, letter: char) -> Option<u16> {
        let font = self.open(listed)?;
        let has = self.open[usize::from(font)].face.has(letter);
        has.then_some(font)
    }

    /// The words of a part, with every space as one of its own.
    fn words(&mut self, font: u16, text: &str, part: Range<usize>) -> Vec<Range<usize>> {
        let mut words = Vec::new();
        let mut start = part.start;
        for end in line_breaks(&text[part.clone()]) {
            let end = part.start + end;
            if end < part.end && self.is_ligature(font, &text[part.clone()], end - part.start) {
                continue;
            }
            let word = start + text[start..end].trim_end().len();
            if start < word {
                words.push(start..word);
            }
            let spaces = text[word..end].char_indices();
            words.extend(spaces.map(|(at, space)| word + at..word + at + space.len_utf8()));
            start = end;
        }
        words
    }

    /// Whether the two signs around `at` are drawn as one, like an arrow.
    fn is_ligature(&mut self, font: u16, text: &str, at: usize) -> bool {
        let before = text[..at].chars().next_back();
        let after = text[at..].chars().next();
        let (Some(before), Some(after)) = (before, after) else {
            return false;
        };
        if !before.is_ascii_punctuation() || !after.is_ascii_punctuation() {
            return false;
        }
        let signs = String::from_iter([before, after]);
        let both = self.run(font, 400, &signs, false);
        let face = &self.open[usize::from(font)].face;
        let plain = [before, after].map(|sign| face.glyph(sign));
        both.iter().map(|shaped| shaped.glyph).ne(plain)
    }

    /// Adds a word to the line, which starts at `start` in the text. What the
    /// font doesn't have comes from others.
    fn word(
        &mut self,
        line: &mut Line,
        font: u16,
        word: &str,
        start: usize,
        size: f32,
        is_backwards: bool,
    ) {
        let word = &*word.replace('\t', " ");
        let weight = self.faces[self.open[usize::from(font)].listed].weight;
        let shaped = self.run(font, weight, word, is_backwards);
        let mut parts = self.parts(font, &shaped);
        let mut missing: Vec<usize> = (shaped.iter())
            .filter(|shaped| shaped.glyph == 0)
            .map(|shaped| shaped.index)
            .collect();
        missing.dedup();
        for at in missing {
            // Until another font brought a glyph for it with one before.
            let Some(first) = parts.iter().position(|part| part.glyph.index == at) else {
                continue;
            };
            let is_it = |part: &Part| part.glyph.index == at;
            let count = parts[first..].iter().take_while(|part| is_it(part)).count();
            let Some((other, shaped)) = self.other(word, at, weight, is_backwards) else {
                continue;
            };
            let new = self.parts(other, &shaped);
            parts.splice(first..first + count, new);
        }
        for Part { mut glyph, advance } in parts {
            let metrics = self.open[usize::from(glyph.font)].face.metrics();
            line.ascent = line.ascent.max(metrics.ascent / metrics.units * size);
            line.descent = line.descent.max(metrics.descent / metrics.units * size);
            let listed = self.open[usize::from(glyph.font)].listed;
            // GPUI leaves out the marks that only say how an emoji should look.
            if glyph.id != 3 || self.faces[listed].name != "NotoColorEmoji" {
                glyph.index += start;
                glyph.x = line.width + glyph.x * size;
                glyph.y *= size;
                line.glyphs.push(glyph);
            }
            line.width += advance * size;
        }
    }

    /// The first other font that has all of what stands at `at` in a word, with
    /// its glyphs for that.
    fn other(
        &mut self,
        word: &str,
        at: usize,
        weight: u16,
        is_backwards: bool,
    ) -> Option<(u16, Vec<Shaped>)> {
        let letter = word[at..].chars().next()?;
        if !self.others.iter().any(|(known, _)| *known == letter) {
            self.others.push((letter, fontconfig::with(letter)));
        }
        let known = self.others.iter().find(|(known, _)| *known == letter)?;
        let has = |face: &Face| {
            let mut others = known.1.iter();
            others.any(|(file, index)| (file, *index) == (&face.file, face.index))
        };
        let faces = fallback::order(&self.faces, word, weight, has);
        faces.into_iter().find_map(|listed| {
            let font = self.open(listed)?;
            let mut shaped = self.run(font, weight, word, is_backwards);
            shaped.retain(|shaped| shaped.index == at);
            let has_all = !shaped.is_empty() && shaped.iter().all(|shaped| shaped.glyph != 0);
            has_all.then_some((font, shaped))
        })
    }

    fn parts(&self, font: u16, shaped: &[Shaped]) -> Vec<Part> {
        let units = self.open[usize::from(font)].face.metrics().units;
        let parts = shaped.iter().map(|shaped| Part {
            glyph: Glyph {
                index: shaped.index,
                font,
                id: shaped.glyph,
                x: shaped.x as f32 / units,
                y: shaped.y as f32 / units,
            },
            advance: shaped.advance as f32 / units,
        });
        parts.collect()
    }

    /// The glyphs of a word in one font, from left to right.
    fn run(&mut self, font: u16, weight: u16, word: &str, is_backwards: bool) -> Vec<Shaped> {
        let font = &mut self.open[usize::from(font)];
        let Some(harfbuzz) = &self.harfbuzz else {
            return plain(&font.face, word, is_backwards);
        };
        let known = font.shapers.iter().find(|(known, _)| *known == weight);
        let shaper = if let Some((_, shaper)) = known {
            *shaper
        } else {
            let index = self.faces[font.listed].index;
            let shaper = harfbuzz.font(font.data, index, weight);
            font.shapers.push((weight, shaper));
            shaper
        };
        harfbuzz.shape(shaper, word, is_backwards)
    }
}

/// Every letter as it is, for systems without HarfBuzz.
fn plain(face: &freetype::Face, word: &str, is_backwards: bool) -> Vec<Shaped> {
    let mut before = 0;
    let mut glyphs: Vec<Shaped> = Vec::new();
    for (index, letter) in word.char_indices() {
        // They only say how to draw the letters around them.
        if matches!(letter as u32, 0x200b..=0x200f | 0xfe00..=0xfe0f) {
            continue;
        }
        let glyph = face.glyph(letter);
        let (advance, closer) = face.advance(before, glyph);
        if let Some(last) = glyphs.last_mut() {
            last.advance += closer;
        }
        glyphs.push(Shaped {
            glyph,
            index,
            advance,
            x: 0,
            y: 0,
        });
        before = glyph;
    }
    if is_backwards {
        glyphs.reverse();
    }
    glyphs
}

/// How far a face is from what is wanted, by the rules of CSS for upright text.
fn away(face: &Face, wanted: u16) -> (u16, bool, u16) {
    let weight = face.weight;
    let away = match (wanted, weight) {
        _ if weight == wanted => 0,
        (..=500, 500) => 1,
        (..=500, _) if weight < wanted => 10 + wanted - weight,
        (501.., _) if weight > wanted => weight - wanted,
        _ => 1000 + weight.abs_diff(wanted),
    };
    (face.width.abs_diff(100), face.is_italic, away)
}
