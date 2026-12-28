//! 4-way parallel Montgomery modular exponentiation in radix 2^28 using AVX2.
//!
//! Each lane of a `__m256i` holds one 28-bit limb of an independent RSA block,
//! so `_mm256_mul_epu32` multiplies four 28×28→56-bit products per instruction.
//! For RSA-1024 (`L = 37`, `R = 2^1036`) and RSA-2048 (`L = 74`, `R = 2^2072`),
//! every intermediate sum has at most `2 * L <= 148` terms of `< 2^56`, which
//! stays strictly below `2^64` with zero inner-loop carry propagation.
use super::*;
use std::arch::x86_64::*;

/// Radix-2^28 limb mask for 4-way AVX2 Montgomery arithmetic.
const MASK28: u64 = (1u64 << 28) - 1;
/// Maximum radix-2^28 limb count (74 covers 2072 bits >= RSA-2048).
const MAX_L28: usize = 74;

#[derive(Clone, Debug)]
pub(super) struct Avx2Key {
    /// Modulus in radix 2^28 (`l` limbs: 37 for RSA-1024, 74 for RSA-2048).
    n: [u64; MAX_L28],
    /// `R_28 mod n` where `R_28 = 2^(28 * l)`.
    r: [u64; MAX_L28],
    /// `R_28^2 mod n`.
    r2: [u64; MAX_L28],
    /// `-n[0]^{-1} mod 2^28`.
    n0_inv: u64,
    /// Active 28-bit limb count (`37` or `74`).
    pub(super) l: usize,
}

#[inline(always)]
pub(super) fn has_avx2() -> bool {
    #[cfg(target_feature = "avx2")]
    {
        true
    }
    #[cfg(not(target_feature = "avx2"))]
    {
        is_x86_feature_detected!("avx2")
    }
}

fn biguint_to_radix28(v: &BigUint, out: &mut [u64; MAX_L28], l: usize) {
    out.fill(0);
    let bytes = v.to_bytes_le();
    for (limb, slot) in out.iter_mut().enumerate().take(l) {
        let bit_start = limb * 28;
        let mut acc = 0u64;
        for b in 0..28 {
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

impl Avx2Key {
    pub(super) fn new(modulus: &BigUint, k64: usize) -> Option<Self> {
        let l = match k64 {
            16 => 37, // 37 * 28 = 1036 >= 1024 + 12
            32 => 74, // 74 * 28 = 2072 >= 2048 + 24
            _ => return None,
        };
        let mut n = [0u64; MAX_L28];
        let mut r = [0u64; MAX_L28];
        let mut r2 = [0u64; MAX_L28];
        biguint_to_radix28(modulus, &mut n, l);
        let r_big = (BigUint::from(1u64) << (28 * l)) % modulus;
        let r2_big = (BigUint::from(1u64) << (56 * l)) % modulus;
        biguint_to_radix28(&r_big, &mut r, l);
        biguint_to_radix28(&r2_big, &mut r2, l);
        let n0_inv = mont_n0_inv(n[0]) & MASK28;
        Some(Self {
            n,
            r,
            r2,
            n0_inv,
            l,
        })
    }
}

/// Convert big-endian bytes into radix-2^28 limbs (`L` limbs).
#[inline]
fn load_be_radix28<const L: usize>(block: &[u8]) -> [u64; L] {
    let mut u64s = [0u64; 33];
    let n64 = block.len().div_ceil(8).min(32);
    load_be_limbs(block, &mut u64s[..n64]);
    let mut out = [0u64; L];
    for (limb, slot) in out.iter_mut().enumerate() {
        let bit_start = limb * 28;
        let word = bit_start >> 6;
        let shift = bit_start & 63;
        let lo = if word < u64s.len() {
            u64s[word] >> shift
        } else {
            0
        };
        let hi = if shift > 36 && word + 1 < u64s.len() {
            u64s[word + 1] << (64 - shift)
        } else {
            0
        };
        *slot = (lo | hi) & MASK28;
    }
    out
}

/// Convert canonical radix-2^28 limbs (`< n`) back to big-endian bytes.
#[inline]
fn store_be_radix28<const L: usize>(limbs: &[u64; L], plain: &mut [u8]) {
    let mut u64s = [0u64; 34];
    for (limb, &val) in limbs.iter().enumerate() {
        let bit_start = limb * 28;
        let word = bit_start >> 6;
        let shift = bit_start & 63;
        u64s[word] |= val << shift;
        if shift > 36 {
            u64s[word + 1] |= val >> (64 - shift);
        }
    }
    store_be_limbs(&u64s, plain);
}

/// Final carry propagation from `t[L..2*L]` into `L` canonical 28-bit limbs.
#[target_feature(enable = "avx2")]
#[inline]
fn carry_limbs_4way<const L: usize>(limbs: &[__m256i]) -> [__m256i; L] {
    let mask = _mm256_set1_epi64x(MASK28 as i64);
    let mut out = [_mm256_setzero_si256(); L];
    let mut carry = _mm256_setzero_si256();
    for (dst, &limb) in out.iter_mut().zip(limbs) {
        let sum = _mm256_add_epi64(limb, carry);
        *dst = _mm256_and_si256(sum, mask);
        carry = _mm256_srli_epi64::<28>(sum);
    }
    out
}

/// 4x-blocked Montgomery reduction of a `2*L`-limb product `t` in radix 2^28.
///
/// Outer-loop 4x blocking loads each `n[j]` once per four `m` values and keeps
/// three running accumulators in registers, cutting L1 traffic roughly 4x.
#[target_feature(enable = "avx2")]
#[inline]
fn reduce_limbs_4way<const L: usize>(
    mut t: [__m256i; 2 * MAX_L28],
    n: &[__m256i; L],
    n0_inv: __m256i,
) -> [__m256i; L] {
    let mask = _mm256_set1_epi64x(MASK28 as i64);
    let n0 = n[0];
    let n1 = n[1];
    let n2 = n[2];
    let n3 = n[3];
    let mut i = 0usize;
    while i + 4 <= L {
        let m0 = _mm256_and_si256(_mm256_mul_epu32(t[i], n0_inv), mask);
        let c0 = _mm256_srli_epi64::<28>(_mm256_add_epi64(t[i], _mm256_mul_epu32(m0, n0)));

        let r1 = _mm256_add_epi64(_mm256_add_epi64(t[i + 1], c0), _mm256_mul_epu32(m0, n1));
        let m1 = _mm256_and_si256(_mm256_mul_epu32(r1, n0_inv), mask);
        let c1 = _mm256_srli_epi64::<28>(_mm256_add_epi64(r1, _mm256_mul_epu32(m1, n0)));

        let r2 = _mm256_add_epi64(
            _mm256_add_epi64(t[i + 2], c1),
            _mm256_add_epi64(_mm256_mul_epu32(m0, n2), _mm256_mul_epu32(m1, n1)),
        );
        let m2 = _mm256_and_si256(_mm256_mul_epu32(r2, n0_inv), mask);
        let c2 = _mm256_srli_epi64::<28>(_mm256_add_epi64(r2, _mm256_mul_epu32(m2, n0)));

        let r3 = _mm256_add_epi64(
            _mm256_add_epi64(t[i + 3], c2),
            _mm256_add_epi64(
                _mm256_mul_epu32(m0, n3),
                _mm256_add_epi64(_mm256_mul_epu32(m1, n2), _mm256_mul_epu32(m2, n1)),
            ),
        );
        let m3 = _mm256_and_si256(_mm256_mul_epu32(r3, n0_inv), mask);
        let c3 = _mm256_srli_epi64::<28>(_mm256_add_epi64(r3, _mm256_mul_epu32(m3, n0)));

        let mut s0 = _mm256_add_epi64(
            _mm256_add_epi64(t[i + 4], c3),
            _mm256_add_epi64(
                _mm256_mul_epu32(m1, n3),
                _mm256_add_epi64(_mm256_mul_epu32(m2, n2), _mm256_mul_epu32(m3, n1)),
            ),
        );
        let mut s1 = _mm256_add_epi64(
            t[i + 5],
            _mm256_add_epi64(_mm256_mul_epu32(m2, n3), _mm256_mul_epu32(m3, n2)),
        );
        let mut s2 = _mm256_add_epi64(t[i + 6], _mm256_mul_epu32(m3, n3));
        for j in 4..L {
            let nj = n[j];
            t[i + j] = _mm256_add_epi64(s0, _mm256_mul_epu32(m0, nj));
            s0 = _mm256_add_epi64(s1, _mm256_mul_epu32(m1, nj));
            s1 = _mm256_add_epi64(s2, _mm256_mul_epu32(m2, nj));
            s2 = _mm256_add_epi64(t[i + j + 3], _mm256_mul_epu32(m3, nj));
        }
        t[i + L] = s0;
        t[i + L + 1] = s1;
        t[i + L + 2] = s2;
        i += 4;
    }
    while i < L {
        let m = _mm256_and_si256(_mm256_mul_epu32(t[i], n0_inv), mask);
        let lo = _mm256_add_epi64(t[i], _mm256_mul_epu32(m, n[0]));
        t[i + 1] = _mm256_add_epi64(t[i + 1], _mm256_srli_epi64::<28>(lo));
        for j in 1..L {
            t[i + j] = _mm256_add_epi64(t[i + j], _mm256_mul_epu32(m, n[j]));
        }
        i += 1;
    }
    carry_limbs_4way::<L>(&t[L..2 * L])
}

/// 4-way 4x-blocked SOS Montgomery multiplication (`a * b * R_28^{-1} mod n`).
#[target_feature(enable = "avx2")]
#[inline]
fn mont_mul_4way<const L: usize>(
    a: &[__m256i; L],
    b: &[__m256i; L],
    n: &[__m256i; L],
    n0_inv: __m256i,
) -> [__m256i; L] {
    let zero = _mm256_setzero_si256();
    let mut t = [zero; 2 * MAX_L28];
    let mut i = 0usize;
    while i + 4 <= L {
        let a0 = a[i];
        let a1 = a[i + 1];
        let a2 = a[i + 2];
        let a3 = a[i + 3];
        let mut s0 = t[i];
        let mut s1 = t[i + 1];
        let mut s2 = t[i + 2];
        for j in 0..L {
            let bj = b[j];
            t[i + j] = _mm256_add_epi64(s0, _mm256_mul_epu32(a0, bj));
            s0 = _mm256_add_epi64(s1, _mm256_mul_epu32(a1, bj));
            s1 = _mm256_add_epi64(s2, _mm256_mul_epu32(a2, bj));
            s2 = _mm256_add_epi64(t[i + j + 3], _mm256_mul_epu32(a3, bj));
        }
        t[i + L] = s0;
        t[i + L + 1] = s1;
        t[i + L + 2] = s2;
        i += 4;
    }
    while i < L {
        let ai = a[i];
        for j in 0..L {
            t[i + j] = _mm256_add_epi64(t[i + j], _mm256_mul_epu32(ai, b[j]));
        }
        i += 1;
    }
    reduce_limbs_4way::<L>(t, n, n0_inv)
}

/// 4-way 4x-blocked symmetric SOS Montgomery squaring (`a * a * R_28^{-1} mod n`).
#[target_feature(enable = "avx2")]
#[inline]
fn mont_sqr_4way<const L: usize>(
    a: &[__m256i; L],
    n: &[__m256i; L],
    n0_inv: __m256i,
) -> [__m256i; L] {
    let zero = _mm256_setzero_si256();
    let mut t = [zero; 2 * MAX_L28];
    let mut i = 0usize;
    while i + 4 <= L {
        let a0 = a[i];
        let a1 = a[i + 1];
        let a2 = a[i + 2];
        let a3 = a[i + 3];
        t[2 * i + 1] = _mm256_add_epi64(t[2 * i + 1], _mm256_mul_epu32(a0, a1));
        t[2 * i + 2] = _mm256_add_epi64(t[2 * i + 2], _mm256_mul_epu32(a0, a2));
        t[2 * i + 3] = _mm256_add_epi64(
            t[2 * i + 3],
            _mm256_add_epi64(_mm256_mul_epu32(a0, a3), _mm256_mul_epu32(a1, a2)),
        );
        t[2 * i + 4] = _mm256_add_epi64(t[2 * i + 4], _mm256_mul_epu32(a1, a3));
        t[2 * i + 5] = _mm256_add_epi64(t[2 * i + 5], _mm256_mul_epu32(a2, a3));
        if i + 4 < L {
            let mut s0 = t[2 * i + 4];
            let mut s1 = t[2 * i + 5];
            let mut s2 = t[2 * i + 6];
            for j in (i + 4)..L {
                let aj = a[j];
                t[i + j] = _mm256_add_epi64(s0, _mm256_mul_epu32(a0, aj));
                s0 = _mm256_add_epi64(s1, _mm256_mul_epu32(a1, aj));
                s1 = _mm256_add_epi64(s2, _mm256_mul_epu32(a2, aj));
                s2 = _mm256_add_epi64(t[i + j + 3], _mm256_mul_epu32(a3, aj));
            }
            t[i + L] = s0;
            t[i + L + 1] = s1;
            t[i + L + 2] = s2;
        }
        i += 4;
    }
    while i < L {
        let ai = a[i];
        for j in (i + 1)..L {
            t[i + j] = _mm256_add_epi64(t[i + j], _mm256_mul_epu32(ai, a[j]));
        }
        i += 1;
    }
    for slot in &mut t[..2 * L] {
        *slot = _mm256_slli_epi64::<1>(*slot);
    }
    for k in 0..L {
        let ak = a[k];
        t[2 * k] = _mm256_add_epi64(t[2 * k], _mm256_mul_epu32(ak, ak));
    }
    reduce_limbs_4way::<L>(t, n, n0_inv)
}

/// 4-way Montgomery reduction (`a * R_28^{-1} mod n`) with canonical subtraction.
#[target_feature(enable = "avx2")]
#[inline]
fn mont_reduce_4way<const L: usize>(
    a: &[__m256i; L],
    n: &[__m256i; L],
    n0_inv: __m256i,
) -> [__m256i; L] {
    let zero = _mm256_setzero_si256();
    let mut t = [zero; 2 * MAX_L28];
    t[..L].copy_from_slice(a);
    let res = reduce_limbs_4way::<L>(t, n, n0_inv);

    // Conditional subtraction `res - n` per lane when `res >= n`.
    let mask = _mm256_set1_epi64x(MASK28 as i64);
    let mut diff = [zero; L];
    let mut borrow = zero;
    for j in 0..L {
        let d = _mm256_sub_epi64(_mm256_sub_epi64(res[j], n[j]), borrow);
        diff[j] = _mm256_and_si256(d, mask);
        borrow = _mm256_srli_epi64::<63>(d);
    }
    // Lanes with `borrow == 0` had `res >= n`, so pick `diff`; else keep `res`.
    let ge_mask = _mm256_cmpeq_epi64(borrow, zero);
    let mut out = [zero; L];
    for j in 0..L {
        out[j] = _mm256_blendv_epi8(res[j], diff[j], ge_mask);
    }
    out
}

/// Addition chain for all-ones exponents `2^k - 1` (e.g. `0xffffffff` in Elden Ring
/// Data2.bhd takes 31 squarings + 5 multiplications instead of 31 + 14).
#[target_feature(enable = "avx2")]
#[inline]
fn modpow_all_ones_4way<const L: usize>(
    base_m: &[__m256i; L],
    k: usize,
    n: &[__m256i; L],
    n0_inv: __m256i,
) -> [__m256i; L] {
    let mut acc = *base_m;
    let mut cur_len = 1usize;
    let top_bit = usize::BITS - 1 - k.leading_zeros();
    for bit in (0..top_bit).rev() {
        let mut shifted = acc;
        for _ in 0..cur_len {
            shifted = mont_sqr_4way::<L>(&shifted, n, n0_inv);
        }
        acc = mont_mul_4way::<L>(&shifted, &acc, n, n0_inv);
        cur_len *= 2;
        if ((k >> bit) & 1) != 0 {
            acc = mont_sqr_4way::<L>(&acc, n, n0_inv);
            acc = mont_mul_4way::<L>(&acc, base_m, n, n0_inv);
            cur_len += 1;
        }
    }
    acc
}

#[target_feature(enable = "avx2")]
pub(super) fn decrypt_4way_avx2_fixed<const L: usize>(
    key: &Avx2Key,
    exp_limbs: &[u64],
    exp_bits: usize,
    blocks4: &[u8],
    plains4: &mut [u8],
    size: usize,
    plain_size: usize,
) {
    let zero = _mm256_setzero_si256();
    let mut lane_in = [[0u64; L]; 4];
    for lane in 0..4 {
        lane_in[lane] = load_be_radix28::<L>(&blocks4[lane * size..(lane + 1) * size]);
    }
    let mut base = [zero; L];
    let mut n_vec = [zero; L];
    let mut r_vec = [zero; L];
    let mut r2_vec = [zero; L];
    for j in 0..L {
        let arr = [lane_in[0][j], lane_in[1][j], lane_in[2][j], lane_in[3][j]];
        // SAFETY: `arr` holds the 32 bytes read by this unaligned load.
        base[j] = unsafe { _mm256_loadu_si256(arr.as_ptr() as *const __m256i) };
        n_vec[j] = _mm256_set1_epi64x(key.n[j] as i64);
        r_vec[j] = _mm256_set1_epi64x(key.r[j] as i64);
        r2_vec[j] = _mm256_set1_epi64x(key.r2[j] as i64);
    }
    let n0_inv = _mm256_set1_epi64x(key.n0_inv as i64);

    let base_m = mont_mul_4way::<L>(&base, &r2_vec, &n_vec, n0_inv);
    let acc = if exp_bits == 0 {
        r_vec
    } else if is_all_ones_exp(exp_limbs, exp_bits) && exp_bits >= 4 {
        modpow_all_ones_4way::<L>(&base_m, exp_bits, &n_vec, n0_inv)
    } else {
        let mut acc = r_vec;
        let window = match exp_limbs {
            [] => 1,
            [exp] if exp.count_ones() <= 4 => 1,
            [_] => 3,
            _ => 5,
        };
        let mut odd = [[zero; L]; 16];
        odd[0] = base_m;
        if window > 1 {
            let g2 = mont_sqr_4way::<L>(&base_m, &n_vec, n0_inv);
            for i in 1..(1 << (window - 1)) {
                odd[i] = mont_mul_4way::<L>(&odd[i - 1], &g2, &n_vec, n0_inv);
            }
        }
        let mut i = exp_bits;
        while i > 0 {
            if !exp_bit(exp_limbs, i - 1) {
                acc = mont_sqr_4way::<L>(&acc, &n_vec, n0_inv);
                i -= 1;
            } else {
                let mut w_len = i.min(window);
                let mut val = 0usize;
                for k in 0..w_len {
                    val = (val << 1) | usize::from(exp_bit(exp_limbs, i - 1 - k));
                }
                while val & 1 == 0 {
                    val >>= 1;
                    w_len -= 1;
                }
                if i == exp_bits {
                    acc = odd[val >> 1];
                } else {
                    for _ in 0..w_len {
                        acc = mont_sqr_4way::<L>(&acc, &n_vec, n0_inv);
                    }
                    acc = mont_mul_4way::<L>(&acc, &odd[val >> 1], &n_vec, n0_inv);
                }
                i -= w_len;
            }
        }
        acc
    };
    let reduced = mont_reduce_4way::<L>(&acc, &n_vec, n0_inv);

    let mut lane_out = [[0u64; L]; 4];
    for j in 0..L {
        let mut arr = [0u64; 4];
        // SAFETY: `arr` holds the 32 bytes written by this unaligned store.
        unsafe { _mm256_storeu_si256(arr.as_mut_ptr() as *mut __m256i, reduced[j]) };
        for (lane, &val) in lane_out.iter_mut().zip(&arr) {
            lane[j] = val;
        }
    }
    for lane in 0..4 {
        store_be_radix28::<L>(
            &lane_out[lane],
            &mut plains4[lane * plain_size..(lane + 1) * plain_size],
        );
    }
}
