use encoding_rs::Encoding;
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::error::{MdxError, Result};
use crate::io::{PositionedFile, decode_bytes, resolve_encoding};

/// Maximum header XML byte length (16 MiB) to guard against corrupted files.
const MAX_HEADER_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    V1,
    V2,
}

impl Version {
    pub fn is_v2(self) -> bool {
        self == Version::V2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentType {
    Html,
    Text,
    Binary,
}

#[derive(Debug, Clone)]
pub struct DbHeader {
    pub version: Version,
    pub content_type: ContentType,
    pub is_mdd: bool,
    pub title: String,
    pub description: String,
    pub encoding_label: String,
    pub encoding: &'static Encoding,
    pub is_utf16: bool,
    pub encrypted: u32,
    pub key_case_sensitive: bool,
    pub strip_key: bool,
    pub compact_stylesheet: Vec<(String, String)>,
    /// File byte offset immediately following the header + 4-byte checksum.
    pub data_start_offset: u64,
}

impl DbHeader {
    pub fn fold_case(&self) -> bool {
        !self.key_case_sensitive || self.is_mdd
    }

    pub fn effective_strip_key(&self) -> bool {
        self.strip_key && !self.is_mdd
    }

    /// Read and validate the MDict header XML and Adler-32 checksum from offset 0.
    pub fn read_from(file: &PositionedFile) -> Result<Self> {
        let len_bytes = file.read_exact_at(0, 4)?;
        let header_len =
            u32::from_be_bytes([len_bytes[0], len_bytes[1], len_bytes[2], len_bytes[3]]) as usize;
        if header_len == 0 || header_len > MAX_HEADER_BYTES {
            return Err(MdxError::InvalidFormat(format!(
                "invalid header length: {header_len}"
            )));
        }

        let header_bytes = file.read_exact_at(4, header_len)?;
        let crc_bytes = file.read_exact_at(4 + header_len as u64, 4)?;
        let expected_crc =
            u32::from_le_bytes([crc_bytes[0], crc_bytes[1], crc_bytes[2], crc_bytes[3]]);
        let actual_crc = adler::adler32_slice(&header_bytes);
        if actual_crc != expected_crc {
            return Err(MdxError::CrcMismatch {
                expected: expected_crc,
                actual: actual_crc,
            });
        }

        let is_header_utf16 = header_bytes.starts_with(&[0xFF, 0xFE])
            || (header_bytes.len() >= 2 && header_bytes[0] != 0 && header_bytes[1] == 0);
        let xml = if is_header_utf16 {
            decode_bytes(&header_bytes, encoding_rs::UTF_16LE, true)
        } else {
            decode_bytes(&header_bytes, encoding_rs::UTF_8, false)
        };

        let mut header = Self::parse_xml(&xml)?;
        header.data_start_offset = 4 + header_len as u64 + 4;
        Ok(header)
    }

    pub fn parse_xml(xml: &str) -> Result<Self> {
        let mut reader = Reader::from_str(xml);
        let root_tag: String;
        let mut attrs: Vec<(String, String)> = Vec::new();

        loop {
            match reader
                .read_event()
                .map_err(|e| MdxError::InvalidFormat(format!("XML header parse error: {e}")))?
            {
                Event::Start(e) | Event::Empty(e) => {
                    root_tag = e.name().as_ref().to_string();
                    for attr_res in e.attributes() {
                        let attr = attr_res.map_err(|e| {
                            MdxError::InvalidFormat(format!("XML attribute error: {e}"))
                        })?;
                        let key = attr.key.as_ref().to_string();
                        // Decode XML entities (&amp;, &quot;, &#x...;) while
                        // preserving literal newlines inside StyleSheet.
                        let val = quick_xml::escape::unescape(&attr.value)
                            .map(|cow| cow.into_owned())
                            .unwrap_or_else(|_| attr.value.to_string());
                        attrs.push((key, val));
                    }
                    break;
                }
                Event::Eof => {
                    return Err(MdxError::InvalidFormat(
                        "no root element in MDict header XML".into(),
                    ));
                }
                _ => {}
            }
        }

        let get = |name: &str| -> &str {
            attrs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
                .unwrap_or("")
        };

        let ver_str = {
            let req = get("RequiredEngineVersion");
            if !req.is_empty() {
                req
            } else {
                get("GeneratedByEngineVersion")
            }
        };
        let ver_num: f32 = ver_str.trim().parse().unwrap_or(2.0);
        let version = if ver_num < 2.0 {
            Version::V1
        } else if ver_num < 3.0 {
            Version::V2
        } else {
            return Err(MdxError::Unsupported(format!(
                "MDict v{ver_str} (v3.0+) is not supported"
            )));
        };

        let tag_lower = root_tag.to_ascii_lowercase();
        let fmt_str = {
            let f = get("Format");
            if !f.is_empty() {
                f
            } else {
                get("ContentType")
            }
        };
        let content_type = match fmt_str.trim().to_ascii_lowercase().as_str() {
            "html" => ContentType::Html,
            "text" => ContentType::Text,
            "binary" | "" => {
                if tag_lower == "library_data" || fmt_str.trim().is_empty() {
                    ContentType::Binary
                } else {
                    ContentType::Html
                }
            }
            other => {
                return Err(MdxError::Unsupported(format!(
                    "unsupported Format/ContentType: '{other}'"
                )));
            }
        };
        let is_mdd = tag_lower == "library_data" || content_type == ContentType::Binary;

        let encrypted = match get("Encrypted").trim().to_ascii_lowercase().as_str() {
            "" | "no" | "0" => 0,
            "yes" | "1" => 1,
            other => other.parse::<u32>().unwrap_or(0),
        };
        if encrypted & 1 != 0 {
            return Err(MdxError::Unsupported(
                "registration-encrypted MDict headers (Encrypted=1/3) are not supported".into(),
            ));
        }

        let enc_raw = get("Encoding").trim();
        let encoding_label = if enc_raw.is_empty() {
            "utf-16le".to_string()
        } else {
            enc_raw.to_ascii_lowercase()
        };
        let (encoding, is_utf16) = resolve_encoding(&encoding_label)?;

        let parse_bool = |name: &str, default: bool| -> bool {
            match get(name).trim().to_ascii_lowercase().as_str() {
                "yes" | "true" | "1" => true,
                "no" | "false" | "0" => false,
                _ => default,
            }
        };
        let key_case_sensitive = parse_bool("KeyCaseSensitive", is_mdd);
        let strip_key = parse_bool("StripKey", !is_mdd);

        let style_raw = get("StyleSheet");
        let compact_stylesheet = parse_compact_stylesheet(style_raw)?;

        Ok(Self {
            version,
            content_type,
            is_mdd,
            title: get("Title").to_string(),
            description: get("Description").to_string(),
            encoding_label,
            encoding,
            is_utf16,
            encrypted,
            key_case_sensitive,
            strip_key,
            compact_stylesheet,
            data_start_offset: 0,
        })
    }
}

/// Parse MDict compact stylesheet triples (`token\nprefix\nsuffix\n...`).
pub fn parse_compact_stylesheet(raw: &str) -> Result<Vec<(String, String)>> {
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut table = vec![(String::new(), String::new()); 256];
    let mut lines = raw.split('\n').peekable();
    let mut any = false;

    while let Some(tok_line) = lines.next() {
        let tok_trim = tok_line.trim();
        if tok_trim.is_empty() {
            if lines.peek().is_none() {
                break;
            }
            continue;
        }
        let token: usize = tok_trim.parse().map_err(|_| {
            MdxError::InvalidFormat(format!("invalid compact stylesheet token: '{tok_trim}'"))
        })?;
        if token >= 256 {
            return Err(MdxError::InvalidFormat(format!(
                "compact stylesheet token out of range: {token}"
            )));
        }
        let prefix = lines
            .next()
            .ok_or_else(|| MdxError::InvalidFormat("compact stylesheet missing prefix".into()))?
            .trim_end_matches('\r');
        let suffix = lines
            .next()
            .ok_or_else(|| MdxError::InvalidFormat("compact stylesheet missing suffix".into()))?
            .trim_end_matches('\r');

        let prefix = quick_xml::escape::unescape(prefix)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| prefix.to_string());
        let suffix = quick_xml::escape::unescape(suffix)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| suffix.to_string());

        table[token] = (prefix, suffix);
        any = true;
    }

    if !any {
        table.clear();
    }
    Ok(table)
}

/// Expand `` `N`text `` compact-stylesheet tokens into full HTML/text.
pub fn expand_compact_stylesheet(source: &str, table: &[(String, String)]) -> String {
    if table.is_empty() {
        return source.to_string();
    }
    let mut out = String::with_capacity(source.len() + 256);
    let mut chars = source.chars().peekable();

    while let Some(c) = chars.next() {
        if c != '`' {
            out.push(c);
            continue;
        }
        let mut raw_token = String::new();
        raw_token.push('`');
        let mut digits = String::new();
        let mut closed = false;

        for nc in chars.by_ref() {
            raw_token.push(nc);
            if nc.is_ascii_digit() {
                digits.push(nc);
            } else if nc == '`' {
                closed = !digits.is_empty();
                break;
            } else {
                break;
            }
        }

        if closed
            && let Ok(idx) = digits.parse::<usize>()
            && let Some((prefix, suffix)) = table.get(idx)
        {
            out.push_str(prefix);
            while let Some(&nc) = chars.peek() {
                if nc == '`' {
                    break;
                }
                out.push(nc);
                chars.next();
            }
            out.push_str(suffix);
            continue;
        }
        out.push_str(&raw_token);
    }

    out
}

/// Escape plain-text MDX entries into safe HTML.
pub fn escape_text_to_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\n' => out.push_str("<br>"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\\' if chars.peek() == Some(&'n') => {
                chars.next();
                out.push_str("<br>");
            }
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_header_unescapes_entities_and_parses_v2() {
        let xml = r#"<Dictionary GeneratedByEngineVersion="2.0" RequiredEngineVersion="2.0" Format="Html" KeyCaseSensitive="No" StripKey="Yes" Encrypted="2" Title="Oxford &amp; Cambridge &quot;Pro&quot;" Encoding="UTF-8" StyleSheet=""/>"#;
        let h = DbHeader::parse_xml(xml).unwrap();
        assert_eq!(h.version, Version::V2);
        assert_eq!(h.content_type, ContentType::Html);
        assert!(!h.is_mdd);
        assert_eq!(h.encrypted, 2);
        assert!(h.strip_key);
        assert!(!h.key_case_sensitive);
        assert_eq!(h.title, "Oxford & Cambridge \"Pro\"");
    }

    #[test]
    fn compact_stylesheet_expansion() {
        let table = parse_compact_stylesheet("1\n<b>\n</b>\n").unwrap();
        assert_eq!(expand_compact_stylesheet("`1`hello", &table), "<b>hello</b>");
    }

    #[test]
    fn read_from_detects_utf16le_header_with_bom() {
        let xml = r#"<Dictionary GeneratedByEngineVersion="2.0" Format="Html" Title="BOM Dict" Encoding="UTF-8" StyleSheet=""/>"#;
        let mut header_bytes = vec![0xFFu8, 0xFEu8];
        for unit in xml.encode_utf16() {
            header_bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(&(header_bytes.len() as u32).to_be_bytes());
        file_bytes.extend_from_slice(&header_bytes);
        file_bytes.extend_from_slice(&adler::adler32_slice(&header_bytes).to_le_bytes());

        let path = std::env::temp_dir().join(format!(
            "lexilo_bom_header_test_{}.mdx",
            std::process::id()
        ));
        std::fs::write(&path, &file_bytes).unwrap();
        let file = PositionedFile::open(&path).unwrap();
        let h = DbHeader::read_from(&file).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(h.title, "BOM Dict");
        assert_eq!(h.version, Version::V2);
    }
}
