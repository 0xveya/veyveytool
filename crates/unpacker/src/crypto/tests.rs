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
        (1024, None, 16),            // K=16, large 1024-bit exp
        (2048, Some(65537u64), 132), // K=32, small exp, parallel (>=128 blocks)
        (2048, Some(0), 4),
        (2048, Some(1), 5),
        (2048, Some(0x7f), 5),         // odd all-ones exponent (2^7 - 1)
        (2048, Some(0xffff_ffff), 10), // Elden Ring Data2 exponent (2^32 - 1)
        (2048, Some(0x8123_4567), 8),
        (2048, Some(u64::MAX - 1), 4),
        (2048, Some(u64::MAX), 5),  // 64-bit all-ones exponent (2^64 - 1)
        (2048, None, 8),            // K=32, large 2048-bit exp
        (1536, Some(65537u64), 12), // K=24, dynamic path, small exp
        (1536, None, 6),            // K=24, dynamic path, large exp
        (4096, Some(65537u64), 4),  // K=64, max stack limbs
        (16, Some(17u64), 32),      // K=1, tiny modulus with values >= n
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

        // Also verify scalar block path (used on non-AVX2 CPUs and tail blocks).
        let mut scalar_out = vec![0u8; (input.len() / size) * (size - 1)];
        for (blk, plain) in input
            .chunks_exact(size)
            .zip(scalar_out.chunks_exact_mut(size - 1))
        {
            key.decrypt_block(blk, plain);
        }
        assert_eq!(
            scalar_out, expected,
            "scalar mismatch for {bits}-bit key (small_exp={small_exp:?})"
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
        (crate::GameKind::DarkSouls2Scholar, "GameDataEbl.bhd"),
        (crate::GameKind::DarkSouls3, "Data1.bhd"),
        (crate::GameKind::EldenRing, "Data0.bhd"),
        (crate::GameKind::EldenRing, "Data2.bhd"),
        (crate::GameKind::EldenRing, "DLC.bhd"),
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
