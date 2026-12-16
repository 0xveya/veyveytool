use super::*;

const DS3_KEY: &[u8; 32] = b"ds3#jn/8_7(rsY9pg55GFN7VFL#+3n/)";
const ER_KEY: [u8; 32] = [
    0x99, 0xBF, 0xFC, 0x36, 0x6A, 0x6B, 0xC8, 0xC6, 0xF5, 0x82, 0x7D, 0x09, 0x36, 0x02, 0xD6, 0x76,
    0xC4, 0x28, 0x92, 0xA0, 0x1C, 0x20, 0x7F, 0xB0, 0x24, 0xD3, 0xAF, 0x4E, 0x49, 0x3F, 0xEF, 0x99,
];

#[inline]
fn xor_in_place_scalar(dst: &mut [u8], src: &[u8]) {
    let (dst8, dst_rem) = dst.as_chunks_mut::<8>();
    let (src8, src_rem) = src.as_chunks::<8>();
    for (d, s) in dst8.iter_mut().zip(src8) {
        let v = u64::from_ne_bytes(*d) ^ u64::from_ne_bytes(*s);
        *d = v.to_ne_bytes();
    }
    for (d, &s) in dst_rem.iter_mut().zip(src_rem) {
        *d ^= s;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn xor_in_place_sse2(dst: &mut [u8], src: &[u8]) {
    use std::arch::x86_64::*;
    let len = dst.len();
    let dptr = dst.as_mut_ptr();
    let sptr = src.as_ptr();
    let mut i = 0usize;
    while i + 16 <= len {
        // SAFETY: `i + 16 <= len` and both slices have length `len`.
        unsafe {
            let a = _mm_loadu_si128(dptr.add(i) as *const __m128i);
            let b = _mm_loadu_si128(sptr.add(i) as *const __m128i);
            _mm_storeu_si128(dptr.add(i) as *mut __m128i, _mm_xor_si128(a, b));
        }
        i += 16;
    }
    xor_in_place_scalar(&mut dst[i..], &src[i..]);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
unsafe fn xor_in_place_avx512(dst: &mut [u8], src: &[u8]) {
    use std::arch::x86_64::*;
    let len = dst.len();
    let dptr = dst.as_mut_ptr();
    let sptr = src.as_ptr();
    let mut i = 0usize;
    while i + 64 <= len {
        // SAFETY: `i + 64 <= len` and both slices have length `len`.
        unsafe {
            let a = _mm512_loadu_si512(dptr.add(i) as *const __m512i);
            let b = _mm512_loadu_si512(sptr.add(i) as *const __m512i);
            _mm512_storeu_si512(dptr.add(i) as *mut __m512i, _mm512_xor_si512(a, b));
        }
        i += 64;
    }
    // SAFETY: AVX-512F implies AVX2 on x86_64, but fall through cleanly via SSE2 tail.
    unsafe { xor_in_place_sse2(&mut dst[i..], &src[i..]) };
}

#[cfg(all(target_arch = "x86_64", not(target_feature = "avx512f")))]
#[target_feature(enable = "avx2")]
unsafe fn xor_in_place_avx2(dst: &mut [u8], src: &[u8]) {
    use std::arch::x86_64::*;
    let len = dst.len();
    let dptr = dst.as_mut_ptr();
    let sptr = src.as_ptr();
    let mut i = 0usize;
    while i + 32 <= len {
        // SAFETY: `i + 32 <= len` and both slices have length `len`.
        unsafe {
            let a = _mm256_loadu_si256(dptr.add(i) as *const __m256i);
            let b = _mm256_loadu_si256(sptr.add(i) as *const __m256i);
            _mm256_storeu_si256(dptr.add(i) as *mut __m256i, _mm256_xor_si256(a, b));
        }
        i += 32;
    }
    // SAFETY: SSE2 is baseline on all x86_64 targets.
    unsafe { xor_in_place_sse2(&mut dst[i..], &src[i..]) };
}

/// Decrypt an AES-256-CBC slice using 8-way pipelined `decrypt_blocks` + SIMD XOR.
/// `prev_ct[i]` is the preceding ciphertext block (`IV` for block 0, `ct[i-1]` otherwise).
fn decrypt_cbc_chunk(cipher: &Aes256, ct: &[u8], prev_ct: &[u8], out: &mut [u8]) {
    debug_assert_eq!(ct.len(), out.len());
    debug_assert_eq!(ct.len(), prev_ct.len());
    debug_assert!(ct.len().is_multiple_of(16));

    #[cfg(all(target_arch = "x86_64", not(target_feature = "avx512f")))]
    let has_avx512 = is_x86_feature_detected!("avx512f");
    #[cfg(all(
        target_arch = "x86_64",
        not(target_feature = "avx512f"),
        not(target_feature = "avx2")
    ))]
    let has_avx2 = is_x86_feature_detected!("avx2");

    let xor_chunk = |dst: &mut [u8], src: &[u8]| {
        #[cfg(all(target_arch = "x86_64", target_feature = "avx512f"))]
        {
            // SAFETY: AVX-512F enabled at compile time.
            unsafe { xor_in_place_avx512(dst, src) };
        }
        #[cfg(all(
            target_arch = "x86_64",
            not(target_feature = "avx512f"),
            target_feature = "avx2"
        ))]
        {
            if has_avx512 {
                // SAFETY: AVX-512F verified at runtime.
                unsafe { xor_in_place_avx512(dst, src) };
            } else {
                // SAFETY: AVX2 enabled at compile time.
                unsafe { xor_in_place_avx2(dst, src) };
            }
        }
        #[cfg(all(
            target_arch = "x86_64",
            not(target_feature = "avx512f"),
            not(target_feature = "avx2")
        ))]
        {
            if has_avx512 {
                // SAFETY: AVX-512F verified at runtime.
                unsafe { xor_in_place_avx512(dst, src) };
            } else if has_avx2 {
                // SAFETY: AVX2 availability verified above.
                unsafe { xor_in_place_avx2(dst, src) };
            } else {
                // SAFETY: SSE2 is baseline on all x86_64 targets.
                unsafe { xor_in_place_sse2(dst, src) };
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        xor_in_place_scalar(dst, src);
    };

    let mut blocks = [aes::Block::default(); 8];
    let (ct_chunks8, ct_rem) = ct.as_chunks::<128>();
    let (prev_chunks8, prev_rem) = prev_ct.as_chunks::<128>();
    let (out_chunks8, out_rem) = out.as_chunks_mut::<128>();
    for ((src, prev), dst) in ct_chunks8
        .iter()
        .zip(prev_chunks8)
        .zip(out_chunks8.iter_mut())
    {
        for (b, s) in blocks.iter_mut().zip(src.as_chunks::<16>().0) {
            b.copy_from_slice(s);
        }
        cipher.decrypt_blocks(&mut blocks);
        for (d, b) in dst.as_chunks_mut::<16>().0.iter_mut().zip(&blocks) {
            d.copy_from_slice(b);
        }
        xor_chunk(dst, prev);
    }
    let rem_ct = ct_rem.as_chunks::<16>().0;
    let rem_out = out_rem.as_chunks_mut::<16>().0;
    if !rem_ct.is_empty() {
        let n = rem_ct.len();
        for (b, s) in blocks[..n].iter_mut().zip(rem_ct) {
            b.copy_from_slice(s);
        }
        cipher.decrypt_blocks(&mut blocks[..n]);
        for (d, b) in rem_out.iter_mut().zip(&blocks[..n]) {
            d.copy_from_slice(b);
        }
        xor_chunk(out_rem, prev_rem);
    }
}

/// Decrypt a regulation (IV in the first 16 bytes, AES-256-CBC, no padding)
/// and undo its DCX compression.
pub fn decrypt_regulation(data: &[u8], layout: Layout) -> Result<Vec<u8>> {
    let key = match layout {
        Layout::Ds3 => DS3_KEY,
        Layout::Er => &ER_KEY,
        Layout::Ds1 => bail!("Dark Souls has no encrypted regulation"),
    };
    ensure!(
        data.len() > 32 && data.len().is_multiple_of(16),
        "regulation size is not a multiple of 16"
    );
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let ct = &data[16..];
    let prev = &data[..ct.len()];
    veyveytool_arena::scratch_streaming(|arena| {
        let mut plain = ArenaVec::with_capacity_in(ct.len(), arena);
        plain.resize(ct.len(), 0);
        // Single-threaded 8-way pipelined AES-NI + AVX2 XOR decrypts 2 MiB in <0.5 ms
        // (avoids OS thread spawn overhead); only fan out on huge >16 MiB buffers.
        if ct.len() >= 16 << 20 {
            let threads = std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(8);
            let blocks_per = (ct.len() / 16).div_ceil(threads);
            let chunk_bytes = blocks_per * 16;
            std::thread::scope(|scope| {
                for ((ct_chunk, prev_chunk), out_chunk) in ct
                    .chunks(chunk_bytes)
                    .zip(prev.chunks(chunk_bytes))
                    .zip(plain.chunks_mut(chunk_bytes))
                {
                    scope.spawn(|| decrypt_cbc_chunk(&cipher, ct_chunk, prev_chunk, out_chunk));
                }
            });
        } else {
            decrypt_cbc_chunk(&cipher, ct, prev, &mut plain);
        }
        if plain.starts_with(b"DCX") {
            dcx::decompress(&plain)
        } else {
            Ok(plain.to_vec())
        }
    })
}

#[cfg(test)]
mod tests;
