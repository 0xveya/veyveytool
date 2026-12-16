use super::*;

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
            (unsafe { _mm512_maskz_loadu_epi8(k, ptr.add(i).cast()) }, k)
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
            (unsafe { _mm512_maskz_loadu_epi8(k, ptr.add(i).cast()) }, k)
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
mod tests;
