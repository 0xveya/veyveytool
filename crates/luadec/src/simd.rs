//! Kernels for decoding Lua 5.0 bytecode and scanning decompiled expressions,
//! each beside the plain loop it replaces. Every version here measured faster
//! than the one below it: AVX2 is about 4x as fast as the plain instruction
//! decoder (AVX-512 was slower), and AVX-512 is up to 2x as fast as AVX2 at
//! scanning text.

use crate::op::Decoder;
use veyveytool_arena::ArenaVec;

/// Compact 16-byte decoded Lua 5.0 instruction (4 instructions per 64-byte cache line).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompactIns {
    pub op: u8,
    pub _pad: u8,
    pub a: u16,
    pub b: u16,
    pub c: u16,
    pub bx: u32,
    pub sbx: i32,
}

/// Decode `code` into `out_ins` and populate `out_flow_bits` (1 bit per
/// instruction, 64 instructions per `u64`), where bit `pc` is 1 iff `code[pc]`
/// is a control-flow / closure instruction that can start or end a basic block:
/// `Jmp..=TForPrep` excluding `Call`, plus `Closure`, plus `LoadBool` with `c != 0`.
pub fn decode_batch_and_flow_mask(
    code: &[u32],
    decoder: &Decoder,
    out_ins: &mut [CompactIns],
    out_flow_bits: &mut [u64],
) {
    debug_assert_eq!(code.len(), out_ins.len());
    debug_assert!(out_flow_bits.len() >= code.len().div_ceil(64));

    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 was just detected.
        unsafe { decode_batch_avx2(code, decoder, out_ins, out_flow_bits) };
        return;
    }
    decode_batch_scalar(code, decoder, out_ins, out_flow_bits, 0);
}

#[inline(always)]
fn is_flow_op_scalar(op: u32, c: u32) -> bool {
    let in_flow_range = op.wrapping_sub(20) <= 10 && op != 25;
    in_flow_range || op == 34 || (op == 2 && c != 0)
}

#[inline]
fn decode_batch_scalar(
    code: &[u32],
    decoder: &Decoder,
    out_ins: &mut [CompactIns],
    out_flow_bits: &mut [u64],
    start: usize,
) {
    let (op_mask, c_shift, c_mask, b_shift, b_mask, a_shift, a_mask, bx_mask, max_sbx) =
        decoder.fields();
    for i in start..code.len() {
        let w = code[i];
        let op = w & op_mask;
        let c = (w >> c_shift) & c_mask;
        let b = (w >> b_shift) & b_mask;
        let a = (w >> a_shift) & a_mask;
        let bx = (w >> c_shift) & bx_mask;
        let sbx = bx.wrapping_sub(max_sbx) as i32;
        out_ins[i] = CompactIns {
            op: op.min(255) as u8,
            _pad: 0,
            a: a as u16,
            b: b as u16,
            c: c as u16,
            bx,
            sbx,
        };
        if is_flow_op_scalar(op, c) {
            out_flow_bits[i >> 6] |= 1u64 << (i & 63);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn decode_batch_avx2(
    code: &[u32],
    decoder: &Decoder,
    out_ins: &mut [CompactIns],
    out_flow_bits: &mut [u64],
) {
    use std::arch::x86_64::*;

    let (op_mask, c_shift, c_mask, b_shift, b_mask, a_shift, a_mask, bx_mask, max_sbx) =
        decoder.fields();

    let v_op_mask = _mm256_set1_epi32(op_mask as i32);
    let v_c_mask = _mm256_set1_epi32(c_mask as i32);
    let v_b_mask = _mm256_set1_epi32(b_mask as i32);
    let v_a_mask = _mm256_set1_epi32(a_mask as i32);
    let v_bx_mask = _mm256_set1_epi32(bx_mask as i32);
    let v_max_sbx = _mm256_set1_epi32(max_sbx as i32);

    let v_c_shift = _mm256_set1_epi32(c_shift as i32);
    let v_b_shift = _mm256_set1_epi32(b_shift as i32);
    let v_a_shift = _mm256_set1_epi32(a_shift as i32);

    let v_19 = _mm256_set1_epi32(19);
    let v_31 = _mm256_set1_epi32(31);
    let v_25 = _mm256_set1_epi32(25);
    let v_34 = _mm256_set1_epi32(34);
    let v_2 = _mm256_set1_epi32(2);
    let v_0 = _mm256_setzero_si256();
    let v_255 = _mm256_set1_epi32(255);
    let v_u16 = _mm256_set1_epi32(0xFFFF);

    let n = code.len();
    let chunks = n / 8;
    let code_ptr = code.as_ptr();

    for chunk in 0..chunks {
        let base = chunk * 8;
        // SAFETY: `base + 8 <= code.len()`.
        let w = unsafe { _mm256_loadu_si256(code_ptr.add(base).cast()) };

        let v_op = _mm256_and_si256(w, v_op_mask);
        let v_shifted_c = _mm256_srlv_epi32(w, v_c_shift);
        let v_c = _mm256_and_si256(v_shifted_c, v_c_mask);
        let v_bx = _mm256_and_si256(v_shifted_c, v_bx_mask);
        let v_b = _mm256_and_si256(_mm256_srlv_epi32(w, v_b_shift), v_b_mask);
        let v_a = _mm256_and_si256(_mm256_srlv_epi32(w, v_a_shift), v_a_mask);
        let v_sbx = _mm256_sub_epi32(v_bx, v_max_sbx);

        let gt19 = _mm256_cmpgt_epi32(v_op, v_19);
        let lt31 = _mm256_cmpgt_epi32(v_31, v_op);
        let eq25 = _mm256_cmpeq_epi32(v_op, v_25);
        let in_range = _mm256_andnot_si256(eq25, _mm256_and_si256(gt19, lt31));
        let eq34 = _mm256_cmpeq_epi32(v_op, v_34);
        let eq2 = _mm256_cmpeq_epi32(v_op, v_2);
        let c_nz = _mm256_andnot_si256(_mm256_cmpeq_epi32(v_c, v_0), eq2);
        let flow_vec = _mm256_or_si256(_mm256_or_si256(in_range, eq34), c_nz);
        let flow_mask = (_mm256_movemask_ps(_mm256_castsi256_ps(flow_vec)) as u32) & 0xFF;

        let word_idx = base >> 6;
        let bit_shift = base & 63;
        out_flow_bits[word_idx] |= u64::from(flow_mask) << bit_shift;

        // Each instruction is four 32-bit words: `op | a << 16`, `b | c << 16`,
        // `bx` and `sbx`.
        let v_op_a = _mm256_or_si256(_mm256_min_epu32(v_op, v_255), _mm256_slli_epi32::<16>(v_a));
        let v_b_c = _mm256_or_si256(_mm256_and_si256(v_b, v_u16), _mm256_slli_epi32::<16>(v_c));
        let ab_lo = _mm256_unpacklo_epi32(v_op_a, v_b_c);
        let ab_hi = _mm256_unpackhi_epi32(v_op_a, v_b_c);
        let bx_lo = _mm256_unpacklo_epi32(v_bx, v_sbx);
        let bx_hi = _mm256_unpackhi_epi32(v_bx, v_sbx);
        let i04 = _mm256_unpacklo_epi64(ab_lo, bx_lo);
        let i15 = _mm256_unpackhi_epi64(ab_lo, bx_lo);
        let i26 = _mm256_unpacklo_epi64(ab_hi, bx_hi);
        let i37 = _mm256_unpackhi_epi64(ab_hi, bx_hi);
        let dst: &mut [CompactIns; 8] = out_ins[base..].first_chunk_mut().unwrap();
        let dst = dst.as_mut_ptr().cast::<__m256i>();
        // SAFETY: four registers are eight `CompactIns`, which are `repr(C)`
        // without implicit padding and take any bits.
        unsafe {
            _mm256_storeu_si256(dst, _mm256_permute2x128_si256::<0x20>(i04, i15));
            _mm256_storeu_si256(dst.add(1), _mm256_permute2x128_si256::<0x20>(i26, i37));
            _mm256_storeu_si256(dst.add(2), _mm256_permute2x128_si256::<0x31>(i04, i15));
            _mm256_storeu_si256(dst.add(3), _mm256_permute2x128_si256::<0x31>(i26, i37));
        }
    }

    let tail = chunks * 8;
    if tail < n {
        decode_batch_scalar(code, decoder, out_ins, out_flow_bits, tail);
    }
}

mod text;
pub use text::{
    all_ident_tail, collect_nonzero_indices, contains_paren_or_brace, find_matching_bracket,
    split_args_into,
};

#[cfg(test)]
mod tests;
