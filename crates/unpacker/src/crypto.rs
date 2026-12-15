//! RSA-encrypted BHD headers and AES-encrypted BDT payload ranges.
//!
//! FromSoftware "encrypts" headers with the RSA *private* key, so decrypting
//! is a raw public-key operation on each block: `m = c^e mod n`, written as a
//! big-endian block one byte shorter than the key (as nuxe and BinderKeys do).
use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine as _;
use num_bigint::BigUint;
use veyveytool_arena::{Arena, ArenaVec};

/// Maximum modulus width supported by the zero-alloc stack Montgomery path (64 * 64 = 4096 bits).
const MAX_LIMBS: usize = 64;
/// Radix-2^52 limb mask for AVX-512IFMA 8-way Montgomery arithmetic.
#[cfg(target_arch = "x86_64")]
const MASK52: u64 = (1u64 << 52) - 1;

#[derive(Clone, Debug)]
struct MontKey {
    /// Modulus `n` in little-endian `u64` limbs (`n[k - 1] != 0`).
    n: [u64; MAX_LIMBS],
    /// `R mod n` where `R = 2^(64 * k)` (Montgomery form of 1).
    r: [u64; MAX_LIMBS],
    /// `R^2 mod n` (for converting inputs into Montgomery form).
    r2: [u64; MAX_LIMBS],
    /// `-n[0]^{-1} mod 2^64`.
    n0_inv: u64,
    /// Active limb count (`1..=MAX_LIMBS`).
    k: usize,
    /// Exponent in little-endian `u64` limbs.
    exp_limbs: Vec<u64>,
    /// Bit length of `exponent` (0 if exponent is 0).
    exp_bits: usize,
    /// Optional radix-2^52 precomputed key for 8-way AVX-512IFMA (1024-bit: 20 limbs, 2048-bit: 40 limbs).
    #[cfg(target_arch = "x86_64")]
    ifma: Option<Box<IfmaKey>>,
}

#[cfg(target_arch = "x86_64")]
#[derive(Clone, Debug)]
struct IfmaKey {
    /// Modulus in radix 2^52 (`l` limbs, 20 for RSA-1024, 40 for RSA-2048).
    n: [u64; 40],
    /// `R_52 mod n` in radix 2^52 where `R_52 = 2^(52 * l)`.
    r: [u64; 40],
    /// `R_52^2 mod n` in radix 2^52.
    r2: [u64; 40],
    /// `-n[0]^{-1} mod 2^52`.
    n0_inv: u64,
    /// Active 52-bit limb count (`20` or `40`).
    l: usize,
}

#[derive(Clone, Debug)]
pub struct RsaKey {
    modulus: BigUint,
    exponent: BigUint,
    size: usize,
    mont: Option<MontKey>,
}

impl RsaKey {
    /// Parse a PKCS#1 (`RSA PUBLIC KEY`) or SPKI (`PUBLIC KEY`) PEM.
    pub fn from_pem(pem: &str) -> Result<Self> {
        let mut body = String::with_capacity(pem.len());
        for line in pem.lines() {
            if !line.starts_with("-----") {
                body.push_str(line.trim());
            }
        }
        let der = base64::engine::general_purpose::STANDARD
            .decode(body)
            .context("decode PEM base64")?;
        let mut outer = Der::new(&der).sequence()?;
        // SPKI wraps the PKCS#1 key in an algorithm sequence and a bit string.
        let mut key = if outer.peek() == Some(0x30) {
            outer.sequence()?; // algorithm identifier
            let bits = outer.element(0x03)?;
            ensure!(bits.first() == Some(&0), "unexpected unused bits in key");
            Der::new(&bits[1..]).sequence()?
        } else {
            outer
        };
        let modulus = BigUint::from_bytes_be(key.element(0x02)?);
        let exponent = BigUint::from_bytes_be(key.element(0x02)?);
        let size = modulus.bits().div_ceil(8) as usize;
        ensure!(size > 1, "RSA modulus is too small");
        let mont = MontKey::new(&modulus, &exponent);
        Ok(Self {
            modulus,
            exponent,
            size,
            mont,
        })
    }

    #[inline]
    fn decrypted_len(&self, encrypted_len: usize) -> Result<usize> {
        let size = self.size;
        ensure!(
            encrypted_len.is_multiple_of(size),
            "header length {encrypted_len} is not a multiple of the {size}-byte key"
        );
        Ok((encrypted_len / size) * (size - 1))
    }

    /// Decrypt a whole header. Blocks are processed in parallel when large.
    pub fn decrypt(&self, encrypted: &[u8]) -> Result<Vec<u8>> {
        let out_len = self.decrypted_len(encrypted.len())?;
        let mut out = vec![0u8; out_len];
        self.decrypt_into_slice(encrypted, &mut out);
        Ok(out)
    }

    /// Decrypt a whole header directly into a scratch [`ArenaVec`].
    pub fn decrypt_in<'a>(&self, encrypted: &[u8], arena: &'a Arena) -> Result<ArenaVec<'a, u8>> {
        let out_len = self.decrypted_len(encrypted.len())?;
        let mut out = ArenaVec::with_capacity_in(out_len, arena);
        out.resize(out_len, 0);
        self.decrypt_into_slice(encrypted, &mut out);
        Ok(out)
    }

    fn decrypt_into_slice(&self, encrypted: &[u8], out: &mut [u8]) {
        let size = self.size;
        let plain_size = size - 1;
        let blocks = encrypted.len() / size;

        #[cfg(target_arch = "x86_64")]
        if let Some(mont) = &self.mont
            && let Some(ifma) = &mont.ifma
            && blocks >= 8
            && has_avx512ifma()
        {
            let full_groups = blocks / 8;
            let enc_prefix = &encrypted[..full_groups * 8 * size];
            let out_prefix = &mut out[..full_groups * 8 * plain_size];
            if full_groups >= 4 {
                use rayon::prelude::*;
                enc_prefix
                    .par_chunks_exact(8 * size)
                    .zip(out_prefix.par_chunks_exact_mut(8 * plain_size))
                    .for_each(|(g_in, g_out)| {
                        // SAFETY: AVX-512IFMA+VL verified at compile time or runtime.
                        unsafe { mont.decrypt_8way_ifma(ifma, g_in, g_out, size, plain_size) };
                    });
            } else {
                for (g_in, g_out) in enc_prefix
                    .chunks_exact(8 * size)
                    .zip(out_prefix.chunks_exact_mut(8 * plain_size))
                {
                    // SAFETY: AVX-512IFMA+VL verified at compile time or runtime.
                    unsafe { mont.decrypt_8way_ifma(ifma, g_in, g_out, size, plain_size) };
                }
            }
            let tail_enc = &encrypted[full_groups * 8 * size..];
            let tail_out = &mut out[full_groups * 8 * plain_size..];
            for (block, plain) in tail_enc
                .chunks_exact(size)
                .zip(tail_out.chunks_exact_mut(plain_size))
            {
                mont.decrypt_block(block, plain);
            }
            return;
        }

        if blocks >= 128 {
            use rayon::prelude::*;
            encrypted
                .par_chunks_exact(size)
                .zip(out.par_chunks_exact_mut(plain_size))
                .for_each(|(block, plain)| self.decrypt_block(block, plain));
        } else {
            for (block, plain) in encrypted
                .chunks_exact(size)
                .zip(out.chunks_exact_mut(plain_size))
            {
                self.decrypt_block(block, plain);
            }
        }
    }

    #[inline]
    fn decrypt_block(&self, block: &[u8], plain: &mut [u8]) {
        if let Some(mont) = &self.mont {
            mont.decrypt_block(block, plain);
        } else {
            self.decrypt_block_bigint(block, plain);
        }
    }

    #[cold]
    fn decrypt_block_bigint(&self, block: &[u8], plain: &mut [u8]) {
        let plain_size = plain.len();
        let value = BigUint::from_bytes_be(block).modpow(&self.exponent, &self.modulus);
        let bytes = value.to_bytes_be();
        let bytes = &bytes[bytes.len().saturating_sub(plain_size)..];
        let pad = plain_size - bytes.len();
        plain[..pad].fill(0);
        plain[pad..].copy_from_slice(bytes);
    }
}

/// Computes `-n0^{-1} mod 2^64` for odd `n0` using 6 Newton-Raphson iterations.
#[inline]
fn mont_n0_inv(n0: u64) -> u64 {
    debug_assert!(n0 & 1 == 1);
    let mut x = 1u64;
    for _ in 0..6 {
        x = x.wrapping_mul(2u64.wrapping_sub(n0.wrapping_mul(x)));
    }
    debug_assert_eq!(n0.wrapping_mul(x), 1);
    x.wrapping_neg()
}

fn copy_digits_to_limbs(digits: &[u64]) -> [u64; MAX_LIMBS] {
    let mut out = [0u64; MAX_LIMBS];
    let len = digits.len().min(MAX_LIMBS);
    out[..len].copy_from_slice(&digits[..len]);
    out
}

#[inline]
fn load_be_limbs(block: &[u8], out: &mut [u64]) {
    out.fill(0);
    let mut pos = block.len();
    let mut limb = 0usize;
    while pos >= 8 {
        pos -= 8;
        out[limb] = u64::from_be_bytes([
            block[pos],
            block[pos + 1],
            block[pos + 2],
            block[pos + 3],
            block[pos + 4],
            block[pos + 5],
            block[pos + 6],
            block[pos + 7],
        ]);
        limb += 1;
    }
    if pos > 0 {
        let mut tmp = [0u8; 8];
        tmp[8 - pos..].copy_from_slice(&block[..pos]);
        out[limb] = u64::from_be_bytes(tmp);
    }
}

#[inline]
fn store_be_limbs(limbs: &[u64], plain: &mut [u8]) {
    let mut pos = plain.len();
    let mut limb = 0usize;
    while pos >= 8 {
        pos -= 8;
        let v = limbs.get(limb).copied().unwrap_or(0);
        plain[pos..pos + 8].copy_from_slice(&v.to_be_bytes());
        limb += 1;
    }
    if pos > 0 {
        let v = limbs.get(limb).copied().unwrap_or(0);
        let bytes = v.to_be_bytes();
        plain[..pos].copy_from_slice(&bytes[8 - pos..]);
    }
}

impl MontKey {
    fn new(modulus: &BigUint, exponent: &BigUint) -> Option<Self> {
        // Montgomery multiplication requires an odd modulus > 1 fitting within MAX_LIMBS.
        if !modulus.bit(0) {
            return None;
        }
        let n_digits = modulus.to_u64_digits();
        let k = n_digits.len();
        if k == 0 || k > MAX_LIMBS {
            return None;
        }
        let n = copy_digits_to_limbs(&n_digits);
        let n0_inv = mont_n0_inv(n[0]);
        let r_big = (BigUint::from(1u64) << (64 * k)) % modulus;
        let r2_big = (BigUint::from(1u64) << (128 * k)) % modulus;
        let r = copy_digits_to_limbs(&r_big.to_u64_digits());
        let r2 = copy_digits_to_limbs(&r2_big.to_u64_digits());
        let exp_limbs = exponent.to_u64_digits();
        let exp_bits = exponent.bits() as usize;
        #[cfg(target_arch = "x86_64")]
        let ifma = IfmaKey::new(modulus, k).map(Box::new);
        Some(Self {
            n,
            r,
            r2,
            n0_inv,
            k,
            exp_limbs,
            exp_bits,
            #[cfg(target_arch = "x86_64")]
            ifma,
        })
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx512ifma,avx512vl")]
    unsafe fn decrypt_8way_ifma(
        &self,
        ifma: &IfmaKey,
        blocks8: &[u8],
        plains8: &mut [u8],
        size: usize,
        plain_size: usize,
    ) {
        match ifma.l {
            20 => unsafe {
                decrypt_8way_ifma_fixed::<20>(
                    ifma,
                    &self.exp_limbs,
                    self.exp_bits,
                    blocks8,
                    plains8,
                    size,
                    plain_size,
                )
            },
            40 => unsafe {
                decrypt_8way_ifma_fixed::<40>(
                    ifma,
                    &self.exp_limbs,
                    self.exp_bits,
                    blocks8,
                    plains8,
                    size,
                    plain_size,
                )
            },
            _ => unreachable!(),
        }
    }

    #[inline]
    fn decrypt_block(&self, block: &[u8], plain: &mut [u8]) {
        match self.k {
            // 1024-bit RSA (DS2, DS3, Sekiro)
            16 => self.decrypt_fixed::<16>(block, plain),
            // 2048-bit RSA (Elden Ring, Nightreign)
            32 => self.decrypt_fixed::<32>(block, plain),
            // Any other modulus up to 4096-bit
            _ => self.decrypt_dyn(block, plain),
        }
    }

    fn decrypt_fixed<const K: usize>(&self, block: &[u8], plain: &mut [u8]) {
        let mut c = [0u64; K];
        load_be_limbs(block, &mut c);
        let n: &[u64; K] = self.n[..K].try_into().expect("K limbs");
        let r: &[u64; K] = self.r[..K].try_into().expect("K limbs");
        let r2: &[u64; K] = self.r2[..K].try_into().expect("K limbs");
        #[cfg(all(
            target_arch = "x86_64",
            target_feature = "bmi2",
            target_feature = "adx"
        ))]
        let res = unsafe {
            modpow_fixed_bmi2_adx::<K>(&c, n, r, r2, self.n0_inv, &self.exp_limbs, self.exp_bits)
        };
        #[cfg(all(
            target_arch = "x86_64",
            not(all(target_feature = "bmi2", target_feature = "adx"))
        ))]
        let res = if is_x86_feature_detected!("bmi2") && is_x86_feature_detected!("adx") {
            // SAFETY: BMI2 and ADX support verified at runtime.
            unsafe {
                modpow_fixed_bmi2_adx::<K>(
                    &c,
                    n,
                    r,
                    r2,
                    self.n0_inv,
                    &self.exp_limbs,
                    self.exp_bits,
                )
            }
        } else {
            modpow_fixed::<K>(&c, n, r, r2, self.n0_inv, &self.exp_limbs, self.exp_bits)
        };
        #[cfg(not(target_arch = "x86_64"))]
        let res = modpow_fixed::<K>(&c, n, r, r2, self.n0_inv, &self.exp_limbs, self.exp_bits);
        store_be_limbs(&res, plain);
    }

    fn decrypt_dyn(&self, block: &[u8], plain: &mut [u8]) {
        let k = self.k;
        let mut c = [0u64; MAX_LIMBS];
        load_be_limbs(block, &mut c[..k]);
        let res = modpow_dyn(
            &c,
            &self.n,
            &self.r,
            &self.r2,
            self.n0_inv,
            k,
            &self.exp_limbs,
            self.exp_bits,
        );
        store_be_limbs(&res[..k], plain);
    }
}

/// CIOS Montgomery multiplication for compile-time limb width `K` (`a * b * R^{-1} mod n`).
/// Works for any `a < 2^(64*K)` and `b < n`.
#[inline]
fn mont_mul_fixed<const K: usize>(
    a: &[u64; K],
    b: &[u64; K],
    n: &[u64; K],
    n0_inv: u64,
) -> [u64; K] {
    let mut t = [0u64; K];
    let mut t_hi: u64 = 0;
    for &ai in a {
        let ai = ai as u128;
        let mut carry: u128 = 0;
        for j in 0..K {
            let sum = (t[j] as u128) + ai * (b[j] as u128) + carry;
            t[j] = sum as u64;
            carry = sum >> 64;
        }
        let sum_k = (t_hi as u128) + carry;
        let t_k = sum_k as u64;
        let t_k1 = (sum_k >> 64) as u64;

        let m = t[0].wrapping_mul(n0_inv) as u128;
        let mut carry = ((t[0] as u128) + m * (n[0] as u128)) >> 64;
        for j in 1..K {
            let sum = (t[j] as u128) + m * (n[j] as u128) + carry;
            t[j - 1] = sum as u64;
            carry = sum >> 64;
        }
        let sum_k = (t_k as u128) + carry;
        t[K - 1] = sum_k as u64;
        t_hi = t_k1 + (sum_k >> 64) as u64;
    }

    let mut sub = [0u64; K];
    let mut borrow: u128 = 0;
    for j in 0..K {
        let diff = (t[j] as u128)
            .wrapping_sub(n[j] as u128)
            .wrapping_sub(borrow);
        sub[j] = diff as u64;
        borrow = (diff >> 127) & 1;
    }
    if (t_hi as u128) < borrow { t } else { sub }
}

/// Separated symmetric Montgomery squaring (`a * a * R^{-1} mod n`) for compile-time width `K`.
/// Exploits `a[i] * a[j] == a[j] * a[i]` to halve the schoolbook multiplications vs `mont_mul_fixed`.
#[inline(always)]
fn mont_sqr_fixed<const K: usize>(a: &[u64; K], n: &[u64; K], n0_inv: u64) -> [u64; K] {
    // Only zero `2 * K` limbs (32 for RSA-1024, 64 for RSA-2048).
    let mut prod = [0u64; 64];
    let p = &mut prod[..2 * K];
    // 1. Off-diagonal terms: sum_{i < j} a[i] * a[j] * 2^(64*(i+j))
    for i in 0..K {
        let ai = a[i] as u128;
        let mut carry = 0u128;
        for j in (i + 1)..K {
            let sum = (p[i + j] as u128) + ai * (a[j] as u128) + carry;
            p[i + j] = sum as u64;
            carry = sum >> 64;
        }
        p[i + K] = carry as u64;
    }
    // 2. Double off-diagonal terms and add diagonal squares a[i]^2
    let mut carry = 0u128;
    for (i, &ai) in a.iter().enumerate() {
        let diag = (ai as u128) * (ai as u128);
        let lo_idx = 2 * i;
        let hi_idx = lo_idx + 1;
        let d_lo = ((p[lo_idx] as u128) << 1) + (diag as u64 as u128) + carry;
        p[lo_idx] = d_lo as u64;
        let d_hi = ((p[hi_idx] as u128) << 1) + (diag >> 64) + (d_lo >> 64);
        p[hi_idx] = d_hi as u64;
        carry = d_hi >> 64;
    }
    // 3. Montgomery reduction of 2*K-limb product in place
    let mut top_carry = carry as u64;
    for i in 0..K {
        let m = p[i].wrapping_mul(n0_inv) as u128;
        let mut c = ((p[i] as u128) + m * (n[0] as u128)) >> 64;
        for j in 1..K {
            let sum = (p[i + j] as u128) + m * (n[j] as u128) + c;
            p[i + j] = sum as u64;
            c = sum >> 64;
        }
        let mut k = i + K;
        while c != 0 && k < 2 * K {
            let sum = (p[k] as u128) + c;
            p[k] = sum as u64;
            c = sum >> 64;
            k += 1;
        }
        top_carry += c as u64;
    }
    let mut t = [0u64; K];
    t.copy_from_slice(&p[K..2 * K]);
    let mut sub = [0u64; K];
    let mut borrow: u128 = 0;
    for j in 0..K {
        let diff = (t[j] as u128)
            .wrapping_sub(n[j] as u128)
            .wrapping_sub(borrow);
        sub[j] = diff as u64;
        borrow = (diff >> 127) & 1;
    }
    if (top_carry as u128) < borrow { t } else { sub }
}

/// CIOS Montgomery reduction (`a * R^{-1} mod n`) for compile-time limb width `K`.
#[inline]
fn mont_reduce_fixed<const K: usize>(a: &[u64; K], n: &[u64; K], n0_inv: u64) -> [u64; K] {
    let mut t = *a;
    let mut t_hi: u64 = 0;
    for _ in 0..K {
        let m = t[0].wrapping_mul(n0_inv) as u128;
        let mut carry = ((t[0] as u128) + m * (n[0] as u128)) >> 64;
        for j in 1..K {
            let sum = (t[j] as u128) + m * (n[j] as u128) + carry;
            t[j - 1] = sum as u64;
            carry = sum >> 64;
        }
        let sum_k = (t_hi as u128) + carry;
        t[K - 1] = sum_k as u64;
        t_hi = (sum_k >> 64) as u64;
    }
    let mut sub = [0u64; K];
    let mut borrow: u128 = 0;
    for j in 0..K {
        let diff = (t[j] as u128)
            .wrapping_sub(n[j] as u128)
            .wrapping_sub(borrow);
        sub[j] = diff as u64;
        borrow = (diff >> 127) & 1;
    }
    if (t_hi as u128) < borrow { t } else { sub }
}

#[inline(always)]
fn exp_bit(limbs: &[u64], bit: usize) -> bool {
    let w = limbs.get(bit / 64).copied().unwrap_or(0);
    ((w >> (bit % 64)) & 1) != 0
}

#[inline(always)]
fn modpow_fixed<const K: usize>(
    base: &[u64; K],
    n: &[u64; K],
    r: &[u64; K],
    r2: &[u64; K],
    n0_inv: u64,
    exp_limbs: &[u64],
    exp_bits: usize,
) -> [u64; K] {
    let base_m = mont_mul_fixed(base, r2, n, n0_inv);
    let mut acc = *r;
    if exp_bits <= 64 {
        let exp = exp_limbs.first().copied().unwrap_or(0);
        for bit in (0..exp_bits).rev() {
            acc = mont_sqr_fixed(&acc, n, n0_inv);
            if (exp >> bit) & 1 != 0 {
                acc = mont_mul_fixed(&acc, &base_m, n, n0_inv);
            }
        }
    } else {
        // 5-bit sliding window exponentiation with precomputed odd powers g^1, g^3, ..., g^31.
        let mut odd = [[0u64; K]; 16];
        let g2 = mont_sqr_fixed(&base_m, n, n0_inv);
        odd[0] = base_m;
        for i in 1..16 {
            odd[i] = mont_mul_fixed(&odd[i - 1], &g2, n, n0_inv);
        }
        let mut i = exp_bits;
        let mut started = false;
        while i > 0 {
            if !exp_bit(exp_limbs, i - 1) {
                if started {
                    acc = mont_sqr_fixed(&acc, n, n0_inv);
                }
                i -= 1;
            } else {
                // Consume up to 5 bits, trimming trailing zeros so window value is odd.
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
                        acc = mont_sqr_fixed(&acc, n, n0_inv);
                    }
                    acc = mont_mul_fixed(&acc, &odd[val >> 1], n, n0_inv);
                } else {
                    acc = odd[val >> 1];
                    started = true;
                }
                i -= w_len;
            }
        }
    }
    mont_reduce_fixed(&acc, n, n0_inv)
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn has_avx512ifma() -> bool {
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
    fn new(modulus: &BigUint, k64: usize) -> Option<Self> {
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
unsafe fn mont_mul_8way<const L: usize>(
    a: &[std::arch::x86_64::__m512i; L],
    b: &[std::arch::x86_64::__m512i; L],
    n: &[std::arch::x86_64::__m512i; L],
    n0_inv: std::arch::x86_64::__m512i,
) -> [std::arch::x86_64::__m512i; L] {
    use std::arch::x86_64::*;
    let zero = _mm512_setzero_si512();
    let mask52 = _mm512_set1_epi64(MASK52 as i64);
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
    // Single carry propagation pass normalizes every limb to `< 2^52`.
    let mut out = [zero; L];
    let mut carry = zero;
    for j in 0..L {
        let sum = _mm512_add_epi64(t[j], carry);
        out[j] = _mm512_and_si512(sum, mask52);
        carry = _mm512_srli_epi64::<52>(sum);
    }
    out
}

/// 8-way parallel Montgomery reduction (`a * R_52^{-1} mod n`) with final canonical subtraction.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512ifma,avx512vl")]
#[inline]
unsafe fn mont_reduce_8way<const L: usize>(
    a: &[std::arch::x86_64::__m512i; L],
    n: &[std::arch::x86_64::__m512i; L],
    n0_inv: std::arch::x86_64::__m512i,
) -> [std::arch::x86_64::__m512i; L] {
    use std::arch::x86_64::*;
    let zero = _mm512_setzero_si512();
    let one_limb = _mm512_set1_epi64(1);
    let mut one = [zero; L];
    one[0] = one_limb;
    let res = unsafe { mont_mul_8way::<L>(a, &one, n, n0_inv) };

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
unsafe fn decrypt_8way_ifma_fixed<const L: usize>(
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
        base[j] = unsafe { _mm512_loadu_si512(arr.as_ptr() as *const __m512i) };
        n_vec[j] = _mm512_set1_epi64(ifma.n[j] as i64);
        r_vec[j] = _mm512_set1_epi64(ifma.r[j] as i64);
        r2_vec[j] = _mm512_set1_epi64(ifma.r2[j] as i64);
    }
    let n0_inv = _mm512_set1_epi64(ifma.n0_inv as i64);

    let base_m = unsafe { mont_mul_8way::<L>(&base, &r2_vec, &n_vec, n0_inv) };
    let mut acc = r_vec;
    if exp_bits <= 64 {
        let exp = exp_limbs.first().copied().unwrap_or(0);
        for bit in (0..exp_bits).rev() {
            acc = unsafe { mont_mul_8way::<L>(&acc, &acc, &n_vec, n0_inv) };
            if (exp >> bit) & 1 != 0 {
                acc = unsafe { mont_mul_8way::<L>(&acc, &base_m, &n_vec, n0_inv) };
            }
        }
    } else {
        // 5-bit sliding window: exponent is shared across all 8 lanes (zero divergence).
        let mut odd = [[zero; L]; 16];
        let g2 = unsafe { mont_mul_8way::<L>(&base_m, &base_m, &n_vec, n0_inv) };
        odd[0] = base_m;
        for i in 1..16 {
            odd[i] = unsafe { mont_mul_8way::<L>(&odd[i - 1], &g2, &n_vec, n0_inv) };
        }
        let mut i = exp_bits;
        let mut started = false;
        while i > 0 {
            if !exp_bit(exp_limbs, i - 1) {
                if started {
                    acc = unsafe { mont_mul_8way::<L>(&acc, &acc, &n_vec, n0_inv) };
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
                        acc = unsafe { mont_mul_8way::<L>(&acc, &acc, &n_vec, n0_inv) };
                    }
                    acc = unsafe { mont_mul_8way::<L>(&acc, &odd[val >> 1], &n_vec, n0_inv) };
                } else {
                    acc = odd[val >> 1];
                    started = true;
                }
                i -= w_len;
            }
        }
    }
    let reduced = unsafe { mont_reduce_8way::<L>(&acc, &n_vec, n0_inv) };

    // Transpose back out to 8 plaintext blocks.
    let mut lane_out = [[0u64; L]; 8];
    for j in 0..L {
        let mut arr = [0u64; 8];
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

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "bmi2,adx")]
unsafe fn modpow_fixed_bmi2_adx<const K: usize>(
    base: &[u64; K],
    n: &[u64; K],
    r: &[u64; K],
    r2: &[u64; K],
    n0_inv: u64,
    exp_limbs: &[u64],
    exp_bits: usize,
) -> [u64; K] {
    modpow_fixed::<K>(base, n, r, r2, n0_inv, exp_limbs, exp_bits)
}

/// CIOS Montgomery multiplication for dynamic limb width `k <= MAX_LIMBS`.
#[inline]
fn mont_mul_dyn(
    a: &[u64; MAX_LIMBS],
    b: &[u64; MAX_LIMBS],
    n: &[u64; MAX_LIMBS],
    n0_inv: u64,
    k: usize,
) -> [u64; MAX_LIMBS] {
    let mut t = [0u64; MAX_LIMBS];
    let mut t_hi: u64 = 0;
    for &ai in &a[..k] {
        let ai = ai as u128;
        let mut carry: u128 = 0;
        for j in 0..k {
            let sum = (t[j] as u128) + ai * (b[j] as u128) + carry;
            t[j] = sum as u64;
            carry = sum >> 64;
        }
        let sum_k = (t_hi as u128) + carry;
        let t_k = sum_k as u64;
        let t_k1 = (sum_k >> 64) as u64;

        let m = t[0].wrapping_mul(n0_inv) as u128;
        let mut carry = ((t[0] as u128) + m * (n[0] as u128)) >> 64;
        for j in 1..k {
            let sum = (t[j] as u128) + m * (n[j] as u128) + carry;
            t[j - 1] = sum as u64;
            carry = sum >> 64;
        }
        let sum_k = (t_k as u128) + carry;
        t[k - 1] = sum_k as u64;
        t_hi = t_k1 + (sum_k >> 64) as u64;
    }

    let mut sub = [0u64; MAX_LIMBS];
    let mut borrow: u128 = 0;
    for j in 0..k {
        let diff = (t[j] as u128)
            .wrapping_sub(n[j] as u128)
            .wrapping_sub(borrow);
        sub[j] = diff as u64;
        borrow = (diff >> 127) & 1;
    }
    if (t_hi as u128) < borrow { t } else { sub }
}

/// CIOS Montgomery reduction for dynamic limb width `k <= MAX_LIMBS`.
#[inline]
fn mont_reduce_dyn(
    a: &[u64; MAX_LIMBS],
    n: &[u64; MAX_LIMBS],
    n0_inv: u64,
    k: usize,
) -> [u64; MAX_LIMBS] {
    let mut t = [0u64; MAX_LIMBS];
    t[..k].copy_from_slice(&a[..k]);
    let mut t_hi: u64 = 0;
    for _ in 0..k {
        let m = t[0].wrapping_mul(n0_inv) as u128;
        let mut carry = ((t[0] as u128) + m * (n[0] as u128)) >> 64;
        for j in 1..k {
            let sum = (t[j] as u128) + m * (n[j] as u128) + carry;
            t[j - 1] = sum as u64;
            carry = sum >> 64;
        }
        let sum_k = (t_hi as u128) + carry;
        t[k - 1] = sum_k as u64;
        t_hi = (sum_k >> 64) as u64;
    }
    let mut sub = [0u64; MAX_LIMBS];
    let mut borrow: u128 = 0;
    for j in 0..k {
        let diff = (t[j] as u128)
            .wrapping_sub(n[j] as u128)
            .wrapping_sub(borrow);
        sub[j] = diff as u64;
        borrow = (diff >> 127) & 1;
    }
    if (t_hi as u128) < borrow { t } else { sub }
}

#[allow(clippy::too_many_arguments)]
fn modpow_dyn(
    base: &[u64; MAX_LIMBS],
    n: &[u64; MAX_LIMBS],
    r: &[u64; MAX_LIMBS],
    r2: &[u64; MAX_LIMBS],
    n0_inv: u64,
    k: usize,
    exp_limbs: &[u64],
    exp_bits: usize,
) -> [u64; MAX_LIMBS] {
    let base_m = mont_mul_dyn(base, r2, n, n0_inv, k);
    let mut acc = [0u64; MAX_LIMBS];
    acc[..k].copy_from_slice(&r[..k]);
    if exp_bits <= 64 {
        let exp = exp_limbs.first().copied().unwrap_or(0);
        for bit in (0..exp_bits).rev() {
            acc = mont_mul_dyn(&acc, &acc, n, n0_inv, k);
            if (exp >> bit) & 1 != 0 {
                acc = mont_mul_dyn(&acc, &base_m, n, n0_inv, k);
            }
        }
    } else {
        let mut table = [[0u64; MAX_LIMBS]; 16];
        table[0][..k].copy_from_slice(&r[..k]);
        table[1] = base_m;
        for i in 2..16 {
            table[i] = mont_mul_dyn(&table[i - 1], &base_m, n, n0_inv, k);
        }
        let mut bit = exp_bits.div_ceil(4) * 4;
        let mut started = false;
        while bit > 0 {
            bit -= 4;
            let word = exp_limbs.get(bit / 64).copied().unwrap_or(0);
            let nibble = ((word >> (bit % 64)) & 0xF) as usize;
            if started {
                acc = mont_mul_dyn(&acc, &acc, n, n0_inv, k);
                acc = mont_mul_dyn(&acc, &acc, n, n0_inv, k);
                acc = mont_mul_dyn(&acc, &acc, n, n0_inv, k);
                acc = mont_mul_dyn(&acc, &acc, n, n0_inv, k);
                if nibble != 0 {
                    acc = mont_mul_dyn(&acc, &table[nibble], n, n0_inv, k);
                }
            } else if nibble != 0 {
                acc = table[nibble];
                started = true;
            }
        }
    }
    mont_reduce_dyn(&acc, n, n0_inv, k)
}

/// Expand an AES-128 key once for repeated window decryptions.
#[inline]
pub(crate) fn aes128_cipher(key: &[u8; 16]) -> aes::Aes128 {
    aes::Aes128::new(GenericArray::from_slice(key))
}

/// Decrypt a block-aligned slice in-place using 8-way pipelined AES-NI `decrypt_blocks`.
#[inline]
fn decrypt_ecb_blocks(cipher: &aes::Aes128, slice: &mut [u8]) {
    let mut blocks = [aes::Block::default(); 8];
    let (chunks8, rem) = slice.as_chunks_mut::<128>();
    for chunk in chunks8 {
        for (dst, src) in blocks.iter_mut().zip(chunk.as_chunks::<16>().0) {
            dst.copy_from_slice(src);
        }
        cipher.decrypt_blocks(&mut blocks);
        for (dst, src) in chunk.as_chunks_mut::<16>().0.iter_mut().zip(&blocks) {
            dst.copy_from_slice(src);
        }
    }
    let rem_blocks = rem.as_chunks_mut::<16>().0;
    if !rem_blocks.is_empty() {
        let n = rem_blocks.len();
        for (dst, src) in blocks[..n].iter_mut().zip(rem_blocks.iter()) {
            dst.copy_from_slice(src);
        }
        cipher.decrypt_blocks(&mut blocks[..n]);
        for (dst, src) in rem_blocks.iter_mut().zip(&blocks[..n]) {
            dst.copy_from_slice(src);
        }
    }
}

/// Decrypt AES-128-ECB `ranges` (start inclusive, end exclusive) in place.
pub fn aes_decrypt(data: &mut [u8], key: &[u8; 16], ranges: &[(i64, i64)]) -> Result<()> {
    let cipher = aes128_cipher(key);
    for &(start, end) in ranges {
        if start < 0 || end < 0 || start == end {
            continue;
        }
        let (start, end) = (start as usize, end as usize);
        ensure!(
            end <= data.len() && start < end,
            "AES range {start:#x}..{end:#x} is out of bounds"
        );
        ensure!((end - start) % 16 == 0, "AES range is not block aligned");
        decrypt_ecb_blocks(&cipher, &mut data[start..end]);
    }
    Ok(())
}

/// Decrypt the parts of AES `ranges` (relative to the entry) that fall in
/// `data`, a window of the entry starting at `offset`, using an already
/// expanded `Aes128` cipher.
pub(crate) fn aes_decrypt_window_with(
    data: &mut [u8],
    offset: u64,
    cipher: &aes::Aes128,
    ranges: &[(i64, i64)],
) -> Result<()> {
    let end = offset + data.len() as u64;
    for &(start, stop) in ranges {
        if start < 0 || stop < 0 || start == stop {
            continue;
        }
        let (start, stop) = (start as u64, stop as u64);
        let (from, to) = (start.max(offset), stop.min(end));
        if from >= to {
            continue;
        }
        ensure!(
            (from - start) % 16 == 0 && (to - from) % 16 == 0,
            "AES window {offset:#x}..{end:#x} splits a block of range {start:#x}..{stop:#x}"
        );
        let slice = &mut data[(from - offset) as usize..(to - offset) as usize];
        decrypt_ecb_blocks(cipher, slice);
    }
    Ok(())
}

/// Decrypt the parts of AES `ranges` (relative to the entry) that fall in
/// `data`, a window of the entry starting at `offset`. The window's edges
/// must sit on block boundaries of any range they cut through.
pub fn aes_decrypt_window(
    data: &mut [u8],
    offset: u64,
    key: &[u8; 16],
    ranges: &[(i64, i64)],
) -> Result<()> {
    let cipher = aes128_cipher(key);
    aes_decrypt_window_with(data, offset, &cipher, ranges)
}

/// Just enough DER to read RSA public keys.
struct Der<'a> {
    data: &'a [u8],
}

impl<'a> Der<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data }
    }
    fn peek(&self) -> Option<u8> {
        self.data.first().copied()
    }
    fn element(&mut self, tag: u8) -> Result<&'a [u8]> {
        let (&found, rest) = self.data.split_first().context("truncated DER")?;
        ensure!(found == tag, "expected DER tag {tag:#x}, found {found:#x}");
        let (&first, mut rest) = rest.split_first().context("truncated DER")?;
        let len = if first & 0x80 == 0 {
            usize::from(first)
        } else {
            let count = usize::from(first & 0x7f);
            ensure!(count <= 4 && rest.len() >= count, "bad DER length");
            let len = rest[..count]
                .iter()
                .fold(0usize, |a, b| a << 8 | usize::from(*b));
            rest = &rest[count..];
            len
        };
        if rest.len() < len {
            bail!("truncated DER element");
        }
        let (value, tail) = rest.split_at(len);
        self.data = tail;
        Ok(value)
    }
    fn sequence(&mut self) -> Result<Der<'a>> {
        Ok(Der::new(self.element(0x30)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bigint_decrypt_ref(key: &RsaKey, encrypted: &[u8]) -> Vec<u8> {
        let size = key.size;
        let plain_size = size - 1;
        let mut out = vec![0u8; (encrypted.len() / size) * plain_size];
        for (block, plain) in encrypted
            .chunks_exact(size)
            .zip(out.chunks_exact_mut(plain_size))
        {
            key.decrypt_block_bigint(block, plain);
        }
        out
    }

    fn key_from_parts(modulus: BigUint, exponent: BigUint) -> RsaKey {
        let size = modulus.bits().div_ceil(8) as usize;
        let mont = MontKey::new(&modulus, &exponent);
        RsaKey {
            modulus,
            exponent,
            size,
            mont,
        }
    }

    fn make_odd_biguint(bits: usize, seed: u64) -> BigUint {
        let bytes_len = bits.div_ceil(8);
        let mut state = seed;
        let mut bytes = vec![0u8; bytes_len];
        for b in &mut bytes {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *b = state as u8;
        }
        // Set MSB to exact bit width and LSB to 1 (odd).
        let top_bit = (bits - 1) % 8;
        bytes[0] = (bytes[0] & ((1u8 << top_bit) - 1)) | (1u8 << top_bit);
        bytes[bytes_len - 1] |= 1;
        BigUint::from_bytes_be(&bytes)
    }

    // A tiny textbook key (n = 3233, e = 17, d = 2753) wrapped as PKCS#1.
    #[test]
    fn raw_rsa_round_trip() {
        let der = [0x30, 0x07, 0x02, 0x02, 0x0c, 0xa1, 0x02, 0x01, 0x11];
        let pem = format!(
            "-----BEGIN RSA PUBLIC KEY-----\n{}\n-----END RSA PUBLIC KEY-----\n",
            base64::engine::general_purpose::STANDARD.encode(der)
        );
        let key = RsaKey::from_pem(&pem).unwrap();
        assert_eq!(key.size, 2);
        // "Encrypt" 65 with the private exponent: 65^2753 mod 3233 = 588.
        let cipher = BigUint::from(65u32).modpow(&BigUint::from(2753u32), &BigUint::from(3233u32));
        let mut block = cipher.to_bytes_be();
        while block.len() < 2 {
            block.insert(0, 0);
        }
        assert_eq!(key.decrypt(&block).unwrap(), vec![65]);
        assert_eq!(
            key.decrypt(&block).unwrap(),
            bigint_decrypt_ref(&key, &block)
        );
    }

    #[test]
    fn montgomery_matches_bigint_across_widths_and_exponents() {
        let cases = [
            // (modulus_bits, exp_bits_or_small, block_count)
            (1024, Some(65537u64), 140), // K=16, small exp, parallel (>=128 blocks)
            (1024, None, 16),            // K=16, large 1024-bit exp (4-bit window)
            (2048, Some(65537u64), 132), // K=32, small exp, parallel (>=128 blocks)
            (2048, None, 8),             // K=32, large 2048-bit exp (4-bit window)
            (1536, Some(65537u64), 12),  // K=24, dynamic path, small exp
            (1536, None, 6),             // K=24, dynamic path, large exp
            (4096, Some(65537u64), 4),   // K=64, max stack limbs
            (16, Some(17u64), 32),       // K=1, tiny modulus with values >= n
        ];
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        for (bits, small_exp, blocks) in cases {
            seed = seed.wrapping_add(0x1234_5678_9ABC_DEF0);
            let n = make_odd_biguint(bits, seed);
            let e = match small_exp {
                Some(v) => BigUint::from(v),
                None => make_odd_biguint(bits - 1, seed ^ 0xA5A5_A5A5_5A5A_5A5A),
            };
            let key = key_from_parts(n.clone(), e);
            assert!(key.mont.is_some());

            let size = key.size;
            let mut input = vec![0u8; blocks * size];
            // Include edge-case blocks: 0, 1, all-0xFF (>= n!), and pseudo-random blocks.
            if blocks >= 3 {
                input[size..2 * size - 1].fill(0);
                input[2 * size - 1] = 1;
                input[2 * size..3 * size].fill(0xFF);
            }
            let mut st = seed ^ 0xDEAD_BEEF_CAFE_BABE;
            for b in input.iter_mut().skip(3 * size) {
                st ^= st << 13;
                st ^= st >> 7;
                st ^= st << 17;
                *b = st as u8;
            }
            let got = key.decrypt(&input).unwrap();
            let expected = bigint_decrypt_ref(&key, &input);
            assert_eq!(
                got, expected,
                "mismatch for {bits}-bit key (small_exp={small_exp:?})"
            );

            // Also verify decrypt_in matches bit-for-bit.
            veyveytool_arena::scratch_streaming(|arena| {
                let got_arena = key.decrypt_in(&input, arena).unwrap();
                assert_eq!(got_arena.as_slice(), expected.as_slice());
            });
        }
    }

    #[test]
    fn montgomery_matches_bigint_on_bundled_keys() {
        if !cfg!(feature = "bundled-keys") {
            return;
        }
        let keys = crate::KeySource::default();
        for (game, bhd) in [
            (crate::GameKind::DarkSouls3, "Data1.bhd"),
            (crate::GameKind::EldenRing, "Data0.bhd"),
        ] {
            let pem = keys
                .key(game, std::path::Path::new("/nonexistent"), bhd)
                .expect("bundled key");
            let key = RsaKey::from_pem(&pem).unwrap();
            assert!(key.mont.is_some());
            let mut input = vec![0u8; 16 * key.size];
            let mut st = 0x517C_C1B7_2722_0A95u64;
            for b in &mut input {
                st ^= st << 13;
                st ^= st >> 7;
                st ^= st << 17;
                *b = st as u8;
            }
            // Keep top byte small so blocks are < modulus like real ciphertexts too.
            for blk in input.chunks_exact_mut(key.size) {
                blk[0] &= 0x3F;
            }
            assert_eq!(
                key.decrypt(&input).unwrap(),
                bigint_decrypt_ref(&key, &input)
            );
        }
    }

    #[test]
    fn pipelined_aes_matches_single_block() {
        let key = *b"0123456789abcdef";
        // Test non-multiple of 8 blocks (e.g., 19 blocks = 2*8 + 3)
        let mut data: Vec<u8> = (0..(19 * 16 + 32)).map(|i| (i * 37 + 13) as u8).collect();
        let mut expected = data.clone();
        let ranges = [(16i64, (16 + 19 * 16) as i64)];
        aes_decrypt(&mut data, &key, &ranges).unwrap();

        let cipher = aes128_cipher(&key);
        for blk in expected[16..16 + 19 * 16].as_chunks_mut::<16>().0 {
            cipher.decrypt_block(GenericArray::from_mut_slice(blk));
        }
        assert_eq!(data, expected);
    }
}
