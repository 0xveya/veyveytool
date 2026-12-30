//! Fonts on Linux: fontconfig says which there are, harfrust puts the glyphs of
//! a word together and FreeType draws them. fontconfig needs FreeType itself,
//! so it is there wherever fontconfig is.
mod coverage;
mod fontconfig;
mod freetype;

use crate::{Glyph, Letters, Line};
use coverage::Coverage;
use fontconfig::{Face, Installed};
use freetype::FreeType;
use harfrust::{Direction, FontRef, ShapePlan, Shaper, ShaperData, UnicodeBuffer};
use unicode_linebreak::linebreaks;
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
    shaper: Shaper<'static>,
    /// How to shape text of a script, once worked out.
    plans: Vec<(harfrust::Script, Direction, ShapePlan)>,
    file: Face,
}

pub struct Fonts {
    installed: Installed,
    freetype: FreeType,
    open: Vec<Font>,
    /// Which font a weight has.
    weights: Vec<(f32, u16)>,
    /// Which font has what the first one doesn't, or none.
    others: Vec<(char, Option<u16>)>,
}

impl Letters for Fonts {
    fn new() -> Self {
        Self {
            installed: Installed::new(),
            freetype: FreeType::new(),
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
        let mut words = Vec::new();
        let mut start = 0;
        for (end, _) in linebreaks(text) {
            if end < text.len() && self.is_ligature(font, text, end) {
                continue;
            }
            let word = text[start..end].trim_end();
            if !word.is_empty() {
                words.push(start..start + word.len());
            }
            // Every space is a word of its own.
            let spaces = text[start + word.len()..end].char_indices();
            words.extend(spaces.map(|(at, space)| {
                let at = start + word.len() + at;
                at..at + space.len_utf8()
            }));
            start = end;
        }
        // Words that read from right to left stand in that order too.
        let is_backwards = |word: &str| word.chars().any(reads_left);
        let mut rest = &words[..];
        while let Some(first) = rest.first() {
            if !is_backwards(&text[first.clone()]) {
                self.word(&mut line, font, text, first.clone(), size);
                rest = &rest[1..];
                continue;
            }
            let last = (rest.iter())
                .take_while(|word| {
                    is_backwards(&text[(*word).clone()]) || text[(*word).clone()].trim().is_empty()
                })
                .count();
            let run = &rest[..last];
            let spaces = (run.iter().rev())
                .take_while(|word| text[(*word).clone()].trim().is_empty())
                .count();
            let (run, after) = rest.split_at(last - spaces);
            for word in run.iter().rev() {
                self.word(&mut line, font, text, word.clone(), size);
            }
            rest = after;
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
        let (left, top) = ((left + right - 0.3).floor(), top.floor());
        let width = ((end + right + 0.3).ceil() - left) as usize;
        let height = (bottom.ceil() - top) as usize;
        let mut covered = vec![[0; 3]; width * height];
        for (part, shift) in PARTS.iter().enumerate() {
            let mut coverage = Coverage::new(width, height);
            let at = |(x, y): (f32, f32)| (x + right + shift - left, y - top);
            for (from, to) in &lines {
                coverage.line(at(*from), at(*to));
            }
            for (pixel, value) in covered.iter_mut().zip(coverage.values()) {
                pixel[part] = value;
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
    fn open(&mut self, face: &Face) -> Option<u16> {
        if let Some(index) = self.open.iter().position(|font| font.file == *face) {
            return Some(index as u16);
        }
        // Text is drawn until the program ends.
        let data: &'static [u8] = std::fs::read(&face.file).ok()?.leak();
        let font = FontRef::from_index(data, face.index).ok()?;
        let shared: &'static ShaperData = Box::leak(Box::new(ShaperData::new(&font)));
        let index = self.open.len() as u16;
        self.open.push(Font {
            face: self.freetype.open(data, face.index)?,
            shaper: shared.shaper(&font).build(),
            plans: Vec::new(),
            file: face.clone(),
        });
        Some(index)
    }

    /// The font for text of this weight, or `None` without any font.
    fn of_weight(&mut self, weight: f32) -> Option<u16> {
        if let Some((_, font)) = self.weights.iter().find(|(known, _)| *known == weight) {
            return Some(*font);
        }
        let mut found = None;
        for (place, family) in FAMILIES.iter().enumerate() {
            let weight = if place == 0 { weight } else { 400. };
            let mut faces = self.installed.family(family);
            faces.sort_by_key(|face| {
                let away = (i32::from(face.weight) - weight as i32).abs();
                away + if face.is_italic { 1000 } else { 0 }
            });
            found = faces.iter().find_map(|face| {
                let font = self.open(face)?;
                self.open[usize::from(font)].face.has('m').then_some(font)
            });
            if found.is_some() {
                break;
            }
        }
        let font = found.or_else(|| self.with('m'))?;
        self.weights.push((weight, font));
        Some(font)
    }

    /// The first font of the system that has `letter`.
    fn with(&mut self, letter: char) -> Option<u16> {
        if let Some((_, font)) = self.others.iter().find(|(known, _)| *known == letter) {
            return *font;
        }
        let faces = self.installed.with(letter);
        let font = faces.iter().find_map(|face| {
            let font = self.open(face)?;
            self.open[usize::from(font)]
                .face
                .has(letter)
                .then_some(font)
        });
        self.others.push((letter, font));
        font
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
        let mut both = Line::default();
        let signs = String::from_iter([before, after]);
        self.run(&mut both, font, &signs, 0, 1.);
        let face = &self.open[usize::from(font)].face;
        let plain = [before, after].map(|sign| face.glyph(sign));
        both.glyphs.iter().map(|glyph| glyph.id).ne(plain)
    }

    /// Splits a word where another font has to help out.
    fn word(
        &mut self,
        line: &mut Line,
        font: u16,
        text: &str,
        range: std::ops::Range<usize>,
        size: f32,
    ) {
        let mut runs: Vec<(u16, usize)> = Vec::new();
        for (at, letter) in text[range.clone()].char_indices() {
            let known = self.open[usize::from(font)].face.has(letter);
            // Marks and joiners belong to the letter before them.
            let joins = matches!(letter as u32, 0x300..=0x36f | 0x200d | 0xfe00..=0xfe0f | 0x1f3fb..=0x1f3ff);
            let of = match runs.last() {
                Some((last, _)) if joins => *last,
                _ if known || letter.is_control() => font,
                _ => self.with(letter).unwrap_or(font),
            };
            if runs.last().is_none_or(|(last, _)| *last != of) {
                runs.push((of, range.start + at));
            }
        }
        for (place, (font, start)) in runs.iter().enumerate() {
            let end = runs.get(place + 1).map_or(range.end, |(_, start)| *start);
            self.run(line, *font, &text[..end], *start, size);
        }
    }

    /// Adds `text[start..]` in one font to the line.
    fn run(&mut self, line: &mut Line, font: u16, text: &str, start: usize, size: f32) {
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(&text[start..].replace('\t', " "));
        buffer.guess_segment_properties();
        let index = usize::from(font);
        let font_ = &mut self.open[index];
        let (script, direction) = (buffer.script(), buffer.direction());
        let is_it = |plan: &(_, _, _)| (plan.0, plan.1) == (script, direction);
        let plan = match font_.plans.iter().position(is_it) {
            Some(known) => known,
            None => {
                let shaper = &font_.shaper;
                let plan = ShapePlan::new(shaper, direction, Some(script), None, &[]);
                font_.plans.push((script, direction, plan));
                font_.plans.len() - 1
            }
        };
        let shaped = font_
            .shaper
            .shape_with_plan(&font_.plans[plan].2, buffer, &[]);
        let metrics = font_.face.metrics();
        let per_unit = 1. / metrics.units;
        line.ascent = line.ascent.max(metrics.ascent * per_unit * size);
        line.descent = line.descent.max(metrics.descent * per_unit * size);
        for (info, at) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let length = |units: i32| units as f32 * per_unit * size;
            line.glyphs.push(Glyph {
                index: start + info.cluster as usize,
                font,
                id: info.glyph_id as u16,
                x: line.width + length(at.x_offset),
                y: length(at.y_offset),
            });
            line.width += length(at.x_advance);
        }
    }
}

/// Letters of Hebrew, Arabic and their relatives.
fn reads_left(letter: char) -> bool {
    matches!(letter as u32, 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x10800..=0x10fff | 0x1e800..=0x1efff)
}
