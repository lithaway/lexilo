use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use tauri::Manager;

use crate::dict::DictState;
use crate::dict::mdict::{DictEntryResult, DictInfo, DictManager, OpenManyResult};

fn manager(app: &tauri::AppHandle) -> Arc<DictManager> {
    Arc::clone(&app.state::<DictState>().0)
}

/// Open (add) a dictionary and return the full list of loaded dictionaries.
#[tauri::command]
pub async fn open_dict(app: tauri::AppHandle, path: String) -> Result<Vec<DictInfo>, String> {
    let mgr = manager(&app);
    tauri::async_runtime::spawn_blocking(move || mgr.open(&path))
        .await
        .map_err(|e| format!("Open dict task failed: {e}"))?
}

/// Open (add) multiple dictionaries concurrently and return the loaded list plus any failures.
#[tauri::command]
pub async fn open_dicts(
    app: tauri::AppHandle,
    paths: Vec<String>,
) -> Result<OpenManyResult, String> {
    let mgr = manager(&app);
    tauri::async_runtime::spawn_blocking(move || mgr.open_many(&paths))
        .await
        .map_err(|e| format!("Open dicts task failed: {e}"))?
}

/// Remove a dictionary and return the remaining list.
#[tauri::command]
pub async fn close_dict(app: tauri::AppHandle, id: String) -> Result<Vec<DictInfo>, String> {
    let mgr = manager(&app);
    tauri::async_runtime::spawn_blocking(move || mgr.close(&id))
        .await
        .map_err(|e| format!("Close dict task failed: {e}"))?
}

/// Recursively scan a folder for `.mdx` dictionary files (without following
/// directory symlinks, preventing symlink cycles).
#[tauri::command]
pub async fn scan_mdx(dir: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut out = Vec::new();
        walk_mdx(Path::new(&dir), &mut out);
        out.sort();
        out
    })
    .await
    .map_err(|e| format!("Scan task failed: {e}"))
}

fn walk_mdx(path: &Path, out: &mut Vec<String>) {
    let rd = match std::fs::read_dir(path) {
        Ok(rd) => rd,
        Err(_) => return,
    };
    for e in rd.flatten() {
        let ft = match e.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        if ft.is_symlink() {
            continue;
        }
        let p = e.path();
        if ft.is_dir() {
            walk_mdx(&p, out);
        } else if ft.is_file()
            && p.extension()
                .map(|x| x.eq_ignore_ascii_case("mdx"))
                .unwrap_or(false)
        {
            out.push(p.to_string_lossy().into_owned());
        }
    }
}

/// Query a word across the selected dictionaries.
#[tauri::command]
pub async fn query(
    app: tauri::AppHandle,
    ids: Vec<String>,
    word: String,
) -> Result<Vec<DictEntryResult>, String> {
    let mgr = manager(&app);
    tauri::async_runtime::spawn_blocking(move || mgr.query(&ids, &word))
        .await
        .map_err(|e| format!("Query task failed: {e}"))
}

#[tauri::command]
pub async fn suggest(
    app: tauri::AppHandle,
    ids: Vec<String>,
    word: String,
    limit: u32,
) -> Result<Vec<String>, String> {
    let mgr = manager(&app);
    tauri::async_runtime::spawn_blocking(move || mgr.suggest(&ids, &word, limit))
        .await
        .map_err(|e| format!("Suggest task failed: {e}"))?
}

#[derive(Serialize)]
pub struct AssetData {
    pub mime: String,
    pub base64: String,
}

/// Fetch a dictionary resource and return it as a `data:` URI payload.
#[tauri::command]
pub async fn get_asset(
    app: tauri::AppHandle,
    id: String,
    key: String,
) -> Result<AssetData, String> {
    use base64::Engine;
    let mgr = manager(&app);
    let res = tauri::async_runtime::spawn_blocking(move || mgr.resource(&id, &key))
        .await
        .map_err(|e| format!("Asset task failed: {e}"))?;
    match res {
        Some(data) => Ok(AssetData {
            mime: data.mime,
            base64: base64::engine::general_purpose::STANDARD.encode(&data.data),
        }),
        None => Err("Resource not found".to_string()),
    }
}
