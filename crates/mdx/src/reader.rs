use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use lru::LruCache;

use crate::block::{MAX_BLOCK_BYTES, decode_block, decrypt_v2_key_info};
use crate::error::{MdxError, Result};
use crate::header::{
    ContentType, DbHeader, escape_text_to_html, expand_compact_stylesheet,
};
use crate::io::{PositionedFile, SliceReader, decode_bytes};
use crate::sort_key::{compare_sort_key, make_sort_key, make_sort_key_for_query};

const KEY_CACHE_CAP: usize = 16;
const RECORD_CACHE_CAP: usize = 16;
const MAX_RECORD_CACHE_BYTES: usize = 8 * 1024 * 1024;
const MAX_CACHED_RECORD_BLOCK_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINK_HOPS: usize = 16;
const MAX_DUPLICATE_ENTRIES: usize = 12;

struct ByteBoundedRecordCache {
    lru: LruCache<usize, Arc<Vec<u8>>>,
    current_bytes: usize,
}

impl ByteBoundedRecordCache {
    fn new() -> Self {
        Self {
            lru: LruCache::unbounded(),
            current_bytes: 0,
        }
    }

    fn get(&mut self, idx: &usize) -> Option<&Arc<Vec<u8>>> {
        self.lru.get(idx)
    }

    fn put(&mut self, idx: usize, val: Arc<Vec<u8>>) {
        let len = val.len();
        if len > MAX_CACHED_RECORD_BLOCK_BYTES {
            return;
        }
        if let Some(old) = self.lru.pop(&idx) {
            self.current_bytes = self.current_bytes.saturating_sub(old.len());
        }
        while !self.lru.is_empty()
            && (self.lru.len() >= RECORD_CACHE_CAP
                || self.current_bytes.saturating_add(len) > MAX_RECORD_CACHE_BYTES)
        {
            if let Some((_, evicted)) = self.lru.pop_lru() {
                self.current_bytes = self.current_bytes.saturating_sub(evicted.len());
            } else {
                break;
            }
        }
        self.lru.put(idx, val);
        self.current_bytes = self.current_bytes.saturating_add(len);
    }

    fn clear(&mut self) {
        self.lru.clear();
        self.current_bytes = 0;
    }
}

struct KeyCursor<'a> {
    reader: &'a DictFileReader,
    block_idx: usize,
    block: Arc<KeyBlock>,
    local_idx: usize,
    remaining: u64,
}

impl<'a> KeyCursor<'a> {
    fn new(
        reader: &'a DictFileReader,
        block_idx: usize,
        block: Arc<KeyBlock>,
        local_idx: usize,
        max_scan: u64,
    ) -> Self {
        Self {
            reader,
            block_idx,
            block,
            local_idx,
            remaining: max_scan,
        }
    }

    fn next_entry(&mut self) -> Result<Option<&KeyEntry>> {
        if self.remaining == 0 {
            return Ok(None);
        }
        while self.local_idx >= self.block.entries.len() {
            let next_block_idx = self.block_idx + 1;
            if next_block_idx >= self.reader.key_block_infos.len() {
                self.remaining = 0;
                return Ok(None);
            }
            self.block = self.reader.load_key_block(next_block_idx)?;
            self.block_idx = next_block_idx;
            self.local_idx = 0;
        }
        let idx = self.local_idx;
        self.local_idx += 1;
        self.remaining -= 1;
        Ok(Some(&self.block.entries[idx]))
    }
}

const LINK_PREFIX_UTF8: &[u8] = b"@@@LINK=";
const LINK_PREFIX_UTF16LE: &[u8] = &[
    b'@', 0, b'@', 0, b'@', 0, b'L', 0, b'I', 0, b'N', 0, b'K', 0, b'=', 0,
];

#[derive(Debug, Clone)]
pub struct KeyEntry {
    pub key: String,
    pub sort_key: Vec<u8>,
    pub record_offset: u64,
    pub entry_no: u64,
}

#[derive(Debug, Clone)]
struct KeyBlockInfo {
    entry_count: u64,
    first_entry_no: u64,
    first_sort_key: Vec<u8>,
    last_sort_key: Vec<u8>,
    comp_size: u64,
    decomp_size: u64,
    comp_offset: u64,
}

struct KeyBlock {
    entries: Vec<KeyEntry>,
}

#[derive(Debug, Clone, Copy)]
struct RecordBlockInfo {
    comp_size: u64,
    decomp_size: u64,
    comp_offset: u64,
    decomp_offset: u64,
}

/// Thread-safe (`Send + Sync`) low-level reader for a single MDict v1.2 / v2.0
/// `.mdx` or `.mdd` file.
pub struct DictFileReader {
    file: PositionedFile,
    pub header: DbHeader,
    key_block_infos: Vec<KeyBlockInfo>,
    key_data_offset: u64,
    total_entries: u64,
    record_block_infos: Vec<RecordBlockInfo>,
    record_data_offset: u64,
    total_record_decomp_len: u64,
    key_cache: Mutex<LruCache<usize, Arc<KeyBlock>>>,
    record_cache: Mutex<ByteBoundedRecordCache>,
}

impl DictFileReader {
    pub fn open(path: &Path) -> Result<Self> {
        let file = PositionedFile::open(path)?;
        let header = DbHeader::read_from(&file)?;
        let is_v2 = header.version.is_v2();

        // 1. Key section header.
        let mut cursor_offset = header.data_start_offset;
        let (num_key_blocks, num_entries, kb_info_decomp, kb_info_comp, kb_comp_total) = if is_v2 {
            let hdr_bytes = file.read_exact_at(cursor_offset, 44)?;
            cursor_offset = checked_add(cursor_offset, 44)?;
            let expected_crc =
                u32::from_be_bytes([hdr_bytes[40], hdr_bytes[41], hdr_bytes[42], hdr_bytes[43]]);
            let actual_crc = adler::adler32_slice(&hdr_bytes[..40]);
            if actual_crc != expected_crc {
                return Err(MdxError::CrcMismatch {
                    expected: expected_crc,
                    actual: actual_crc,
                });
            }
            let mut r = SliceReader::new(&hdr_bytes[..40]);
            (
                r.read_u64_be()?,
                r.read_u64_be()?,
                r.read_u64_be()?,
                r.read_u64_be()?,
                r.read_u64_be()?,
            )
        } else {
            let hdr_bytes = file.read_exact_at(cursor_offset, 16)?;
            cursor_offset = checked_add(cursor_offset, 16)?;
            let mut r = SliceReader::new(&hdr_bytes);
            let nb = r.read_u32_be()? as u64;
            let ne = r.read_u32_be()? as u64;
            let info_sz = r.read_u32_be()? as u64;
            let kb_sz = r.read_u32_be()? as u64;
            (nb, ne, info_sz, info_sz, kb_sz)
        };

        if kb_info_comp as usize > MAX_BLOCK_BYTES || kb_info_decomp as usize > MAX_BLOCK_BYTES {
            return Err(MdxError::InvalidFormat(
                "key block info size exceeds safety limit".into(),
            ));
        }

        // 2. Key block index table.
        let mut kb_info_raw = file.read_exact_at(cursor_offset, kb_info_comp as usize)?;
        cursor_offset = checked_add(cursor_offset, kb_info_comp)?;
        let kb_info_bytes = if is_v2 {
            if header.encrypted & 2 != 0 {
                decrypt_v2_key_info(&mut kb_info_raw)?;
            }
            decode_block(&kb_info_raw, kb_info_decomp as usize)?
        } else {
            kb_info_raw
        };

        let key_block_infos = parse_key_block_infos(&kb_info_bytes, num_key_blocks, &header)?;
        let parsed_entries: u64 = key_block_infos
            .last()
            .map(|b| b.first_entry_no.saturating_add(b.entry_count))
            .unwrap_or(0);
        if parsed_entries != num_entries {
            return Err(MdxError::InvalidFormat(format!(
                "key entry count mismatch: header says {num_entries}, blocks sum to {parsed_entries}"
            )));
        }

        let key_data_offset = cursor_offset;
        let record_section_offset = checked_add(key_data_offset, kb_comp_total)?;

        // 3. Record section header.
        let rec_hdr_len = if is_v2 { 32u64 } else { 16u64 };
        let rec_hdr_bytes = file.read_exact_at(record_section_offset, rec_hdr_len as usize)?;
        let mut rr = SliceReader::new(&rec_hdr_bytes);
        let num_rec_blocks = rr.read_uint(is_v2)?;
        let rec_entries = rr.read_uint(is_v2)?;
        let rec_info_size = rr.read_uint(is_v2)?;
        let _rec_comp_total = rr.read_uint(is_v2)?;

        if rec_entries != num_entries {
            return Err(MdxError::InvalidFormat(format!(
                "record count {rec_entries} does not match key count {num_entries}"
            )));
        }
        if rec_info_size as usize > MAX_BLOCK_BYTES {
            return Err(MdxError::InvalidFormat(
                "record block info size exceeds safety limit".into(),
            ));
        }

        // 4. Record block index table.
        let rec_info_offset = checked_add(record_section_offset, rec_hdr_len)?;
        let rec_info_bytes = file.read_exact_at(rec_info_offset, rec_info_size as usize)?;
        let (record_block_infos, total_record_decomp_len) =
            parse_record_block_infos(&rec_info_bytes, num_rec_blocks, is_v2)?;
        let record_data_offset = checked_add(rec_info_offset, rec_info_size)?;

        Ok(Self {
            file,
            header,
            key_block_infos,
            key_data_offset,
            total_entries: num_entries,
            record_block_infos,
            record_data_offset,
            total_record_decomp_len,
            key_cache: Mutex::new(LruCache::new(NonZeroUsize::new(KEY_CACHE_CAP).unwrap())),
            record_cache: Mutex::new(ByteBoundedRecordCache::new()),
        })
    }

    pub fn clear_caches(&self) {
        if let Ok(mut cache) = self.key_cache.lock() {
            cache.clear();
        }
        if let Ok(mut cache) = self.record_cache.lock() {
            cache.clear();
        }
    }

    pub fn entry_count(&self) -> u64 {
        self.total_entries
    }

    fn load_key_block(&self, block_idx: usize) -> Result<Arc<KeyBlock>> {
        if let Ok(mut cache) = self.key_cache.lock()
            && let Some(blk) = cache.get(&block_idx)
        {
            return Ok(Arc::clone(blk));
        }

        let info = self
            .key_block_infos
            .get(block_idx)
            .ok_or_else(|| MdxError::OutOfRange(format!("key block index {block_idx}")))?;

        let file_offset = checked_add(self.key_data_offset, info.comp_offset)?;
        let raw = self.file.read_exact_at(file_offset, info.comp_size as usize)?;
        let data = decode_block(&raw, info.decomp_size as usize)?;

        let mut r = SliceReader::new(&data);
        let is_v2 = self.header.version.is_v2();
        let fold_case = self.header.fold_case();
        let strip_key = self.header.effective_strip_key();
        let mut entries = Vec::with_capacity(info.entry_count as usize);

        for i in 0..info.entry_count {
            let record_offset = r.read_uint(is_v2)?;
            let raw_key = r.read_cstr(self.header.is_utf16)?;
            let key = decode_bytes(raw_key, self.header.encoding, self.header.is_utf16);
            let sort_key = make_sort_key(
                raw_key,
                fold_case,
                strip_key,
                self.header.is_utf16,
                &self.header.encoding_label,
            )?;
            entries.push(KeyEntry {
                key,
                sort_key,
                record_offset,
                entry_no: info.first_entry_no + i,
            });
        }

        let blk = Arc::new(KeyBlock { entries });
        if let Ok(mut cache) = self.key_cache.lock() {
            cache.put(block_idx, Arc::clone(&blk));
        }
        Ok(blk)
    }

    fn load_record_block(&self, block_idx: usize) -> Result<Arc<Vec<u8>>> {
        if let Ok(mut cache) = self.record_cache.lock()
            && let Some(blk) = cache.get(&block_idx)
        {
            return Ok(Arc::clone(blk));
        }

        let info = self
            .record_block_infos
            .get(block_idx)
            .ok_or_else(|| MdxError::OutOfRange(format!("record block index {block_idx}")))?;

        let file_offset = checked_add(self.record_data_offset, info.comp_offset)?;
        let raw = self.file.read_exact_at(file_offset, info.comp_size as usize)?;
        let data = decode_block(&raw, info.decomp_size as usize)?;

        let blk = Arc::new(data);
        if let Ok(mut cache) = self.record_cache.lock() {
            cache.put(block_idx, Arc::clone(&blk));
        }
        Ok(blk)
    }

    /// Retrieve key metadata by 0-based `entry_no`.
    pub fn get_entry(&self, entry_no: u64) -> Result<KeyEntry> {
        if entry_no >= self.total_entries {
            return Err(MdxError::OutOfRange(format!(
                "entry_no {entry_no} >= {}",
                self.total_entries
            )));
        }
        let block_idx = self.find_key_block_by_entry_no(entry_no)?;
        let info = &self.key_block_infos[block_idx];
        let blk = self.load_key_block(block_idx)?;
        let local_idx = (entry_no - info.first_entry_no) as usize;
        blk.entries
            .get(local_idx)
            .cloned()
            .ok_or_else(|| MdxError::OutOfRange(format!("local key index {local_idx}")))
    }

    fn find_key_block_by_entry_no(&self, entry_no: u64) -> Result<usize> {
        let mut lo = 0usize;
        let mut hi = self.key_block_infos.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let b = &self.key_block_infos[mid];
            let end = b.first_entry_no.saturating_add(b.entry_count);
            if entry_no < b.first_entry_no {
                hi = mid;
            } else if entry_no >= end {
                lo = mid + 1;
            } else {
                return Ok(mid);
            }
        }
        Err(MdxError::OutOfRange(format!(
            "entry_no {entry_no} not found in any key block"
        )))
    }

    /// Binary search for the leftmost key block whose `[first_sort_key, last_sort_key]`
    /// range overlaps `query_sk`.
    fn find_leftmost_key_block(&self, query_sk: &[u8], prefix: bool) -> Option<usize> {
        use std::cmp::Ordering;
        let mut lo = 0usize;
        let mut hi = self.key_block_infos.len();
        let mut found = None;

        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let blk = &self.key_block_infos[mid];
            let cmp = if compare_sort_key(&blk.last_sort_key, query_sk, prefix) == Ordering::Less {
                Ordering::Less
            } else if compare_sort_key(&blk.first_sort_key, query_sk, prefix) == Ordering::Greater {
                Ordering::Greater
            } else {
                Ordering::Equal
            };
            match cmp {
                Ordering::Less => lo = mid + 1,
                Ordering::Greater => hi = mid,
                Ordering::Equal => {
                    found = Some(mid);
                    hi = mid;
                }
            }
        }
        found
    }

    fn query_sort_key(&self, word: &str) -> Result<Vec<u8>> {
        make_sort_key_for_query(
            word,
            self.header.encoding,
            self.header.is_utf16,
            &self.header.encoding_label,
            self.header.fold_case(),
            self.header.effective_strip_key(),
        )
    }

    /// Locate the leftmost entry position matching `query_sk` (exact or prefix).
    fn find_first_entry_pos(
        &self,
        query_sk: &[u8],
        prefix: bool,
    ) -> Result<Option<(usize, Arc<KeyBlock>, usize)>> {
        if query_sk.is_empty() || self.key_block_infos.is_empty() {
            return Ok(None);
        }
        let Some(block_idx) = self.find_leftmost_key_block(query_sk, prefix) else {
            return Ok(None);
        };
        let blk = self.load_key_block(block_idx)?;

        use std::cmp::Ordering;
        let mut lo = 0usize;
        let mut hi = blk.entries.len();
        let mut found = None;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match compare_sort_key(&blk.entries[mid].sort_key, query_sk, prefix) {
                Ordering::Less => lo = mid + 1,
                Ordering::Greater => hi = mid,
                Ordering::Equal => {
                    found = Some(mid);
                    hi = mid;
                }
            }
        }
        Ok(found.map(|i| (block_idx, blk, i)))
    }

    /// Find the leftmost entry matching `query_sk` (exact sort key or prefix sort key).
    fn find_first_entry_by_sort_key(&self, query_sk: &[u8], prefix: bool) -> Result<Option<KeyEntry>> {
        Ok(self
            .find_first_entry_pos(query_sk, prefix)?
            .map(|(_, blk, i)| blk.entries[i].clone()))
    }

    /// Find the leftmost entry matching `word` (exact sort key or prefix sort key).
    pub fn find_first_entry(&self, word: &str, prefix: bool) -> Result<Option<KeyEntry>> {
        if word.is_empty() || self.key_block_infos.is_empty() {
            return Ok(None);
        }
        let query_sk = self.query_sort_key(word)?;
        self.find_first_entry_by_sort_key(&query_sk, prefix)
    }

    /// Find all entries matching `word` (prefers exact case matches, then
    /// case-insensitive exact matches; for `StripKey=Yes` dicts, scans all
    /// consecutive records sharing the same sort key so punctuation variants
    /// never hide the true headword).
    pub fn find_matching_entries(&self, word: &str, max_entries: usize) -> Result<Vec<KeyEntry>> {
        if word.is_empty() || max_entries == 0 || self.key_block_infos.is_empty() {
            return Ok(Vec::new());
        }
        let query_sk = self.query_sort_key(word)?;
        if query_sk.is_empty() {
            return Ok(Vec::new());
        }
        let Some((block_idx, blk, local_idx)) = self.find_first_entry_pos(&query_sk, false)? else {
            return Ok(Vec::new());
        };
        let word_lower = word.to_lowercase();

        let mut exact_case = Vec::new();
        let mut case_insensitive = Vec::new();
        let max_scan = (max_entries.saturating_mul(16)).max(256) as u64;
        let mut cursor = KeyCursor::new(self, block_idx, blk, local_idx, max_scan);

        while let Some(entry) = cursor.next_entry()? {
            if entry.sort_key != query_sk {
                break;
            }
            if entry.key == word {
                exact_case.push(entry.clone());
                if exact_case.len() >= max_entries {
                    break;
                }
            } else if entry.key.to_lowercase() == word_lower
                && case_insensitive.len() < max_entries
            {
                case_insensitive.push(entry.clone());
            }
        }

        if !exact_case.is_empty() {
            Ok(exact_case)
        } else {
            Ok(case_insensitive)
        }
    }

    /// Return up to `limit` deduplicated headwords starting with `word`.
    ///
    /// Deduplication is case-sensitive so languages like German preserve both
    /// capitalized nouns (e.g. `Essen`, `Arm`) and lowercase verbs/adjectives
    /// (e.g. `essen`, `arm`). Results are ranked by:
    /// 1. Exact case-sensitive match (`key == word`)
    /// 2. Other-case exact match (`key.to_lowercase() == word.to_lowercase()`)
    /// 3. Exact-case prefix matches (`key.starts_with(word)`)
    /// 4. Other-case prefix matches
    pub fn suggest_prefix(&self, word: &str, limit: usize) -> Result<Vec<String>> {
        if word.is_empty() || limit == 0 || self.key_block_infos.is_empty() {
            return Ok(Vec::new());
        }
        let query_sk = self.query_sort_key(word)?;
        if query_sk.is_empty() {
            return Ok(Vec::new());
        }
        let Some((block_idx, blk, local_idx)) = self.find_first_entry_pos(&query_sk, true)? else {
            return Ok(Vec::new());
        };

        let word_lower = word.to_lowercase();
        let max_scan = (limit.saturating_mul(8)).max(128) as u64;
        let mut cursor = KeyCursor::new(self, block_idx, blk, local_idx, max_scan);
        let mut seen: HashSet<String> = HashSet::with_capacity(limit.saturating_mul(2));
        let mut exact_case_exact: Option<String> = None;
        let mut other_case_exact = Vec::new();
        let mut exact_case_prefix = Vec::with_capacity(limit);
        let mut other_case_prefix = Vec::with_capacity(limit);
        let mut misses = 0usize;

        while let Some(entry) = cursor.next_entry()? {
            let in_sort_prefix = entry.sort_key.starts_with(&query_sk);
            let key_lower = entry.key.to_lowercase();
            let matches_prefix = if self.header.fold_case() {
                key_lower.starts_with(&word_lower)
            } else {
                entry.key.starts_with(word)
            };

            if matches_prefix {
                misses = 0;
                if !seen.contains(entry.key.as_str()) {
                    let key = entry.key.clone();
                    seen.insert(key.clone());
                    if key == word {
                        exact_case_exact = Some(key);
                    } else if key_lower == word_lower {
                        other_case_exact.push(key);
                    } else if key.starts_with(word) {
                        exact_case_prefix.push(key);
                    } else {
                        other_case_prefix.push(key);
                    }
                }
                let exact_tier_count = usize::from(exact_case_exact.is_some())
                    + other_case_exact.len()
                    + exact_case_prefix.len();
                if entry.sort_key != query_sk && exact_tier_count >= limit {
                    break;
                }
            } else if in_sort_prefix {
                // Still inside the sort-key prefix range (e.g. StripKey=Yes
                // punctuation-prefixed entries like `-arm`); keep scanning.
                misses = 0;
            } else {
                misses += 1;
                if misses >= 16 {
                    break;
                }
            }
        }

        let mut out = Vec::with_capacity(limit);
        if let Some(e) = exact_case_exact {
            out.push(e);
        }
        for bucket in [other_case_exact, exact_case_prefix, other_case_prefix] {
            for k in bucket {
                if out.len() >= limit {
                    return Ok(out);
                }
                out.push(k);
            }
        }
        Ok(out)
    }

    fn find_record_block(&self, record_offset: u64) -> Result<usize> {
        let mut lo = 0usize;
        let mut hi = self.record_block_infos.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let b = &self.record_block_infos[mid];
            let end = b.decomp_offset.saturating_add(b.decomp_size);
            if record_offset < b.decomp_offset {
                hi = mid;
            } else if record_offset >= end {
                lo = mid + 1;
            } else {
                return Ok(mid);
            }
        }
        Err(MdxError::OutOfRange(format!(
            "record offset {record_offset} not found in any record block"
        )))
    }

    /// Resolve `(record_offset, byte_len)` for `entry_no` without cloning `KeyEntry`.
    fn entry_record_span(&self, entry_no: u64) -> Result<(u64, usize)> {
        if entry_no >= self.total_entries {
            return Err(MdxError::OutOfRange(format!(
                "entry_no {entry_no} >= {}",
                self.total_entries
            )));
        }
        let block_idx = self.find_key_block_by_entry_no(entry_no)?;
        let info = &self.key_block_infos[block_idx];
        let blk = self.load_key_block(block_idx)?;
        let local_idx = (entry_no - info.first_entry_no) as usize;
        let start = blk
            .entries
            .get(local_idx)
            .ok_or_else(|| MdxError::OutOfRange(format!("local key index {local_idx}")))?
            .record_offset;
        let next_offset = if entry_no + 1 >= self.total_entries {
            self.total_record_decomp_len
        } else if let Some(next_entry) = blk.entries.get(local_idx + 1) {
            next_entry.record_offset
        } else {
            let next_blk_idx = block_idx + 1;
            let next_blk = self.load_key_block(next_blk_idx)?;
            next_blk
                .entries
                .first()
                .ok_or_else(|| MdxError::OutOfRange(format!("empty key block {next_blk_idx}")))?
                .record_offset
        };
        let raw_len = next_offset.checked_sub(start).ok_or_else(|| {
            MdxError::InvalidFormat(format!(
                "non-monotonic record offset at entry {entry_no}: {start} > {next_offset}"
            ))
        })?;
        let len = usize::try_from(raw_len)
            .map_err(|_| MdxError::OutOfRange(format!("record length overflow: {raw_len}")))?;
        Ok((start, len))
    }

    /// Read raw record bytes for `entry_no` without following `@@@LINK=`,
    /// seamlessly stitching records that span multiple consecutive record blocks.
    pub fn read_raw_record(&self, entry_no: u64) -> Result<Vec<u8>> {
        let (start, len) = self.entry_record_span(entry_no)?;
        if len == 0 {
            return Ok(Vec::new());
        }

        let mut block_idx = self.find_record_block(start)?;
        let info = self.record_block_infos[block_idx];
        let block = self.load_record_block(block_idx)?;

        let local_start = (start - info.decomp_offset) as usize;
        if let Some(end) = local_start.checked_add(len)
            && end <= block.len()
        {
            return Ok(block[local_start..end].to_vec());
        }
        if local_start > block.len() {
            return Err(MdxError::OutOfRange(format!(
                "record offset {local_start} exceeds block len {}",
                block.len()
            )));
        }

        let mut out = Vec::with_capacity(len);
        out.extend_from_slice(&block[local_start..]);
        while out.len() < len {
            block_idx += 1;
            if block_idx >= self.record_block_infos.len() {
                return Err(MdxError::OutOfRange(format!(
                    "record span [{start}..{}) extends past final record block",
                    start.saturating_add(len as u64)
                )));
            }
            let next_blk = self.load_record_block(block_idx)?;
            if next_blk.is_empty() {
                return Err(MdxError::InvalidFormat(
                    "empty record block in multi-block span".into(),
                ));
            }
            let take = (len - out.len()).min(next_blk.len());
            out.extend_from_slice(&next_blk[..take]);
        }
        Ok(out)
    }

    /// Read record bytes, transparently following `@@@LINK=` redirects in a
    /// single pass (no double block reads for non-link entries).
    pub fn read_record_resolved(&self, entry_no: u64) -> Result<Vec<u8>> {
        let mut current = entry_no;
        let mut visited = HashSet::new();

        for _ in 0..MAX_LINK_HOPS {
            if !visited.insert(current) {
                return Err(MdxError::Link(format!(
                    "cyclic @@@LINK= detected at entry {current}"
                )));
            }
            let raw = self.read_raw_record(current)?;
            let is_link = raw.starts_with(LINK_PREFIX_UTF8) || raw.starts_with(LINK_PREFIX_UTF16LE);
            if !is_link {
                return Ok(raw);
            }
            let decoded = decode_bytes(&raw, self.header.encoding, self.header.is_utf16);
            let target = decoded
                .strip_prefix("@@@LINK=")
                .unwrap_or("")
                .trim_matches(|c: char| c.is_whitespace() || c == '\0');
            if target.is_empty() {
                return Err(MdxError::Link("empty @@@LINK= target".into()));
            }
            let matches = self.find_matching_entries(target, 1)?;
            let Some(next) = matches.into_iter().next() else {
                return Err(MdxError::Link(format!(
                    "unresolved @@@LINK= target '{target}'"
                )));
            };
            current = next.entry_no;
        }

        Err(MdxError::Link(format!(
            "exceeded max @@@LINK= depth ({MAX_LINK_HOPS})"
        )))
    }

    /// Read and decode an entry as HTML (resolving `@@@LINK=`, expanding compact
    /// stylesheets, and escaping plain-text dictionaries).
    pub fn read_entry_html(&self, entry_no: u64) -> Result<String> {
        let bytes = self.read_record_resolved(entry_no)?;
        let mut text = decode_bytes(&bytes, self.header.encoding, self.header.is_utf16);
        if !self.header.compact_stylesheet.is_empty() {
            text = expand_compact_stylesheet(&text, &self.header.compact_stylesheet);
        }
        match self.header.content_type {
            ContentType::Html => Ok(text),
            ContentType::Text => Ok(escape_text_to_html(&text)),
            ContentType::Binary => Err(MdxError::InvalidFormat(
                "cannot decode binary MDD entry as HTML".into(),
            )),
        }
    }
}

/// Multi-volume `.mdd` resource reader (`.mdd`, `.1.mdd`, `.2.mdd`, ...) with
/// canonicalized filesystem override protection.
pub struct MddReader {
    volumes: Vec<DictFileReader>,
    canon_dir: Option<PathBuf>,
}

impl MddReader {
    /// Discover and open `.mdd` and consecutive `.1.mdd`, `.2.mdd`, ... volumes
    /// next to `mdx_path`. Stops scanning immediately on the first missing index.
    pub fn open_for_mdx(mdx_path: &Path) -> Result<Option<Self>> {
        let canon_dir = mdx_path
            .parent()
            .and_then(|d| std::fs::canonicalize(d).ok());
        let mut volumes = Vec::new();

        let base_mdd = mdx_path.with_extension("mdd");
        if base_mdd.is_file() {
            volumes.push(DictFileReader::open(&base_mdd)?);
        }

        // Probe numbered continuation volumes: `<stem>.1.mdd`, `<stem>.2.mdd`, ...
        if let (Some(parent), Some(stem)) = (mdx_path.parent(), mdx_path.file_stem()) {
            let stem_str = stem.to_string_lossy();
            for i in 1u32..100 {
                let candidate = parent.join(format!("{stem_str}.{i}.mdd"));
                if !candidate.is_file() {
                    break;
                }
                volumes.push(DictFileReader::open(&candidate)?);
            }
        }

        if volumes.is_empty() {
            Ok(None)
        } else {
            Ok(Some(Self { volumes, canon_dir }))
        }
    }

    pub fn volume_count(&self) -> usize {
        self.volumes.len()
    }

    pub fn clear_caches(&self) {
        for vol in &self.volumes {
            vol.clear_caches();
        }
    }

    /// Look up a resource by key (e.g. `/uk/cat.mp3` or `\uk\cat.mp3`), checking
    /// for a safe sibling override on disk first if `allow_override` is true.
    pub fn get_data(&self, key: &str, allow_override: bool) -> Result<Option<Vec<u8>>> {
        if allow_override && let Some(bytes) = self.read_safe_override(key) {
            return Ok(Some(bytes));
        }

        // Standard MDict v1/v2 MDD keys begin with `\` and use `\` separators.
        let mdd_key = normalize_mdd_key(key);
        for vol in &self.volumes {
            let matches = vol.find_matching_entries(&mdd_key, 1)?;
            if let Some(entry) = matches.into_iter().next() {
                return Ok(Some(vol.read_record_resolved(entry.entry_no)?));
            }
        }
        Ok(None)
    }

    fn read_safe_override(&self, key: &str) -> Option<Vec<u8>> {
        let canon_dir = self.canon_dir.as_ref()?;
        let path = resolve_safe_sibling_file(canon_dir, key)?;
        std::fs::read(path).ok()
    }
}

/// Resolve a resource key to a sibling file strictly inside `canon_dir`.
///
/// Rejects absolute paths and `..` traversal components. On case-sensitive
/// filesystems (Linux), falls back to an ASCII case-insensitive directory walk
/// so references like `oald.css` match `OALD.css`.
fn resolve_safe_sibling_file(canon_dir: &Path, key: &str) -> Option<PathBuf> {
    let rel = key.trim_start_matches(['/', '\\']).replace('\\', "/");
    if rel.is_empty() {
        return None;
    }
    let rel_path = Path::new(&rel);
    if rel_path.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return None;
    }

    let candidate = canon_dir.join(rel_path);
    if let Ok(canon) = std::fs::canonicalize(&candidate)
        && canon.starts_with(canon_dir)
        && canon.is_file()
    {
        return Some(canon);
    }

    // ASCII case-insensitive segment walk fallback.
    let mut cur = canon_dir.to_path_buf();
    for comp in rel_path.components() {
        match comp {
            Component::CurDir => continue,
            Component::Normal(seg) => {
                let seg_str = seg.to_str()?;
                let mut matched = None;
                for entry in std::fs::read_dir(&cur).ok()?.flatten() {
                    if entry
                        .file_name()
                        .to_str()
                        .is_some_and(|name| name.eq_ignore_ascii_case(seg_str))
                    {
                        matched = Some(entry.path());
                        break;
                    }
                }
                cur = matched?;
            }
            _ => return None,
        }
    }
    let canon = std::fs::canonicalize(&cur).ok()?;
    if canon.starts_with(canon_dir) && canon.is_file() {
        Some(canon)
    } else {
        None
    }
}

/// High-level, thread-safe (`Send + Sync`) MDict dictionary reader combining an
/// `.mdx` content file with optional multi-volume `.mdd` resource files.
pub struct MdxReader {
    pub content: DictFileReader,
    pub mdd: Option<MddReader>,
    pub db_name: String,
    pub path: PathBuf,
    canon_dir: Option<PathBuf>,
}

impl MdxReader {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let content = DictFileReader::open(&path)?;
        let mdd = MddReader::open_for_mdx(&path)?;
        let canon_dir = path.parent().and_then(|d| std::fs::canonicalize(d).ok());
        let db_name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Self {
            content,
            mdd,
            db_name,
            path,
            canon_dir,
        })
    }

    pub fn clear_caches(&self) {
        self.content.clear_caches();
        if let Some(mdd) = &self.mdd {
            mdd.clear_caches();
        }
    }

    /// Preferred display title (header `Title` if non-empty, otherwise file stem).
    pub fn title(&self) -> &str {
        if self.content.header.title.trim().is_empty() {
            &self.db_name
        } else {
            &self.content.header.title
        }
    }

    pub fn entry_count(&self) -> u64 {
        self.content.entry_count()
    }

    /// Look up `word` (combining consecutive duplicate headwords) and return
    /// `(matched_headword, html)`.
    pub fn lookup_html(&self, word: &str) -> Result<Option<(String, String)>> {
        let entries = self
            .content
            .find_matching_entries(word, MAX_DUPLICATE_ENTRIES)?;
        if entries.is_empty() {
            return Ok(None);
        }
        let matched = entries[0].key.clone();
        let mut parts = Vec::with_capacity(entries.len());
        for entry in &entries {
            if let Ok(html) = self.content.read_entry_html(entry.entry_no)
                && !html.trim().is_empty()
            {
                parts.push(html);
            }
        }
        if parts.is_empty() {
            return Ok(None);
        }
        let combined = if parts.len() == 1 {
            parts.pop().unwrap()
        } else {
            parts.join(
                r#"<hr class="lexilo-entry-sep" style="border:none;border-top:1px solid rgba(128,128,128,0.28);margin:1.25em 0;">"#,
            )
        };
        Ok(Some((matched, combined)))
    }

    pub fn suggest(&self, word: &str, limit: usize) -> Result<Vec<String>> {
        self.content.suggest_prefix(word, limit)
    }

    pub fn get_resource(&self, key: &str) -> Result<Option<(Vec<u8>, String)>> {
        if let Some(canon_dir) = &self.canon_dir
            && let Some(path) = resolve_safe_sibling_file(canon_dir, key)
            && let Ok(bytes) = std::fs::read(&path)
        {
            let mime = mime_guess::from_path(&path)
                .first_or_octet_stream()
                .to_string();
            return Ok(Some((bytes, mime)));
        }
        if let Some(mdd) = &self.mdd
            && let Some(bytes) = mdd.get_data(key, false)?
        {
            let mime = mime_guess::from_path(key)
                .first_or_octet_stream()
                .to_string();
            return Ok(Some((bytes, mime)));
        }
        Ok(None)
    }
}

fn normalize_mdd_key(key: &str) -> String {
    let replaced = key.replace('/', "\\");
    if replaced.starts_with('\\') {
        replaced
    } else {
        format!("\\{replaced}")
    }
}

fn read_header_key<'a>(r: &mut SliceReader<'a>, header: &DbHeader) -> Result<&'a [u8]> {
    let is_v2 = header.version.is_v2();
    let units = if is_v2 {
        r.read_u16_be()? as usize
    } else {
        r.read_u8()? as usize
    };
    let byte_len = if header.is_utf16 {
        units
            .checked_mul(2)
            .ok_or_else(|| MdxError::InvalidFormat("key length overflow".into()))?
    } else {
        units
    };
    let term_len = if is_v2 {
        if header.is_utf16 { 2 } else { 1 }
    } else {
        0
    };
    let slice = r.read_bytes(byte_len)?;
    if term_len > 0 {
        let _ = r.read_bytes(term_len)?;
    }
    Ok(slice)
}

fn parse_key_block_infos(
    data: &[u8],
    num_blocks: u64,
    header: &DbHeader,
) -> Result<Vec<KeyBlockInfo>> {
    let is_v2 = header.version.is_v2();
    let fold_case = header.fold_case();
    let strip_key = header.effective_strip_key();

    let mut r = SliceReader::new(data);
    let mut infos = Vec::with_capacity((num_blocks as usize).min(65536));
    let mut first_entry_no = 0u64;
    let mut comp_offset = 0u64;

    for _ in 0..num_blocks {
        let entry_count = r.read_uint(is_v2)?;
        let first_raw = read_header_key(&mut r, header)?;
        let last_raw = read_header_key(&mut r, header)?;
        let comp_size = r.read_uint(is_v2)?;
        let decomp_size = r.read_uint(is_v2)?;

        let first_sort_key = make_sort_key(
            first_raw,
            fold_case,
            strip_key,
            header.is_utf16,
            &header.encoding_label,
        )?;
        let last_sort_key = make_sort_key(
            last_raw,
            fold_case,
            strip_key,
            header.is_utf16,
            &header.encoding_label,
        )?;

        infos.push(KeyBlockInfo {
            entry_count,
            first_entry_no,
            first_sort_key,
            last_sort_key,
            comp_size,
            decomp_size,
            comp_offset,
        });

        first_entry_no = checked_add(first_entry_no, entry_count)?;
        comp_offset = checked_add(comp_offset, comp_size)?;
    }
    Ok(infos)
}

fn parse_record_block_infos(
    data: &[u8],
    num_blocks: u64,
    is_v2: bool,
) -> Result<(Vec<RecordBlockInfo>, u64)> {
    let mut r = SliceReader::new(data);
    let mut infos = Vec::with_capacity((num_blocks as usize).min(65536));
    let mut comp_offset = 0u64;
    let mut decomp_offset = 0u64;

    for _ in 0..num_blocks {
        let comp_size = r.read_uint(is_v2)?;
        let decomp_size = r.read_uint(is_v2)?;
        infos.push(RecordBlockInfo {
            comp_size,
            decomp_size,
            comp_offset,
            decomp_offset,
        });
        comp_offset = checked_add(comp_offset, comp_size)?;
        decomp_offset = checked_add(decomp_offset, decomp_size)?;
    }
    Ok((infos, decomp_offset))
}

#[inline]
fn checked_add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b)
        .ok_or_else(|| MdxError::InvalidFormat("integer offset overflow".into()))
}

// Compile-time assertion: MdxReader MUST be Send + Sync so Lexilo can share
// loaded dictionaries concurrently across async commands and HTTP threads.
#[allow(dead_code)]
const fn assert_send_sync<T: Send + Sync>() {}
const _: () = {
    assert_send_sync::<DictFileReader>();
    assert_send_sync::<MddReader>();
    assert_send_sync::<MdxReader>();
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn pack_uncompressed_block(payload: &[u8]) -> Vec<u8> {
        let crc = adler::adler32_slice(payload);
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&crc.to_be_bytes());
        out.extend_from_slice(payload);
        out
    }

    /// Build a minimal valid MDict v2.0 UTF-8 `.mdx` file on disk for testing.
    fn write_test_mdx(entries: &[(&str, &str)], key_case_sensitive: bool) -> PathBuf {
        let kcs = if key_case_sensitive { "Yes" } else { "No" };
        let header_xml = format!(
            r#"<Dictionary GeneratedByEngineVersion="2.0" RequiredEngineVersion="2.0" Format="Html" KeyCaseSensitive="{kcs}" StripKey="Yes" Encrypted="0" Title="Test German Dict" Encoding="UTF-8" StyleSheet=""/>"#
        );
        let header_bytes = header_xml.as_bytes();

        // Sort entries the same way MdxBuilder does.
        let fold_case = !key_case_sensitive;
        let mut sorted: Vec<(&str, &str, Vec<u8>)> = entries
            .iter()
            .map(|&(k, v)| {
                let sk = make_sort_key(k.as_bytes(), fold_case, true, false, "utf-8").unwrap();
                (k, v, sk)
            })
            .collect();
        sorted.sort_by(|a, b| a.2.cmp(&b.2));

        // Build record data and key block payload.
        let mut record_plain = Vec::new();
        let mut key_plain = Vec::new();
        for &(k, v, _) in &sorted {
            let rec_offset = record_plain.len() as u64;
            record_plain.extend_from_slice(v.as_bytes());
            key_plain.extend_from_slice(&rec_offset.to_be_bytes());
            key_plain.extend_from_slice(k.as_bytes());
            key_plain.push(0);
        }

        let key_block = pack_uncompressed_block(&key_plain);
        let rec_block = pack_uncompressed_block(&record_plain);

        // Single key block info entry.
        let first_key = sorted.first().map(|e| e.0.as_bytes()).unwrap_or(b"");
        let last_key = sorted.last().map(|e| e.0.as_bytes()).unwrap_or(b"");
        let mut kb_info_plain = Vec::new();
        kb_info_plain.extend_from_slice(&(sorted.len() as u64).to_be_bytes());
        kb_info_plain.extend_from_slice(&(first_key.len() as u16).to_be_bytes());
        kb_info_plain.extend_from_slice(first_key);
        kb_info_plain.push(0);
        kb_info_plain.extend_from_slice(&(last_key.len() as u16).to_be_bytes());
        kb_info_plain.extend_from_slice(last_key);
        kb_info_plain.push(0);
        kb_info_plain.extend_from_slice(&(key_block.len() as u64).to_be_bytes());
        kb_info_plain.extend_from_slice(&(key_plain.len() as u64).to_be_bytes());
        let kb_info_block = pack_uncompressed_block(&kb_info_plain);

        // Key section header (40 bytes + 4-byte Adler-32 BE).
        let mut key_sec_hdr = Vec::with_capacity(44);
        key_sec_hdr.extend_from_slice(&1u64.to_be_bytes()); // num_key_blocks
        key_sec_hdr.extend_from_slice(&(sorted.len() as u64).to_be_bytes()); // num_entries
        key_sec_hdr.extend_from_slice(&(kb_info_plain.len() as u64).to_be_bytes());
        key_sec_hdr.extend_from_slice(&(kb_info_block.len() as u64).to_be_bytes());
        key_sec_hdr.extend_from_slice(&(key_block.len() as u64).to_be_bytes());
        let key_hdr_crc = adler::adler32_slice(&key_sec_hdr);
        key_sec_hdr.extend_from_slice(&key_hdr_crc.to_be_bytes());

        // Record block info (single block).
        let mut rec_info = Vec::with_capacity(16);
        rec_info.extend_from_slice(&(rec_block.len() as u64).to_be_bytes());
        rec_info.extend_from_slice(&(record_plain.len() as u64).to_be_bytes());

        // Record section header (32 bytes).
        let mut rec_sec_hdr = Vec::with_capacity(32);
        rec_sec_hdr.extend_from_slice(&1u64.to_be_bytes());
        rec_sec_hdr.extend_from_slice(&(sorted.len() as u64).to_be_bytes());
        rec_sec_hdr.extend_from_slice(&(rec_info.len() as u64).to_be_bytes());
        rec_sec_hdr.extend_from_slice(&(rec_block.len() as u64).to_be_bytes());

        // Assemble file bytes.
        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(&(header_bytes.len() as u32).to_be_bytes());
        file_bytes.extend_from_slice(header_bytes);
        file_bytes.extend_from_slice(&adler::adler32_slice(header_bytes).to_le_bytes());
        file_bytes.extend_from_slice(&key_sec_hdr);
        file_bytes.extend_from_slice(&kb_info_block);
        file_bytes.extend_from_slice(&key_block);
        file_bytes.extend_from_slice(&rec_sec_hdr);
        file_bytes.extend_from_slice(&rec_info);
        file_bytes.extend_from_slice(&rec_block);

        let id = TEST_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "lexilo_mdx_test_{}_{}.mdx",
            std::process::id(),
            id
        ));
        std::fs::write(&path, &file_bytes).unwrap();
        path
    }

    #[test]
    fn german_case_sensitive_lookup_and_suggest_preserve_both_cases() {
        let path = write_test_mdx(
            &[
                ("-arm", "<p>suffix -arm</p>"),
                ("Arm", "<p>noun: arm</p>"),
                ("arm", "<p>adj: poor</p>"),
                ("Armada", "<p>noun: armada</p>"),
                ("Armband", "<p>noun: bracelet</p>"),
                ("armselig", "<p>adj: wretched</p>"),
                ("Essen", "<p>noun: food (1)</p>"),
                ("Essen", "<p>noun: food (2)</p>"),
                ("essen", "<p>verb: to eat</p>"),
                ("Essenszeit", "<p>noun: mealtime</p>"),
                ("essbar", "<p>adj: edible</p>"),
                ("Haus", "<p>noun: house</p>"),
                ("Hausbau", "<p>noun: house building</p>"),
            ],
            false,
        );

        let reader = MdxReader::open(&path).unwrap();

        // Exact-case lookup separates German nouns from verbs/adjectives.
        let (w_upper, html_upper) = reader.lookup_html("Arm").unwrap().unwrap();
        assert_eq!(w_upper, "Arm");
        assert!(html_upper.contains("noun: arm"));
        assert!(!html_upper.contains("adj: poor"));

        let (w_lower, html_lower) = reader.lookup_html("arm").unwrap().unwrap();
        assert_eq!(w_lower, "arm");
        assert!(html_lower.contains("adj: poor"));
        assert!(!html_lower.contains("noun: arm"));

        // Duplicate identical-case headwords are still combined without pulling in the other case.
        let (w_essen_noun, html_essen_noun) = reader.lookup_html("Essen").unwrap().unwrap();
        assert_eq!(w_essen_noun, "Essen");
        assert!(html_essen_noun.contains("food (1)"));
        assert!(html_essen_noun.contains("food (2)"));
        assert!(!html_essen_noun.contains("to eat"));

        let (w_essen_verb, html_essen_verb) = reader.lookup_html("essen").unwrap().unwrap();
        assert_eq!(w_essen_verb, "essen");
        assert!(html_essen_verb.contains("to eat"));
        assert!(!html_essen_verb.contains("food"));

        // Case-insensitive fallback still works when only one casing exists.
        let (w_haus, html_haus) = reader.lookup_html("haus").unwrap().unwrap();
        assert_eq!(w_haus, "Haus");
        assert!(html_haus.contains("noun: house"));

        // Suggestions keep BOTH cases, deduplicating only exact-case duplicates,
        // and rank exact-case matches ahead of other-case matches.
        let sug_lower = reader.suggest("arm", 10).unwrap();
        assert_eq!(sug_lower, vec!["arm", "Arm", "armselig", "Armada", "Armband"]);

        let sug_upper = reader.suggest("Arm", 10).unwrap();
        assert_eq!(sug_upper, vec!["Arm", "arm", "Armada", "Armband", "armselig"]);

        // Duplicate "Essen" is deduplicated once, while "essen" is kept distinct.
        let sug_essen_lower = reader.suggest("essen", 10).unwrap();
        assert_eq!(sug_essen_lower, vec!["essen", "Essen", "Essenszeit"]);

        let sug_essen_upper = reader.suggest("Essen", 10).unwrap();
        assert_eq!(sug_essen_upper, vec!["Essen", "essen", "Essenszeit"]);

        // Even with limit=1, exact case wins over an earlier other-case entry on disk.
        let sug_limit1 = reader.suggest("arm", 1).unwrap();
        assert_eq!(sug_limit1, vec!["arm"]);

        // Fallback suggestions when only capitalized entries exist.
        let sug_haus = reader.suggest("haus", 10).unwrap();
        assert_eq!(sug_haus, vec!["Haus", "Hausbau"]);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn key_case_sensitive_header_matches_exact_case() {
        let path = write_test_mdx(
            &[
                ("Arm", "<p>noun: arm</p>"),
                ("Armband", "<p>noun: bracelet</p>"),
                ("arm", "<p>adj: poor</p>"),
                ("armselig", "<p>adj: wretched</p>"),
            ],
            true,
        );

        let reader = MdxReader::open(&path).unwrap();
        assert_eq!(reader.suggest("Arm", 10).unwrap(), vec!["Arm", "Armband"]);
        assert_eq!(reader.suggest("arm", 10).unwrap(), vec!["arm", "armselig"]);
        assert_eq!(reader.lookup_html("Arm").unwrap().unwrap().0, "Arm");
        assert_eq!(reader.lookup_html("arm").unwrap().unwrap().0, "arm");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_raw_record_stitches_entry_spanning_multiple_record_blocks() {
        let header_xml = r#"<Dictionary GeneratedByEngineVersion="2.0" RequiredEngineVersion="2.0" Format="Html" KeyCaseSensitive="No" StripKey="Yes" Encrypted="0" Title="Multi Block" Encoding="UTF-8" StyleSheet=""/>"#;
        let header_bytes = header_xml.as_bytes();

        let body = "<p>hello-across-two-blocks</p>";
        let split_at = 10usize;
        let rec_plain_1 = &body.as_bytes()[..split_at];
        let rec_plain_2 = &body.as_bytes()[split_at..];
        let rec_block_1 = pack_uncompressed_block(rec_plain_1);
        let rec_block_2 = pack_uncompressed_block(rec_plain_2);

        let mut key_plain = Vec::new();
        key_plain.extend_from_slice(&0u64.to_be_bytes());
        key_plain.extend_from_slice(b"span");
        key_plain.push(0);
        let key_block = pack_uncompressed_block(&key_plain);

        let mut kb_info_plain = Vec::new();
        kb_info_plain.extend_from_slice(&1u64.to_be_bytes());
        kb_info_plain.extend_from_slice(&4u16.to_be_bytes());
        kb_info_plain.extend_from_slice(b"span");
        kb_info_plain.push(0);
        kb_info_plain.extend_from_slice(&4u16.to_be_bytes());
        kb_info_plain.extend_from_slice(b"span");
        kb_info_plain.push(0);
        kb_info_plain.extend_from_slice(&(key_block.len() as u64).to_be_bytes());
        kb_info_plain.extend_from_slice(&(key_plain.len() as u64).to_be_bytes());
        let kb_info_block = pack_uncompressed_block(&kb_info_plain);

        let mut key_sec_hdr = Vec::with_capacity(44);
        key_sec_hdr.extend_from_slice(&1u64.to_be_bytes());
        key_sec_hdr.extend_from_slice(&1u64.to_be_bytes());
        key_sec_hdr.extend_from_slice(&(kb_info_plain.len() as u64).to_be_bytes());
        key_sec_hdr.extend_from_slice(&(kb_info_block.len() as u64).to_be_bytes());
        key_sec_hdr.extend_from_slice(&(key_block.len() as u64).to_be_bytes());
        key_sec_hdr.extend_from_slice(&adler::adler32_slice(&key_sec_hdr).to_be_bytes());

        let mut rec_info = Vec::with_capacity(32);
        rec_info.extend_from_slice(&(rec_block_1.len() as u64).to_be_bytes());
        rec_info.extend_from_slice(&(rec_plain_1.len() as u64).to_be_bytes());
        rec_info.extend_from_slice(&(rec_block_2.len() as u64).to_be_bytes());
        rec_info.extend_from_slice(&(rec_plain_2.len() as u64).to_be_bytes());

        let total_rec_comp = (rec_block_1.len() + rec_block_2.len()) as u64;
        let mut rec_sec_hdr = Vec::with_capacity(32);
        rec_sec_hdr.extend_from_slice(&2u64.to_be_bytes());
        rec_sec_hdr.extend_from_slice(&1u64.to_be_bytes());
        rec_sec_hdr.extend_from_slice(&(rec_info.len() as u64).to_be_bytes());
        rec_sec_hdr.extend_from_slice(&total_rec_comp.to_be_bytes());

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(&(header_bytes.len() as u32).to_be_bytes());
        file_bytes.extend_from_slice(header_bytes);
        file_bytes.extend_from_slice(&adler::adler32_slice(header_bytes).to_le_bytes());
        file_bytes.extend_from_slice(&key_sec_hdr);
        file_bytes.extend_from_slice(&kb_info_block);
        file_bytes.extend_from_slice(&key_block);
        file_bytes.extend_from_slice(&rec_sec_hdr);
        file_bytes.extend_from_slice(&rec_info);
        file_bytes.extend_from_slice(&rec_block_1);
        file_bytes.extend_from_slice(&rec_block_2);

        let id = TEST_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lexilo_multiblock_{}_{}",
            std::process::id(),
            id
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("multi.mdx");
        std::fs::write(&path, &file_bytes).unwrap();
        std::fs::write(dir.join("OALD.CSS"), "body{color:green}").unwrap();

        let reader = MdxReader::open(&path).unwrap();
        let (matched, html) = reader.lookup_html("span").unwrap().unwrap();
        assert_eq!(matched, "span");
        assert_eq!(html, body);

        // Case-insensitive sibling override + path traversal rejection.
        let (css, mime) = reader.get_resource("/oald.css").unwrap().unwrap();
        assert_eq!(String::from_utf8(css).unwrap(), "body{color:green}");
        assert!(mime.contains("css"));
        assert!(reader.get_resource("/../secret.txt").unwrap().is_none());

        reader.clear_caches();
        assert_eq!(reader.lookup_html("span").unwrap().unwrap().1, body);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
