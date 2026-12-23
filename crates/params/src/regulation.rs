use super::*;

const DS3_KEY: &[u8; 32] = b"ds3#jn/8_7(rsY9pg55GFN7VFL#+3n/)";
const ER_KEY: [u8; 32] = [
    0x99, 0xBF, 0xFC, 0x36, 0x6A, 0x6B, 0xC8, 0xC6, 0xF5, 0x82, 0x7D, 0x09, 0x36, 0x02, 0xD6, 0x76,
    0xC4, 0x28, 0x92, 0xA0, 0x1C, 0x20, 0x7F, 0xB0, 0x24, 0xD3, 0xAF, 0x4E, 0x49, 0x3F, 0xEF, 0x99,
];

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
    let (iv, body) = data.split_at(16);
    let mut plain = body.to_vec();
    cbc::Decryptor::<Aes256>::new(key.into(), iv.into())
        .decrypt_padded_mut::<NoPadding>(&mut plain)
        .map_err(|_| anyhow!("regulation size is not a multiple of 16"))?;
    if plain.starts_with(b"DCX") {
        dcx::decompress(&plain)
    } else {
        Ok(plain)
    }
}

#[cfg(test)]
mod tests;
