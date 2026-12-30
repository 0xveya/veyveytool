use super::*;

fn unplaced<'a>(glyphs: &'a [u16], clusters: &'a [u16], starts: &'a [usize]) -> Unplaced<'a> {
    const ADVANCES: &[f32] = &[5., 6., 7.];
    const OFFSETS: &[Offset] = &[Offset { along: 0., up: 0. }; 3];
    Unplaced {
        font: 0,
        x: 0.,
        goes_left: false,
        glyphs,
        advances: &ADVANCES[..glyphs.len()],
        offsets: &OFFSETS[..glyphs.len()],
        clusters,
        starts,
    }
}

fn places(drawn: &Drawn) -> Vec<(u16, f32, usize)> {
    let glyphs = drawn.glyphs.iter();
    glyphs
        .map(|glyph| (glyph.id, glyph.x, glyph.index))
        .collect()
}

#[test]
fn glyphs_know_the_text_of_their_cluster() {
    // Two letters in one glyph, then one letter of three bytes in two.
    let drawn = unplaced(&[10, 20, 30], &[0, 0, 1], &[0, 1, 2]).place();
    assert_eq!(places(&drawn), [(10, 0., 0), (20, 5., 2), (30, 11., 2)]);
    assert_eq!((drawn.left, drawn.right), (0., 18.));
}

#[test]
fn text_to_the_left_ends_up_from_left_to_right() {
    let drawn = Unplaced {
        x: 18.,
        goes_left: true,
        ..unplaced(&[10, 20, 30], &[0, 1, 2], &[0, 2, 4])
    }
    .place();
    assert_eq!(places(&drawn), [(30, 0., 4), (20, 7., 2), (10, 13., 0)]);
    assert_eq!((drawn.left, drawn.right), (0., 18.));
}

#[test]
fn letters_have_a_place_and_a_picture() {
    let mut fonts = Fonts::new();
    let text = "Bring these along?";
    let line = fonts.shape(text, 22., 600.);
    assert!((100. ..350.).contains(&line.width), "{}", line.width);
    assert!(line.ascent > 10. && line.descent > 0.);
    let indices: Vec<_> = line.glyphs.iter().map(|glyph| glyph.index).collect();
    assert_eq!(indices, (0..text.len()).collect::<Vec<_>>());
    let first = line.glyphs[0];
    let mask = fonts.mask(first.font, first.id, 44., 0.25);
    assert!(mask.width > 0 && mask.height() > 10);
    assert_eq!(mask.covered.len(), mask.width * mask.height());
    assert!(mask.covered.contains(&[255; 3]));
}

#[test]
fn a_font_keeps_its_number() {
    let mut fonts = Fonts::new();
    let first = fonts.shape("setup", 14., 400.);
    let other = fonts.shape("setup", 14., 700.);
    let again = fonts.shape("setup", 14., 400.);
    assert_eq!(first, again);
    assert!(other.width != first.width);
}

#[test]
fn hebrew_is_drawn_from_left_to_right() {
    let line = Fonts::new().shape("a שלום b", 16., 400.);
    assert!(line.glyphs.is_sorted_by(|a, b| a.x <= b.x), "{line:?}");
    let indices: Vec<_> = line.glyphs.iter().map(|glyph| glyph.index).collect();
    assert_eq!(indices, [0, 1, 8, 6, 4, 2, 10, 11]);
}

#[test]
fn nothing_breaks_a_line() {
    let mut fonts = Fonts::new();
    let spaces = fonts.shape("a b c", 16., 400.);
    let breaks = fonts.shape("a\u{2028}b\tc", 16., 400.);
    assert_eq!(breaks.width, spaces.width);
    assert_eq!(fonts.shape("", 16., 400.), Line::default());
}

#[test]
fn layers_cover_each_other() {
    let layer = |color, left, covered: &[u8]| {
        let area = Rect {
            left,
            top: -1,
            right: left + covered.len() as i32,
            bottom: 0,
        };
        let covered = covered.to_vec();
        (color, Coverage { area, covered })
    };
    let red = layer([1., 0., 0., 1.], 0, &[255, 255]);
    let blue = layer([0., 0., 1., 1.], 1, &[255, 0]);
    let mask = flattened(&[red, blue], 1.);
    assert_eq!((mask.left, mask.top, mask.width), (0, -1, 3));
    assert_eq!(mask.colors, [[255, 0, 0, 255], [0, 0, 255, 255], [0; 4]]);
}
