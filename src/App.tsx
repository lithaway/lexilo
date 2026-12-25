import {
  batch,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { listen } from "@tauri-apps/api/event";

import { createTheme } from "./theme";
import { bindI18nEffects, t } from "./i18n";
import {
  closeWindow,
  getAsset,
  query,
  quit,
  scanMdx,
  shieldClose,
  suggest,
  takePendingSummon,
  type DictEntryResult,
} from "./dictApi";
import { isSafeExternalUrl, matchAppShortcut, MOD_KEY } from "./shortcuts";
import { createHistoryStore } from "./stores/historyStore";
import { createDictStore } from "./stores/dictStore";
import { Toolbar } from "./components/Toolbar";
import { SearchBar } from "./components/SearchBar";
import { DictPanel } from "./components/DictPanel";
import { ResultTabs } from "./components/ResultTabs";
import { SuggestionPopover } from "./components/SuggestionPopover";
import { EmptyState } from "./components/EmptyState";
import { ResultView } from "./components/ResultView";
import "./App.css";

const SIDEBAR_STORAGE_KEY = "lexilo-sidebar";
const DBLCLICK_STORAGE_KEY = "lexilo-dblclick-lookup";

function readBoolStorage(key: string, fallback = true): boolean {
  try {
    const raw = localStorage.getItem(key);
    if (raw === "0" || raw === "false") return false;
    if (raw === "1" || raw === "true") return true;
  } catch {
    /* fall through */
  }
  return fallback;
}

function writeBoolStorage(key: string, value: boolean) {
  try {
    localStorage.setItem(key, value ? "1" : "0");
  } catch {
    /* ignore */
  }
}

const SearchGlyph = () => (
  <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true">
    <circle cx="11" cy="11" r="7" />
    <path d="m20 20-3.8-3.8" />
  </svg>
);

const PowerGlyph = () => (
  <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true">
    <path d="M12 3v8" />
    <path d="M6.4 6.4a8 8 0 1 0 11.2 0" />
  </svg>
);

const CLOSE_GLYPH = () => (
  <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
    <path d="M6 6l12 12M18 6L6 18" />
  </svg>
);

function App() {
  const theme = createTheme();
  bindI18nEffects();
  const historyStore = createHistoryStore();

  const [word, setWord] = createSignal("");
  const [suggestions, setSuggestions] = createSignal<string[]>([]);
  const [results, setResults] = createSignal<DictEntryResult[]>([]);
  const [error, setError] = createSignal("");
  const [loading, setLoading] = createSignal(false);
  const [highlight, setHighlight] = createSignal(-1);
  const [sidebarOpen, setSidebarOpen] = createSignal(readBoolStorage(SIDEBAR_STORAGE_KEY));
  const [dblClickLookup, setDblClickLookup] = createSignal(readBoolStorage(DBLCLICK_STORAGE_KEY));
  const [pendingAnchor, setPendingAnchor] = createSignal<{ id: string; seq: number } | null>(null);
  const [searched, setSearched] = createSignal(false);
  const [suggestOpen, setSuggestOpen] = createSignal(false);
  const [revealActiveSeq, setRevealActiveSeq] = createSignal(0);

  let searchInput: HTMLInputElement | undefined;
  let resultFrame: HTMLIFrameElement | undefined;
  let heroSearch: HTMLDivElement | undefined;
  let anchorSeq = 0;
  let querySeq = 0;
  let suggestSeq = 0;
  let audioSeq = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function reportError(msg: string) {
    const text = String(msg).replace(/^Error:\s*/i, "").trim();
    if (text) setError(text);
  }

  function resetWorkspace() {
    ++querySeq;
    ++suggestSeq;
    setLoading(false);
    setResults([]);
    setSuggestions([]);
    setWord("");
    setHighlight(-1);
    setSearched(false);
    setSuggestOpen(false);
    setPendingAnchor(null);
  }

  function afterSelectionChange() {
    if (dictStore.enabledOrderedIds().length === 0) {
      ++querySeq;
      ++suggestSeq;
      setLoading(false);
      setResults([]);
      setSuggestions([]);
      setHighlight(-1);
      return;
    }
    if (searched() && word().trim()) {
      void doSearch(word(), { pushHistory: false, preserveSidebarScroll: true });
    }
  }

  const dictStore = createDictStore({
    reportError,
    setError,
    setLoading,
    onDictsAdded: () => {
      if (searched() && word().trim()) {
        void doSearch(word(), { pushHistory: false, preserveSidebarScroll: true });
      } else {
        focusSearch();
      }
    },
    onDictRemoved: (id, remainingCount) => {
      const nextResults = results().filter((x) => x.id !== id);
      setResults(nextResults);
      dictStore.setViewId((cur) =>
        cur === id ? nextResults[0]?.id ?? dictStore.dicts()[0]?.id ?? "" : cur
      );
      if (remainingCount === 0) resetWorkspace();
    },
    onSelectionChanged: afterSelectionChange,
    onOrderChanged: (order) => {
      setResults((rs) =>
        [...rs].sort(
          (a, b) => (order.get(a.id) ?? 9999) - (order.get(b.id) ?? 9999)
        )
      );
    },
  });

  const matchedIds = createMemo(() => new Set(results().map((r) => r.id)));
  const canNavigateHistory = () =>
    dictStore.hasDict() && dictStore.enabledOrderedIds().length > 0;
  const isClearedWithHistory = () =>
    !searched() && results().length === 0 && historyStore.hasEntries();
  const canBack = () =>
    canNavigateHistory() && historyStore.canBack(isClearedWithHistory());
  const canForward = () => canNavigateHistory() && historyStore.canForward();

  function toggleDblClickLookup() {
    setDblClickLookup((prev) => {
      const next = !prev;
      writeBoolStorage(DBLCLICK_STORAGE_KEY, next);
      return next;
    });
  }

  async function pickDict() {
    try {
      const selectedFiles = await open({
        multiple: true,
        directory: false,
        filters: [{ name: t().app.mdxFilterName, extensions: ["mdx"] }],
      });
      const paths = Array.isArray(selectedFiles)
        ? selectedFiles
        : selectedFiles
          ? [selectedFiles]
          : [];
      if (paths.length > 0) await dictStore.addDicts(paths);
    } catch (e) {
      reportError(String(e));
    }
  }

  async function importFolder() {
    let dir: string | null;
    try {
      dir = await open({ multiple: false, directory: true });
    } catch (e) {
      reportError(String(e));
      return;
    }
    if (typeof dir !== "string") return;
    setLoading(true);
    let files: string[] = [];
    try {
      setError("");
      files = await scanMdx(dir);
    } catch (e) {
      reportError(String(e));
      setLoading(false);
      return;
    }
    setLoading(false);
    if (files.length === 0) {
      setError(t().app.noMdxInFolder);
      return;
    }
    await dictStore.addDicts(files);
  }

  async function doSearch(
    term: string,
    opts?: {
      pushHistory?: boolean;
      anchor?: string;
      preferredViewId?: string;
      preserveSidebarScroll?: boolean;
    }
  ) {
    const cleaned = term.trim();
    if (!cleaned) return;
    setSearched(true);
    setSuggestOpen(false);
    setPendingAnchor(opts?.anchor ? { id: opts.anchor, seq: ++anchorSeq } : null);
    const ids = dictStore.enabledOrderedIds();
    if (ids.length === 0) {
      ++querySeq;
      setLoading(false);
      setResults([]);
      return;
    }
    if (opts?.pushHistory !== false) {
      historyStore.pushHistory(cleaned, dictStore.viewId());
    }
    const mySeq = ++querySeq;
    setLoading(true);
    try {
      setError("");
      const res = await query(cleaned, ids);
      if (mySeq !== querySeq) return;
      const order = new Map(dictStore.dicts().map((d, i) => [d.id, i] as const));
      const ordered = [...res]
        .filter((r) => order.has(r.id))
        .sort((a, b) => (order.get(a.id) ?? 9999) - (order.get(b.id) ?? 9999));
      const curView = dictStore.viewId();
      const pref = opts?.preferredViewId;
      // Keep the user's preferred dictionary tab when a query returns no results
      // so the next successful lookup lands on the same tab if it matches.
      const nextView =
        ordered.length === 0
          ? curView
          : pref && ordered.some((r) => r.id === pref)
            ? pref
            : ordered.some((r) => r.id === curView)
              ? curView
              : ordered[0].id;
      batch(() => {
        setResults(ordered);
        setWord(cleaned);
        if (ordered.length > 0) {
          dictStore.setViewId(nextView);
          historyStore.recordHistoryView(nextView, true, cleaned);
          if (!opts?.preserveSidebarScroll) {
            setRevealActiveSeq((n) => n + 1);
          }
        }
      });
    } catch (e) {
      if (mySeq === querySeq) reportError(String(e));
    } finally {
      if (mySeq === querySeq) setLoading(false);
    }
  }

  function goBack() {
    if (!canNavigateHistory()) return;
    const entry = historyStore.stepBack(isClearedWithHistory());
    if (!entry) return;
    setWord(entry.term);
    void doSearch(entry.term, { pushHistory: false, preferredViewId: entry.viewId });
  }

  function goForward() {
    if (!canNavigateHistory()) return;
    const entry = historyStore.stepForward();
    if (!entry) return;
    setWord(entry.term);
    void doSearch(entry.term, { pushHistory: false, preferredViewId: entry.viewId });
  }

  function selectTab(id: string) {
    setPendingAnchor(null);
    dictStore.setViewId(id);
    setRevealActiveSeq((n) => n + 1);
    historyStore.recordHistoryView(id, searched());
  }

  function switchTabByIndex(index: number) {
    const list = results();
    if (index >= 0 && index < list.length) {
      selectTab(list[index].id);
    }
  }

  function cycleTab(delta: number) {
    const list = results();
    if (list.length <= 1) return;
    const cur = list.findIndex((r) => r.id === dictStore.viewId());
    const start = cur >= 0 ? cur : 0;
    const next = (start + delta + list.length) % list.length;
    selectTab(list[next].id);
  }

  function focusSearch(openSuggestions = false) {
    searchInput?.focus();
    searchInput?.select();
    if (openSuggestions && word().trim() && suggestions().length > 0) {
      if (!suggestOpen()) setHighlight(defaultHighlight(suggestions(), word()));
      setSuggestOpen(true);
    }
  }

  function clearSearch() {
    ++querySeq;
    ++suggestSeq;
    setLoading(false);
    setWord("");
    setSuggestions([]);
    setResults([]);
    setHighlight(-1);
    setSearched(false);
    setSuggestOpen(false);
    setPendingAnchor(null);
    focusSearch();
  }

  function handleEscape() {
    if (suggestOpen()) {
      setSuggestOpen(false);
      return;
    }
    if (word().trim() || results().length > 0) {
      clearSearch();
      return;
    }
    closeWindow().catch(() => {});
  }

  function onSummon(termRaw: string | null | undefined) {
    shieldClose();
    focusSearch();
    const term = (termRaw ?? "").trim();
    if (term) {
      setWord(term);
      void doSearch(term);
    } else if (!searched()) {
      setSuggestOpen(false);
    }
  }

  function onInput(value: string) {
    setWord(value);
    setHighlight(-1);
    if (value.trim()) {
      setSuggestOpen(true);
    } else {
      setSuggestOpen(false);
      setSuggestions([]);
    }
  }

  function moveHighlight(delta: number) {
    const len = suggestions().length;
    if (len === 0) return;
    const cur = highlight();
    const next = cur < 0 ? (delta > 0 ? 0 : len - 1) : (cur + delta + len) % len;
    setHighlight(next);
  }

  function onSearchKeyDown(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return;
    const hasMod = e.altKey || e.ctrlKey || e.metaKey;
    if (!hasMod && e.key === "ArrowDown") {
      e.preventDefault();
      setSuggestOpen(true);
      moveHighlight(1);
      return;
    }
    if (!hasMod && e.key === "ArrowUp") {
      e.preventDefault();
      moveHighlight(-1);
      return;
    }
    if (e.key === "Enter" && suggestOpen() && highlight() >= 0) {
      const item = suggestions()[highlight()];
      if (item) {
        e.preventDefault();
        onSelectSuggestion(item, highlight());
      }
    }
  }

  function onSearchFocus() {
    if (!suggestOpen() && word().trim() && suggestions().length > 0) {
      setHighlight(defaultHighlight(suggestions(), word()));
      setSuggestOpen(true);
    }
  }

  function onSelectSuggestion(item: string, index: number) {
    setHighlight(index);
    setWord(item);
    void doSearch(item);
  }

  function onKeyDown(e: KeyboardEvent) {
    const pickingCandidate =
      suggestOpen() ||
      (!searched() &&
        results().length === 0 &&
        Boolean(word().trim()) &&
        suggestions().length > 0);
    const action = matchAppShortcut(e, {
      hasDict: dictStore.hasDict(),
      pickingCandidate,
      resultCount: results().length,
    });
    if (!action) return;
    e.preventDefault();
    switch (action.type) {
      case "quit":
        quit().catch(() => {});
        break;
      case "focus":
        focusSearch(true);
        break;
      case "sidebar":
        toggleSidebar();
        break;
      case "tab":
        if (action.index !== undefined) switchTabByIndex(action.index);
        else if (action.delta !== undefined) cycleTab(action.delta);
        break;
      case "suggestion":
        if (!suggestOpen()) setSuggestOpen(true);
        if (document.activeElement !== searchInput) searchInput?.focus();
        moveHighlight(action.delta);
        break;
      case "history":
        if (action.dir === "back") goBack();
        else goForward();
        break;
      case "escape":
        handleEscape();
        break;
    }
  }

  function onMouseUp(e: MouseEvent) {
    if (e.button === 3) {
      e.preventDefault();
      goBack();
    } else if (e.button === 4) {
      e.preventDefault();
      goForward();
    }
  }

  function defaultHighlight(list: string[], term: string): number {
    if (list.length === 0) return -1;
    const cleaned = term.trim();
    const exactCase = list.findIndex((w) => w === cleaned);
    const exact =
      exactCase >= 0
        ? exactCase
        : list.findIndex((w) => w.toLowerCase() === cleaned.toLowerCase());
    return exact >= 0 ? exact : 0;
  }

  async function refreshSuggestions(term: string, ids: string[]) {
    const cleaned = term.trim();
    if (ids.length === 0 || !cleaned) {
      setSuggestions([]);
      setHighlight(-1);
      return;
    }
    const mySeq = ++suggestSeq;
    try {
      const list = await suggest(ids, cleaned, 40);
      if (mySeq !== suggestSeq) return;
      setSuggestions(list);
      setHighlight(defaultHighlight(list, cleaned));
      if (list.length === 0) setSuggestOpen(false);
    } catch {
      if (mySeq === suggestSeq) {
        setSuggestions([]);
        setHighlight(-1);
        setSuggestOpen(false);
      }
    }
  }

  createEffect(() => {
    const term = word();
    const ids = dictStore.enabledOrderedIds();
    clearTimeout(timer);
    if (ids.length === 0 || !term.trim()) {
      setSuggestions([]);
      setHighlight(-1);
      return;
    }
    timer = setTimeout(() => void refreshSuggestions(term, ids), 160);
  });
  onCleanup(() => clearTimeout(timer));

  function onDocPointerDown(e: PointerEvent) {
    if (suggestOpen() && heroSearch && !heroSearch.contains(e.target as Node)) {
      setSuggestOpen(false);
    }
  }

  function onMessage(e: MessageEvent) {
    if (!resultFrame || e.source !== resultFrame.contentWindow) return;
    const data = e.data as
      | {
          source?: string;
          type?: string;
          dict?: string;
          key?: string;
          anchor?: string;
          url?: string;
        }
      | undefined;
    if (data?.source !== "lexilo") return;
    if (data.type === "pointerdown") {
      document.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
      return;
    }
    if (data.type === "key") {
      if (data.key === "quit") quit().catch(() => {});
      else if (data.key === "close") handleEscape();
      else if (data.key === "focus") focusSearch(true);
      else if (data.key === "sidebar" && dictStore.hasDict()) toggleSidebar();
      else if (data.key === "back") goBack();
      else if (data.key === "forward") goForward();
      else if (data.key === "tab:next") cycleTab(1);
      else if (data.key === "tab:prev") cycleTab(-1);
      else if (data.key?.startsWith("tab:")) {
        const idx = Number(data.key.slice(4)) - 1;
        if (!Number.isNaN(idx)) switchTabByIndex(idx);
      }
      return;
    }
    if (data.type === "external" && data.url) {
      if (isSafeExternalUrl(data.url)) {
        openUrl(data.url).catch(() => {});
      }
      return;
    }
    if (data.type === "navigate" && data.key) {
      const target = data.key.trim();
      const anchor = data.anchor?.trim() || undefined;
      if (anchor && target === word() && results().length > 0) {
        setPendingAnchor({ id: anchor, seq: ++anchorSeq });
      } else {
        void doSearch(target, { anchor });
      }
    } else if (data.type === "audio" && data.key && e.source) {
      const dictId = data.dict || displayResult()?.id || "";
      const myAudioSeq = ++audioSeq;
      const targetWindow = e.source as Window;
      getAsset(dictId, data.key)
        .then((asset) => {
          if (myAudioSeq !== audioSeq) return;
          targetWindow.postMessage(
            {
              source: "lexilo",
              type: "audio",
              mime: asset.mime,
              data: asset.base64,
            },
            "*"
          );
        })
        .catch(() => {
          /* asset missing: keep the entry visible, ignore */
        });
    }
  }

  function armCloseShield() {
    if (document.visibilityState === "visible") shieldClose();
  }

  onMount(() => {
    window.addEventListener("message", onMessage);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("mouseup", onMouseUp);
    window.addEventListener("focus", armCloseShield);
    document.addEventListener("visibilitychange", armCloseShield);
    document.addEventListener("pointerdown", onDocPointerDown);

    let disposed = false;
    const stop = { unsummon: () => {} } as { unsummon: () => void };
    onCleanup(() => {
      disposed = true;
      stop.unsummon();
      clearTimeout(timer);
      window.removeEventListener("message", onMessage);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("mouseup", onMouseUp);
      window.removeEventListener("focus", armCloseShield);
      document.removeEventListener("visibilitychange", armCloseShield);
      document.removeEventListener("pointerdown", onDocPointerDown);
    });

    (async () => {
      try {
        const unlisten = await listen<string | null>("lexilo:summon", (e) =>
          onSummon(e.payload)
        );
        if (disposed) {
          unlisten();
        } else {
          stop.unsummon = unlisten;
        }
      } catch (e) {
        console.warn("Failed to listen for summon events:", e);
      }

      await dictStore.loadInitialConfig();
      const pendingTerm = await takePendingSummon().catch(() => null);
      if (disposed) return;
      if (pendingTerm) {
        onSummon(pendingTerm);
      } else if (dictStore.hasDict() && dictStore.enabledOrderedIds().length > 0) {
        requestAnimationFrame(() => focusSearch());
      }
    })();
  });

  const displayResult = () =>
    results().find((r) => r.id === dictStore.viewId()) ?? results()[0] ?? null;

  const spotlight = () =>
    dictStore.hasDict() &&
    dictStore.enabledOrderedIds().length > 0 &&
    !searched() &&
    results().length === 0;

  const suggestVisible = () =>
    suggestOpen() && !loading() && suggestions().length > 0;

  const emptyLayout = () => dictStore.booted() && !dictStore.hasDict();

  function toggleSidebar() {
    if (spotlight()) {
      setSearched(true);
      setSidebarOpen(true);
      writeBoolStorage(SIDEBAR_STORAGE_KEY, true);
      return;
    }
    setSidebarOpen((v) => {
      const next = !v;
      writeBoolStorage(SIDEBAR_STORAGE_KEY, next);
      return next;
    });
  }

  return (
    <div
      class={`lg-shell lg-liquid ${spotlight() ? "is-spotlight" : ""} ${
        suggestVisible() ? "has-suggest" : ""
      } ${results().length > 0 ? "has-tabs" : ""} ${
        emptyLayout() ? "is-empty" : ""
      }`}
    >
      <Toolbar
        dictCount={dictStore.dicts().length}
        selectedCount={dictStore.enabledOrderedIds().length}
        activeGroupName={dictStore.activeGroup()?.name ?? null}
        sidebarOpen={sidebarOpen()}
        spotlight={spotlight()}
        canBack={canBack()}
        canForward={canForward()}
        onBack={goBack}
        onForward={goForward}
        onToggleSidebar={toggleSidebar}
        onCloseToTray={() => closeWindow().catch(() => {})}
        theme={theme}
        dblClickLookup={dblClickLookup}
        onToggleDblClickLookup={toggleDblClickLookup}
      />

      <div class="lg-stage">
        <Show when={error() || dictStore.undoRemove()}>
          <div class="lg-toast-stack">
            <Show when={error()}>
              <div class="lg-toast is-error" role="alert">
                <span class="lg-toast__text">{error()}</span>
                <button
                  type="button"
                  class="lg-toast__close"
                  onClick={() => setError("")}
                  aria-label={t().app.dismissError}
                  title={t().app.close}
                >
                  <CLOSE_GLYPH />
                </button>
              </div>
            </Show>
            <Show when={dictStore.undoRemove()}>
              {(snap) => (
                <div class="lg-toast is-info" role="status">
                  <span class="lg-toast__text">{t().app.removedDict(snap().name)}</span>
                  <button
                    type="button"
                    class="lg-toast__action"
                    onClick={() => void dictStore.undoLastRemove()}
                  >
                    {t().app.undo}
                  </button>
                  <button
                    type="button"
                    class="lg-toast__close"
                    onClick={dictStore.clearUndoBanner}
                    aria-label={t().app.dismissNotice}
                    title={t().app.close}
                  >
                    <CLOSE_GLYPH />
                  </button>
                </div>
              )}
            </Show>
          </div>
        </Show>

        <div class="lg-hero">
          <div class="lg-hero__search" ref={heroSearch}>
            <SearchBar
              value={word}
              onInput={onInput}
              onSubmit={() => void doSearch(word())}
              onClear={clearSearch}
              onKeyDown={onSearchKeyDown}
              onFocus={onSearchFocus}
              disabled={() =>
                !dictStore.hasDict() || dictStore.enabledOrderedIds().length === 0
              }
              placeholder={() =>
                !dictStore.hasDict()
                  ? t().search.placeholderNoDict
                  : dictStore.enabledOrderedIds().length === 0
                    ? t().search.placeholderNoneEnabled
                    : t().search.placeholder
              }
              loading={loading}
              expanded={suggestVisible}
              activeDescendant={() =>
                suggestVisible() && highlight() >= 0
                  ? `lexilo-suggestion-${highlight()}`
                  : undefined
              }
              inputRef={(el) => (searchInput = el)}
            />
            <Show when={suggestVisible()}>
              <SuggestionPopover
                items={suggestions}
                active={highlight}
                query={word}
                onSelect={onSelectSuggestion}
              />
            </Show>
          </div>

          <Show when={results().length > 0}>
            <div class="lg-hero__tabs">
              <ResultTabs
                results={results}
                viewId={dictStore.viewId}
                onView={selectTab}
              />
            </div>
          </Show>

          <Show when={!suggestVisible()}>
            <p class="lg-hero__hint">
              <kbd>Enter</kbd> {t().search.hintLookup} · <kbd>{MOD_KEY}+F</kbd> {t().search.hintFocus} · <kbd>Esc</kbd> {t().search.hintHide}
            </p>
          </Show>
        </div>

        <div class="lg-body">
          <aside class={`lg-sidebar lg-liquid ${sidebarOpen() ? "" : "is-collapsed"}`}>
            <DictPanel
              dicts={dictStore.dicts}
              selectedIds={dictStore.selectedSet}
              groups={dictStore.groups}
              activeGroupId={dictStore.activeGroupId}
              matchedIds={matchedIds}
              activeId={dictStore.viewId}
              revealActiveSeq={revealActiveSeq}
              loading={loading}
              onSelect={selectTab}
              onToggle={dictStore.toggleDict}
              onSetAllEnabled={dictStore.setAllEnabled}
              onRemove={(id) => void dictStore.removeDict(id)}
              onReorder={dictStore.reorderDicts}
              onAddFiles={() => void pickDict()}
              onAddFolder={() => void importFolder()}
              onSelectGroup={dictStore.selectGroup}
              onCreateGroup={dictStore.createGroup}
              onRenameGroup={dictStore.renameGroup}
              onDeleteGroup={dictStore.deleteGroup}
            />
          </aside>

          <main class="lg-content lg-liquid">
            <div class="lg-content__view">
              <Show when={loading() || !dictStore.booted()}>
                <div class="lg-progress" role="progressbar" aria-label={t().app.loading}>
                  <span />
                </div>
              </Show>
              <Show when={displayResult()}>
                <ResultView
                  html={() => displayResult()?.html ?? ""}
                  isDark={() => theme.effective() === "dark"}
                  darkInvert={theme.darkInvert}
                  dblClickLookup={dblClickLookup}
                  anchor={pendingAnchor}
                  windowRef={(el) => (resultFrame = el)}
                />
              </Show>

              <Show when={dictStore.booted() && !loading() && !dictStore.hasDict()}>
                <div class="lg-hero-empty">
                  <div class="lg-hero-empty__orb" aria-hidden="true">
                    <svg viewBox="0 0 24 24" width="30" height="30" fill="currentColor">
                      <path d="M6.5 2A2.5 2.5 0 0 0 4 4.5v15A2.5 2.5 0 0 0 6.5 22H20V2H6.5zM8 5h9v2H8V5zm3.75 13.25a1.75 1.75 0 1 1 0-3.5 1.75 1.75 0 0 1 0 3.5z" />
                    </svg>
                  </div>
                  <p class="lg-hero-empty__title">{t().app.emptyNoDictTitle}</p>
                  <p class="lg-hero-empty__desc">{t().app.emptyNoDictDescLine1}<br />{t().app.emptyNoDictDescLine2}</p>
                  <div class="lg-hero-empty__actions">
                    <button type="button" class="lg-btn lg-btn--filled" onClick={() => void pickDict()}>
                      {t().app.openDictFiles}
                    </button>
                    <button type="button" class="lg-btn lg-btn--glass" onClick={() => void importFolder()}>
                      {t().app.importFolder}
                    </button>
                  </div>
                </div>
              </Show>

              <Show
                when={
                  dictStore.booted() &&
                  !loading() &&
                  dictStore.hasDict() &&
                  dictStore.enabledOrderedIds().length === 0
                }
              >
                <EmptyState
                  icon={<PowerGlyph />}
                  title={
                    dictStore.activeGroup()
                      ? t().app.groupEmptyTitle(dictStore.activeGroup()!.name)
                      : t().app.allOffTitle
                  }
                  desc={
                    dictStore.activeGroup()
                      ? t().app.groupEmptyDesc
                      : t().app.allOffDesc
                  }
                  actionLabel={dictStore.activeGroup() ? t().app.switchToAll : t().app.enableAll}
                  onAction={() =>
                    dictStore.activeGroup()
                      ? dictStore.selectGroup(null)
                      : dictStore.setAllEnabled(true)
                  }
                />
              </Show>

              <Show
                when={
                  dictStore.booted() &&
                  !loading() &&
                  dictStore.hasDict() &&
                  dictStore.enabledOrderedIds().length > 0 &&
                  results().length === 0 &&
                  searched() &&
                  word().trim()
                }
              >
                <EmptyState
                  icon={<SearchGlyph />}
                  title={t().app.noResultTitle(word())}
                  desc={t().app.noResultDesc}
                  actionLabel={t().app.clearSearch}
                  onAction={clearSearch}
                />
              </Show>

              <Show
                when={
                  dictStore.booted() &&
                  !loading() &&
                  dictStore.hasDict() &&
                  dictStore.enabledOrderedIds().length > 0 &&
                  results().length === 0 &&
                  !word().trim()
                }
              >
                <EmptyState
                  icon={<SearchGlyph />}
                  title={t().app.readyTitle}
                  desc={t().app.readyDesc}
                />
              </Show>
            </div>
          </main>
        </div>
      </div>
    </div>
  );
}

export default App;
