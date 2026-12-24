use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use mdx::{MdxHtmlRewriter, MdxReader};

fn dict_root() -> PathBuf {
    let raw = std::env::var("MDX_TEST_DICT_DIR").unwrap_or_else(|_| {
        panic!(
            "MDX_TEST_DICT_DIR is not set. Run with:\n\
             MDX_TEST_DICT_DIR=/path/to/dicts cargo test -p mdx --test real_dicts -- --ignored --nocapture"
        )
    });
    PathBuf::from(raw)
}

fn collect_mdx_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("failed to read directory {}: {e}", dir.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|e| panic!("failed to read entry in {}: {e}", dir.display()));
        let path = entry.path();
        if path.is_dir() {
            collect_mdx_files(&path, out);
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mdx"))
        {
            out.push(path);
        }
    }
}

/// Real-world integration test against a local directory of `.mdx` dictionaries.
/// Run with:
/// `MDX_TEST_DICT_DIR=/path/to/dicts cargo test -p mdx --test real_dicts -- --ignored --nocapture`
#[test]
#[ignore]
fn real_world_dictionaries_regression() {
    let root = dict_root();
    assert!(root.is_dir(), "expected dict folder at {}", root.display());

    let mut mdx_files = Vec::new();
    collect_mdx_files(&root, &mut mdx_files);
    mdx_files.sort();
    assert!(
        !mdx_files.is_empty(),
        "no .mdx files found under {}",
        root.display()
    );

    const STARTER_PREFIXES: &[&str] = &["a", "e", "s", "t", "H", "W", "水", "的", "一"];

    let mut opened: Vec<Arc<MdxReader>> = Vec::new();
    let mut stress_words: Vec<String> = Vec::new();

    for path in mdx_files {
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let t0 = Instant::now();
        let reader = MdxReader::open(&path)
            .unwrap_or_else(|e| panic!("failed to open {}: {e}", path.display()));
        let open_ms = t0.elapsed().as_millis();
        let vols = reader.mdd.as_ref().map(|m| m.volume_count()).unwrap_or(0);
        println!(
            "[OPEN] {} | title={:?} | entries={} | mdd_vols={} | {}ms",
            rel,
            reader.title(),
            reader.entry_count(),
            vols,
            open_ms
        );
        assert!(reader.entry_count() > 0, "empty dictionary: {rel}");

        // Dynamically sample real headwords via common starter prefixes.
        let mut sampled: Vec<String> = Vec::new();
        let mut seen = BTreeSet::new();
        for &prefix in STARTER_PREFIXES {
            let hits = reader
                .suggest(prefix, 15)
                .unwrap_or_else(|e| panic!("suggest({prefix}) failed in {rel}: {e}"));
            if !hits.is_empty() {
                println!(
                    "  suggest({prefix:?}) -> {} hits, first 5: {:?}",
                    hits.len(),
                    &hits[..hits.len().min(5)]
                );
            }
            for hit in hits {
                if seen.insert(hit.clone()) {
                    sampled.push(hit);
                    if sampled.len() >= 5 {
                        break;
                    }
                }
            }
            if sampled.len() >= 5 {
                break;
            }
        }
        assert!(
            !sampled.is_empty(),
            "no headwords sampled from starter prefixes in {rel}"
        );

        let mut first_sample_html: Option<String> = None;
        for w in &sampled {
            let t1 = Instant::now();
            let res = reader
                .lookup_html(w)
                .unwrap_or_else(|e| panic!("lookup({w}) failed in {rel}: {e}"));
            let (matched, html) = res.unwrap_or_else(|| panic!("word '{w}' not found in {rel}"));
            assert!(
                !html.trim().is_empty(),
                "empty HTML for '{w}' in {rel}"
            );
            let rewritten =
                MdxHtmlRewriter::rewrite_html(&html, "0", "http://127.0.0.1:9999/t/service/")
                    .unwrap_or_else(|e| panic!("rewrite_html failed for '{w}' in {rel}: {e}"));
            assert!(!rewritten.is_empty());
            println!(
                "  lookup({w:?}) -> matched={matched:?} ({} bytes, {:.2}ms)",
                html.len(),
                t1.elapsed().as_secs_f64() * 1000.0
            );
            if first_sample_html.is_none() {
                first_sample_html = Some(html);
            }
            if stress_words.len() < 12 {
                stress_words.push(w.clone());
            }
        }

        // Verify real MDD resource lookup (including uppercase case folding).
        if let (Some(mdd), Some(sample_html)) = (&reader.mdd, first_sample_html.as_deref()) {
            let mut tested_asset = false;
            for token in sample_html.split('"') {
                let lower = token.to_ascii_lowercase();
                if (lower.ends_with(".mp3")
                    || lower.ends_with(".spx")
                    || lower.ends_with(".png")
                    || lower.ends_with(".jpg")
                    || lower.ends_with(".svg")
                    || lower.ends_with(".css")
                    || lower.ends_with(".js"))
                    && !lower.starts_with("http")
                {
                    let clean = token
                        .trim_start_matches("sound://")
                        .trim_start_matches("file://");
                    if let Ok(Some(bytes)) = mdd.get_data(clean, false) {
                        assert!(!bytes.is_empty());
                        let upper = clean.to_uppercase();
                        let bytes_upper = mdd
                            .get_data(&upper, false)
                            .unwrap_or_else(|e| panic!("uppercase MDD lookup({upper}) failed: {e}"))
                            .unwrap_or_else(|| panic!("uppercase MDD lookup({upper}) missed"));
                        assert_eq!(bytes.len(), bytes_upper.len());
                        println!(
                            "  mdd({clean:?}) -> {} bytes (case-insensitive OK)",
                            bytes.len()
                        );
                        tested_asset = true;
                        break;
                    }
                }
            }
            if !tested_asset {
                println!("  mdd: no embedded asset matched in first entry of {rel}");
            }
        }

        opened.push(Arc::new(reader));
    }

    if stress_words.is_empty() {
        stress_words.push("a".to_string());
    }

    // Concurrent multi-threaded stress test across all discovered dictionaries.
    let t_conc = Instant::now();
    let dict_count = opened.len();
    let shared_words = Arc::new(stress_words);
    let handles: Vec<_> = (0..8)
        .map(|tid| {
            let dicts = opened.clone();
            let words = Arc::clone(&shared_words);
            thread::spawn(move || {
                for i in 0..25 {
                    let w = &words[(tid + i) % words.len()];
                    let prefix_len = w.chars().next().map(|c| c.len_utf8()).unwrap_or(0);
                    let prefix = &w[..prefix_len];
                    for d in &dicts {
                        let _ = d.lookup_html(w).expect("concurrent lookup error");
                        if !prefix.is_empty() {
                            let _ = d.suggest(prefix, 10).expect("concurrent suggest error");
                        }
                    }
                }
            })
        })
        .collect();
    for h in handles {
        h.join().expect("worker thread panicked");
    }
    println!(
        "[CONCURRENT] 8 threads x 25 rounds x {} dicts completed in {:.1}ms!",
        dict_count,
        t_conc.elapsed().as_secs_f64() * 1000.0
    );
}
