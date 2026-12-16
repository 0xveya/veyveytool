use super::*;
use aes::cipher::BlockEncrypt;

fn encrypt_cbc(plaintext: &[u8], key: &[u8; 32], iv: [u8; 16]) -> Vec<u8> {
    assert!(plaintext.len().is_multiple_of(16));
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut out = Vec::with_capacity(16 + plaintext.len());
    out.extend_from_slice(&iv);
    let mut prev = iv;
    for chunk in plaintext.as_chunks::<16>().0 {
        let mut block = [0u8; 16];
        for i in 0..16 {
            block[i] = chunk[i] ^ prev[i];
        }
        let mut ga = GenericArray::clone_from_slice(&block);
        cipher.encrypt_block(&mut ga);
        prev.copy_from_slice(&ga);
        out.extend_from_slice(&ga);
    }
    out
}

#[test]
fn regulation_aes256_cbc_round_trip() {
    // Test both small (< 64 KiB, single-thread) and large (>= 64 KiB, parallel) + DCX payloads.
    let iv = [
        0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0xFE, 0xDC, 0xBA, 0x98, 0x76, 0x54, 0x32,
        0x10,
    ];
    // Small non-multiple-of-8-blocks raw payload (11 blocks = 176 bytes).
    let small: Vec<u8> = (0..176).map(|i| (i * 29 + 7) as u8).collect();
    let enc_small = encrypt_cbc(&small, DS3_KEY, iv);
    assert_eq!(decrypt_regulation(&enc_small, Layout::Ds3).unwrap(), small);

    // Large payload (> 128 KiB, non-multiple of 128 bytes: 8195 * 16 = 131120 bytes) exercising parallel path.
    let large: Vec<u8> = (0..(8195 * 16)).map(|i| (i * 131 + 17) as u8).collect();
    let enc_large = encrypt_cbc(&large, &ER_KEY, iv);
    assert_eq!(decrypt_regulation(&enc_large, Layout::Er).unwrap(), large);

    // DCX-compressed payload padded to 16-byte AES boundary.
    let original = b"BND4 synthetic regulation payload ".repeat(5000);
    let mut packed = dcx::compress_dflt(&original);
    let rem = packed.len() % 16;
    if rem != 0 {
        packed.resize(packed.len() + (16 - rem), 0);
    }
    let enc_dcx = encrypt_cbc(&packed, &ER_KEY, iv);
    assert_eq!(decrypt_regulation(&enc_dcx, Layout::Er).unwrap(), original);
}
