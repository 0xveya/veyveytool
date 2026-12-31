use std::ops::Range;
use std::sync::Arc;

use crate::{DecoderScratch, Error, PixelLayout, Stream};

fn ivf_frames(data: &[u8]) -> Vec<Range<usize>> {
    assert!(data.len() >= 32 && &data[..4] == b"DKIF");
    let mut out = Vec::new();
    let mut pos = 32;
    while pos + 12 <= data.len() {
        let len = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 12;
        assert!(pos + len <= data.len());
        if len > 0 {
            out.push(pos..pos + len);
        }
        pos += len;
    }
    out
}

fn fnv1a_plane(hash: &mut u64, data: &[u8], stride: usize, w: usize, h: usize) {
    for y in 0..h {
        for &b in &data[y * stride..y * stride + w] {
            *hash ^= u64::from(b);
            *hash = hash.wrapping_mul(0x100000001b3);
        }
    }
}

fn decode_ivf_hash(data: &[u8]) -> (usize, u64) {
    let frames = ivf_frames(data);
    let arc: Arc<[u8]> = Arc::from(data);
    let mut scratch = DecoderScratch::new();
    let mut stream = Stream::new(u32::MAX);
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut count = 0usize;
    for range in frames {
        match stream.decode(&mut scratch, arc.clone(), range) {
            Ok(pic) => {
                let w = pic.width() as usize;
                let h = pic.height() as usize;
                let (ss_x, ss_y, planes) = match pic.pixel_layout() {
                    PixelLayout::I400 => (0, 0, 1),
                    PixelLayout::I420 => (1, 1, 3),
                    PixelLayout::I422 => (1, 0, 3),
                    PixelLayout::I444 => (0, 0, 3),
                };
                for pl in 0..planes {
                    let pw = if pl == 0 { w } else { (w + ss_x) >> ss_x };
                    let ph = if pl == 0 { h } else { (h + ss_y) >> ss_y };
                    let plane = pic.plane(pl);
                    fnv1a_plane(&mut hash, &plane, pic.stride_of(pl), pw, ph);
                }
                count += 1;
            }
            Err(Error::TryAgain) => {}
            Err(e) => panic!("unexpected decode error: {e}"),
        }
    }
    (count, hash)
}

#[test]
fn reference_vectors_match_rav1d_hashes() {
    // Reference hashes verified bit-for-bit against rav1d 1.1.1 (rev 570ea3b).
    let vectors: &[(&str, &[u8], usize, u64)] = &[
        (
            "odd-51x39-yuv420p",
            include_bytes!("../tests/vectors/odd-51x39-yuv420p.ivf"),
            3,
            0x997f2d945fe9451e,
        ),
        (
            "odd-51x39-yuv422p",
            include_bytes!("../tests/vectors/odd-51x39-yuv422p.ivf"),
            3,
            0xbd13f303cc57016b,
        ),
        (
            "odd-51x39-yuv444p",
            include_bytes!("../tests/vectors/odd-51x39-yuv444p.ivf"),
            3,
            0x3e8eec28c9626e77,
        ),
        (
            "mono-1x1",
            include_bytes!("../tests/vectors/mono-1x1.ivf"),
            2,
            0x5a722d310497deaf,
        ),
        (
            "odd-7x9",
            include_bytes!("../tests/vectors/odd-7x9.ivf"),
            2,
            0xf6c7e0b41771b00c,
        ),
        (
            "odd-65x63",
            include_bytes!("../tests/vectors/odd-65x63.ivf"),
            2,
            0x0997efe309f546be,
        ),
        (
            "filmgrain-35x29",
            include_bytes!("../tests/vectors/filmgrain-35x29.ivf"),
            2,
            0x945fdf6a13c2b4fd,
        ),
        (
            "screen-palette-intrabc",
            include_bytes!("../tests/vectors/screen-palette-intrabc.ivf"),
            2,
            0x1f5b9e0c0af79abb,
        ),
        (
            "superres-64x48",
            include_bytes!("../tests/vectors/superres-64x48.ivf"),
            2,
            0xfafaac941f30e708,
        ),
        (
            "scaled-ref-64x48",
            include_bytes!("../tests/vectors/scaled-ref-64x48.ivf"),
            4,
            0xe9f7894b1468a484,
        ),
    ];

    for &(name, bytes, expected_frames, expected_hash) in vectors {
        let (frames, hash) = decode_ivf_hash(bytes);
        assert_eq!(frames, expected_frames, "{name}: frame count mismatch");
        assert_eq!(
            hash, expected_hash,
            "{name}: pixel hash mismatch (got {hash:016x}, expected {expected_hash:016x})"
        );
    }
}

#[test]
fn ten_bit_stream_is_rejected_with_clear_error() {
    let data = include_bytes!("../tests/vectors/tenbit-16x16.ivf");
    let frames = ivf_frames(data);
    let arc: Arc<[u8]> = Arc::from(data.as_slice());
    let mut scratch = DecoderScratch::new();
    let mut stream = Stream::new(u32::MAX);
    let err = stream
        .decode(&mut scratch, arc, frames[0].clone())
        .unwrap_err();
    assert_eq!(err, Error::UnsupportedBitDepth);
}

#[test]
fn each_side_has_a_limit() {
    let data = include_bytes!("../tests/vectors/odd-65x63.ivf");
    let frames = ivf_frames(data);
    let arc: Arc<[u8]> = Arc::from(data.as_slice());
    let mut scratch = DecoderScratch::new();
    let mut decode = |side| Stream::new(side).decode(&mut scratch, arc.clone(), frames[0].clone());
    assert_eq!(decode(64).unwrap_err(), Error::OutOfRange);
    assert_eq!(decode(65).unwrap().width(), 65);
}

#[test]
fn a_packet_has_few_frames_that_are_not_shown() {
    let data = include_bytes!("../tests/vectors/hidden-64x48.ivf");
    let [first, second] = &ivf_frames(data)[..] else {
        panic!("two packets");
    };
    // A delimiter, four frames that aren't shown and one that is.
    let packet = &data[second.clone()];
    let hidden = 2..2 + 2 + 1 + 159;
    assert_eq!((packet[2] >> 3) & 15, 6);
    let decode = |more: usize| {
        let mut scratch = DecoderScratch::new();
        let mut stream = Stream::new(64);
        let start: Arc<[u8]> = Arc::from(&data[first.clone()]);
        let len = start.len();
        stream.decode(&mut scratch, start, 0..len).unwrap();
        let mut packet = packet.to_vec();
        let copies = packet[hidden.clone()].repeat(more);
        packet.splice(2..2, copies);
        let len = packet.len();
        stream.decode(&mut scratch, Arc::from(packet), 0..len)
    };
    assert_eq!(decode(4).unwrap().width(), 64);
    assert_eq!(decode(5).unwrap_err(), Error::OutOfRange);
}

#[test]
fn references_take_no_more_than_was_said() {
    for data in [
        include_bytes!("../tests/vectors/odd-51x39-yuv420p.ivf").as_slice(),
        include_bytes!("../tests/vectors/odd-51x39-yuv444p.ivf"),
        include_bytes!("../tests/vectors/odd-65x63.ivf"),
        include_bytes!("../tests/vectors/screen-palette-intrabc.ivf"),
        include_bytes!("../tests/vectors/hidden-64x48.ivf"),
        include_bytes!("../tests/vectors/mono-1x1.ivf"),
    ] {
        let mut scratch = DecoderScratch::new();
        let mut stream = Stream::new(1024);
        let file: Arc<[u8]> = Arc::from(data);
        let mut most = None;
        for range in ivf_frames(data) {
            let picture = stream.decode(&mut scratch, file.clone(), range).unwrap();
            if most.is_none() {
                stream.fit(&picture);
                most = Some(stream.most_bytes());
            }
            let now: usize = stream.state.refs.iter().map(|kept| kept.bytes()).sum();
            assert!(now <= most.unwrap(), "{now} of {most:?}");
        }
    }
}

#[test]
fn truncated_and_bitflipped_packets_never_panic() {
    let vectors: &[&[u8]] = &[
        include_bytes!("../tests/vectors/odd-51x39-yuv420p.ivf"),
        include_bytes!("../tests/vectors/filmgrain-35x29.ivf"),
        include_bytes!("../tests/vectors/screen-palette-intrabc.ivf"),
        include_bytes!("../tests/vectors/superres-64x48.ivf"),
        include_bytes!("../tests/vectors/scaled-ref-64x48.ivf"),
    ];
    let mut scratch = DecoderScratch::new();
    for data in vectors {
        let frames = ivf_frames(data);
        let first = &data[frames[0].clone()];
        // Every prefix truncation of frame 0.
        for len in 0..first.len() {
            let mut stream = Stream::new(512);
            let arc: Arc<[u8]> = Arc::from(&first[..len]);
            let _ = stream.decode(&mut scratch, arc, 0..len);
        }
        // Single-byte mutations across frame 0.
        let mut buf = first.to_vec();
        for i in 0..first.len() {
            for mask in [0x01u8, 0x80, 0xff] {
                buf[i] = first[i] ^ mask;
                let mut stream = Stream::new(512);
                let arc: Arc<[u8]> = Arc::from(buf.as_slice());
                let _ = stream.decode(&mut scratch, arc, 0..buf.len());
            }
            buf[i] = first[i];
        }
    }
}

#[test]
fn sb128_narrow_rectangular_frame_does_not_panic() {
    // Regression from fuzzing: 233x4 frame with `sb128 = 1` where a 128x128
    // superblock chooses `PARTITION_H` (128x64), requiring `min_axis >= 64`.
    const PACKET: &[u8] = &[
        0x12, 0x00, 0x0a, 0x0a, 0x00, 0x00, 0x00, 0x03, 0xa7, 0x40, 0xda, 0xf9, 0x80, 0x40, 0x32,
        0x36, 0x10, 0x00, 0xb7, 0x80, 0x00, 0x02, 0x40, 0x00, 0x00, 0xb1, 0x4b, 0x7b, 0xb5, 0x2f,
        0x24, 0x4c, 0x6a, 0x2a, 0x41, 0x9f, 0xd5, 0xab, 0x59, 0x4b, 0x5f, 0xd0, 0xf7, 0xa4, 0x9c,
        0xf4, 0x75, 0xd0, 0x4d, 0x7b, 0xf8, 0x6f, 0x0f, 0xd8, 0x9a, 0x0d, 0x23, 0x32, 0xa7, 0x01,
        0xb2, 0x8a, 0x30, 0x9d, 0x30, 0xd9, 0x4d, 0xaf, 0xfe, 0xc0,
    ];
    let mut scratch = DecoderScratch::new();
    let mut stream = Stream::new(1024);
    let arc: Arc<[u8]> = Arc::from(PACKET);
    let _ = stream.decode(&mut scratch, arc, 0..PACKET.len());
}

#[test]
fn partial_frame_does_not_poison_following_frame_tiles() {
    // Regression from stateful fuzzing: feeding a truncated/damaged packet
    // followed by a valid frame on the same `Stream` must clear pending
    // `state.tiles` instead of overflowing `f.a[t.a]`.
    let data = include_bytes!("../tests/vectors/odd-51x39-yuv420p.ivf");
    let frames = ivf_frames(data);
    let valid = &data[frames[0].clone()];
    let mut scratch = DecoderScratch::new();
    let mut stream = Stream::new(1024);
    for cut in 1..valid.len().min(64) {
        let bad: Arc<[u8]> = Arc::from(&valid[..cut]);
        let _ = stream.decode(&mut scratch, bad, 0..cut);
        let good: Arc<[u8]> = Arc::from(valid);
        let pic = stream.decode(&mut scratch, good, 0..valid.len()).unwrap();
        assert_eq!((pic.width(), pic.height()), (51, 39));
    }
}

#[test]
fn stream_and_picture_are_send() {
    fn assert_send<T: Send>() {}
    assert_send::<Stream>();
    assert_send::<crate::Picture>();
}
