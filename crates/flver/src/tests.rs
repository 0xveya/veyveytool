mod model;

use super::Flver;

fn header() -> Vec<u8> {
    let mut data = vec![0u8; 0x80];
    data[..6].copy_from_slice(b"FLVER\0");
    data[6..8].copy_from_slice(b"L\0");
    data[8..12].copy_from_slice(&0x2000Cu32.to_le_bytes());
    data
}

#[test]
fn truncated_header_is_an_error() {
    for len in 6..0x80 {
        let data = &header()[..len];
        assert!(Flver::parse(data).is_err(), "{len} bytes");
    }
}

#[test]
fn huge_counts_are_rejected_before_allocating() {
    for field in [0x14, 0x18, 0x1C, 0x20, 0x24, 0x50, 0x54, 0x58] {
        let mut data = header();
        data[field..field + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let Err(error) = Flver::parse(&data) else {
            panic!("{field:#x}: accepted")
        };
        let error = error.to_string();
        assert!(error.contains("past the end"), "{field:#x}: {error}");
    }
}

#[test]
fn placement_drops_a_missing_tangent_and_reads_past_the_stride() {
    use super::place;
    // Position (12) + tangent (4) + UV (4) in a 16-byte vertex: the tangent isn't stored.
    let layout = [(0x02, 0), (0x10, 6), (0x15, 5)];
    let members = place(&layout, 16);
    let uv = members.iter().find(|m| m.semantic == 5).unwrap();
    assert_eq!(uv.offset, 12);
    assert!(members.iter().all(|m| m.semantic != 6));
    // A UV whose read would cross into the next vertex is left out.
    assert!(
        place(&[(0x02, 0), (0x15, 5)], 14)
            .iter()
            .all(|m| m.semantic != 5)
    );
}

/// One mesh referencing one 100-vertex buffer `refs` times.
fn shared_buffer(refs: u32) -> Vec<u8> {
    let mut data = header();
    let put = |data: &mut Vec<u8>, at: usize, value: u32| {
        if data.len() < at + 4 {
            data.resize(at + 4, 0);
        }
        data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    let (mesh, buffer, layout, member, table) = (0x80, 0xB0, 0xD0, 0xE0, 0x100);
    let vertices = table + refs as usize * 4;
    put(&mut data, 0x0C, vertices as u32); // data offset
    put(&mut data, 0x20, 1); // meshes
    put(&mut data, 0x24, 1); // buffers
    put(&mut data, 0x54, 1); // layouts
    put(&mut data, mesh + 0x28, refs);
    put(&mut data, mesh + 0x2C, table as u32);
    put(&mut data, buffer + 8, 12); // stride
    put(&mut data, buffer + 0x0C, 100); // vertices
    put(&mut data, layout, 1);
    put(&mut data, layout + 0x0C, member as u32);
    put(&mut data, member + 8, 0x02); // float3 position
    data.resize(vertices + 100 * 12, 0);
    data
}

#[test]
fn repeated_references_to_one_buffer_are_budgeted() {
    let data = shared_buffer(50);
    assert!(Flver::parse_within(&data, 10_000).is_ok());
    let Err(error) = Flver::parse_within(&shared_buffer(500), 10_000) else {
        panic!("500 references x 100 vertices fit a 10k budget")
    };
    assert!(error.to_string().contains("too often"), "{error}");
}

#[test]
fn materials_sharing_one_long_string_are_budgeted() {
    let mut data = header();
    let materials = 100u32;
    let text = 0x80 + materials as usize * 0x20;
    data[0x18..0x1C].copy_from_slice(&materials.to_le_bytes());
    data.resize(text, 0);
    for i in 0..materials as usize {
        let at = 0x80 + i * 0x20;
        data[at..at + 4].copy_from_slice(&(text as u32).to_le_bytes());
        data[at + 4..at + 8].copy_from_slice(&(text as u32).to_le_bytes());
    }
    data.extend(std::iter::repeat_n(b'a', 200));
    data.push(0);
    assert!(Flver::parse_within(&data, 100_000).is_ok());
    assert!(Flver::parse_within(&data, 10_000).is_err());
}

#[test]
fn scans_of_an_unterminated_string_tail_are_budgeted() {
    // 100 materials whose names start at different offsets of one 4 KiB tail
    // without a terminator: each scan runs to the end of the file.
    let mut data = header();
    let materials = 100usize;
    let tail = 0x80 + materials * 0x20;
    data[0x18..0x1C].copy_from_slice(&(materials as u32).to_le_bytes());
    data.resize(tail, 0);
    for i in 0..materials {
        let at = 0x80 + i * 0x20;
        let name = (tail + i) as u32;
        data[at..at + 4].copy_from_slice(&name.to_le_bytes());
        data[at + 4..at + 8].copy_from_slice(&name.to_le_bytes());
    }
    data.extend(std::iter::repeat_n(b'a', 4096));
    assert!(Flver::parse_within(&data, 1_000_000).is_ok());
    assert!(Flver::parse_within(&data, 100_000).is_err());
}

#[test]
fn empty_model_parses() {
    let flver = Flver::parse(&header()).unwrap();
    assert!(flver.meshes.is_empty() && flver.bones.is_empty());
}

#[test]
fn simd_vertex_and_index_decoders_match_scalar() {
    use super::*;
    // Build 35 vertices with position + i8 weights + u8 bones + i16 UVs (stride 24)
    let n = 35usize;
    let stride = 24usize;
    let mut buf = vec![0u8; n * stride];
    for i in 0..n {
        let base = i * stride;
        buf[base..base + 4].copy_from_slice(&(i as f32 * 1.25).to_le_bytes());
        buf[base + 4..base + 8].copy_from_slice(&(-(i as f32) * 0.5).to_le_bytes());
        buf[base + 8..base + 12].copy_from_slice(&(i as f32 + 3.0).to_le_bytes());
        buf[base + 12] = (i as i8).wrapping_mul(3) as u8;
        buf[base + 13] = (127 - i as i8) as u8;
        buf[base + 14] = (-50 + i as i8) as u8;
        buf[base + 15] = 0;
        buf[base + 16] = i as u8;
        buf[base + 17] = (i + 1) as u8;
        buf[base + 18] = (i + 2) as u8;
        buf[base + 19] = (i + 3) as u8;
        buf[base + 20..base + 22].copy_from_slice(&((i as i16) * 100 - 500).to_le_bytes());
        buf[base + 22..base + 24].copy_from_slice(&((i as i16) * -75 + 200).to_le_bytes());
    }
    let layout = [
        Member {
            kind: 0x02,
            semantic: 0,
            offset: 0,
        },
        Member {
            kind: 0x10,
            semantic: 1,
            offset: 12,
        },
        Member {
            kind: 0x11,
            semantic: 2,
            offset: 16,
        },
        Member {
            kind: 0x15,
            semantic: 5,
            offset: 20,
        },
    ];
    let mut verts = vec![Vertex::default(); n];
    decode_vertex_buffer(&buf, stride, n, &layout, 0, 1.0 / 2048.0, &mut verts, None);
    for i in 0..n {
        let base = i * stride;
        assert_eq!(
            verts[i].position,
            Vec3::new(i as f32 * 1.25, -(i as f32) * 0.5, i as f32 + 3.0)
        );
        for k in 0..4 {
            assert_eq!(
                verts[i].weights[k].to_bits(),
                (buf[base + 12 + k] as i8 as f32 / 127.0).to_bits()
            );
            assert_eq!(verts[i].bones[k], buf[base + 16 + k] as u16);
        }
        assert_eq!(
            verts[i].uv[0].to_bits(),
            (((i as i16) * 100 - 500) as f32 / 2048.0).to_bits()
        );
        assert_eq!(
            verts[i].uv[1].to_bits(),
            (((i as i16) * -75 + 200) as f32 / 2048.0).to_bits()
        );
    }

    // Test 16-bit strip with restart (0xFFFF), degenerate, and out-of-range indices
    let strip_idx: Vec<u16> = vec![
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 0xFFFF, 2, 3, 4, 4, 5, 6,
        99, 7, 8, 9,
    ];
    let strip_bytes: Vec<u8> = strip_idx.iter().flat_map(|v| v.to_le_bytes()).collect();
    let got = decode_triangles(&strip_bytes, strip_idx.len(), 16, true, 20);
    // Reference scalar
    let mut expected = Vec::new();
    let mut flip = false;
    for w in strip_idx.windows(3) {
        if w.contains(&0xFFFF) {
            flip = false;
            continue;
        }
        if w[0] != w[1] && w[1] != w[2] && w[0] != w[2] {
            expected.push(if flip {
                [w[2] as u32, w[1] as u32, w[0] as u32]
            } else {
                [w[0] as u32, w[1] as u32, w[2] as u32]
            });
        }
        flip = !flip;
    }
    expected.retain(|t| t.iter().all(|&i| (i as usize) < 20));
    assert_eq!(got, expected);

    // Test 16-bit list (> 8 triangles to hit AVX2 bulk + tail)
    let list_idx: Vec<u16> = (0..30u16)
        .map(|v| if v == 25 { 99 } else { v % 20 })
        .collect();
    let list_bytes: Vec<u8> = list_idx.iter().flat_map(|v| v.to_le_bytes()).collect();
    let got_list = decode_triangles(&list_bytes, list_idx.len(), 16, false, 20);
    let expected_list: Vec<[u32; 3]> = list_idx
        .chunks_exact(3)
        .map(|c| [c[0] as u32, c[1] as u32, c[2] as u32])
        .filter(|t| t.iter().all(|&i| (i as usize) < 20))
        .collect();
    assert_eq!(got_list, expected_list);

    // Test u8 weights, i16 weights, u16 bones, f32 UV, normal_w
    let mut verts2 = vec![Vertex::default(); 5];
    let mut w_u8_buf = vec![0u8; 5 * 4];
    for i in 0..5 {
        w_u8_buf[i * 4..i * 4 + 4].copy_from_slice(&[i as u8 * 50, 255, 0, 128]);
    }
    decode_weights_u8(&w_u8_buf, 4, 0, &mut verts2);
    for i in 0..5 {
        assert_eq!(
            verts2[i].weights[0].to_bits(),
            ((i as u8 * 50) as f32 / 255.0).to_bits()
        );
        assert_eq!(verts2[i].weights[1], 1.0);
    }

    let mut w_i16_buf = vec![0u8; 5 * 8];
    for i in 0..5 {
        let vals: [i16; 4] = [i as i16 * 1000, -16384, 32767, 0];
        for k in 0..4 {
            w_i16_buf[i * 8 + k * 2..i * 8 + k * 2 + 2].copy_from_slice(&vals[k].to_le_bytes());
        }
    }
    decode_weights_i16(&w_i16_buf, 8, 0, &mut verts2);
    for i in 0..5 {
        assert_eq!(
            verts2[i].weights[0].to_bits(),
            ((i as i16 * 1000) as f32 / 32767.0).to_bits()
        );
        assert_eq!(verts2[i].weights[2], 1.0);
    }

    let mut nw = vec![0i32; 5];
    decode_normal_w(&w_u8_buf, 4, 0, 0x10, &mut nw);
    assert_eq!(nw, vec![128; 5]);
}

#[test]
fn world_matrices_handles_out_of_order_and_cycles() {
    use super::*;
    // Bone 0 has parent 2, bone 1 has parent 0, bone 2 has no parent, bone 3<->4 cycle
    let parents = [2, 0, -1, 4, 3];
    let locals = [
        Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0)),
        Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0)),
        Mat4::from_translation(Vec3::new(0.0, 0.0, 3.0)),
        Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)),
        Mat4::from_translation(Vec3::new(0.0, 20.0, 0.0)),
    ];
    let world = world_matrices(&parents, |i| locals[i]);
    assert_eq!(world[2], locals[2]);
    assert_eq!(world[0], locals[2] * locals[0]);
    assert_eq!(world[1], locals[2] * locals[0] * locals[1]);
    // Cycle: starts at 3 -> pushes [3, 4], reverses -> 4 has parent 3 (not done -> None), then 3 has parent 4 (done)
    assert_eq!(world[4], locals[4]);
    assert_eq!(world[3], locals[4] * locals[3]);
}
