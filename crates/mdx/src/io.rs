use std::fs::File;
use std::path::Path;

use encoding_rs::Encoding;

use crate::error::{MdxError, Result};

/// Thread-safe random-access file reader (`Send + Sync`).
///
/// On Unix this delegates directly to `pread` (`FileExt::read_exact_at`), which
/// performs lock-free concurrent reads from multiple threads on the same file
/// descriptor. Non-Unix platforms fall back to a per-file mutex + seek.
pub struct PositionedFile {
    #[cfg(unix)]
    file: File,
    #[cfg(not(unix))]
    file: std::sync::Mutex<File>,
    len: u64,
}

impl PositionedFile {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            #[cfg(unix)]
            file,
            #[cfg(not(unix))]
            file: std::sync::Mutex::new(file),
            len,
        })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn read_exact_at(&self, offset: u64, len: usize) -> Result<Vec<u8>> {
        let end = offset
            .checked_add(len as u64)
            .ok_or_else(|| MdxError::OutOfRange("file read offset overflow".into()))?;
        if end > self.len {
            return Err(MdxError::OutOfRange(format!(
                "read [{offset}..{end}) exceeds file size {}",
                self.len
            )));
        }
        let mut buf = vec![0u8; len];
        self.read_into_at(offset, &mut buf)?;
        Ok(buf)
    }

    #[cfg(unix)]
    pub fn read_into_at(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        use std::os::unix::fs::FileExt;
        self.file.read_exact_at(buf, offset)?;
        Ok(())
    }

    #[cfg(not(unix))]
    pub fn read_into_at(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = self
            .file
            .lock()
            .map_err(|_| MdxError::InvalidFormat("file mutex poisoned".into()))?;
        f.seek(SeekFrom::Start(offset))?;
        f.read_exact(buf)?;
        Ok(())
    }
}

/// Bounds-checked binary slice cursor that never panics on truncated input.
pub struct SliceReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> SliceReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn read_bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| MdxError::InvalidFormat("cursor offset overflow".into()))?;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| MdxError::InvalidFormat("unexpected EOF in binary block".into()))?;
        self.pos = end;
        Ok(slice)
    }

    pub fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_bytes(1)?[0])
    }

    pub fn read_u16_be(&mut self) -> Result<u16> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn read_u32_be(&mut self) -> Result<u32> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64_be(&mut self) -> Result<u64> {
        let b = self.read_bytes(8)?;
        Ok(u64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_uint(&mut self, is_v2: bool) -> Result<u64> {
        if is_v2 {
            self.read_u64_be()
        } else {
            Ok(self.read_u32_be()? as u64)
        }
    }

    /// Read a NUL-terminated string slice (excluding the NUL terminator).
    pub fn read_cstr(&mut self, is_utf16: bool) -> Result<&'a [u8]> {
        let start = self.pos;
        if is_utf16 {
            while self.pos + 2 <= self.data.len() {
                if self.data[self.pos] == 0 && self.data[self.pos + 1] == 0 {
                    let slice = &self.data[start..self.pos];
                    self.pos += 2;
                    return Ok(slice);
                }
                self.pos += 2;
            }
            Err(MdxError::InvalidFormat(
                "unterminated UTF-16 key string".into(),
            ))
        } else {
            let rel = self.data[start..]
                .iter()
                .position(|&b| b == 0)
                .ok_or_else(|| MdxError::InvalidFormat("unterminated key string".into()))?;
            let end = start + rel;
            self.pos = end + 1;
            Ok(&self.data[start..end])
        }
    }
}

/// Strip a trailing NUL terminator (2 bytes for UTF-16, 1 byte otherwise) and decode.
pub fn decode_bytes(bytes: &[u8], encoding: &'static Encoding, is_utf16: bool) -> String {
    let trimmed = if is_utf16 {
        let mut end = bytes.len();
        while end >= 2 && bytes[end - 1] == 0 && bytes[end - 2] == 0 {
            end -= 2;
        }
        &bytes[..end]
    } else {
        let mut end = bytes.len();
        while end >= 1 && bytes[end - 1] == 0 {
            end -= 1;
        }
        &bytes[..end]
    };
    let (decoded, _, _) = encoding.decode(trimmed);
    decoded.into_owned()
}

/// Encode a UTF-8 `&str` into the dictionary's native byte encoding.
pub fn encode_str(s: &str, encoding: &'static Encoding, is_utf16: bool) -> Vec<u8> {
    if encoding == encoding_rs::UTF_8 {
        s.as_bytes().to_vec()
    } else if is_utf16 {
        let mut out = Vec::with_capacity(s.len() * 2);
        for unit in s.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out
    } else {
        encoding.encode(s).0.into_owned()
    }
}

/// Resolve an MDict encoding attribute string to an `encoding_rs::Encoding`.
pub fn resolve_encoding(label: &str) -> Result<(&'static Encoding, bool)> {
    let lower = label.trim().to_ascii_lowercase();
    let normalized = match lower.as_str() {
        "" | "utf-16" | "utf-16le" | "utf16" | "utf16le" => "utf-16le",
        "utf-8" | "utf8" => "utf-8",
        "gbk" | "gb2312" | "gb18030" => "gb18030",
        "big5" => "big5",
        other => other,
    };
    let enc = Encoding::for_label(normalized.as_bytes())
        .ok_or_else(|| MdxError::Unsupported(format!("unsupported encoding: '{label}'")))?;
    let is_utf16 = enc == encoding_rs::UTF_16LE || enc == encoding_rs::UTF_16BE;
    Ok((enc, is_utf16))
}
