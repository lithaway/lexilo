import { invoke } from "@tauri-apps/api/core";

export interface DictInfo {
  id: string;
  name: string;
  entry_count: number;
}

export interface DictEntryResult {
  id: string;
  name: string;
  word: string;
  html: string;
}

export interface DictGroup {
  id: string;
  name: string;
  dict_ids: string[];
}

export interface DictConfig {
  dict_paths: string[];
  disabled_dicts?: string[];
  groups?: DictGroup[];
  active_group?: string | null;
  hotkey?: string | null;
}

export interface OpenFailure {
  path: string;
  error: string;
}

export interface OpenManyResult {
  dicts: DictInfo[];
  failures: OpenFailure[];
}

export function getDictConfig(): Promise<DictConfig> {
  return invoke("get_dict_config");
}

export function setDictConfig(
  dict_paths: string[],
  disabled_dicts?: string[],
  groups?: DictGroup[],
  active_group?: string | null
): Promise<void> {
  return invoke("set_dict_config", {
    dictPaths: dict_paths,
    disabledDicts: disabled_dicts,
    groups,
    activeGroup: active_group ?? null,
  });
}

export function getHotkey(): Promise<string> {
  return invoke("get_hotkey");
}

export function setGlobalShortcut(shortcut: string): Promise<string> {
  return invoke("set_global_shortcut", { shortcut });
}

export function clearGlobalShortcut(): Promise<string> {
  return setGlobalShortcut("");
}

export function resetGlobalShortcut(): Promise<string> {
  return invoke("reset_global_shortcut");
}

export function isWayland(): Promise<boolean> {
  return invoke("is_wayland");
}

export function setLocale(locale: string): Promise<void> {
  return invoke("set_locale", { locale });
}

export function openDict(path: string): Promise<DictInfo[]> {
  return invoke("open_dict", { path });
}

export function openDicts(paths: string[]): Promise<OpenManyResult> {
  return invoke("open_dicts", { paths });
}

export function closeDict(id: string): Promise<DictInfo[]> {
  return invoke("close_dict", { id });
}

export function scanMdx(dir: string): Promise<string[]> {
  return invoke("scan_mdx", { dir });
}

export function query(word: string, ids: string[]): Promise<DictEntryResult[]> {
  return invoke("query", { ids, word });
}

export function suggest(
  ids: string[],
  word: string,
  limit = 40
): Promise<string[]> {
  return invoke("suggest", { ids, word, limit });
}

export interface AssetData {
  mime: string;
  base64: string;
}

export function getAsset(id: string, key: string): Promise<AssetData> {
  return invoke("get_asset", { id, key });
}

export function quit(): Promise<void> {
  return invoke("quit");
}

let shieldUntil = 0;

// When the window is re-shown from the tray, GTK/WebKitGTK may re-deliver the
// ESC keydown that hid it, immediately firing close_window again and making the
// window flash then vanish. Keep a short shield after regaining visibility so a
// replayed close is absorbed.
export function shieldClose(ms = 400): void {
  shieldUntil = Date.now() + ms;
}

export function closeWindow(): Promise<void> {
  if (Date.now() < shieldUntil) return Promise.resolve();
  return invoke("close_window");
}

export function takePendingSummon(): Promise<string | null> {
  return invoke("take_pending_summon");
}
