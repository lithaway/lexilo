use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use mdx::{MdxHtmlRewriter, MdxReader};
use serde::Serialize;
use url::Url;

/// Metadata about an opened dictionary. `id` is the dictionary file path.
#[derive(Serialize, Clone, Debug)]
pub struct DictInfo {
    pub id: String,
    pub name: String,
    pub entry_count: u64,
}

/// One dictionary path that failed to open during a batch load.
#[derive(Serialize, Clone, Debug)]
pub struct OpenFailure {
    pub path: String,
    pub error: String,
}

/// Result of batch-opening multiple dictionaries in parallel.
#[derive(Serialize, Clone, Debug)]
pub struct OpenManyResult {
    pub dicts: Vec<DictInfo>,
    pub failures: Vec<OpenFailure>,
}

/// A matched entry in one dictionary.
#[derive(Serialize, Clone, Debug)]
pub struct DictEntryResult {
    pub id: String,
    pub name: String,
    pub word: String,
    pub html: String,
}

/// Binary resource (image/audio/css/js) resolved from an MDD or filesystem.
#[derive(Clone)]
pub struct ResponseData {
    pub data: Vec<u8>,
    pub mime: String,
}

/// Percent-decode a small URL path component (handles `%XX`).
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(hi << 4 | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Reduce a `src`/`href` value to a lowercase base file name.
fn base_file_name(value: &str) -> String {
    let value = value.split(['?', '#']).next().unwrap_or(value);
    let decoded = percent_decode(value);
    let segment = decoded.rsplit(['/', '\\']).next().unwrap_or(&decoded);
    segment.trim().to_ascii_lowercase()
}

/// Normalize a stylesheet `href` into a leading-slash resource path.
fn normalize_css_href(value: &str) -> String {
    let value = value.split(['?', '#']).next().unwrap_or(value);
    let decoded = percent_decode(value);
    let trimmed = decoded
        .trim()
        .trim_start_matches("file://")
        .trim_start_matches("./")
        .replace('\\', "/");
    format!("/{}", trimmed.trim_start_matches('/'))
}

fn is_external_href(href: &str) -> bool {
    let trimmed = href.trim();
    if trimmed.starts_with("//") {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("data:")
}

/// Resolve either a filesystem path or a `file://` URL to a `PathBuf`.
fn resolve_path(path: &str) -> Result<PathBuf, String> {
    if path.starts_with("file:") {
        Url::parse(path)
            .map_err(|e| format!("Invalid URL '{path}': {e}"))?
            .to_file_path()
            .map_err(|()| format!("Invalid file URL '{path}'"))
    } else {
        let p = PathBuf::from(path);
        if p.is_absolute() {
            Ok(p)
        } else {
            Err(format!("Invalid file path '{path}': not absolute"))
        }
    }
}

/// One loaded dictionary and its thread-safe reader (`Send + Sync`).
pub struct LoadedDict {
    id: String,
    /// Short opaque slot id exposed in local HTTP URLs instead of raw file paths.
    slot: String,
    name: String,
    reader: MdxReader,
    /// Base URL entry HTML is rewritten to (served by the local resource server).
    base_url: String,
    /// Lazily-populated cache for transformed inline `.css` stylesheets.
    css_cache: RwLock<HashMap<String, Option<String>>>,
}

impl LoadedDict {
    fn new(path: &str, slot: String, base_url: &str) -> Result<Self, String> {
        let fs_path = resolve_path(path)?;
        let reader = MdxReader::open(&fs_path).map_err(|e| e.to_string())?;
        let name = reader.title().to_string();
        Ok(LoadedDict {
            id: path.to_string(),
            slot,
            name,
            reader,
            base_url: base_url.to_string(),
            css_cache: RwLock::new(HashMap::new()),
        })
    }

    fn info(&self) -> DictInfo {
        DictInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            entry_count: self.reader.entry_count(),
        }
    }

    fn query_entry(&self, word: &str) -> Option<DictEntryResult> {
        let (matched_word, raw_html) = self.reader.lookup_html(word).ok().flatten()?;
        let html = self.render_html(&raw_html).ok()?;
        Some(DictEntryResult {
            id: self.id.clone(),
            name: self.name.clone(),
            word: matched_word,
            html,
        })
    }

    fn resolve_inline_css(&self, href: &str) -> Option<String> {
        if is_external_href(href) {
            return None;
        }
        let norm_key = normalize_css_href(href);
        let cache_key = norm_key.to_ascii_lowercase();
        if let Ok(guard) = self.css_cache.read()
            && let Some(cached) = guard.get(&cache_key)
        {
            return cached.clone();
        }
        let raw_bytes = self
            .reader
            .get_resource(&norm_key)
            .ok()
            .flatten()
            .map(|(data, _)| data)
            .or_else(|| {
                let mdd = self.reader.mdd.as_ref()?;
                let base = base_file_name(href);
                let fallback = format!("/{base}");
                if fallback.eq_ignore_ascii_case(&norm_key) {
                    None
                } else {
                    mdd.get_data(&fallback, false).ok().flatten()
                }
            });
        let transformed = raw_bytes.map(|bytes| {
            let raw = String::from_utf8_lossy(&bytes);
            MdxHtmlRewriter::rewrite_css_urls(&raw, &self.slot, &self.base_url)
        });
        if let Ok(mut guard) = self.css_cache.write() {
            guard.insert(cache_key, transformed.clone());
        }
        transformed
    }

    fn render_html(&self, html: &str) -> Result<String, String> {
        MdxHtmlRewriter::rewrite_html_with_css(html, &self.slot, &self.base_url, |href| {
            self.resolve_inline_css(href)
        })
        .map_err(|e| e.to_string())
    }

    fn raw_resource(&self, key: &str) -> Option<ResponseData> {
        self.reader
            .get_resource(key)
            .ok()
            .flatten()
            .map(|(data, mime)| ResponseData { data, mime })
    }

    pub fn resource(&self, key: &str) -> Option<ResponseData> {
        let res = self.raw_resource(key)?;
        if res.mime.eq_ignore_ascii_case("text/css")
            || key
                .split(['?', '#'])
                .next()
                .unwrap_or(key)
                .to_ascii_lowercase()
                .ends_with(".css")
        {
            let raw = String::from_utf8_lossy(&res.data);
            let rewritten = MdxHtmlRewriter::rewrite_css_urls(&raw, &self.slot, &self.base_url);
            return Some(ResponseData {
                data: rewritten.into_bytes(),
                mime: "text/css; charset=utf-8".to_string(),
            });
        }
        Some(res)
    }
}

/// Concurrent manager for all opened dictionaries.
///
/// Opening a new dictionary parses files outside the lock; queries, prefix
/// suggestions, and HTTP resource lookups only hold a brief read lock to clone
/// `Arc<LoadedDict>` handles and then execute concurrently.
pub struct DictManager {
    dicts: RwLock<Vec<Arc<LoadedDict>>>,
    next_slot: AtomicU64,
    base_url: String,
}

/// Merge per-dictionary prefix suggestions with case-sensitive deduplication so
/// capitalized nouns (e.g. German `Essen`, `Arm`) and lowercase verbs/adjectives
/// (`essen`, `arm`) stay distinct, while prioritizing exact-case matches first.
fn merge_suggestions(
    word: &str,
    per_dict_lists: impl IntoIterator<Item = Vec<String>>,
    limit: usize,
) -> Vec<String> {
    if word.is_empty() || limit == 0 {
        return Vec::new();
    }
    let word_lower = word.to_lowercase();
    let mut seen = HashSet::with_capacity(limit.saturating_mul(2));
    let mut exact_case_exact: Option<String> = None;
    let mut other_case_exact = Vec::new();
    let mut exact_case_prefix = Vec::with_capacity(limit);
    let mut other_case_prefix = Vec::with_capacity(limit);

    for per_dict in per_dict_lists {
        for key in per_dict {
            if !seen.insert(key.clone()) {
                continue;
            }
            if key == word {
                exact_case_exact = Some(key);
            } else if key.to_lowercase() == word_lower {
                other_case_exact.push(key);
            } else if key.starts_with(word) {
                exact_case_prefix.push(key);
            } else {
                other_case_prefix.push(key);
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
                return out;
            }
            out.push(k);
        }
    }
    out
}

impl DictManager {
    pub fn new(base_url: String) -> Self {
        Self {
            dicts: RwLock::new(Vec::new()),
            next_slot: AtomicU64::new(0),
            base_url,
        }
    }

    fn list_locked(dicts: &[Arc<LoadedDict>]) -> Vec<DictInfo> {
        dicts.iter().map(|d| d.info()).collect()
    }

    pub fn open(&self, path: &str) -> Result<Vec<DictInfo>, String> {
        let slot = self.next_slot.fetch_add(1, Ordering::Relaxed).to_string();
        let loaded = Arc::new(LoadedDict::new(path, slot, &self.base_url)?);
        let mut guard = self
            .dicts
            .write()
            .map_err(|_| "Dictionary lock poisoned".to_string())?;
        if let Some(pos) = guard.iter().position(|d| d.id == path) {
            guard[pos] = loaded;
        } else {
            guard.push(loaded);
        }
        Ok(Self::list_locked(&guard))
    }

    /// Open multiple dictionaries in parallel using a bounded worker pool while
    /// preserving the exact input order and collecting per-file errors.
    pub fn open_many(&self, paths: &[String]) -> Result<OpenManyResult, String> {
        if paths.is_empty() {
            let guard = self
                .dicts
                .read()
                .map_err(|_| "Dictionary lock poisoned".to_string())?;
            return Ok(OpenManyResult {
                dicts: Self::list_locked(&guard),
                failures: Vec::new(),
            });
        }

        // Preserve first occurrence order while deduplicating identical paths.
        let mut seen = HashSet::with_capacity(paths.len());
        let unique: Vec<&str> = paths
            .iter()
            .map(String::as_str)
            .filter(|p| seen.insert(*p))
            .collect();

        let count = unique.len();
        let workers = count.min(
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
                .clamp(1, 6),
        );
        let next_idx = AtomicUsize::new(0);
        type LoadSlot = Mutex<Option<Result<Arc<LoadedDict>, String>>>;
        let results: Vec<LoadSlot> = (0..count).map(|_| Mutex::new(None)).collect();

        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    loop {
                        let i = next_idx.fetch_add(1, Ordering::Relaxed);
                        if i >= count {
                            break;
                        }
                        let path = unique[i];
                        let slot = self.next_slot.fetch_add(1, Ordering::Relaxed).to_string();
                        let res = LoadedDict::new(path, slot, &self.base_url).map(Arc::new);
                        if let Ok(mut cell) = results[i].lock() {
                            *cell = Some(res);
                        }
                    }
                });
            }
        });

        let mut guard = self
            .dicts
            .write()
            .map_err(|_| "Dictionary lock poisoned".to_string())?;
        let mut failures = Vec::new();
        for (i, cell) in results.into_iter().enumerate() {
            let path = unique[i];
            match cell.into_inner().ok().flatten() {
                Some(Ok(loaded)) => {
                    if let Some(pos) = guard.iter().position(|d| d.id == path) {
                        guard[pos] = loaded;
                    } else {
                        guard.push(loaded);
                    }
                }
                Some(Err(error)) => failures.push(OpenFailure {
                    path: path.to_string(),
                    error,
                }),
                None => failures.push(OpenFailure {
                    path: path.to_string(),
                    error: "Dictionary loader worker aborted".to_string(),
                }),
            }
        }

        Ok(OpenManyResult {
            dicts: Self::list_locked(&guard),
            failures,
        })
    }

    pub fn close(&self, id: &str) -> Result<Vec<DictInfo>, String> {
        let mut guard = self
            .dicts
            .write()
            .map_err(|_| "Dictionary lock poisoned".to_string())?;
        guard.retain(|d| d.id != id);
        Ok(Self::list_locked(&guard))
    }

    pub fn query(&self, ids: &[String], word: &str) -> Vec<DictEntryResult> {
        if word.is_empty() || ids.is_empty() {
            return Vec::new();
        }
        let snapshot: Vec<Arc<LoadedDict>> = match self.dicts.read() {
            Ok(guard) => ids
                .iter()
                .filter_map(|id| guard.iter().find(|d| &d.id == id).cloned())
                .collect(),
            Err(_) => return Vec::new(),
        };
        if snapshot.len() <= 1 {
            return snapshot
                .iter()
                .filter_map(|d| d.query_entry(word))
                .collect();
        }
        let count = snapshot.len();
        let workers = count.min(
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
                .clamp(1, 6),
        );
        let next_idx = AtomicUsize::new(0);
        let slots: Vec<Mutex<Option<DictEntryResult>>> =
            (0..count).map(|_| Mutex::new(None)).collect();
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    loop {
                        let i = next_idx.fetch_add(1, Ordering::Relaxed);
                        if i >= count {
                            break;
                        }
                        let res = snapshot[i].query_entry(word);
                        if let Ok(mut cell) = slots[i].lock() {
                            *cell = res;
                        }
                    }
                });
            }
        });
        slots
            .into_iter()
            .filter_map(|cell| cell.into_inner().ok().flatten())
            .collect()
    }

    pub fn suggest(&self, ids: &[String], word: &str, limit: u32) -> Result<Vec<String>, String> {
        if word.is_empty() || ids.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let snapshot: Vec<Arc<LoadedDict>> = {
            let guard = self
                .dicts
                .read()
                .map_err(|_| "Dictionary lock poisoned".to_string())?;
            ids.iter()
                .filter_map(|id| guard.iter().find(|d| &d.id == id).cloned())
                .collect()
        };

        let limit_usize = limit as usize;
        if snapshot.len() <= 1 {
            let per_dict_lists = snapshot
                .iter()
                .map(|dict| dict.reader.suggest(word, limit_usize).unwrap_or_default());
            return Ok(merge_suggestions(word, per_dict_lists, limit_usize));
        }

        let count = snapshot.len();
        let workers = count.min(
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
                .clamp(1, 6),
        );
        let next_idx = AtomicUsize::new(0);
        let slots: Vec<Mutex<Vec<String>>> = (0..count).map(|_| Mutex::new(Vec::new())).collect();
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    loop {
                        let i = next_idx.fetch_add(1, Ordering::Relaxed);
                        if i >= count {
                            break;
                        }
                        let hits = snapshot[i]
                            .reader
                            .suggest(word, limit_usize)
                            .unwrap_or_default();
                        if let Ok(mut cell) = slots[i].lock() {
                            *cell = hits;
                        }
                    }
                });
            }
        });
        let per_dict_lists = slots
            .into_iter()
            .filter_map(|cell| cell.into_inner().ok());
        Ok(merge_suggestions(word, per_dict_lists, limit_usize))
    }

    pub fn trim_caches(&self) {
        let snapshot: Vec<Arc<LoadedDict>> = match self.dicts.read() {
            Ok(guard) => guard.iter().cloned().collect(),
            Err(_) => return,
        };
        for dict in &snapshot {
            dict.reader.clear_caches();
        }
    }

    pub fn resource(&self, id_or_slot: &str, key: &str) -> Option<ResponseData> {
        let dict = {
            let guard = self.dicts.read().ok()?;
            guard
                .iter()
                .find(|d| d.slot == id_or_slot || d.id == id_or_slot)
                .cloned()?
        };
        dict.resource(key)
    }
}

#[cfg(test)]
mod tests {
    use super::{DictManager, merge_suggestions, normalize_css_href};
    use mdx::MdxHtmlRewriter;

    #[test]
    fn merge_suggestions_preserves_distinct_cases_and_ranks_exact_case_first() {
        let dict1 = vec![
            "Arm".to_string(),
            "Armband".to_string(),
            "arm".to_string(),
        ];
        let dict2 = vec![
            "arm".to_string(),
            "armselig".to_string(),
            "Armada".to_string(),
        ];

        assert_eq!(
            merge_suggestions("arm", [dict1.clone(), dict2.clone()], 10),
            vec!["arm", "Arm", "armselig", "Armband", "Armada"]
        );

        assert_eq!(
            merge_suggestions("Arm", [dict1, dict2], 10),
            vec!["Arm", "arm", "Armband", "Armada", "armselig"]
        );

        // Fallback when only capitalized entries exist.
        let dict3 = vec!["Haus".to_string(), "Hausbau".to_string()];
        assert_eq!(
            merge_suggestions("haus", [dict3], 10),
            vec!["Haus", "Hausbau"]
        );
    }

    #[test]
    fn normalize_css_href_and_inline_injection_work_for_mdd_stylesheets() {
        assert_eq!(normalize_css_href("./styles\\dict.css?v=2#top"), "/styles/dict.css");
        assert_eq!(normalize_css_href("file://oald.css"), "/oald.css");

        let html = r#"<link rel="stylesheet" href="oald.css"><div>hello</div>"#;
        let out = MdxHtmlRewriter::rewrite_html_with_css(
            html,
            "0",
            "http://127.0.0.1:9999/t/service/",
            |href| (normalize_css_href(href) == "/oald.css").then(|| "body{color:red}".to_string()),
        )
        .unwrap();
        assert_eq!(out, "<style>body{color:red}</style><div>hello</div>");
    }

    #[test]
    fn open_many_collects_failures_and_deduplicates_paths() {
        let mgr = DictManager::new("http://127.0.0.1:9999/t/service/".into());
        let res = mgr
            .open_many(&[
                "/nonexistent/a.mdx".into(),
                "/nonexistent/a.mdx".into(),
                "/nonexistent/b.mdx".into(),
            ])
            .unwrap();
        assert!(res.dicts.is_empty());
        assert_eq!(res.failures.len(), 2);
        assert_eq!(res.failures[0].path, "/nonexistent/a.mdx");
        assert_eq!(res.failures[1].path, "/nonexistent/b.mdx");
    }
}
