use super::*;
use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::NoPadding};

fn encrypt_cbc(plaintext: &[u8], key: &[u8; 32], iv: [u8; 16]) -> Vec<u8> {
    let mut out = [&iv[..], plaintext].concat();
    cbc::Encryptor::<Aes256>::new(key.into(), &iv.into())
        .encrypt_padded_mut::<NoPadding>(&mut out[16..], plaintext.len())
        .unwrap();
    out
}

#[test]
fn regulation_aes256_cbc_round_trip() {
    let iv = [
        0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0xFE, 0xDC, 0xBA, 0x98, 0x76, 0x54, 0x32,
        0x10,
    ];
    let small: Vec<u8> = (0..176).map(|i| (i * 29 + 7) as u8).collect();
    let enc_small = encrypt_cbc(&small, DS3_KEY, iv);
    assert_eq!(decrypt_regulation(&enc_small, Layout::Ds3).unwrap(), small);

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
