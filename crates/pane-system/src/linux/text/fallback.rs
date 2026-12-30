//! Which font to take a letter from that the first one doesn't have.
use super::fontconfig::Face;

/// Where scripts begin and end, and the font for each after `Noto Sans`.
const SCRIPTS: [(u32, u32, &str); 32] = [
    (0x530, 0x58f, "Armenian"),
    (0x590, 0x5ff, "Hebrew"),
    (0x600, 0x6ff, "Arabic"),
    (0x700, 0x74f, "Syriac"),
    (0x750, 0x77f, "Arabic"),
    (0x780, 0x7bf, "Thaana"),
    (0x870, 0x8ff, "Arabic"),
    (0x900, 0x97f, "Devanagari"),
    (0x980, 0x9ff, "Bengali"),
    (0xa00, 0xa7f, "Gurmukhi"),
    (0xa80, 0xaff, "Gujarati"),
    (0xb00, 0xb7f, "Oriya"),
    (0xb80, 0xbff, "Tamil"),
    (0xc00, 0xc7f, "Telugu"),
    (0xc80, 0xcff, "Kannada"),
    (0xd00, 0xd7f, "Malayalam"),
    (0xd80, 0xdff, "Sinhala"),
    (0xe00, 0xe7f, "Thai"),
    (0xe80, 0xeff, "Lao"),
    (0x1000, 0x109f, "Myanmar"),
    (0x10a0, 0x10ff, "Georgian"),
    (0x1200, 0x139f, "Ethiopic"),
    (0x13a0, 0x13ff, "Cherokee"),
    (0x1780, 0x17ff, "Khmer"),
    (0x1800, 0x18af, "Mongolian"),
    (0x1c90, 0x1cbf, "Georgian"),
    (0x2d30, 0x2d7f, "Tifinagh"),
    (0xa8e0, 0xa8ff, "Devanagari"),
    (0xfb13, 0xfb17, "Armenian"),
    (0xfb1d, 0xfb4f, "Hebrew"),
    (0xfb50, 0xfdff, "Arabic"),
    (0xfe70, 0xfefe, "Arabic"),
];

/// Those that scripts share, although they are among the letters of one.
const SHARED: [u32; 9] = [
    0x60c, 0x61b, 0x61f, 0x640, 0x964, 0x965, 0x30a0, 0x30fb, 0x30fc,
];

/// The fonts after those for scripts.
const COMMON: [&str; 9] = [
    "Noto Sans",
    "DejaVu Sans",
    "FreeSans",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
    "FreeMono",
    "Noto Sans Symbols",
    "Noto Sans Symbols2",
    "Noto Color Emoji",
];

/// The font for the script of a letter, if there is a special one.
fn family(letter: char) -> Option<String> {
    let letter = letter as u32;
    if SHARED.contains(&letter) {
        return None;
    }
    let name = match letter {
        0xf00..=0xfff => return Some("Noto Serif Tibetan".into()),
        0x2801..=0x28ff => return Some("FreeMono".into()),
        0x1100..=0x11ff | 0x3131..=0x318f | 0xa960..=0xa97f | 0xac00..=0xd7ff => "CJK KR",
        0x3041..=0x30ff | 0x31f0..=0x31ff | 0xff66..=0xff9d => "CJK JP",
        0x2e80..=0x2fdf
        | 0x3005
        | 0x3007
        | 0x3105..=0x312f
        | 0x3400..=0x9fff
        | 0xa000..=0xa4cf
        | 0xf900..=0xfaff
        | 0x20000..=0x3ffff => chinese(),
        _ => {
            let mut scripts = SCRIPTS.iter();
            scripts
                .find(|(start, end, _)| (*start..=*end).contains(&letter))?
                .2
        }
    };
    Some(format!("Noto Sans {name}"))
}

/// The signs of Hong Kong and Taiwan look different from those of China.
fn chinese() -> &'static str {
    let set = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    let language = ["LC_ALL", "LC_CTYPE", "LANG"].into_iter().find_map(set);
    match language.unwrap_or_default().split('.').next() {
        Some("zh_HK") => "CJK HK",
        Some("zh_TW") => "CJK TC",
        _ => "CJK SC",
    }
}

/// Places in `faces` of those that `has` a letter of `word`, the first being the
/// one to take: those for its scripts, then the common ones, then any.
pub fn order(faces: &[Face], word: &str, weight: u16, has: impl Fn(&Face) -> bool) -> Vec<usize> {
    let mut families: Vec<String> = Vec::new();
    for family in word.chars().filter_map(family) {
        if !families.contains(&family) {
            families.push(family);
        }
    }
    families.extend(COMMON.map(str::to_owned));
    let faces = faces.iter().enumerate().filter(|(_, face)| has(face));
    let mut faces: Vec<_> = faces
        .map(|(at, face)| {
            let can_be = |(least, most)| (least..=most).contains(&f32::from(weight));
            let fits = face.weight == weight || face.weights.is_some_and(can_be);
            let place = families.iter().position(|family| *family == face.family);
            let place = place.filter(|_| fits).unwrap_or(families.len());
            // Among those of a kind, fonts for emoji come first.
            let is_plain = !face.name.contains("Emoji");
            let away = (face.weight.abs_diff(weight), face.width.abs_diff(100));
            let own = (face.is_italic, face.weight, face.width);
            (place, is_plain, away, own, at)
        })
        .collect();
    faces.sort_unstable();
    faces.into_iter().map(|(.., at)| at).collect()
}

#[cfg(test)]
mod tests {
    use super::{Face, SCRIPTS, order};

    fn face(family: &str, weight: u16) -> Face {
        Face {
            file: "font.ttf".into(),
            index: 0,
            family: family.into(),
            name: family.replace(' ', ""),
            weight,
            weights: None,
            width: 100,
            is_italic: false,
        }
    }

    #[test]
    fn scripts_have_their_font_and_emoji_come_before_the_rest() {
        let faces = [
            face("Any", 400),
            face("Some Emoji", 400),
            face("DejaVu Sans", 400),
            face("Noto Sans Hebrew", 700),
            face("Noto Sans Hebrew", 400),
        ];
        assert_eq!(order(&faces, "ראש", 400, |_| true), [4, 2, 1, 0, 3]);
        assert_eq!(order(&faces, "★", 400, |_| true)[..2], [2, 1]);
        assert_eq!(order(&faces, "ראש", 400, |face| face.family == "Any"), [0]);
    }

    #[test]
    fn scripts_are_in_order() {
        assert!(SCRIPTS.is_sorted_by_key(|(start, ..)| *start));
        assert!(SCRIPTS.iter().all(|(start, end, _)| start < end));
    }
}
