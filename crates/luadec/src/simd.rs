//! AVX-512 (with AVX2 and scalar fallbacks) SIMD kernels for Lua 5.0 bytecode
//! decoding, CFG leader bitmask extraction, and decompiled-expression scanning.
//!
//! Follows the crate workspace's two-level dispatch pattern:
//! - Compile-time direct dispatch when built with `-C target-feature=+avx512...`
//! - Runtime `is_x86_feature_detected!` dispatch in portable builds (AVX-512 →
//!   AVX2 → scalar), so AVX-512 hosts get 16-wide / 64-byte masked kernels while
//!   older CPUs get AVX2 8-wide / 32-byte kernels or scalar.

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

    #[cfg(all(target_arch = "x86_64", target_feature = "avx512f"))]
    {
        // SAFETY: compile-time avx512f enabled.
        unsafe { decode_batch_avx512(code, decoder, out_ins, out_flow_bits) };
        return;
    }

    #[cfg(all(target_arch = "x86_64", not(target_feature = "avx512f")))]
    {
        if code.len() >= 16 && is_x86_feature_detected!("avx512f") {
            // SAFETY: runtime avx512f detected.
            unsafe { decode_batch_avx512(code, decoder, out_ins, out_flow_bits) };
            return;
        }
        #[cfg(target_feature = "avx2")]
        {
            // SAFETY: compile-time avx2 enabled.
            unsafe { decode_batch_avx2(code, decoder, out_ins, out_flow_bits) };
            return;
        }
        #[cfg(not(target_feature = "avx2"))]
        if code.len() >= 8 && is_x86_feature_detected!("avx2") {
            // SAFETY: runtime avx2 detected.
            unsafe { decode_batch_avx2(code, decoder, out_ins, out_flow_bits) };
            return;
        }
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
#[target_feature(enable = "avx512f")]
unsafe fn decode_batch_avx512(
    code: &[u32],
    decoder: &Decoder,
    out_ins: &mut [CompactIns],
    out_flow_bits: &mut [u64],
) {
    use std::arch::x86_64::*;

    let (op_mask, c_shift, c_mask, b_shift, b_mask, a_shift, a_mask, bx_mask, max_sbx) =
        decoder.fields();

    let v_op_mask = _mm512_set1_epi32(op_mask as i32);
    let v_c_mask = _mm512_set1_epi32(c_mask as i32);
    let v_b_mask = _mm512_set1_epi32(b_mask as i32);
    let v_a_mask = _mm512_set1_epi32(a_mask as i32);
    let v_bx_mask = _mm512_set1_epi32(bx_mask as i32);
    let v_max_sbx = _mm512_set1_epi32(max_sbx as i32);

    let v_c_shift = _mm512_set1_epi32(c_shift as i32);
    let v_b_shift = _mm512_set1_epi32(b_shift as i32);
    let v_a_shift = _mm512_set1_epi32(a_shift as i32);

    let v_20 = _mm512_set1_epi32(20);
    let v_10 = _mm512_set1_epi32(10);
    let v_25 = _mm512_set1_epi32(25);
    let v_34 = _mm512_set1_epi32(34);
    let v_2 = _mm512_set1_epi32(2);
    let v_0 = _mm512_setzero_si512();

    let mut ops_buf = [0u32; 16];
    let mut a_buf = [0u32; 16];
    let mut b_buf = [0u32; 16];
    let mut c_buf = [0u32; 16];
    let mut bx_buf = [0u32; 16];
    let mut sbx_buf = [0i32; 16];

    let n = code.len();
    let chunks = n / 16;
    let code_ptr = code.as_ptr();

    for chunk in 0..chunks {
        let base = chunk * 16;
        // SAFETY: `base + 16 <= code.len()`.
        let w = unsafe { _mm512_loadu_si512(code_ptr.add(base).cast()) };

        let v_op = _mm512_and_epi32(w, v_op_mask);
        let v_shifted_c = _mm512_srlv_epi32(w, v_c_shift);
        let v_c = _mm512_and_epi32(v_shifted_c, v_c_mask);
        let v_bx = _mm512_and_epi32(v_shifted_c, v_bx_mask);
        let v_b = _mm512_and_epi32(_mm512_srlv_epi32(w, v_b_shift), v_b_mask);
        let v_a = _mm512_and_epi32(_mm512_srlv_epi32(w, v_a_shift), v_a_mask);
        let v_sbx = _mm512_sub_epi32(v_bx, v_max_sbx);

        // Compute 16-bit CFG flow mask in vector registers:
        // ((op - 20) <=u 10 && op != 25) || op == 34 || (op == 2 && c != 0)
        let m_range = _mm512_cmple_epu32_mask(_mm512_sub_epi32(v_op, v_20), v_10);
        let m_not_call = _mm512_cmpneq_epi32_mask(v_op, v_25);
        let m_closure = _mm512_cmpeq_epi32_mask(v_op, v_34);
        let m_loadbool_skip =
            _mm512_cmpeq_epi32_mask(v_op, v_2) & _mm512_cmpneq_epi32_mask(v_c, v_0);
        let flow_mask = (m_range & m_not_call) | m_closure | m_loadbool_skip;

        let word_idx = base >> 6;
        let bit_shift = base & 63;
        out_flow_bits[word_idx] |= u64::from(flow_mask) << bit_shift;

        // SAFETY: stack arrays hold 16 u32/i32 elements.
        unsafe {
            _mm512_storeu_si512(ops_buf.as_mut_ptr().cast(), v_op);
            _mm512_storeu_si512(a_buf.as_mut_ptr().cast(), v_a);
            _mm512_storeu_si512(b_buf.as_mut_ptr().cast(), v_b);
            _mm512_storeu_si512(c_buf.as_mut_ptr().cast(), v_c);
            _mm512_storeu_si512(bx_buf.as_mut_ptr().cast(), v_bx);
            _mm512_storeu_si512(sbx_buf.as_mut_ptr().cast(), v_sbx);
        }

        let dst = &mut out_ins[base..base + 16];
        for lane in 0..16 {
            dst[lane] = CompactIns {
                op: ops_buf[lane] as u8,
                _pad: 0,
                a: a_buf[lane] as u16,
                b: b_buf[lane] as u16,
                c: c_buf[lane] as u16,
                bx: bx_buf[lane],
                sbx: sbx_buf[lane],
            };
        }
    }

    let tail = chunks * 16;
    if tail < n {
        decode_batch_scalar(code, decoder, out_ins, out_flow_bits, tail);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn decode_batch_avx2(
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

    let mut ops_buf = [0u32; 8];
    let mut a_buf = [0u32; 8];
    let mut b_buf = [0u32; 8];
    let mut c_buf = [0u32; 8];
    let mut bx_buf = [0u32; 8];
    let mut sbx_buf = [0i32; 8];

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

        // SAFETY: stack arrays hold 8 u32/i32 elements.
        unsafe {
            _mm256_storeu_si256(ops_buf.as_mut_ptr().cast(), v_op);
            _mm256_storeu_si256(a_buf.as_mut_ptr().cast(), v_a);
            _mm256_storeu_si256(b_buf.as_mut_ptr().cast(), v_b);
            _mm256_storeu_si256(c_buf.as_mut_ptr().cast(), v_c);
            _mm256_storeu_si256(bx_buf.as_mut_ptr().cast(), v_bx);
            _mm256_storeu_si256(sbx_buf.as_mut_ptr().cast(), v_sbx);
        }

        let dst = &mut out_ins[base..base + 8];
        for lane in 0..8 {
            dst[lane] = CompactIns {
                op: ops_buf[lane] as u8,
                _pad: 0,
                a: a_buf[lane] as u16,
                b: b_buf[lane] as u16,
                c: c_buf[lane] as u16,
                bx: bx_buf[lane],
                sbx: sbx_buf[lane],
            };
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
