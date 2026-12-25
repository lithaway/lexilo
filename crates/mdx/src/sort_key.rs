use std::cmp::Ordering;

use encoding_rs::Encoding;

use crate::error::{MdxError, Result};
use crate::io::encode_str;

#[inline]
fn is_big5_pair(c1: u8, c2: u8) -> bool {
    (0xa1..=0xf9).contains(&c1) && ((0x40..=0x7e).contains(&c2) || (0xa1..=0xfe).contains(&c2))
}

#[inline]
fn is_gbk_pair(c1: u8, c2: u8) -> bool {
    let code = ((c1 as u16) << 8) | (c2 as u16);
    code > 0x8140 && code < 0xfefe && c2 != 0xff
}

/// Build an MDict v1/v2 sort key from raw key bytes (in the dictionary's native
/// encoding).
///
/// - For UTF-16LE keys, `u16` code units are written in **Big-Endian** order so
///   lexicographic `&[u8]` comparison matches MDict's numeric `wchar_t` order on
///   all platforms (fixing the little-endian inversion bug in legacy readers).
/// - For GBK / Big5 multi-byte encodings, valid 2-byte characters advance by 2
///   bytes so trailing bytes are never duplicated or case-folded.
pub fn make_sort_key_into(
    raw: &[u8],
    fold_case: bool,
    strip_key: bool,
    is_utf16: bool,
    encoding_label: &str,
    out: &mut Vec<u8>,
) -> Result<()> {
    out.clear();
    if out.capacity() < raw.len() {
        out.reserve(raw.len() - out.capacity());
    }
    if is_utf16 {
        if raw.len() % 2 != 0 {
            return Err(MdxError::InvalidFormat(
                "UTF-16 key byte length must be even".into(),
            ));
        }
        for chunk in raw.as_chunks::<2>().0 {
            let mut wc = u16::from_le_bytes([chunk[0], chunk[1]]);
            if wc <= 0x00ff {
                let mut ch = wc as u8;
                if fold_case && ch.is_ascii_uppercase() {
                    ch = ch.to_ascii_lowercase();
                    wc = ch as u16;
                    out.extend_from_slice(&wc.to_be_bytes());
                    continue;
                }
                if strip_key {
                    if ch.is_ascii_alphanumeric() || ch > 127 {
                        out.extend_from_slice(&wc.to_be_bytes());
                    }
                } else {
                    out.extend_from_slice(&wc.to_be_bytes());
                }
            } else {
                out.extend_from_slice(&wc.to_be_bytes());
            }
        }
        return Ok(());
    }

    let is_gbk = encoding_label.eq_ignore_ascii_case("gbk")
        || encoding_label.eq_ignore_ascii_case("gb2312")
        || encoding_label.eq_ignore_ascii_case("gb18030");
    let is_big5 = encoding_label.eq_ignore_ascii_case("big5");

    let mut i = 0;
    while i < raw.len() {
        let mut ch = raw[i];
        if i + 1 < raw.len() {
            let next = raw[i + 1];
            if (is_big5 && is_big5_pair(ch, next)) || (is_gbk && is_gbk_pair(ch, next)) {
                out.push(ch);
                out.push(next);
                i += 2;
                continue;
            }
        }
        if fold_case && ch.is_ascii_uppercase() {
            ch = ch.to_ascii_lowercase();
            out.push(ch);
            i += 1;
            continue;
        }
        if strip_key {
            if ch.is_ascii_alphanumeric() || ch > 127 {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
        i += 1;
    }
    Ok(())
}

pub fn make_sort_key(
    raw: &[u8],
    fold_case: bool,
    strip_key: bool,
    is_utf16: bool,
    encoding_label: &str,
) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(raw.len());
    make_sort_key_into(raw, fold_case, strip_key, is_utf16, encoding_label, &mut out)?;
    Ok(out)
}

/// Encode a UTF-8 search term into the dictionary's native encoding first, then
/// compute its MDict sort key.
pub fn make_sort_key_for_query(
    query: &str,
    encoding: &'static Encoding,
    is_utf16: bool,
    encoding_label: &str,
    fold_case: bool,
    strip_key: bool,
) -> Result<Vec<u8>> {
    let encoded = encode_str(query, encoding, is_utf16);
    make_sort_key(&encoded, fold_case, strip_key, is_utf16, encoding_label)
}

/// Compare two sort keys; when `prefix` is true, an entry whose sort key starts
/// with `query` compares `Ordering::Equal`.
#[inline]
pub fn compare_sort_key(entry: &[u8], query: &[u8], prefix: bool) -> Ordering {
    let lhs = if prefix && entry.len() > query.len() {
        &entry[..query.len()]
    } else {
        entry
    };
    lhs.cmp(query)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_sort_key_preserves_code_unit_order() {
        let a = encode_str("a", encoding_rs::UTF_16LE, true);
        let z = encode_str("z", encoding_rs::UTF_16LE, true);
        let cjk = encode_str("一", encoding_rs::UTF_16LE, true); // U+4E00

        let ka = make_sort_key(&a, true, false, true, "utf-16le").unwrap();
        let kz = make_sort_key(&z, true, false, true, "utf-16le").unwrap();
        let kc = make_sort_key(&cjk, true, false, true, "utf-16le").unwrap();

        assert!(ka < kz);
        assert!(kz < kc, "U+4E00 must sort after ASCII 'z', not before");
    }

    #[test]
    fn gbk_sort_key_advances_two_bytes_per_hanzi() {
        // "中文A" in GBK: 中 = D6 D0, 文 = CE C4, A = 41
        let raw = [0xD6u8, 0xD0, 0xCE, 0xC4, b'A'];
        let key = make_sort_key(&raw, true, true, false, "gbk").unwrap();
        assert_eq!(key, vec![0xD6, 0xD0, 0xCE, 0xC4, b'a']);
    }

    #[test]
    fn strip_key_removes_ascii_punctuation() {
        let key = make_sort_key(b"a-b's!", true, true, false, "utf-8").unwrap();
        assert_eq!(key, b"abs");
    }
}
