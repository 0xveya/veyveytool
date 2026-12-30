use super::{CLASSES, Class, RUNS, line_breaks};
use icu_properties::props::{
    EastAsianWidth as Width, ExtendedPictographic, GeneralCategory as Category, LineBreak,
};
use icu_properties::{CodePointMapData, CodePointSetData};
use icu_segmenter::LineSegmenter;

/// The class of a letter by ICU's data.
fn byte(letter: u32) -> u8 {
    let class = CodePointMapData::<LineBreak>::new().get32(letter);
    let category = CodePointMapData::<Category>::new().get32(letter);
    let is_emoji = CodePointSetData::new::<ExtendedPictographic>().contains32(letter);
    let is_unknown = category == Category::Unassigned;
    let is_mark = matches!(category, Category::NonspacingMark | Category::SpacingMark);
    let width = CodePointMapData::<Width>::new().get32(letter);
    let is_wide = matches!(width, Width::Fullwidth | Width::Halfwidth | Width::Wide);
    let class = match class {
        LineBreak::BreakBoth => Class::B2,
        LineBreak::BreakAfter => Class::Ba,
        LineBreak::BreakBefore => Class::Bb,
        LineBreak::MandatoryBreak | LineBreak::NextLine => Class::Bk,
        LineBreak::ContingentBreak => Class::Cb,
        LineBreak::ClosePunctuation => Class::Cl,
        LineBreak::CombiningMark => Class::Cm,
        LineBreak::ComplexContext if is_mark => Class::Cm,
        LineBreak::CloseParenthesis => Class::Cp,
        LineBreak::CarriageReturn => Class::Cr,
        LineBreak::EBase => Class::Eb,
        LineBreak::EModifier => Class::Em,
        LineBreak::Ideographic | LineBreak::Unknown if is_emoji && is_unknown => Class::En,
        LineBreak::Exclamation => Class::Ex,
        LineBreak::Glue => Class::Gl,
        LineBreak::H2 => Class::H2,
        LineBreak::H3 => Class::H3,
        LineBreak::UnambiguousHyphen => Class::Hh,
        LineBreak::Hyphen => Class::Hy,
        LineBreak::HebrewLetter => Class::Hl,
        LineBreak::Ideographic => Class::Id,
        LineBreak::Inseparable => Class::In,
        LineBreak::InfixNumeric => Class::Is,
        LineBreak::JL => Class::Jl,
        LineBreak::JT => Class::Jt,
        LineBreak::JV => Class::Jv,
        LineBreak::LineFeed => Class::Lf,
        LineBreak::Nonstarter | LineBreak::ConditionalJapaneseStarter => Class::Ns,
        LineBreak::Numeric => Class::Nu,
        LineBreak::OpenPunctuation if is_wide => Class::Ow,
        LineBreak::OpenPunctuation => Class::Op,
        LineBreak::PostfixNumeric => Class::Po,
        LineBreak::PrefixNumeric => Class::Pr,
        LineBreak::Quotation if category == Category::InitialPunctuation => Class::Qi,
        LineBreak::Quotation if category == Category::FinalPunctuation => Class::Qf,
        LineBreak::Quotation => Class::Qu,
        LineBreak::RegionalIndicator => Class::Ri,
        LineBreak::Space => Class::Sp,
        LineBreak::BreakSymbols => Class::Sy,
        LineBreak::WordJoiner => Class::Wj,
        LineBreak::ZWSpace => Class::Zw,
        LineBreak::ZWJ => Class::Zj,
        _ => Class::Al,
    };
    class as u8
}

/// `UPDATE=1 cargo test -p veyveytool-line-breaks` writes the file anew.
#[test]
fn classes_are_those_of_icu() {
    let mut runs: Vec<(u32, u8)> = Vec::new();
    for letter in 0..0x11_0000 {
        let byte = byte(letter);
        match runs.last_mut() {
            Some((length, last)) if *last == byte => *length += 1,
            _ => runs.push((1, byte)),
        }
    }
    while runs
        .last()
        .is_some_and(|(_, last)| *last == Class::Al as u8)
    {
        runs.pop();
    }
    let mut packed = Vec::new();
    for (mut length, byte) in runs {
        while length > 0x7f {
            packed.push(length as u8 | 0x80);
            length >>= 7;
        }
        packed.extend([length as u8, byte]);
    }
    if std::env::var_os("UPDATE").is_some() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/src/classes.bin");
        std::fs::write(file, packed).unwrap();
    } else {
        assert!(packed == RUNS, "classes.bin is out of date");
    }
}

#[test]
fn classes_have_their_numbers() {
    for (number, class) in CLASSES.iter().enumerate() {
        assert_eq!(*class as usize, number);
    }
}

fn compare(text: &str) {
    let icu = LineSegmenter::new_for_non_complex_scripts(Default::default());
    let theirs: Vec<_> = icu.segment_str(text).filter(|at| *at > 0).collect();
    let own: Vec<_> = line_breaks(text).collect();
    assert_eq!(own, theirs, "{text:?} {text}");
}

/// Texts of letters that have every class, in all orders of three and in many
/// longer ones.
#[test]
fn lines_break_where_icu_breaks_them() {
    // Two of each: wide and not.
    const LETTERS: &str = "a—-\u{2010}´\u{b}\u{fffc}}」\u{301}\u{3099})\r☝👆🏽\u{1fafb}!！\u{a0}가각\
        אア中…,ᄀᆨᅡ\nっ・1(（%￠$￥\"«“»”🇩 /\u{2060}\u{200b}\u{200d}é";
    let letters: Vec<char> = LETTERS.chars().collect();
    let mut text = String::new();
    for a in &letters {
        for b in &letters {
            for c in &letters {
                text.clear();
                text.extend([a, b, c]);
                compare(&text);
            }
        }
    }
    let mut dice = 1u64;
    for _ in 0..60_000 {
        text.clear();
        for _ in 0..8 {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            text.push(letters[(dice >> 33) as usize % letters.len()]);
        }
        compare(&text);
    }
}

#[test]
fn texts_break_where_people_expect_it() {
    let parts = |text: &'static str| {
        let mut start = 0;
        let parts = line_breaks(text).map(move |end| {
            let part = &text[start..end];
            start = end;
            part
        });
        parts.collect::<Vec<_>>()
    };
    assert_eq!(parts(""), [""; 0]);
    assert_eq!(parts("one two-three"), ["one ", "two-", "three"]);
    assert_eq!(parts("home/me/a.sl2"), ["home/", "me/", "a.sl2"]);
    assert_eq!(parts("Set $1,000 (50%)"), ["Set ", "$1,000 ", "(50%)"]);
    assert_eq!(parts("黒き剣"), ["黒", "き", "剣"]);
}
