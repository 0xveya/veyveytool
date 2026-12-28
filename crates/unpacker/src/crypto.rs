//! RSA-encrypted BHD headers and AES-encrypted BDT payload ranges.
//!
//! FromSoftware "encrypts" headers with the RSA *private* key, so decrypting
//! is a raw public-key operation on each block: `m = c^e mod n`, written as a
//! big-endian block one byte shorter than the key (as nuxe and BinderKeys do).
use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine as _;
use num_bigint::BigUint;
#[cfg(target_arch = "x86_64")]
use std::sync::OnceLock;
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
    ifma: OnceLock<Option<Box<IfmaKey>>>,
    /// Optional radix-2^28 precomputed key for 4-way AVX2 (1024-bit: 37 limbs, 2048-bit: 74 limbs).
    #[cfg(target_arch = "x86_64")]
    avx2: OnceLock<Option<Box<Avx2Key>>>,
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
    pub fn key_size(&self) -> usize {
        self.size
    }

    #[inline]
    pub fn plain_block_size(&self) -> usize {
        self.size - 1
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

    /// Decrypt `encrypted` (a whole number of key-sized blocks) directly into `out`.
    pub fn decrypt_blocks_into(&self, encrypted: &[u8], out: &mut [u8]) -> Result<()> {
        let expected = self.decrypted_len(encrypted.len())?;
        ensure!(
            out.len() == expected,
            "output slice length {} does not match expected {expected}",
            out.len()
        );
        self.decrypt_into_slice(encrypted, out);
        Ok(())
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
            && blocks >= 8
            && has_avx512ifma()
            && let Some(ifma) = mont.ifma_key(&self.modulus)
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

        #[cfg(target_arch = "x86_64")]
        if let Some(mont) = &self.mont
            && blocks >= 4
            && has_avx2()
            && let Some(avx2) = mont.avx2_key(&self.modulus)
        {
            let full_groups = blocks / 4;
            let enc_prefix = &encrypted[..full_groups * 4 * size];
            let out_prefix = &mut out[..full_groups * 4 * plain_size];
            if full_groups >= 8 {
                use rayon::prelude::*;
                enc_prefix
                    .par_chunks_exact(4 * size)
                    .zip(out_prefix.par_chunks_exact_mut(4 * plain_size))
                    .for_each(|(g_in, g_out)| {
                        // SAFETY: AVX2 verified at compile time or runtime.
                        unsafe { mont.decrypt_4way_avx2(avx2, g_in, g_out, size, plain_size) };
                    });
            } else {
                for (g_in, g_out) in enc_prefix
                    .chunks_exact(4 * size)
                    .zip(out_prefix.chunks_exact_mut(4 * plain_size))
                {
                    // SAFETY: AVX2 verified at compile time or runtime.
                    unsafe { mont.decrypt_4way_avx2(avx2, g_in, g_out, size, plain_size) };
                }
            }
            let tail_enc = &encrypted[full_groups * 4 * size..];
            let tail_out = &mut out[full_groups * 4 * plain_size..];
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
        Some(Self {
            n,
            r,
            r2,
            n0_inv,
            k,
            exp_limbs,
            exp_bits,
            #[cfg(target_arch = "x86_64")]
            ifma: OnceLock::new(),
            #[cfg(target_arch = "x86_64")]
            avx2: OnceLock::new(),
        })
    }

    #[cfg(target_arch = "x86_64")]
    fn ifma_key(&self, modulus: &BigUint) -> Option<&IfmaKey> {
        self.ifma
            .get_or_init(|| IfmaKey::new(modulus, self.k).map(Box::new))
            .as_deref()
    }

    #[cfg(target_arch = "x86_64")]
    fn avx2_key(&self, modulus: &BigUint) -> Option<&Avx2Key> {
        self.avx2
            .get_or_init(|| Avx2Key::new(modulus, self.k).map(Box::new))
            .as_deref()
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx512ifma,avx512vl")]
    fn decrypt_8way_ifma(
        &self,
        ifma: &IfmaKey,
        blocks8: &[u8],
        plains8: &mut [u8],
        size: usize,
        plain_size: usize,
    ) {
        match ifma.l {
            20 => decrypt_8way_ifma_fixed::<20>(
                ifma,
                &self.exp_limbs,
                self.exp_bits,
                blocks8,
                plains8,
                size,
                plain_size,
            ),
            40 => decrypt_8way_ifma_fixed::<40>(
                ifma,
                &self.exp_limbs,
                self.exp_bits,
                blocks8,
                plains8,
                size,
                plain_size,
            ),
            _ => unreachable!(),
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn decrypt_4way_avx2(
        &self,
        avx2: &Avx2Key,
        blocks4: &[u8],
        plains4: &mut [u8],
        size: usize,
        plain_size: usize,
    ) {
        match avx2.l {
            37 => decrypt_4way_avx2_fixed::<37>(
                avx2,
                &self.exp_limbs,
                self.exp_bits,
                blocks4,
                plains4,
                size,
                plain_size,
            ),
            74 => decrypt_4way_avx2_fixed::<74>(
                avx2,
                &self.exp_limbs,
                self.exp_bits,
                blocks4,
                plains4,
                size,
                plain_size,
            ),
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
        // SAFETY: this build is for CPUs with BMI2 and ADX.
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
#[inline(always)]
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
#[inline(always)]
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
fn is_all_ones_exp(limbs: &[u64], exp_bits: usize) -> bool {
    exp_bits > 0
        && exp_bits <= 64
        && matches!(limbs, [exp] if *exp == (u64::MAX >> (64 - exp_bits)))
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
    if exp_bits == 0 {
        return mont_reduce_fixed(r, n, n0_inv);
    }
    if is_all_ones_exp(exp_limbs, exp_bits) && exp_bits >= 4 {
        let mut acc = base_m;
        let mut cur_len = 1usize;
        let top_bit = usize::BITS - 1 - exp_bits.leading_zeros();
        for bit in (0..top_bit).rev() {
            let mut shifted = acc;
            for _ in 0..cur_len {
                shifted = mont_sqr_fixed(&shifted, n, n0_inv);
            }
            acc = mont_mul_fixed(&shifted, &acc, n, n0_inv);
            cur_len *= 2;
            if ((exp_bits >> bit) & 1) != 0 {
                acc = mont_sqr_fixed(&acc, n, n0_inv);
                acc = mont_mul_fixed(&acc, &base_m, n, n0_inv);
                cur_len += 1;
            }
        }
        return mont_reduce_fixed(&acc, n, n0_inv);
    }
    let mut acc = *r;
    // The game keys have short public exponents. A smaller window saves
    // building powers we rarely use. Sparse exponents need only the base.
    let window = match exp_limbs {
        [] => 1,
        [exp] if exp.count_ones() <= 4 => 1,
        [_] => 3,
        _ => 5,
    };
    let mut odd = [[0u64; K]; 16];
    odd[0] = base_m;
    if window > 1 {
        let g2 = mont_sqr_fixed(&base_m, n, n0_inv);
        for i in 1..(1 << (window - 1)) {
            odd[i] = mont_mul_fixed(&odd[i - 1], &g2, n, n0_inv);
        }
    }
    let mut i = exp_bits;
    while i > 0 {
        if !exp_bit(exp_limbs, i - 1) {
            acc = mont_sqr_fixed(&acc, n, n0_inv);
            i -= 1;
        } else {
            // Trim trailing zeros to select an odd power.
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
                    acc = mont_sqr_fixed(&acc, n, n0_inv);
                }
                acc = mont_mul_fixed(&acc, &odd[val >> 1], n, n0_inv);
            }
            i -= w_len;
        }
    }
    mont_reduce_fixed(&acc, n, n0_inv)
}

#[cfg(target_arch = "x86_64")]
mod avx2;
#[cfg(target_arch = "x86_64")]
mod ifma;
#[cfg(target_arch = "x86_64")]
use avx2::{Avx2Key, decrypt_4way_avx2_fixed, has_avx2};
#[cfg(target_arch = "x86_64")]
use ifma::{decrypt_8way_ifma_fixed, has_avx512ifma};

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "bmi2,adx")]
fn modpow_fixed_bmi2_adx<const K: usize>(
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

/// Decrypt a block-aligned slice in-place using AES-NI pipelined `decrypt_blocks`.
#[inline]
fn decrypt_ecb_blocks(cipher: &aes::Aes128, slice: &mut [u8]) {
    const {
        assert!(std::mem::size_of::<aes::Block>() == 16);
        assert!(std::mem::align_of::<aes::Block>() == 1);
    }
    let blocks_raw = slice.as_chunks_mut::<16>().0;
    if blocks_raw.is_empty() {
        return;
    }
    // SAFETY: `aes::Block` has size 16 and alignment 1, identical to `[u8; 16]`,
    // and `blocks_raw` is a valid uniquely-borrowed slice of `[u8; 16]`.
    let blocks: &mut [aes::Block] =
        unsafe { std::slice::from_raw_parts_mut(blocks_raw.as_mut_ptr().cast(), blocks_raw.len()) };
    cipher.decrypt_blocks(blocks);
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
mod tests;
