use super::*;
use crate::chunk::Layout;

fn default_layout() -> Layout {
    Layout {
        size_t: 4,
        int: 4,
        op: 6,
        a: 8,
        b: 9,
        c: 9,
        number: 8,
    }
}

#[test]
fn decode_batch_matches_scalar_across_lengths() {
    let layout = default_layout();
    let decoder = Decoder::new(&layout);
    let mut seed = 0x1234_5678u32;
    for len in [0, 1, 7, 8, 15, 16, 17, 63, 64, 65, 131] {
        let mut code = Vec::with_capacity(len);
        for i in 0..len {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let op = (i as u32) % 40;
            let w = (seed & !0x3F) | op;
            code.push(w);
        }
        let zero_ins = CompactIns {
            op: 0,
            _pad: 0,
            a: 0,
            b: 0,
            c: 0,
            bx: 0,
            sbx: 0,
        };
        let mut simd_ins = vec![zero_ins; len];
        let mut simd_flow = vec![0u64; len.div_ceil(64)];
        decode_batch_and_flow_mask(&code, &decoder, &mut simd_ins, &mut simd_flow);

        let mut ref_ins = vec![zero_ins; len];
        let mut ref_flow = vec![0u64; len.div_ceil(64)];
        decode_batch_scalar(&code, &decoder, &mut ref_ins, &mut ref_flow, 0);

        assert_eq!(simd_ins, ref_ins, "len={len}");
        assert_eq!(simd_flow, ref_flow, "flow mask len={len}");
    }
}
