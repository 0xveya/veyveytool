//! The installed fonts, from fontconfig's cache.
use fontconfig::{
    FC_FAMILY, FC_FILE, FC_INDEX, FC_POSTSCRIPT_NAME, FC_SLANT, FC_SPACING, FC_WEIGHT, FC_WIDTH,
    Fontconfig, ObjectSet, Pattern,
};
use scanning::{FaceInfo, ID, Language, Source, Stretch, Style, Weight};
use std::{collections::HashSet, path::PathBuf};

/// The formats fontdb reads.
const EXTENSIONS: [&str; 4] = ["ttf", "ttc", "otf", "otc"];

/// Every installed face and whether its font is variable, or `None` if
/// fontconfig doesn't work or knows none.
pub fn faces() -> Option<Vec<(FaceInfo, bool)>> {
    let fontconfig = Fontconfig::new()?;
    let mut wanted = ObjectSet::new(&fontconfig).ok()?;
    for name in [
        FC_FAMILY,
        FC_FILE,
        FC_INDEX,
        FC_POSTSCRIPT_NAME,
        FC_SLANT,
        FC_SPACING,
        FC_WEIGHT,
        FC_WIDTH,
    ] {
        wanted.add(name).ok()?;
    }
    let every = Pattern::new(&fontconfig).ok()?;
    let fonts = fontconfig::list_fonts(&every, Some(&wanted)).ok()?;
    let mut seen = HashSet::new();
    let faces: Vec<_> = (fonts.iter())
        .filter_map(|font| face(&font))
        .filter(|(face, _)| match &face.source {
            Source::File(path) => seen.insert((path.clone(), face.index)),
            _ => true,
        })
        .collect();
    (!faces.is_empty()).then_some(faces)
}

fn face(font: &Pattern) -> Option<(FaceInfo, bool)> {
    let path = PathBuf::from(font.get_string(FC_FILE).ok()?);
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !EXTENSIONS.contains(&extension.as_str()) {
        return None;
    }
    let family = font.get_string(FC_FAMILY).ok()?.to_owned();
    // A variable font has one weight or width per instance and a range for the
    // font itself, which isn't an integer: that one counts as regular.
    let number = |name, default| font.get_int(name).unwrap_or(default);
    let (index, is_variable) = face_index(number(FC_INDEX, 0))?;
    let face = FaceInfo {
        id: ID::dummy(),
        index,
        source: Source::File(path),
        // fontconfig puts the English name first.
        families: vec![(family, Language::English_UnitedStates)],
        post_script_name: font
            .get_string(FC_POSTSCRIPT_NAME)
            .unwrap_or_default()
            .to_owned(),
        // Going by its name, fontconfig calls a font oblique that says of itself
        // that it's italic. Text only ever asks for italic.
        style: match number(FC_SLANT, 0) {
            0 => Style::Normal,
            _ => Style::Italic,
        },
        weight: Weight(open_type_weight(number(FC_WEIGHT, 80))),
        stretch: stretch(number(FC_WIDTH, 100)),
        monospaced: number(FC_SPACING, 0) == 100,
    };
    Some((face, is_variable))
}

/// The place in the file of a face, and whether its font is variable. The upper
/// half of `index` is `0x8000` for a variable font, or the number of one of its
/// instances, which fontdb doesn't list.
fn face_index(index: i32) -> Option<(u32, bool)> {
    let index = index.cast_unsigned();
    match index >> 16 {
        0 => Some((index, false)),
        0x8000 => Some((index & 0xffff, true)),
        _ => None,
    }
}

/// fontconfig's weights go from 0 to 215 with regular at 80.
fn open_type_weight(weight: i32) -> u16 {
    const WEIGHTS: [(i32, u16); 12] = [
        (0, 100),
        (40, 200),
        (50, 300),
        (55, 350),
        (75, 380),
        (80, 400),
        (100, 500),
        (180, 600),
        (200, 700),
        (205, 800),
        (210, 900),
        (215, 1000),
    ];
    let nearest = WEIGHTS
        .iter()
        .min_by_key(|(known, _)| known.abs_diff(weight));
    nearest.map_or(400, |(_, weight)| *weight)
}

/// fontconfig's widths are in percent.
fn stretch(width: i32) -> Stretch {
    match width {
        ..57 => Stretch::UltraCondensed,
        57..70 => Stretch::ExtraCondensed,
        70..82 => Stretch::Condensed,
        82..94 => Stretch::SemiCondensed,
        94..107 => Stretch::Normal,
        107..120 => Stretch::SemiExpanded,
        120..138 => Stretch::Expanded,
        138..176 => Stretch::ExtraExpanded,
        176.. => Stretch::UltraExpanded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn instances_of_a_variable_font_are_left_out() {
        assert_eq!(face_index(0), Some((0, false)));
        assert_eq!(face_index(3), Some((3, false)), "of a collection");
        assert_eq!(
            face_index(i32::MIN | 2),
            Some((2, true)),
            "the variable font"
        );
        assert_eq!(face_index(0x0004_0002), None, "its fourth instance");
    }

    #[test]
    fn weights_and_widths_are_translated() {
        assert_eq!(
            [0, 80, 180, 200, 210].map(open_type_weight),
            [100, 400, 600, 700, 900]
        );
        assert_eq!(open_type_weight(199), 700, "between two");
        assert_eq!(stretch(100), Stretch::Normal);
        assert_eq!(stretch(75), Stretch::Condensed);
        assert_eq!(stretch(200), Stretch::UltraExpanded);
    }

    /// On this computer: fontconfig and the files say the same.
    #[test]
    fn the_cache_agrees_with_the_files() {
        let ci = cfg!(target_os = "linux") && std::env::var_os("CI").is_some();
        let Some(known) = faces() else {
            assert!(!ci, "CI has fonts, but the cache wasn't read");
            return;
        };
        let mut scan = scanning::Database::new();
        scan.load_system_fonts();
        let key = |face: &FaceInfo| match &face.source {
            Source::File(path) => (path.clone(), face.index),
            _ => unreachable!("system fonts are files"),
        };
        let scanned: HashMap<_, _> = scan.faces().map(|face| (key(face), face)).collect();
        let mut compared = 0;
        let mut different = Vec::new();
        for (face, _) in &known {
            let Some(file) = scanned.get(&key(face)) else {
                continue;
            };
            compared += 1;
            let has_family = file
                .families
                .iter()
                .any(|(name, _)| *name == face.families[0].0);
            let is_slanted = |face: &FaceInfo| face.style != Style::Normal;
            if !has_family
                || is_slanted(file) != is_slanted(face)
                || file.weight.0.abs_diff(face.weight.0) > 50
            {
                different.push((face, *file));
            }
        }
        eprintln!(
            "{} known, {} scanned, {compared} in both",
            known.len(),
            scanned.len()
        );
        // CI has a few fonts, so that it doesn't compare nothing.
        assert!(!ci || compared > 0, "They name none of the same files");
        assert!(
            different.len() * 50 <= compared,
            "{} of {compared} differ, such as {:#?}",
            different.len(),
            &different[..different.len().min(3)]
        );
    }
}
