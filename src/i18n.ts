import { createEffect, createSignal, onCleanup } from "solid-js";
import { setLocale } from "./dictApi";

export type Locale = "en" | "zh-CN";
export type LocaleMode = "system" | Locale;

const STORAGE_KEY = "lexilo-lang";

function detectSystemLocale(): Locale {
  try {
    const raw = navigator.language || navigator.languages?.[0] || "en";
    return /^zh\b/i.test(raw) ? "zh-CN" : "en";
  } catch {
    return "en";
  }
}

function loadLocaleMode(): LocaleMode {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw === "en" || raw === "zh-CN") return raw;
  } catch {
    /* localStorage unavailable: fall back to system */
  }
  return "system";
}

const [mode, setModeSignal] = createSignal<LocaleMode>(loadLocaleMode());
const [systemLocale, setSystemLocale] = createSignal<Locale>(detectSystemLocale());

export const localeMode = mode;

export function locale(): Locale {
  const m = mode();
  return m === "system" ? systemLocale() : m;
}

export function setLocaleMode(next: LocaleMode): void {
  try {
    localStorage.setItem(STORAGE_KEY, next);
  } catch {
    /* ignore */
  }
  setModeSignal(next);
}

/**
 * Subscribe to OS language changes and sync the resolved locale to `<html lang>`
 * and the Rust backend (tray menu / error messages). Call once inside `App()`.
 */
export function bindI18nEffects(): void {
  const onLangChange = () => setSystemLocale(detectSystemLocale());
  window.addEventListener("languagechange", onLangChange);
  onCleanup(() => window.removeEventListener("languagechange", onLangChange));

  createEffect(() => {
    const loc = locale();
    document.documentElement.lang = loc;
    setLocale(loc).catch(() => {});
  });
}

const en = {
  theme: {
    light: "Light",
    dark: "Dark",
    system: "System",
  },
  toolbar: {
    showSidebar: "Show dictionary sidebar",
    collapseSidebar: "Collapse sidebar",
    expandSidebar: "Expand sidebar",
    historyNav: "Lookup history",
    prevWord: "Previous word",
    prevWordTitle: "Previous word (Alt+↑ / Alt+K)",
    nextWord: "Next word",
    nextWordTitle: "Next word (Alt+↓ / Alt+J)",
    dictCount: (selected: number, total: number) =>
      `${selected}/${total} ${total === 1 ? "dict" : "dicts"}`,
    appearance: (label: string) => `Appearance: ${label} (click to switch)`,
    minimize: "Minimize",
    minimizeAria: "Minimize window",
    maximize: "Maximize / Restore",
    maximizeAria: "Maximize or restore window",
    close: "Close (hide to tray)",
    closeAria: "Close window (hide to tray)",
  },
  search: {
    placeholder: "Search words or phrases…",
    placeholderNoDict: "Add a dictionary first",
    placeholderNoneEnabled: "Enable a dictionary to search",
    inputAria: "Look up word",
    clear: "Clear",
    clearTitle: "Clear (Esc)",
    submit: "Search",
    submitTitle: "Search (Enter)",
    hintLookup: "Look up",
    hintFocus: "Focus",
    hintHide: "Hide",
  },
  suggest: {
    listAria: "Suggestions",
    select: "Select",
    lookup: "Look up",
    close: "Close",
  },
  result: {
    tabsAria: "Dictionary result tabs",
    frameTitle: "Dictionary entry",
  },
  dictPanel: {
    title: "Dictionaries",
    allOff: "All off",
    allOn: "All on",
    disableAllTitle: "Disable all dictionaries in current view",
    enableAllTitle: "Enable all dictionaries in current view",
    add: "Add",
    addTitle: "Add dictionaries",
    openFiles: "Open MDX files…",
    importFolder: "Import folder…",
    groupsAria: "Dictionary groups",
    allGroup: "All",
    allGroupTitle: "Show and query all enabled dictionaries",
    groupRenameTitle: (name: string) => `${name} (double-click to rename)`,
    deleteGroupAria: (name: string) => `Delete group ${name}`,
    deleteGroupTitle: "Delete group",
    renameGroupAria: "Rename group",
    newGroupTitle: "Create group from currently enabled dictionaries",
    newGroupAria: "New group",
    newGroupPlaceholder: "Group…",
    newGroupNameAria: "New group name",
    reorderAria: (name: string) => `Reorder ${name} (hold Alt and press arrow keys)`,
    reorderTitle: "Drag to reorder · Alt+↑/↓",
    removeAria: (name: string) => `Remove ${name}`,
    removeTitle: "Remove dictionary",
    toggleAria: (name: string) => `Include ${name} in lookups`,
    enabledTitle: "Enabled for lookup",
    disabledTitle: "Disabled, click to enable",
    entryCount: (n: number) =>
      n >= 1_000_000
        ? `${(n / 1_000_000).toFixed(2)}M entries`
        : n >= 10_000
          ? `${(n / 1_000).toFixed(1)}k entries`
          : n === 1
            ? "1 entry"
            : `${n.toLocaleString("en-US")} entries`,
  },
  settings: {
    title: "Settings",
    hotkeyTitle: "Global Hotkey",
    reset: "Reset",
    resetTitle: "Reset to default hotkey",
    hotkeyDesc:
      "Press this shortcut in any app to summon Lexilo and look up the clipboard word.",
    summonLabel: "Summon",
    recorderTitle: "Click and press a new shortcut",
    pressKeys: "Press keys…",
    unbound: "Unbound",
    unbindTitle: "Unbind shortcut",
    waylandPrefix:
      "Wayland session detected. Global shortcuts registered by apps are not forwarded by the compositor. Bind ",
    waylandSuffix:
      " in your window manager (e.g. niri/Hyprland) to toggle Lexilo and look up the clipboard.",
    statusLoadErr: (e: unknown) => `Failed to load shortcut: ${e}`,
    statusRecordHint:
      "Press a new key combo (with at least one modifier), Backspace to unbind, Esc to cancel.",
    statusCleared: "Shortcut unbound",
    statusClearErr: (e: unknown) => `Failed to unbind: ${e}`,
    statusResetOk: (s: string) => `Reset to default: ${s}`,
    statusResetErr: (e: unknown) => `Failed to reset: ${e}`,
    statusSetOk: (s: string) => `Shortcut set to ${s}`,
    statusSetErr: (e: unknown) => `Failed to set shortcut: ${e}`,
    readingTitle: "Reading",
    darkInvertLabel: "Smart dark invert",
    darkInvertSub: "Adapt light-theme entries while preserving images",
    darkInvertAria: "Smart invert entry content in dark mode",
    dblClickLabel: "Double-click lookup",
    dblClickSub: "Double-click any word inside an entry",
    dblClickAria: "Look up word on double-click inside entry",
    languageLabel: "Language",
    languageGroupAria: "Interface language",
    langAuto: "Auto",
    langAutoTitle: "Follow system language",
  },
  app: {
    mdxFilterName: "MDX Dictionary",
    noMdxInFolder: "No .mdx files found in this folder.",
    close: "Close",
    dismissError: "Dismiss error",
    dismissNotice: "Dismiss notice",
    removedDict: (name: string) => `Removed “${name}”`,
    undo: "Undo",
    loading: "Loading",
    emptyNoDictTitle: "No dictionaries loaded",
    emptyNoDictDescLine1: "Open .mdx files or import a folder,",
    emptyNoDictDescLine2: "then start looking up words right away.",
    openDictFiles: "Open Dictionary Files",
    importFolder: "Import Folder",
    groupEmptyTitle: (name: string) => `No enabled dictionaries in “${name}”`,
    allOffTitle: "All dictionaries are disabled",
    groupEmptyDesc:
      "Enable dictionaries for this group in the sidebar, or switch back to “All”.",
    allOffDesc: "Turn on at least one dictionary in the sidebar to search.",
    switchToAll: "Switch to All",
    enableAll: "Enable All",
    noResultTitle: (word: string) => `No results for “${word}”`,
    noResultDesc: "Check the spelling or enable more dictionaries in the sidebar.",
    clearSearch: "Clear Search",
    readyTitle: "Start looking up",
    readyDesc:
      "Type a word and press Enter, or use ↑/↓ (Alt+J/K) to pick a suggestion.",
  },
  store: {
    saveConfigErr: (e: unknown) => `Failed to save dictionary config: ${e}`,
    loadFailures: (items: { path: string; error: string }[]) =>
      `Failed to load the following dictionaries:\n${items.map((f) => `${f.path} (${f.error})`).join("\n")}`,
    undoErr: (e: unknown) => `Failed to undo removal: ${e}`,
  },
};

export type Messages = typeof en;

const zhCN: Messages = {
  theme: {
    light: "浅色",
    dark: "深色",
    system: "跟随系统",
  },
  toolbar: {
    showSidebar: "显示词典边栏",
    collapseSidebar: "收起边栏",
    expandSidebar: "展开边栏",
    historyNav: "查词历史导航",
    prevWord: "上一个词",
    prevWordTitle: "上一个词（Alt+↑ / Alt+K）",
    nextWord: "下一个词",
    nextWordTitle: "下一个词（Alt+↓ / Alt+J）",
    dictCount: (selected: number, total: number) => `${selected}/${total} 词典`,
    appearance: (label: string) => `外观：${label}（点击切换）`,
    minimize: "最小化",
    minimizeAria: "最小化窗口",
    maximize: "最大化 / 还原",
    maximizeAria: "最大化或还原窗口",
    close: "关闭（隐藏到托盘）",
    closeAria: "关闭窗口（隐藏到托盘）",
  },
  search: {
    placeholder: "搜索单词、词组…",
    placeholderNoDict: "先添加词典",
    placeholderNoneEnabled: "启用词典后可查询",
    inputAria: "查询单词",
    clear: "清空",
    clearTitle: "清空（Esc）",
    submit: "搜索",
    submitTitle: "搜索（Enter）",
    hintLookup: "查词",
    hintFocus: "聚焦",
    hintHide: "隐藏",
  },
  suggest: {
    listAria: "候选词",
    select: "选择",
    lookup: "查词",
    close: "关闭",
  },
  result: {
    tabsAria: "词典结果切换",
    frameTitle: "词典释义",
  },
  dictPanel: {
    title: "词典",
    allOff: "全关",
    allOn: "全开",
    disableAllTitle: "关闭当前视图下的所有词典",
    enableAllTitle: "启用当前视图下的所有词典",
    add: "添加",
    addTitle: "添加词典",
    openFiles: "打开 MDX 文件…",
    importFolder: "导入文件夹…",
    groupsAria: "词典分组",
    allGroup: "全部",
    allGroupTitle: "显示并使用全部已启用的词典",
    groupRenameTitle: (name: string) => `${name}（双击重命名）`,
    deleteGroupAria: (name: string) => `删除分组 ${name}`,
    deleteGroupTitle: "删除分组",
    renameGroupAria: "重命名分组",
    newGroupTitle: "以当前启用的词典新建分组",
    newGroupAria: "新建分组",
    newGroupPlaceholder: "分组名…",
    newGroupNameAria: "新分组名称",
    reorderAria: (name: string) => `调整 ${name} 的顺序（按住 Alt 并使用方向键）`,
    reorderTitle: "拖动排序 · Alt+↑/↓",
    removeAria: (name: string) => `移除 ${name}`,
    removeTitle: "移除词典",
    toggleAria: (name: string) => `在查询中使用 ${name}`,
    enabledTitle: "参与查询：开",
    disabledTitle: "已排除，点击启用",
    entryCount: (n: number) =>
      n >= 10_000 ? `${(n / 10_000).toFixed(1)} 万条` : `${n} 条`,
  },
  settings: {
    title: "设置",
    hotkeyTitle: "全局热键",
    reset: "恢复默认",
    resetTitle: "恢复默认快捷键",
    hotkeyDesc: "在任意应用下按此组合键，即可呼出窗口并直接查剪贴板中的词。",
    summonLabel: "呼出查词",
    recorderTitle: "点击后按下新的快捷键",
    pressKeys: "请按键…",
    unbound: "未绑定",
    unbindTitle: "取消绑定快捷键",
    waylandPrefix:
      "当前为 Wayland 会话，系统不会把按键转发给应用注册的热键，此功能可能无效。可改在窗口管理器（如 niri/Hyprland）中绑定 ",
    waylandSuffix: " 来呼出/隐藏窗口并自动查剪贴板。",
    statusLoadErr: (e: unknown) => `读取快捷键失败：${e}`,
    statusRecordHint:
      "请按新的快捷键组合（含至少一个修饰键），按 Backspace 解绑，按 Esc 取消",
    statusCleared: "已取消绑定快捷键",
    statusClearErr: (e: unknown) => `取消绑定失败：${e}`,
    statusResetOk: (s: string) => `已恢复默认：${s}`,
    statusResetErr: (e: unknown) => `恢复默认失败：${e}`,
    statusSetOk: (s: string) => `已设置为 ${s}`,
    statusSetErr: (e: unknown) => `设置失败：${e}`,
    readingTitle: "阅读显示",
    darkInvertLabel: "深色智能反色",
    darkInvertSub: "适配深色文字词典，保持图片原色",
    darkInvertAria: "深色模式下智能反色词条正文",
    dblClickLabel: "双击正文查词",
    dblClickSub: "在词条释义中双击单词直接跳转查询",
    dblClickAria: "双击词条正文单词直接跳转查询",
    languageLabel: "界面语言",
    languageGroupAria: "界面语言",
    langAuto: "自动",
    langAutoTitle: "跟随系统语言",
  },
  app: {
    mdxFilterName: "MDX 词典",
    noMdxInFolder: "该文件夹中没有找到 .mdx 文件。",
    close: "关闭",
    dismissError: "关闭错误提示",
    dismissNotice: "关闭提示",
    removedDict: (name: string) => `已移除「${name}」`,
    undo: "撤销",
    loading: "加载中",
    emptyNoDictTitle: "还没有加载词典",
    emptyNoDictDescLine1: "打开 .mdx 文件或导入整个文件夹，",
    emptyNoDictDescLine2: "加载完成后即可查词。",
    openDictFiles: "打开词典文件",
    importFolder: "导入文件夹",
    groupEmptyTitle: (name: string) => `分组「${name}」没有启用的词典`,
    allOffTitle: "所有词典都已关闭",
    groupEmptyDesc: "在左侧打开属于该分组的词典开关，或切回「全部」。",
    allOffDesc: "打开至少一本词典的开关后即可查询。",
    switchToAll: "切回全部",
    enableAll: "全部启用",
    noResultTitle: (word: string) => `没有找到 “${word}”`,
    noResultDesc: "检查拼写，或在左侧启用更多词典后再试。",
    clearSearch: "清除搜索",
    readyTitle: "开始查词",
    readyDesc: "输入单词后回车，或使用 ↑/↓（Alt+J/K）选择候选词。",
  },
  store: {
    saveConfigErr: (e: unknown) => `保存词典配置失败：${e}`,
    loadFailures: (items: { path: string; error: string }[]) =>
      `以下词典加载失败：\n${items.map((f) => `${f.path}（${f.error}）`).join("\n")}`,
    undoErr: (e: unknown) => `撤销移除失败：${e}`,
  },
};

export function t(): Messages {
  return locale() === "zh-CN" ? zhCN : en;
}
