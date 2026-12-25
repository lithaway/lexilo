use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};

use mdx::{BlockCache, MdxHtmlRewriter, MdxReader};
use serde::Serialize;
use url::Url;

const SHARED_KEY_CACHE_BYTES: usize = 6 * 1024 * 1024;
const SHARED_RECORD_CACHE_BYTES: usize = 12 * 1024 * 1024;

/// Hint the OS allocator to release unused heap pages back to the kernel.
pub fn trim_os_allocator() {
    #[cfg(target_env = "gnu")]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: `malloc_trim(0)` is a standard thread-safe glibc call that
        // trims free heap arenas back to the OS.
        unsafe {
            let _ = malloc_trim(0);
        }
    }
}

type PoolJob = Box<dyn FnOnce() + Send>;

struct PoolShared {
    queue: Mutex<(VecDeque<PoolJob>, bool)>,
    cvar: Condvar,
}

/// Fixed-size worker pool reused across `open_many`, `query`, and `suggest` so
/// glibc does not accumulate per-thread arenas from ephemeral OS threads.
struct WorkerPool {
    shared: Arc<PoolShared>,
    workers: usize,
    handles: Vec<JoinHandle<()>>,
}

impl WorkerPool {
    fn new(max_workers: usize) -> Self {
        let workers = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, max_workers.max(1));
        let shared = Arc::new(PoolShared {
            queue: Mutex::new((VecDeque::new(), false)),
            cvar: Condvar::new(),
        });
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let shared = Arc::clone(&shared);
            let handle = thread::Builder::new()
                .name("lexilo-dict-worker".into())
                .spawn(move || {
                    loop {
                        let job = {
                            let mut guard = match shared.queue.lock() {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                            while guard.0.is_empty() && !guard.1 {
                                guard = match shared.cvar.wait(guard) {
                                    Ok(g) => g,
                                    Err(_) => return,
                                };
                            }
                            if let Some(job) = guard.0.pop_front() {
                                job
                            } else if guard.1 {
                                return;
                            } else {
                                continue;
                            }
                        };
                        job();
                    }
                })
                .expect("spawn dict worker thread");
            handles.push(handle);
        }
        Self {
            shared,
            workers,
            handles,
        }
    }

    fn run_parallel<T, R, F>(&self, items: Vec<T>, f: F) -> Vec<R>
    where
        T: Send + 'static,
        R: Send + 'static,
        F: Fn(T) -> R + Send + Sync + 'static,
    {
        let count = items.len();
        if count == 0 {
            return Vec::new();
        }
        if count == 1 {
            let item = items.into_iter().next().unwrap();
            return vec![f(item)];
        }

        let input_slots: Arc<Vec<Mutex<Option<T>>>> = Arc::new(
            items
                .into_iter()
                .map(|x| Mutex::new(Some(x)))
                .collect(),
        );
        let output_slots: Arc<Vec<Mutex<Option<R>>>> =
            Arc::new((0..count).map(|_| Mutex::new(None)).collect());
        let next_idx = Arc::new(AtomicUsize::new(0));
        let done = Arc::new((Mutex::new(self.workers.min(count)), Condvar::new()));
        let f = Arc::new(f);
        let num_tasks = self.workers.min(count);

        {
            let mut guard = match self.shared.queue.lock() {
                Ok(g) => g,
                Err(_) => return Vec::new(),
            };
            for _ in 0..num_tasks {
                let input_slots = Arc::clone(&input_slots);
                let output_slots = Arc::clone(&output_slots);
                let next_idx = Arc::clone(&next_idx);
                let done = Arc::clone(&done);
                let f = Arc::clone(&f);
                guard.0.push_back(Box::new(move || {
                    struct DoneGuard(Arc<(Mutex<usize>, Condvar)>);
                    impl Drop for DoneGuard {
                        fn drop(&mut self) {
                            if let Ok(mut rem) = self.0.0.lock() {
                                *rem = rem.saturating_sub(1);
                                if *rem == 0 {
                                    self.0.1.notify_all();
                                }
                            }
                        }
                    }
                    let _guard = DoneGuard(done);
                    loop {
                        let i = next_idx.fetch_add(1, Ordering::Relaxed);
                        if i >= count {
                            break;
                        }
                        let item = input_slots[i].lock().ok().and_then(|mut s| s.take());
                        if let Some(item) = item {
                            let res = f(item);
                            if let Ok(mut out) = output_slots[i].lock() {
                                *out = Some(res);
                            }
                        }
                    }
                }));
            }
            self.shared.cvar.notify_all();
        }

        if let Ok(mut rem) = done.0.lock() {
            while *rem > 0 {
                rem = match done.1.wait(rem) {
                    Ok(g) => g,
                    Err(_) => break,
                };
            }
        }

        output_slots
            .iter()
            .filter_map(|slot| slot.lock().ok().and_then(|mut s| s.take()))
            .collect()
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.shared.queue.lock() {
            guard.1 = true;
            self.shared.cvar.notify_all();
        }
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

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
    /// Lazily-populated cache for URL-rewritten `.css` stylesheets served over HTTP.
    css_cache: RwLock<HashMap<String, Option<Arc<Vec<u8>>>>>,
}

impl LoadedDict {
    fn new(
        path: &str,
        slot: String,
        base_url: &str,
        cache: Arc<BlockCache>,
    ) -> Result<Self, String> {
        let fs_path = resolve_path(path)?;
        let reader = MdxReader::open_with_cache(&fs_path, cache).map_err(|e| e.to_string())?;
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

    fn clear_caches(&self) {
        if let Ok(mut guard) = self.css_cache.write() {
            guard.clear();
            guard.shrink_to_fit();
        }
        self.reader.clear_caches();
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

    fn resolve_css_response(&self, href: &str) -> Option<ResponseData> {
        let norm_key = normalize_css_href(href);
        let cache_key = norm_key.to_ascii_lowercase();
        if let Ok(guard) = self.css_cache.read()
            && let Some(cached) = guard.get(&cache_key)
        {
            return cached.as_ref().map(|bytes| ResponseData {
                data: bytes.as_ref().clone(),
                mime: "text/css; charset=utf-8".to_string(),
            });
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
            let rewritten = MdxHtmlRewriter::rewrite_css_urls(&raw, &self.slot, &self.base_url);
            Arc::new(rewritten.into_bytes())
        });
        if let Ok(mut guard) = self.css_cache.write() {
            guard.insert(cache_key, transformed.clone());
        }
        transformed.map(|bytes| ResponseData {
            data: bytes.as_ref().clone(),
            mime: "text/css; charset=utf-8".to_string(),
        })
    }

    fn render_html(&self, html: &str) -> Result<String, String> {
        MdxHtmlRewriter::rewrite_html(html, &self.slot, &self.base_url).map_err(|e| e.to_string())
    }

    fn raw_resource(&self, key: &str) -> Option<ResponseData> {
        self.reader
            .get_resource(key)
            .ok()
            .flatten()
            .map(|(data, mime)| ResponseData { data, mime })
    }

    pub fn resource(&self, key: &str) -> Option<ResponseData> {
        let clean_key = key.split(['?', '#']).next().unwrap_or(key);
        if clean_key.to_ascii_lowercase().ends_with(".css") {
            return self.resolve_css_response(clean_key);
        }
        let res = self
            .raw_resource(key)
            .or_else(|| (clean_key != key).then(|| self.raw_resource(clean_key)).flatten())?;
        if res.mime.eq_ignore_ascii_case("text/css") {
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
    cache: Arc<BlockCache>,
    pool: WorkerPool,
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
            cache: Arc::new(BlockCache::new(
                SHARED_KEY_CACHE_BYTES,
                SHARED_RECORD_CACHE_BYTES,
            )),
            pool: WorkerPool::new(4),
        }
    }

    fn list_locked(dicts: &[Arc<LoadedDict>]) -> Vec<DictInfo> {
        dicts.iter().map(|d| d.info()).collect()
    }

    pub fn open(&self, path: &str) -> Result<Vec<DictInfo>, String> {
        if let Ok(guard) = self.dicts.read()
            && guard.iter().any(|d| d.id == path)
        {
            return Ok(Self::list_locked(&guard));
        }
        let slot = self.next_slot.fetch_add(1, Ordering::Relaxed).to_string();
        let loaded = Arc::new(LoadedDict::new(
            path,
            slot,
            &self.base_url,
            Arc::clone(&self.cache),
        )?);
        let mut guard = self
            .dicts
            .write()
            .map_err(|_| "Dictionary lock poisoned".to_string())?;
        if !guard.iter().any(|d| d.id == path) {
            guard.push(loaded);
        }
        Ok(Self::list_locked(&guard))
    }

    /// Open multiple dictionaries in parallel using the fixed worker pool while
    /// preserving the exact input order, reusing already-opened dicts, and
    /// collecting per-file errors.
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
        let unique: Vec<String> = paths
            .iter()
            .filter(|p| seen.insert(p.as_str()))
            .cloned()
            .collect();

        // Snapshot already-loaded dicts so WebView recreation is instantaneous
        // and never re-parses open dictionary files.
        let already_open: HashSet<String> = {
            let guard = self
                .dicts
                .read()
                .map_err(|_| "Dictionary lock poisoned".to_string())?;
            guard.iter().map(|d| d.id.clone()).collect()
        };

        let to_open: Vec<(String, String)> = unique
            .iter()
            .filter(|p| !already_open.contains(*p))
            .map(|p| {
                let slot = self.next_slot.fetch_add(1, Ordering::Relaxed).to_string();
                (p.clone(), slot)
            })
            .collect();

        let base_url = self.base_url.clone();
        let cache = Arc::clone(&self.cache);
        let results: Vec<(String, Result<Arc<LoadedDict>, String>)> =
            self.pool.run_parallel(to_open, move |(path, slot)| {
                let res = LoadedDict::new(&path, slot, &base_url, Arc::clone(&cache)).map(Arc::new);
                (path, res)
            });

        let mut guard = self
            .dicts
            .write()
            .map_err(|_| "Dictionary lock poisoned".to_string())?;
        let mut failures = Vec::new();
        for (path, res) in results {
            match res {
                Ok(loaded) => {
                    if !guard.iter().any(|d| d.id == path) {
                        guard.push(loaded);
                    }
                }
                Err(error) => failures.push(OpenFailure { path, error }),
            }
        }

        Ok(OpenManyResult {
            dicts: Self::list_locked(&guard),
            failures,
        })
    }

    pub fn close(&self, id: &str) -> Result<Vec<DictInfo>, String> {
        let mut removed = Vec::new();
        let list = {
            let mut guard = self
                .dicts
                .write()
                .map_err(|_| "Dictionary lock poisoned".to_string())?;
            let mut i = 0;
            while i < guard.len() {
                if guard[i].id == id {
                    removed.push(guard.remove(i));
                } else {
                    i += 1;
                }
            }
            Self::list_locked(&guard)
        };
        for dict in removed {
            dict.clear_caches();
        }
        Ok(list)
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
        let word = word.to_string();
        self.pool
            .run_parallel(snapshot, move |dict| dict.query_entry(&word))
            .into_iter()
            .flatten()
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

        let word_owned = word.to_string();
        let per_dict_lists = self.pool.run_parallel(snapshot, move |dict| {
            dict.reader
                .suggest(&word_owned, limit_usize)
                .unwrap_or_default()
        });
        Ok(merge_suggestions(word, per_dict_lists, limit_usize))
    }

    pub fn trim_caches(&self) {
        self.cache.clear();
        let snapshot: Vec<Arc<LoadedDict>> = match self.dicts.read() {
            Ok(guard) => guard.iter().cloned().collect(),
            Err(_) => return,
        };
        for dict in &snapshot {
            dict.clear_caches();
        }
        trim_os_allocator();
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

    #[test]
    fn render_html_rewrites_css_link_and_resource_serves_cached_css() {
        let dir = std::env::temp_dir().join(format!(
            "lexilo_css_http_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("oald.css"), ".a { background: url(bg.png); }").unwrap();

        let header_xml = r#"<Dictionary GeneratedByEngineVersion="2.0" RequiredEngineVersion="2.0" Format="Html" KeyCaseSensitive="No" StripKey="Yes" Encrypted="0" Title="CSS Test" Encoding="UTF-8" StyleSheet=""/>"#;
        let header_bytes = header_xml.as_bytes();
        let adler32 = |data: &[u8]| -> u32 {
            let mut a: u32 = 1;
            let mut b: u32 = 0;
            for &byte in data {
                a = (a + byte as u32) % 65521;
                b = (b + a) % 65521;
            }
            (b << 16) | a
        };
        let pack = |payload: &[u8]| -> Vec<u8> {
            let mut out = Vec::with_capacity(8 + payload.len());
            out.extend_from_slice(&[0, 0, 0, 0]);
            out.extend_from_slice(&adler32(payload).to_be_bytes());
            out.extend_from_slice(payload);
            out
        };
        let rec_plain = br#"<link rel="stylesheet" href="sub/oald.css"><p>hi</p>"#;
        let rec_block = pack(rec_plain);
        let mut key_plain = Vec::new();
        key_plain.extend_from_slice(&0u64.to_be_bytes());
        key_plain.extend_from_slice(b"hi");
        key_plain.push(0);
        let key_block = pack(&key_plain);
        let mut kb_info_plain = Vec::new();
        kb_info_plain.extend_from_slice(&1u64.to_be_bytes());
        kb_info_plain.extend_from_slice(&2u16.to_be_bytes());
        kb_info_plain.extend_from_slice(b"hi");
        kb_info_plain.push(0);
        kb_info_plain.extend_from_slice(&2u16.to_be_bytes());
        kb_info_plain.extend_from_slice(b"hi");
        kb_info_plain.push(0);
        kb_info_plain.extend_from_slice(&(key_block.len() as u64).to_be_bytes());
        kb_info_plain.extend_from_slice(&(key_plain.len() as u64).to_be_bytes());
        let kb_info_block = pack(&kb_info_plain);
        let mut key_sec_hdr = Vec::with_capacity(44);
        key_sec_hdr.extend_from_slice(&1u64.to_be_bytes());
        key_sec_hdr.extend_from_slice(&1u64.to_be_bytes());
        key_sec_hdr.extend_from_slice(&(kb_info_plain.len() as u64).to_be_bytes());
        key_sec_hdr.extend_from_slice(&(kb_info_block.len() as u64).to_be_bytes());
        key_sec_hdr.extend_from_slice(&(key_block.len() as u64).to_be_bytes());
        key_sec_hdr.extend_from_slice(&adler32(&key_sec_hdr).to_be_bytes());
        let mut rec_info = Vec::with_capacity(16);
        rec_info.extend_from_slice(&(rec_block.len() as u64).to_be_bytes());
        rec_info.extend_from_slice(&(rec_plain.len() as u64).to_be_bytes());
        let mut rec_sec_hdr = Vec::with_capacity(32);
        rec_sec_hdr.extend_from_slice(&1u64.to_be_bytes());
        rec_sec_hdr.extend_from_slice(&1u64.to_be_bytes());
        rec_sec_hdr.extend_from_slice(&(rec_info.len() as u64).to_be_bytes());
        rec_sec_hdr.extend_from_slice(&(rec_block.len() as u64).to_be_bytes());
        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(&(header_bytes.len() as u32).to_be_bytes());
        file_bytes.extend_from_slice(header_bytes);
        file_bytes.extend_from_slice(&adler32(header_bytes).to_le_bytes());
        file_bytes.extend_from_slice(&key_sec_hdr);
        file_bytes.extend_from_slice(&kb_info_block);
        file_bytes.extend_from_slice(&key_block);
        file_bytes.extend_from_slice(&rec_sec_hdr);
        file_bytes.extend_from_slice(&rec_info);
        file_bytes.extend_from_slice(&rec_block);

        let mdx_path = dir.join("test.mdx");
        std::fs::write(&mdx_path, &file_bytes).unwrap();
        let mdx_str = mdx_path.to_string_lossy().into_owned();

        let mgr = DictManager::new("http://127.0.0.1:9999/t/service/".into());
        let r1 = mgr.open_many(std::slice::from_ref(&mdx_str)).unwrap();
        assert_eq!(r1.dicts.len(), 1);
        // Re-opening via open_many reuses the already-loaded instance idempotently.
        let r2 = mgr.open_many(std::slice::from_ref(&mdx_str)).unwrap();
        assert_eq!(r2.dicts.len(), 1);

        let hits = mgr.query(std::slice::from_ref(&mdx_str), "hi");
        assert_eq!(hits.len(), 1);
        assert!(hits[0].html.contains("<link"));
        assert!(!hits[0].html.contains("<style>"));

        let css = mgr.resource("0", "/oald.css").expect("css resource");
        assert_eq!(css.mime, "text/css; charset=utf-8");
        let css_text = String::from_utf8(css.data).unwrap();
        assert!(css_text.contains("mdd?dict=0&key=/bg.png"));

        mgr.trim_caches();
        let css_after = mgr.resource("0", "/oald.css").expect("css after trim");
        assert_eq!(String::from_utf8(css_after.data).unwrap(), css_text);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
