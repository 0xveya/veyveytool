//! RSA-encrypted BHD headers and AES-encrypted BDT payload ranges.
//!
//! FromSoftware "encrypts" headers with the RSA *private* key, so decrypting
//! is a raw public-key operation on each block: `m = c^e mod n`, written as a
//! big-endian block one byte shorter than the key (as nuxe and BinderKeys do).
use anyhow::{Context, Result, bail, ensure};
use base64::Engine as _;
use num_bigint::BigUint;

#[derive(Clone, Debug)]
pub struct RsaKey {
    modulus: BigUint,
    exponent: BigUint,
    size: usize,
}

impl RsaKey {
    /// Parse a PKCS#1 (`RSA PUBLIC KEY`) or SPKI (`PUBLIC KEY`) PEM.
    pub fn from_pem(pem: &str) -> Result<Self> {
        let body: String = pem
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .map(str::trim)
            .collect();
        let der = base64::engine::general_purpose::STANDARD
            .decode(body)
            .context("decode PEM base64")?;
        let mut outer = Der::new(&der).sequence()?;
        // SPKI wraps the PKCS#1 key in an algorithm sequence and a bit string.
        let key = if outer.peek() == Some(0x30) {
            outer.sequence()?; // algorithm identifier
            let bits = outer.element(0x03)?;
            ensure!(bits.first() == Some(&0), "unexpected unused bits in key");
            Der::new(&bits[1..]).sequence()?
        } else {
            outer
        };
        let mut key = key;
        let modulus = BigUint::from_bytes_be(key.element(0x02)?);
        let exponent = BigUint::from_bytes_be(key.element(0x02)?);
        let size = modulus.bits().div_ceil(8) as usize;
        ensure!(size > 1, "RSA modulus is too small");
        Ok(Self {
            modulus,
            exponent,
            size,
        })
    }

    /// Decrypt a whole header. Blocks are processed on all cores.
    pub fn decrypt(&self, encrypted: &[u8]) -> Result<Vec<u8>> {
        let size = self.size;
        ensure!(
            encrypted.len().is_multiple_of(size),
            "header length {} is not a multiple of the {size}-byte key",
            encrypted.len()
        );
        let blocks = encrypted.len() / size;
        let mut out = vec![0u8; blocks * (size - 1)];
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(blocks.max(1));
        let per = blocks.div_ceil(threads.max(1)).max(1);
        std::thread::scope(|scope| {
            for (input, output) in encrypted
                .chunks(per * size)
                .zip(out.chunks_mut(per * (size - 1)))
            {
                scope.spawn(move || {
                    for (block, plain) in input.chunks(size).zip(output.chunks_mut(size - 1)) {
                        let value =
                            BigUint::from_bytes_be(block).modpow(&self.exponent, &self.modulus);
                        let bytes = value.to_bytes_be();
                        let bytes = &bytes[bytes.len().saturating_sub(size - 1)..];
                        plain[size - 1 - bytes.len()..].copy_from_slice(bytes);
                    }
                });
            }
        });
        Ok(out)
    }
}

/// Decrypt AES-128-ECB `ranges` (start inclusive, end exclusive) in place.
pub fn aes_decrypt(data: &mut [u8], key: &[u8; 16], ranges: &[(i64, i64)]) -> Result<()> {
    use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
    let cipher = aes::Aes128::new(GenericArray::from_slice(key));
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
        for block in data[start..end].as_chunks_mut::<16>().0 {
            cipher.decrypt_block(GenericArray::from_mut_slice(block.as_mut_slice()));
        }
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
    use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
    let cipher = aes::Aes128::new(GenericArray::from_slice(key));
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
        for block in slice.as_chunks_mut::<16>().0 {
            cipher.decrypt_block(GenericArray::from_mut_slice(block.as_mut_slice()));
        }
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
mod tests {
    use super::*;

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
    }
}
