use crate::{Avif, Frame, MAX_BYTES};
use std::time::Duration;

const STILL: &[u8] = include_bytes!("../tests/files/still.avif");
const MOVING: &[u8] = include_bytes!("../tests/files/moving.avif");
const LIMITED: &[u8] = include_bytes!("../tests/files/limited-420.avif");
const RGB: &[u8] = include_bytes!("../tests/files/rgb.avif");
const TEN_BIT: &[u8] = include_bytes!("../tests/files/ten-bit.avif");

/// The pixel at `x` in the middle row, in RGBA.
fn pixel(frame: &Frame, x: u32) -> [u8; 4] {
    let at = (frame.height / 2 * frame.width + x) as usize * 4;
    let [blue, green, red, alpha] = frame.pixels[at..at + 4] else {
        panic!("a pixel has four bytes")
    };
    [red, green, blue, alpha]
}

fn assert_close(found: [u8; 4], wanted: [u8; 4]) {
    let is_close = (found.iter().zip(wanted)).all(|(found, wanted)| found.abs_diff(wanted) <= 4);
    assert!(is_close, "{found:?} instead of {wanted:?}");
}

fn error(file: &[u8]) -> String {
    let error = Avif::read(file).and_then(|avif| avif.check());
    format!("{:#}", error.unwrap_err())
}

#[test]
fn a_still_has_its_colors_and_its_alpha() {
    let avif = Avif::read(STILL).unwrap();
    assert!(!avif.moves());
    let frame = avif.still(100).unwrap();
    assert_eq!((frame.width, frame.height), (24, 16));
    assert_eq!(frame.pixels.len(), 24 * 16 * 4);
    assert_close(pixel(&frame, 5), [200, 100, 50, 255]);
    assert_eq!(pixel(&frame, 18)[3], 0);
    // Looping a still through `Frames` reuses one decoder for color and alpha.
    let mut frames = avif.frames(100).unwrap();
    assert_eq!(frames.next().unwrap(), frame);
    assert_eq!(frames.next().unwrap(), frame);
}

#[test]
fn frames_come_in_order_with_their_times_and_start_over() {
    let avif = Avif::read(MOVING).unwrap();
    assert!(avif.moves());
    let mut frames = avif.frames(16).unwrap();
    let mut next = || frames.next().unwrap();
    let all = [next(), next(), next()];
    let times = all.each_ref().map(|frame| frame.lasts);
    assert_eq!(times, [100, 10, 50].map(Duration::from_millis));
    assert_close(pixel(&all[0], 5), [200, 100, 50, 255]);
    assert_close(pixel(&all[1], 18), [20, 180, 60, 255]);
    assert_eq!(pixel(&all[1], 5)[3], 0);
    assert_close(pixel(&all[2], 5), [30, 60, 220, 255]);
    for frame in all {
        assert_eq!(next(), frame);
    }
}

#[test]
fn next_into_reuses_buffer_and_matches_next() {
    let avif = Avif::read(MOVING).unwrap();
    let mut owned = avif.frames(16).unwrap();
    let mut reused = avif.frames(16).unwrap();
    let mut buf = Vec::new();
    let mut ptr = None;
    for _ in 0..6 {
        let expected = owned.next().unwrap();
        let info = reused.next_into(&mut buf).unwrap();
        assert_eq!(info.width, expected.width);
        assert_eq!(info.height, expected.height);
        assert_eq!(info.lasts, expected.lasts);
        assert_eq!(buf, expected.pixels);
        match ptr {
            None => ptr = Some(buf.as_ptr()),
            Some(first) => assert_eq!(buf.as_ptr(), first, "buffer should not reallocate"),
        }
    }
}

#[test]
fn what_converters_write_has_the_same_colors() {
    for file in [LIMITED, RGB] {
        let frame = Avif::read(file).unwrap().still(16).unwrap();
        assert_close(pixel(&frame, 0), [200, 100, 50, 255]);
        assert_close(pixel(&frame, 23), [200, 100, 50, 255]);
    }
}

#[test]
fn a_smaller_one_mixes_colors_but_not_what_is_invisible() {
    let frame = Avif::read(STILL).unwrap().still(5).unwrap();
    assert_eq!((frame.width, frame.height), (8, 5));
    assert_close(pixel(&frame, 0), [200, 100, 50, 255]);
    // Next to the edge there's still no other color.
    let [red, green, blue, _] = pixel(&frame, 3);
    assert_close([red, green, blue, 255], [200, 100, 50, 255]);
    let frame = Avif::read(STILL).unwrap().still(0).unwrap();
    assert_eq!((frame.width, frame.height), (2, 1));
}

#[test]
fn anything_else_is_refused() {
    assert_eq!(error(b"\x89PNG\r\n\x1a\n"), "It has to be an AVIF picture");
    assert_eq!(error(b""), "It has to be an AVIF picture");
    assert_eq!(error(TEN_BIT), "Only AVIF with 8 bits per color works");
    let mut big = STILL.to_vec();
    big.resize(MAX_BYTES + 1, 0);
    assert_eq!(error(&big), "The picture is too big");
}

/// Reads and decodes a file, whatever comes of it. It mustn't panic.
fn try_out(file: &[u8]) {
    let Ok(avif) = Avif::read(file) else {
        return;
    };
    let _ = avif.check();
    let _ = avif.still(32);
}

#[test]
fn files_that_are_cut_off_are_errors() {
    for file in [STILL, MOVING, LIMITED] {
        for length in 0..file.len() {
            let cut = &file[..length];
            assert!(
                Avif::read(cut).and_then(|avif| avif.check()).is_err(),
                "{length}"
            );
        }
    }
}

#[test]
fn damaged_files_end_nothing_but_themselves() {
    for file in [STILL, MOVING, LIMITED, RGB] {
        let mut damaged = file.to_vec();
        for at in 0..file.len() {
            for change in [0x01, 0x80, 0xff] {
                damaged[at] = file[at] ^ change;
                try_out(&damaged);
            }
            damaged[at] = file[at];
        }
    }
}

#[test]
fn oversized_box_and_sample_counts_are_rejected() {
    // Offsets from the box type to the size or count field.
    for (kind, offset) in [(b"moov", -4), (b"stsz", 12), (b"stco", 8)] {
        let mut file = MOVING.to_vec();
        let at = file.windows(4).position(|bytes| bytes == kind).unwrap();
        let start = at.checked_add_signed(offset).unwrap();
        file[start..start + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(Avif::read(file).is_err());
    }
}
