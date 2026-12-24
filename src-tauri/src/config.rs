use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

/// Fallback global hotkey used when the user hasn't configured one yet.
pub const DEFAULT_HOTKEY: &str = "CommandOrControl+Shift+Space";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct DictGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub dict_ids: Vec<String>,
}

#[derive(Serialize, Deserialize, Default, Debug, Clone)]
pub struct DictConfig {
    #[serde(default, alias = "dict_path")]
    pub dict_paths: Vec<String>,
    #[serde(default)]
    pub disabled_dicts: Vec<String>,
    #[serde(default)]
    pub groups: Vec<DictGroup>,
    #[serde(default)]
    pub active_group: Option<String>,
    #[serde(default)]
    pub hotkey: Option<String>,
}

fn config_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("Failed to resolve config dir: {e}"))?;
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create config dir: {e}"))?;
    Ok(dir.join("lexilo.json"))
}

struct ConfigInner {
    config: DictConfig,
    load_error: Option<String>,
}

/// Serialized, thread-safe configuration state so concurrent saves never race
/// on the temp file or silently overwrite unrelated fields (e.g. `hotkey`).
pub struct ConfigState(Mutex<ConfigInner>);

impl ConfigState {
    pub fn load(app: &AppHandle) -> Self {
        let (config, load_error) = match config_path(app) {
            Ok(path) => match read_config_from_path(&path) {
                Ok(cfg) => (cfg, None),
                Err(err) => (DictConfig::default(), Some(err)),
            },
            Err(err) => (DictConfig::default(), Some(err)),
        };
        Self(Mutex::new(ConfigInner { config, load_error }))
    }

    pub fn get_config(&self) -> Result<DictConfig, String> {
        let inner = self
            .0
            .lock()
            .map_err(|_| "Config lock poisoned".to_string())?;
        if let Some(err) = &inner.load_error {
            return Err(err.clone());
        }
        Ok(inner.config.clone())
    }

    pub fn update_dict_config(
        &self,
        app: &AppHandle,
        dict_paths: Vec<String>,
        disabled_dicts: Option<Vec<String>>,
        groups: Option<Vec<DictGroup>>,
        active_group: Option<String>,
    ) -> Result<(), String> {
        let mut inner = self
            .0
            .lock()
            .map_err(|_| "Config lock poisoned".to_string())?;
        let mut next = inner.config.clone();
        next.dict_paths = dict_paths;
        if let Some(disabled) = disabled_dicts {
            next.disabled_dicts = disabled;
        }
        if let Some(g) = groups {
            next.groups = g;
        }
        next.active_group = active_group.filter(|s| !s.is_empty());
        write_config(app, &next)?;
        inner.config = next;
        inner.load_error = None;
        Ok(())
    }

    pub fn get_hotkey(&self) -> String {
        self.0
            .lock()
            .map(|inner| resolve_hotkey(inner.config.hotkey.as_deref()))
            .unwrap_or_else(|_| DEFAULT_HOTKEY.to_string())
    }

    pub fn set_hotkey(&self, app: &AppHandle, hotkey: String) -> Result<(), String> {
        let mut inner = self
            .0
            .lock()
            .map_err(|_| "Config lock poisoned".to_string())?;
        let mut next = inner.config.clone();
        next.hotkey = Some(hotkey.trim().to_string());
        write_config(app, &next)?;
        inner.config = next;
        inner.load_error = None;
        Ok(())
    }
}

fn read_config_from_path(path: &Path) -> Result<DictConfig, String> {
    if !path.exists() {
        return Ok(DictConfig::default());
    }
    let content = fs::read_to_string(path).map_err(|e| format!("Failed to read config: {e}"))?;
    match serde_json::from_str(&content) {
        Ok(cfg) => Ok(cfg),
        Err(e) => {
            // Preserve the unreadable file so a later save never silently wipes user data.
            if !content.is_empty() {
                let backup = path.with_extension("json.bak");
                let _ = fs::copy(path, &backup);
            }
            Err(crate::i18n::Locale::detect_system().err_corrupt_config(e))
        }
    }
}

fn write_config(app: &AppHandle, config: &DictConfig) -> Result<(), String> {
    let path = config_path(app)?;
    write_config_to_path(&path, config)
}

fn write_config_to_path(path: &Path, config: &DictConfig) -> Result<(), String> {
    let content = serde_json::to_string_pretty(config)
        .map_err(|e| format!("Failed to serialize config: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, &content).map_err(|e| format!("Failed to write temp config: {e}"))?;
    fs::rename(&tmp, path).or_else(|_| {
        // Windows `rename` can fail if the target already exists; fall back safely.
        fs::write(path, &content).map_err(|e| format!("Failed to write config: {e}"))?;
        let _ = fs::remove_file(&tmp);
        Ok(())
    })
}

#[tauri::command]
pub fn get_dict_config(state: tauri::State<'_, ConfigState>) -> Result<DictConfig, String> {
    state.get_config()
}

#[tauri::command]
pub fn set_dict_config(
    app: AppHandle,
    state: tauri::State<'_, ConfigState>,
    dict_paths: Vec<String>,
    disabled_dicts: Option<Vec<String>>,
    groups: Option<Vec<DictGroup>>,
    active_group: Option<String>,
) -> Result<(), String> {
    state.update_dict_config(&app, dict_paths, disabled_dicts, groups, active_group)
}

/// Resolve the persisted `hotkey` field into an active shortcut string:
/// - `None` (never configured / legacy config) falls back to `DEFAULT_HOTKEY`
/// - `Some("")` (or whitespace-only) means the user explicitly unbound it
/// - `Some(s)` returns the trimmed custom shortcut
pub fn resolve_hotkey(hotkey: Option<&str>) -> String {
    match hotkey {
        None => DEFAULT_HOTKEY.to_string(),
        Some(s) => s.trim().to_string(),
    }
}

#[tauri::command]
pub fn get_hotkey(state: tauri::State<'_, ConfigState>) -> String {
    state.get_hotkey()
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_HOTKEY, DictConfig, DictGroup, resolve_hotkey};

    #[test]
    fn config_deserializes_legacy_json_without_groups() {
        let legacy = r#"{"dict_paths":["/a.mdx"],"disabled_dicts":[],"hotkey":null}"#;
        let cfg: DictConfig = serde_json::from_str(legacy).unwrap();
        assert_eq!(cfg.dict_paths, vec!["/a.mdx"]);
        assert!(cfg.groups.is_empty());
        assert_eq!(cfg.active_group, None);
    }

    #[test]
    fn config_roundtrips_groups_and_active_group() {
        let cfg = DictConfig {
            dict_paths: vec!["/en.mdx".into(), "/de.mdx".into()],
            disabled_dicts: vec![],
            groups: vec![DictGroup {
                id: "g-de".into(),
                name: "德语".into(),
                dict_ids: vec!["/de.mdx".into()],
            }],
            active_group: Some("g-de".into()),
            hotkey: None,
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let parsed: DictConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.groups, cfg.groups);
        assert_eq!(parsed.active_group.as_deref(), Some("g-de"));
    }

    #[test]
    fn resolve_hotkey_distinguishes_default_unbound_and_custom() {
        assert_eq!(resolve_hotkey(None), DEFAULT_HOTKEY);
        assert_eq!(resolve_hotkey(Some("")), "");
        assert_eq!(resolve_hotkey(Some("   ")), "");
        assert_eq!(
            resolve_hotkey(Some(" CommandOrControl+Shift+D ")),
            "CommandOrControl+Shift+D"
        );
    }

    #[test]
    fn config_distinguishes_unbound_empty_string_from_null_and_omitted_hotkey() {
        let unbound: DictConfig = serde_json::from_str(r#"{"hotkey":""}"#).unwrap();
        assert_eq!(unbound.hotkey.as_deref(), Some(""));
        assert_eq!(resolve_hotkey(unbound.hotkey.as_deref()), "");

        let unbound_json = serde_json::to_string(&unbound).unwrap();
        let reparsed: DictConfig = serde_json::from_str(&unbound_json).unwrap();
        assert_eq!(reparsed.hotkey.as_deref(), Some(""));
        assert_eq!(resolve_hotkey(reparsed.hotkey.as_deref()), "");

        let null_hotkey: DictConfig = serde_json::from_str(r#"{"hotkey":null}"#).unwrap();
        assert_eq!(null_hotkey.hotkey, None);
        assert_eq!(resolve_hotkey(null_hotkey.hotkey.as_deref()), DEFAULT_HOTKEY);

        let omitted: DictConfig = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(omitted.hotkey, None);
        assert_eq!(resolve_hotkey(omitted.hotkey.as_deref()), DEFAULT_HOTKEY);
    }

    #[test]
    fn corrupt_config_backs_up_and_preserves_state_across_updates() {
        let dir = std::env::temp_dir().join(format!("lexilo_cfg_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lexilo.json");
        std::fs::write(&path, "{not valid json").unwrap();

        let err = super::read_config_from_path(&path).unwrap_err();
        assert!(err.contains("lexilo.json.bak"));
        assert!(dir.join("lexilo.json.bak").exists());

        let cfg = DictConfig {
            dict_paths: vec!["/a.mdx".into()],
            hotkey: Some("Alt+D".into()),
            ..Default::default()
        };
        super::write_config_to_path(&path, &cfg).unwrap();
        let loaded = super::read_config_from_path(&path).unwrap();
        assert_eq!(loaded.dict_paths, vec!["/a.mdx"]);
        assert_eq!(loaded.hotkey.as_deref(), Some("Alt+D"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
