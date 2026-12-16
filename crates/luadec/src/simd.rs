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

/// Fast check whether `bytes` contains `b'('` or `b'{'`.
#[inline]
pub fn contains_paren_or_brace(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }

    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    ))]
    {
        // SAFETY: compile-time avx512bw+vl enabled.
        return unsafe { contains_paren_or_brace_avx512(bytes) };
    }

    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl"))
    ))]
    {
        if is_x86_feature_detected!("avx512bw") && is_x86_feature_detected!("avx512vl") {
            // SAFETY: runtime avx512bw+vl detected.
            return unsafe { contains_paren_or_brace_avx512(bytes) };
        }
        if bytes.len() >= 32 && is_x86_feature_detected!("avx2") {
            // SAFETY: runtime avx2 detected.
            return unsafe { contains_paren_or_brace_avx2(bytes) };
        }
    }

    bytes.iter().any(|&b| b == b'(' || b == b'{')
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512bw,avx512vl")]
unsafe fn contains_paren_or_brace_avx512(bytes: &[u8]) -> bool {
    use std::arch::x86_64::*;

    let paren = _mm512_set1_epi8(b'(' as i8);
    let brace = _mm512_set1_epi8(b'{' as i8);
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let mut i = 0usize;

    while i + 64 <= len {
        // SAFETY: `i + 64 <= len`.
        let v = unsafe { _mm512_loadu_si512(ptr.add(i).cast()) };
        let m = _mm512_cmpeq_epi8_mask(v, paren) | _mm512_cmpeq_epi8_mask(v, brace);
        if m != 0 {
            return true;
        }
        i += 64;
    }

    let rem = len - i;
    if rem > 0 {
        let k = (1u64 << rem) - 1;
        // SAFETY: masked load suppresses faults outside `0..rem`.
        let v = unsafe { _mm512_maskz_loadu_epi8(k, ptr.add(i).cast()) };
        let m = (_mm512_cmpeq_epi8_mask(v, paren) | _mm512_cmpeq_epi8_mask(v, brace)) & k;
        return m != 0;
    }
    false
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn contains_paren_or_brace_avx2(bytes: &[u8]) -> bool {
    use std::arch::x86_64::*;

    let paren = _mm256_set1_epi8(b'(' as i8);
    let brace = _mm256_set1_epi8(b'{' as i8);
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let mut i = 0usize;

    while i + 32 <= len {
        // SAFETY: `i + 32 <= len`.
        let v = unsafe { _mm256_loadu_si256(ptr.add(i).cast()) };
        let eq = _mm256_or_si256(_mm256_cmpeq_epi8(v, paren), _mm256_cmpeq_epi8(v, brace));
        if _mm256_movemask_epi8(eq) != 0 {
            return true;
        }
        i += 32;
    }
    bytes[i..].iter().any(|&b| b == b'(' || b == b'{')
}

/// Fast check whether every byte in `bytes` is `[A-Za-z0-9_]`.
#[inline]
pub fn all_ident_tail(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }

    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    ))]
    {
        // SAFETY: compile-time avx512bw+vl enabled.
        return unsafe { all_ident_tail_avx512(bytes) };
    }

    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl"))
    ))]
    {
        if bytes.len() >= 8
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
        {
            // SAFETY: runtime avx512bw+vl detected.
            return unsafe { all_ident_tail_avx512(bytes) };
        }
    }

    bytes
        .iter()
        .all(|&c| c.is_ascii_alphanumeric() || c == b'_')
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512bw,avx512vl")]
unsafe fn all_ident_tail_avx512(bytes: &[u8]) -> bool {
    use std::arch::x86_64::*;

    let v_20 = _mm512_set1_epi8(0x20);
    let v_a = _mm512_set1_epi8(b'a' as i8);
    let v_25 = _mm512_set1_epi8(25);
    let v_0 = _mm512_set1_epi8(b'0' as i8);
    let v_9 = _mm512_set1_epi8(9);
    let v_under = _mm512_set1_epi8(b'_' as i8);

    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let mut i = 0usize;

    while i + 64 <= len {
        // SAFETY: `i + 64 <= len`.
        let v = unsafe { _mm512_loadu_si512(ptr.add(i).cast()) };
        let lower = _mm512_or_si512(v, v_20);
        let m_alpha = _mm512_cmple_epu8_mask(_mm512_sub_epi8(lower, v_a), v_25);
        let m_digit = _mm512_cmple_epu8_mask(_mm512_sub_epi8(v, v_0), v_9);
        let m_under = _mm512_cmpeq_epi8_mask(v, v_under);
        if (m_alpha | m_digit | m_under) != u64::MAX {
            return false;
        }
        i += 64;
    }

    let rem = len - i;
    if rem > 0 {
        let k = (1u64 << rem) - 1;
        // SAFETY: masked load suppresses faults outside `0..rem`.
        let v = unsafe { _mm512_maskz_loadu_epi8(k, ptr.add(i).cast()) };
        let lower = _mm512_or_si512(v, v_20);
        let m_alpha = _mm512_cmple_epu8_mask(_mm512_sub_epi8(lower, v_a), v_25);
        let m_digit = _mm512_cmple_epu8_mask(_mm512_sub_epi8(v, v_0), v_9);
        let m_under = _mm512_cmpeq_epi8_mask(v, v_under);
        return ((m_alpha | m_digit | m_under) & k) == k;
    }
    true
}

/// Index of the bracket closing `bytes[0]`, ignoring quoted strings.
#[inline]
pub fn find_matching_bracket(bytes: &[u8]) -> Option<usize> {
    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    ))]
    {
        // SAFETY: compile-time avx512bw+vl enabled.
        return unsafe { find_matching_bracket_avx512(bytes) };
    }

    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl"))
    ))]
    {
        if bytes.len() >= 16
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
        {
            // SAFETY: runtime avx512bw+vl detected.
            return unsafe { find_matching_bracket_avx512(bytes) };
        }
        if bytes.len() >= 32 && is_x86_feature_detected!("avx2") {
            // SAFETY: runtime avx2 detected.
            return unsafe { find_matching_bracket_avx2(bytes) };
        }
    }

    find_matching_bracket_scalar(bytes, 0, 0, false)
}

#[inline]
fn find_matching_bracket_scalar(
    bytes: &[u8],
    start: usize,
    mut depth: i32,
    mut quoted: bool,
) -> Option<usize> {
    for (offset, &b) in bytes[start..].iter().enumerate() {
        match b {
            b'"' => quoted = !quoted,
            b'(' | b'{' | b'[' if !quoted => depth += 1,
            b')' | b'}' | b']' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(start + offset);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512bw,avx512vl")]
unsafe fn find_matching_bracket_avx512(bytes: &[u8]) -> Option<usize> {
    use std::arch::x86_64::*;

    let v_quote = _mm512_set1_epi8(b'"' as i8);
    let v_lp = _mm512_set1_epi8(b'(' as i8);
    let v_lb = _mm512_set1_epi8(b'{' as i8);
    let v_ls = _mm512_set1_epi8(b'[' as i8);
    let v_rp = _mm512_set1_epi8(b')' as i8);
    let v_rb = _mm512_set1_epi8(b'}' as i8);
    let v_rs = _mm512_set1_epi8(b']' as i8);

    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let mut depth = 0i32;
    let mut quoted = false;
    let mut i = 0usize;

    while i < len {
        let rem = len - i;
        let (v, active) = if rem >= 64 {
            // SAFETY: `i + 64 <= len`.
            (unsafe { _mm512_loadu_si512(ptr.add(i).cast()) }, u64::MAX)
        } else {
            let k = (1u64 << rem) - 1;
            // SAFETY: masked load suppresses faults outside `0..rem`.
            (
                unsafe { _mm512_maskz_loadu_epi8(k, ptr.add(i).cast()) },
                k,
            )
        };
        let m_quote = _mm512_cmpeq_epi8_mask(v, v_quote) & active;
        let m_open = (_mm512_cmpeq_epi8_mask(v, v_lp)
            | _mm512_cmpeq_epi8_mask(v, v_lb)
            | _mm512_cmpeq_epi8_mask(v, v_ls))
            & active;
        let m_close = (_mm512_cmpeq_epi8_mask(v, v_rp)
            | _mm512_cmpeq_epi8_mask(v, v_rb)
            | _mm512_cmpeq_epi8_mask(v, v_rs))
            & active;

        let mut mask = m_quote | m_open | m_close;
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            let bit_mask = 1u64 << bit;
            mask &= mask - 1;
            if (m_quote & bit_mask) != 0 {
                quoted = !quoted;
            } else if !quoted {
                if (m_open & bit_mask) != 0 {
                    depth += 1;
                } else {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i + bit);
                    }
                }
            }
        }
        i += 64;
    }
    None
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn find_matching_bracket_avx2(bytes: &[u8]) -> Option<usize> {
    use std::arch::x86_64::*;

    let v_quote = _mm256_set1_epi8(b'"' as i8);
    let v_lp = _mm256_set1_epi8(b'(' as i8);
    let v_lb = _mm256_set1_epi8(b'{' as i8);
    let v_ls = _mm256_set1_epi8(b'[' as i8);
    let v_rp = _mm256_set1_epi8(b')' as i8);
    let v_rb = _mm256_set1_epi8(b'}' as i8);
    let v_rs = _mm256_set1_epi8(b']' as i8);

    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let mut depth = 0i32;
    let mut quoted = false;
    let mut i = 0usize;

    while i + 32 <= len {
        // SAFETY: `i + 32 <= len`.
        let v = unsafe { _mm256_loadu_si256(ptr.add(i).cast()) };
        let m_quote = _mm256_movemask_epi8(_mm256_cmpeq_epi8(v, v_quote)) as u32;
        let m_open = _mm256_movemask_epi8(_mm256_or_si256(
            _mm256_or_si256(_mm256_cmpeq_epi8(v, v_lp), _mm256_cmpeq_epi8(v, v_lb)),
            _mm256_cmpeq_epi8(v, v_ls),
        )) as u32;
        let m_close = _mm256_movemask_epi8(_mm256_or_si256(
            _mm256_or_si256(_mm256_cmpeq_epi8(v, v_rp), _mm256_cmpeq_epi8(v, v_rb)),
            _mm256_cmpeq_epi8(v, v_rs),
        )) as u32;

        let mut mask = m_quote | m_open | m_close;
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            let bit_mask = 1u32 << bit;
            mask &= mask - 1;
            if (m_quote & bit_mask) != 0 {
                quoted = !quoted;
            } else if !quoted {
                if (m_open & bit_mask) != 0 {
                    depth += 1;
                } else {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i + bit);
                    }
                }
            }
        }
        i += 32;
    }
    find_matching_bracket_scalar(bytes, i, depth, quoted)
}

/// Split top-level comma-separated arguments into `out`, skipping commas inside
/// nested brackets or double-quoted strings.
#[inline]
pub fn split_args_into<'a>(s: &'a str, out: &mut ArenaVec<'_, &'a str>) {
    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    ))]
    {
        // SAFETY: compile-time avx512bw+vl enabled.
        unsafe { split_args_avx512(s, out) };
        return;
    }

    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl"))
    ))]
    {
        if s.len() >= 16
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
        {
            // SAFETY: runtime avx512bw+vl detected.
            unsafe { split_args_avx512(s, out) };
            return;
        }
        if s.len() >= 32 && is_x86_feature_detected!("avx2") {
            // SAFETY: runtime avx2 detected.
            unsafe { split_args_avx2(s, out) };
            return;
        }
    }

    split_args_scalar(s, 0, 0, 0, false, out);
}

#[inline]
fn split_args_scalar<'a>(
    s: &'a str,
    offset: usize,
    mut start: usize,
    mut depth: i32,
    mut quoted: bool,
    out: &mut ArenaVec<'_, &'a str>,
) {
    for (rel, &b) in s.as_bytes()[offset..].iter().enumerate() {
        let i = offset + rel;
        match b {
            b'"' => quoted = !quoted,
            b'(' | b'{' | b'[' if !quoted => depth += 1,
            b')' | b'}' | b']' if !quoted => depth -= 1,
            b',' if depth == 0 && !quoted => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if !s[start..].trim().is_empty() {
        out.push(&s[start..]);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512bw,avx512vl")]
unsafe fn split_args_avx512<'a>(s: &'a str, out: &mut ArenaVec<'_, &'a str>) {
    use std::arch::x86_64::*;

    let v_quote = _mm512_set1_epi8(b'"' as i8);
    let v_comma = _mm512_set1_epi8(b',' as i8);
    let v_lp = _mm512_set1_epi8(b'(' as i8);
    let v_lb = _mm512_set1_epi8(b'{' as i8);
    let v_ls = _mm512_set1_epi8(b'[' as i8);
    let v_rp = _mm512_set1_epi8(b')' as i8);
    let v_rb = _mm512_set1_epi8(b'}' as i8);
    let v_rs = _mm512_set1_epi8(b']' as i8);

    let bytes = s.as_bytes();
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let (mut depth, mut start) = (0i32, 0usize);
    let mut quoted = false;
    let mut i = 0usize;

    while i < len {
        let rem = len - i;
        let (v, active) = if rem >= 64 {
            // SAFETY: `i + 64 <= len`.
            (unsafe { _mm512_loadu_si512(ptr.add(i).cast()) }, u64::MAX)
        } else {
            let k = (1u64 << rem) - 1;
            // SAFETY: masked load suppresses faults outside `0..rem`.
            (
                unsafe { _mm512_maskz_loadu_epi8(k, ptr.add(i).cast()) },
                k,
            )
        };

        let m_quote = _mm512_cmpeq_epi8_mask(v, v_quote) & active;
        let m_comma = _mm512_cmpeq_epi8_mask(v, v_comma) & active;
        let m_open = (_mm512_cmpeq_epi8_mask(v, v_lp)
            | _mm512_cmpeq_epi8_mask(v, v_lb)
            | _mm512_cmpeq_epi8_mask(v, v_ls))
            & active;
        let m_close = (_mm512_cmpeq_epi8_mask(v, v_rp)
            | _mm512_cmpeq_epi8_mask(v, v_rb)
            | _mm512_cmpeq_epi8_mask(v, v_rs))
            & active;

        let mut mask = m_quote | m_comma | m_open | m_close;
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            let bit_mask = 1u64 << bit;
            mask &= mask - 1;
            if (m_quote & bit_mask) != 0 {
                quoted = !quoted;
            } else if !quoted {
                if (m_open & bit_mask) != 0 {
                    depth += 1;
                } else if (m_close & bit_mask) != 0 {
                    depth -= 1;
                } else if depth == 0 {
                    let pos = i + bit;
                    out.push(&s[start..pos]);
                    start = pos + 1;
                }
            }
        }
        i += 64;
    }

    if !s[start..].trim().is_empty() {
        out.push(&s[start..]);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn split_args_avx2<'a>(s: &'a str, out: &mut ArenaVec<'_, &'a str>) {
    use std::arch::x86_64::*;

    let v_quote = _mm256_set1_epi8(b'"' as i8);
    let v_comma = _mm256_set1_epi8(b',' as i8);
    let v_lp = _mm256_set1_epi8(b'(' as i8);
    let v_lb = _mm256_set1_epi8(b'{' as i8);
    let v_ls = _mm256_set1_epi8(b'[' as i8);
    let v_rp = _mm256_set1_epi8(b')' as i8);
    let v_rb = _mm256_set1_epi8(b'}' as i8);
    let v_rs = _mm256_set1_epi8(b']' as i8);

    let bytes = s.as_bytes();
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let (mut depth, mut start) = (0i32, 0usize);
    let mut quoted = false;
    let mut i = 0usize;

    while i + 32 <= len {
        // SAFETY: `i + 32 <= len`.
        let v = unsafe { _mm256_loadu_si256(ptr.add(i).cast()) };
        let m_quote = _mm256_movemask_epi8(_mm256_cmpeq_epi8(v, v_quote)) as u32;
        let m_comma = _mm256_movemask_epi8(_mm256_cmpeq_epi8(v, v_comma)) as u32;
        let m_open = _mm256_movemask_epi8(_mm256_or_si256(
            _mm256_or_si256(_mm256_cmpeq_epi8(v, v_lp), _mm256_cmpeq_epi8(v, v_lb)),
            _mm256_cmpeq_epi8(v, v_ls),
        )) as u32;
        let m_close = _mm256_movemask_epi8(_mm256_or_si256(
            _mm256_or_si256(_mm256_cmpeq_epi8(v, v_rp), _mm256_cmpeq_epi8(v, v_rb)),
            _mm256_cmpeq_epi8(v, v_rs),
        )) as u32;

        let mut mask = m_quote | m_comma | m_open | m_close;
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            let bit_mask = 1u32 << bit;
            mask &= mask - 1;
            if (m_quote & bit_mask) != 0 {
                quoted = !quoted;
            } else if !quoted {
                if (m_open & bit_mask) != 0 {
                    depth += 1;
                } else if (m_close & bit_mask) != 0 {
                    depth -= 1;
                } else if depth == 0 {
                    let pos = i + bit;
                    out.push(&s[start..pos]);
                    start = pos + 1;
                }
            }
        }
        i += 32;
    }

    split_args_scalar(s, i, start, depth, quoted, out);
}

/// Collect indices where `flags[i] != 0` into `out` using AVX-512BW 64-byte
/// masked bitmask extraction (falling back to AVX2 32-byte or scalar).
#[inline]
pub fn collect_nonzero_indices(flags: &[u8], out: &mut ArenaVec<'_, usize>) {
    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    ))]
    {
        // SAFETY: compile-time avx512bw+vl enabled.
        unsafe { collect_nonzero_avx512(flags, out) };
        return;
    }

    #[cfg(all(
        target_arch = "x86_64",
        not(all(target_feature = "avx512bw", target_feature = "avx512vl"))
    ))]
    {
        if flags.len() >= 16
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
        {
            // SAFETY: runtime avx512bw+vl detected.
            unsafe { collect_nonzero_avx512(flags, out) };
            return;
        }
        if flags.len() >= 32 && is_x86_feature_detected!("avx2") {
            // SAFETY: runtime avx2 detected.
            unsafe { collect_nonzero_avx2(flags, out) };
            return;
        }
    }

    for (i, &f) in flags.iter().enumerate() {
        if f != 0 {
            out.push(i);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512bw,avx512vl")]
unsafe fn collect_nonzero_avx512(flags: &[u8], out: &mut ArenaVec<'_, usize>) {
    use std::arch::x86_64::*;

    let len = flags.len();
    let ptr = flags.as_ptr();
    let mut i = 0usize;
    while i < len {
        let rem = len - i;
        let mut mask = if rem >= 64 {
            // SAFETY: `i + 64 <= len`.
            let v = unsafe { _mm512_loadu_si512(ptr.add(i).cast()) };
            _mm512_test_epi8_mask(v, v)
        } else {
            let k = (1u64 << rem) - 1;
            // SAFETY: masked load suppresses faults outside `0..rem`.
            let v = unsafe { _mm512_maskz_loadu_epi8(k, ptr.add(i).cast()) };
            _mm512_test_epi8_mask(v, v) & k
        };
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            out.push(i + bit);
            mask &= mask - 1;
        }
        i += 64;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn collect_nonzero_avx2(flags: &[u8], out: &mut ArenaVec<'_, usize>) {
    use std::arch::x86_64::*;

    let zero = _mm256_setzero_si256();
    let len = flags.len();
    let ptr = flags.as_ptr();
    let mut i = 0usize;
    while i + 32 <= len {
        // SAFETY: `i + 32 <= len`.
        let v = unsafe { _mm256_loadu_si256(ptr.add(i).cast()) };
        let eq0 = _mm256_movemask_epi8(_mm256_cmpeq_epi8(v, zero)) as u32;
        let mut mask = !eq0;
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            out.push(i + bit);
            mask &= mask - 1;
        }
        i += 32;
    }
    for (rel, &f) in flags[i..].iter().enumerate() {
        if f != 0 {
            out.push(i + rel);
        }
    }
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn byte_scanners_match_scalar_across_edge_lengths() {
        for len in [0, 1, 7, 15, 16, 31, 32, 33, 63, 64, 65, 130] {
            let plain = "a".repeat(len);
            assert!(!contains_paren_or_brace(plain.as_bytes()));
            assert!(all_ident_tail(plain.as_bytes()));

            if len > 0 {
                let mut with_paren = plain.clone().into_bytes();
                with_paren[len - 1] = b'(';
                assert!(contains_paren_or_brace(&with_paren));
                assert!(!all_ident_tail(&with_paren));

                let mut with_brace = plain.clone().into_bytes();
                with_brace[len / 2] = b'{';
                assert!(contains_paren_or_brace(&with_brace));
            }
        }
    }

    #[test]
    fn matching_and_split_args_match_scalar() {
        let cases = [
            "(GOAL_COMMON_Attack, 10, 3000, TARGET_ENE_0, DIST_Middle, 0)",
            "(\"a, ) b\", {1, 2, (3, 4)}, foo(bar, baz), 3005, \"closing ) inside quote\", end_arg)",
            &format!("({}, 3000, {})", "x".repeat(70), "y".repeat(70)),
        ];
        veyveytool_arena::scratch_small(|arena| {
            for case in cases {
                assert_eq!(
                    find_matching_bracket(case.as_bytes()),
                    find_matching_bracket_scalar(case.as_bytes(), 0, 0, false),
                    "matching mismatch for {case}"
                );
                let inner = &case[1..case.len() - 1];
                let mut got = arena.vec::<&str>();
                let mut expected = arena.vec::<&str>();
                split_args_into(inner, &mut got);
                split_args_scalar(inner, 0, 0, 0, false, &mut expected);
                assert_eq!(got.as_slice(), expected.as_slice(), "split mismatch");
            }
        });
    }

    #[test]
    fn collect_nonzero_matches_scalar_across_lengths() {
        veyveytool_arena::scratch_small(|arena| {
            for len in [0, 1, 7, 15, 16, 31, 32, 33, 63, 64, 65, 130] {
                let flags: Vec<u8> = (0..len)
                    .map(|i| u8::from(i % 7 == 0 || i == len - 1))
                    .collect();
                let mut got = arena.vec::<usize>();
                collect_nonzero_indices(&flags, &mut got);
                let expected: Vec<usize> = flags
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &f)| (f != 0).then_some(i))
                    .collect();
                assert_eq!(got.as_slice(), expected.as_slice(), "len={len}");
            }
        });
    }
}
