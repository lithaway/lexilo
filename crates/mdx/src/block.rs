use std::io::Read;

use flate2::read::ZlibDecoder;
use ripemd128::{Digest, Ripemd128};

use crate::error::{MdxError, Result};

/// Hard ceiling on single-block allocations to protect against malformed headers.
pub const MAX_BLOCK_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    None = 0,
    Lzo = 1,
    Zlib = 2,
}

impl TryFrom<u8> for Compression {
    type Error = MdxError;

    fn try_from(value: u8) -> Result<Self> {
        match value {
            0 => Ok(Compression::None),
            1 => Ok(Compression::Lzo),
            2 => Ok(Compression::Zlib),
            other => Err(MdxError::Unsupported(format!(
                "unsupported block compression type: {other}"
            ))),
        }
    }
}

/// Fast in-place XOR decryption used by MDict v2 (`Encrypted="2"`) on the
/// key-block-index payload (`raw[8..]`).
pub fn decrypt_v2_key_info(raw: &mut [u8]) -> Result<()> {
    if raw.len() < 8 {
        return Err(MdxError::InvalidFormat(
            "encrypted key-block-info shorter than 8-byte header".into(),
        ));
    }
    let mut seed = [0u8; 8];
    seed[0..4].copy_from_slice(&raw[4..8]);
    seed[4..8].copy_from_slice(&0x3695u32.to_le_bytes());

    let mut hasher = Ripemd128::new();
    hasher.input(seed);
    let key = hasher.result();
    let key_len = key.len(); // always 16

    let mut prev: u8 = 0x36;
    for (i, byte) in raw[8..].iter_mut().enumerate() {
        let orig = *byte;
        let swapped = ((orig & 0x0f) << 4) | ((orig & 0xf0) >> 4);
        *byte = swapped ^ key[i % key_len] ^ (i as u8) ^ prev;
        prev = orig;
    }
    Ok(())
}

/// Decode a standard MDict v1/v2 compressed storage block (8-byte header +
/// compressed payload) and verify its Adler-32 checksum and output size.
pub fn decode_block(raw: &[u8], expected_len: usize) -> Result<Vec<u8>> {
    if raw.len() < 8 {
        return Err(MdxError::InvalidFormat(
            "storage block shorter than 8-byte header".into(),
        ));
    }
    if expected_len > MAX_BLOCK_BYTES {
        return Err(MdxError::InvalidFormat(format!(
            "declared decompressed block size {expected_len} exceeds limit {MAX_BLOCK_BYTES}"
        )));
    }

    let comp_byte = raw[0];
    let enc_nibble = (comp_byte & 0xf0) >> 4;
    if enc_nibble != 0 {
        return Err(MdxError::Unsupported(format!(
            "block-level encryption mode {enc_nibble} is not supported"
        )));
    }
    let compression = Compression::try_from(comp_byte & 0x0f)?;
    let expected_crc = u32::from_be_bytes([raw[4], raw[5], raw[6], raw[7]]);
    let payload = &raw[8..];

    let data = match compression {
        Compression::None => payload.to_vec(),
        Compression::Zlib => {
            let mut decoder = ZlibDecoder::new(payload);
            let mut out = Vec::with_capacity(expected_len);
            // Cap decompressed read to `expected_len + 1` to guard against zip bombs.
            decoder
                .by_ref()
                .take((expected_len as u64).saturating_add(1))
                .read_to_end(&mut out)
                .map_err(|e| MdxError::Decompression(format!("zlib: {e}")))?;
            out
        }
        Compression::Lzo => {
            let mut out = vec![0u8; expected_len];
            let (slice, err) = rust_lzo::LZOContext::decompress_to_slice(payload, &mut out);
            if err != rust_lzo::LZOError::OK {
                return Err(MdxError::Decompression(format!("lzo error {}", err as u32)));
            }
            let actual_len = slice.len();
            out.truncate(actual_len);
            out
        }
    };

    if data.len() != expected_len {
        return Err(MdxError::Decompression(format!(
            "decompressed length mismatch: expected {expected_len}, got {}",
            data.len()
        )));
    }

    let actual_crc = adler::adler32_slice(&data);
    if actual_crc != expected_crc {
        return Err(MdxError::CrcMismatch {
            expected: expected_crc,
            actual: actual_crc,
        });
    }

    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression as FlateLevel, write::ZlibEncoder};
    use std::io::Write;

    #[test]
    fn decode_zlib_block_roundtrip_and_bounds() {
        let plain = b"hello mdict v2 block data!";
        let crc = adler::adler32_slice(plain);
        let mut enc = ZlibEncoder::new(Vec::new(), FlateLevel::default());
        enc.write_all(plain).unwrap();
        let comp = enc.finish().unwrap();

        let mut block = Vec::with_capacity(8 + comp.len());
        block.extend_from_slice(&[2, 0, 0, 0]);
        block.extend_from_slice(&crc.to_be_bytes());
        block.extend_from_slice(&comp);

        let decoded = decode_block(&block, plain.len()).unwrap();
        assert_eq!(decoded, plain);

        // Short / malformed input must return Err, never panic.
        assert!(decode_block(&[0, 1, 2], 10).is_err());
        assert!(decode_block(&block, plain.len() + 1).is_err());
    }
}
