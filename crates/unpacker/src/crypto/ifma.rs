use super::*;

#[cfg(target_arch = "x86_64")]
#[inline(always)]
pub(super) fn has_avx512ifma() -> bool {
    #[cfg(all(target_feature = "avx512ifma", target_feature = "avx512vl"))]
    {
        true
    }
    #[cfg(not(all(target_feature = "avx512ifma", target_feature = "avx512vl")))]
    {
        is_x86_feature_detected!("avx512ifma") && is_x86_feature_detected!("avx512vl")
    }
}

#[cfg(target_arch = "x86_64")]
fn biguint_to_radix52(v: &BigUint, out: &mut [u64; 40], l: usize) {
    out.fill(0);
    let bytes = v.to_bytes_le();
    for (limb, slot) in out.iter_mut().enumerate().take(l) {
        let bit_start = limb * 52;
        let mut acc = 0u64;
        for b in 0..52 {
            let bit_idx = bit_start + b;
            let byte_idx = bit_idx >> 3;
            if byte_idx >= bytes.len() {
                break;
            }
            if ((bytes[byte_idx] >> (bit_idx & 7)) & 1) != 0 {
                acc |= 1u64 << b;
            }
        }
        *slot = acc;
    }
}

#[cfg(target_arch = "x86_64")]
impl IfmaKey {
    pub(super) fn new(modulus: &BigUint, k64: usize) -> Option<Self> {
        let l = match k64 {
            16 => 20, // 20 * 52 = 1040 >= 1024 bits
            32 => 40, // 40 * 52 = 2080 >= 2048 bits
            _ => return None,
        };
        let mut n = [0u64; 40];
        let mut r = [0u64; 40];
        let mut r2 = [0u64; 40];
        biguint_to_radix52(modulus, &mut n, l);
        let r_big = (BigUint::from(1u64) << (52 * l)) % modulus;
        let r2_big = (BigUint::from(1u64) << (104 * l)) % modulus;
        biguint_to_radix52(&r_big, &mut r, l);
        biguint_to_radix52(&r2_big, &mut r2, l);
        let n0_inv = mont_n0_inv(n[0]) & MASK52;
        Some(Self {
            n,
            r,
            r2,
            n0_inv,
            l,
        })
    }
}

/// Convert big-endian bytes into radix-2^52 limbs (`L` limbs).
#[cfg(target_arch = "x86_64")]
#[inline]
fn load_be_radix52<const L: usize>(block: &[u8]) -> [u64; L] {
    let mut u64s = [0u64; 33];
    let n64 = block.len().div_ceil(8).min(32);
    load_be_limbs(block, &mut u64s[..n64]);
    let mut out = [0u64; L];
    for (limb, slot) in out.iter_mut().enumerate() {
        let bit_start = limb * 52;
        let word = bit_start >> 6;
        let shift = bit_start & 63;
        let lo = if word < u64s.len() {
            u64s[word] >> shift
        } else {
            0
        };
        let hi = if shift > 12 && word + 1 < u64s.len() {
            u64s[word + 1] << (64 - shift)
        } else {
            0
        };
        *slot = (lo | hi) & MASK52;
    }
    out
}

/// Convert canonical radix-2^52 limbs (`< n`) back to big-endian bytes.
#[cfg(target_arch = "x86_64")]
#[inline]
fn store_be_radix52<const L: usize>(limbs: &[u64; L], plain: &mut [u8]) {
    let mut u64s = [0u64; 34];
    for (limb, &val) in limbs.iter().enumerate() {
        let bit_start = limb * 52;
        let word = bit_start >> 6;
        let shift = bit_start & 63;
        u64s[word] |= val << shift;
        if shift > 12 {
            u64s[word + 1] |= val >> (64 - shift);
        }
    }
    store_be_limbs(&u64s, plain);
}

/// 8-way parallel CIOS Montgomery multiplication in radix 2^52 using AVX-512IFMA.
/// Because `2^(52*L) > 4*n`, any `a, b < 2*n` produces `T < 2*n` without inner subtraction.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512ifma,avx512vl")]
#[inline]
fn mont_mul_8way<const L: usize>(
    a: &[std::arch::x86_64::__m512i; L],
    b: &[std::arch::x86_64::__m512i; L],
    n: &[std::arch::x86_64::__m512i; L],
    n0_inv: std::arch::x86_64::__m512i,
) -> [std::arch::x86_64::__m512i; L] {
    use std::arch::x86_64::*;
    let zero = _mm512_setzero_si512();
    let mut t = [zero; 42];
    for &ai in a.iter().take(L) {
        for j in 0..L {
            t[j] = _mm512_madd52lo_epu64(t[j], ai, b[j]);
            t[j + 1] = _mm512_madd52hi_epu64(t[j + 1], ai, b[j]);
        }
        let m = _mm512_madd52lo_epu64(zero, t[0], n0_inv);
        let t0 = _mm512_madd52lo_epu64(t[0], m, n[0]);
        t[1] = _mm512_add_epi64(t[1], _mm512_srli_epi64::<52>(t0));
        t[1] = _mm512_madd52hi_epu64(t[1], m, n[0]);
        for j in 1..L {
            t[j] = _mm512_madd52lo_epu64(t[j], m, n[j]);
            t[j + 1] = _mm512_madd52hi_epu64(t[j + 1], m, n[j]);
        }
        for j in 0..=L {
            t[j] = t[j + 1];
        }
        t[L + 1] = zero;
    }
    carry_limbs(&t)
}

/// Every limb with less than 52 bits, in one pass of carries.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512ifma,avx512vl")]
#[inline]
fn carry_limbs<const L: usize>(
    limbs: &[std::arch::x86_64::__m512i],
) -> [std::arch::x86_64::__m512i; L] {
    use std::arch::x86_64::*;
    let mask52 = _mm512_set1_epi64(MASK52 as i64);
    let mut out = [_mm512_setzero_si512(); L];
    let mut carry = _mm512_setzero_si512();
    for (out, &limb) in out.iter_mut().zip(limbs) {
        let sum = _mm512_add_epi64(limb, carry);
        *out = _mm512_and_si512(sum, mask52);
        carry = _mm512_srli_epi64::<52>(sum);
    }
    out
}

/// `mont_mul_8way(a, a)`: every product of two different limbs is needed twice
/// but made once.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512ifma,avx512vl")]
#[inline]
fn mont_sqr_8way<const L: usize>(
    a: &[std::arch::x86_64::__m512i; L],
    n: &[std::arch::x86_64::__m512i; L],
    n0_inv: std::arch::x86_64::__m512i,
) -> [std::arch::x86_64::__m512i; L] {
    use std::arch::x86_64::*;
    let mut t = [_mm512_setzero_si512(); 81];
    for i in 0..L {
        for j in i + 1..L {
            t[i + j] = _mm512_madd52lo_epu64(t[i + j], a[i], a[j]);
            t[i + j + 1] = _mm512_madd52hi_epu64(t[i + j + 1], a[i], a[j]);
        }
    }
    for i in 0..L {
        let (low, high) = (t[2 * i], t[2 * i + 1]);
        t[2 * i] = _mm512_madd52lo_epu64(_mm512_add_epi64(low, low), a[i], a[i]);
        t[2 * i + 1] = _mm512_madd52hi_epu64(_mm512_add_epi64(high, high), a[i], a[i]);
    }
    reduce_limbs(t, n, n0_inv)
}

/// `t * R_52^{-1} mod n` of up to `2 * L` limbs, not quite reduced. A limb is a
/// sum of at most `4 * L` halves of products, which 64 bits have room for.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512ifma,avx512vl")]
#[inline]
fn reduce_limbs<const L: usize>(
    mut t: [std::arch::x86_64::__m512i; 81],
    n: &[std::arch::x86_64::__m512i; L],
    n0_inv: std::arch::x86_64::__m512i,
) -> [std::arch::x86_64::__m512i; L] {
    use std::arch::x86_64::*;
    for i in 0..L {
        let m = _mm512_madd52lo_epu64(_mm512_setzero_si512(), t[i], n0_inv);
        let low = _mm512_madd52lo_epu64(t[i], m, n[0]);
        t[i + 1] = _mm512_add_epi64(t[i + 1], _mm512_srli_epi64::<52>(low));
        t[i + 1] = _mm512_madd52hi_epu64(t[i + 1], m, n[0]);
        for j in 1..L {
            t[i + j] = _mm512_madd52lo_epu64(t[i + j], m, n[j]);
            t[i + j + 1] = _mm512_madd52hi_epu64(t[i + j + 1], m, n[j]);
        }
    }
    carry_limbs(&t[L..])
}

/// 8-way parallel Montgomery reduction (`a * R_52^{-1} mod n`) with final canonical subtraction.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512ifma,avx512vl")]
#[inline]
fn mont_reduce_8way<const L: usize>(
    a: &[std::arch::x86_64::__m512i; L],
    n: &[std::arch::x86_64::__m512i; L],
    n0_inv: std::arch::x86_64::__m512i,
) -> [std::arch::x86_64::__m512i; L] {
    use std::arch::x86_64::*;
    let zero = _mm512_setzero_si512();
    let mut t = [zero; 81];
    t[..L].copy_from_slice(a);
    let res = reduce_limbs::<L>(t, n, n0_inv);

    // Conditional subtraction `res - n` per lane when `res >= n`.
    let mask52 = _mm512_set1_epi64(MASK52 as i64);
    let mut diff = [zero; L];
    let mut borrow = zero;
    for j in 0..L {
        let d = _mm512_sub_epi64(_mm512_sub_epi64(res[j], n[j]), borrow);
        diff[j] = _mm512_and_si512(d, mask52);
        // Arithmetic sign bit: `d < 0` iff bit 63 is 1 -> borrow = 1.
        borrow = _mm512_srli_epi64::<63>(d);
    }
    // Lanes with `borrow == 0` had `res >= n`, so pick `diff`; else keep `res`.
    let ge_mask = _mm512_cmpeq_epi64_mask(borrow, zero);
    let mut out = [zero; L];
    for j in 0..L {
        out[j] = _mm512_mask_blend_epi64(ge_mask, res[j], diff[j]);
    }
    out
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512ifma,avx512vl")]
pub(super) fn decrypt_8way_ifma_fixed<const L: usize>(
    ifma: &IfmaKey,
    exp_limbs: &[u64],
    exp_bits: usize,
    blocks8: &[u8],
    plains8: &mut [u8],
    size: usize,
    plain_size: usize,
) {
    use std::arch::x86_64::*;
    let zero = _mm512_setzero_si512();

    // Load 8 independent blocks and transpose into 8-lane radix-2^52 vectors.
    let mut lane_in = [[0u64; L]; 8];
    for lane in 0..8 {
        lane_in[lane] = load_be_radix52::<L>(&blocks8[lane * size..(lane + 1) * size]);
    }
    let mut base = [zero; L];
    let mut n_vec = [zero; L];
    let mut r_vec = [zero; L];
    let mut r2_vec = [zero; L];
    for j in 0..L {
        let arr = [
            lane_in[0][j],
            lane_in[1][j],
            lane_in[2][j],
            lane_in[3][j],
            lane_in[4][j],
            lane_in[5][j],
            lane_in[6][j],
            lane_in[7][j],
        ];
        // SAFETY: `arr` holds the 64 bytes that are read, and the load is unaligned.
        base[j] = unsafe { _mm512_loadu_si512(arr.as_ptr() as *const __m512i) };
        n_vec[j] = _mm512_set1_epi64(ifma.n[j] as i64);
        r_vec[j] = _mm512_set1_epi64(ifma.r[j] as i64);
        r2_vec[j] = _mm512_set1_epi64(ifma.r2[j] as i64);
    }
    let n0_inv = _mm512_set1_epi64(ifma.n0_inv as i64);

    let base_m = mont_mul_8way::<L>(&base, &r2_vec, &n_vec, n0_inv);
    let mut acc = r_vec;
    if exp_bits <= 64 {
        let exp = exp_limbs.first().copied().unwrap_or(0);
        for bit in (0..exp_bits).rev() {
            acc = mont_sqr_8way::<L>(&acc, &n_vec, n0_inv);
            if (exp >> bit) & 1 != 0 {
                acc = mont_mul_8way::<L>(&acc, &base_m, &n_vec, n0_inv);
            }
        }
    } else {
        // 5-bit sliding window: exponent is shared across all 8 lanes (zero divergence).
        let mut odd = [[zero; L]; 16];
        let g2 = mont_sqr_8way::<L>(&base_m, &n_vec, n0_inv);
        odd[0] = base_m;
        for i in 1..16 {
            odd[i] = mont_mul_8way::<L>(&odd[i - 1], &g2, &n_vec, n0_inv);
        }
        let mut i = exp_bits;
        let mut started = false;
        while i > 0 {
            if !exp_bit(exp_limbs, i - 1) {
                if started {
                    acc = mont_sqr_8way::<L>(&acc, &n_vec, n0_inv);
                }
                i -= 1;
            } else {
                let mut w_len = i.min(5);
                let mut val = 0usize;
                for k in 0..w_len {
                    val = (val << 1) | usize::from(exp_bit(exp_limbs, i - 1 - k));
                }
                while val & 1 == 0 {
                    val >>= 1;
                    w_len -= 1;
                }
                if started {
                    for _ in 0..w_len {
                        acc = mont_sqr_8way::<L>(&acc, &n_vec, n0_inv);
                    }
                    acc = mont_mul_8way::<L>(&acc, &odd[val >> 1], &n_vec, n0_inv);
                } else {
                    acc = odd[val >> 1];
                    started = true;
                }
                i -= w_len;
            }
        }
    }
    let reduced = mont_reduce_8way::<L>(&acc, &n_vec, n0_inv);

    // Transpose back out to 8 plaintext blocks.
    let mut lane_out = [[0u64; L]; 8];
    for j in 0..L {
        let mut arr = [0u64; 8];
        // SAFETY: `arr` holds the 64 bytes that are written, and the store is unaligned.
        unsafe { _mm512_storeu_si512(arr.as_mut_ptr() as *mut __m512i, reduced[j]) };
        for lane in 0..8 {
            lane_out[lane][j] = arr[lane];
        }
    }
    for lane in 0..8 {
        store_be_radix52::<L>(
            &lane_out[lane],
            &mut plains8[lane * plain_size..(lane + 1) * plain_size],
        );
    }
}
