import { batch, createSignal } from "solid-js";

export interface HistoryEntry {
  term: string;
  viewId?: string;
}

const MAX_HISTORY = 100;

export function createHistoryStore() {
  const [history, setHistory] = createSignal<HistoryEntry[]>([]);
  const [historyIdx, setHistoryIdx] = createSignal(-1);

  function pushHistory(term: string, currentViewId?: string) {
    const cur = history();
    const idx = historyIdx();
    if (idx >= 0 && cur[idx]?.term === term) return;
    const truncated = cur.slice(0, idx + 1);
    truncated.push({ term, viewId: currentViewId || undefined });
    const next = truncated.length > MAX_HISTORY ? truncated.slice(-MAX_HISTORY) : truncated;
    batch(() => {
      setHistory(next);
      setHistoryIdx(next.length - 1);
    });
  }

  function recordHistoryView(id: string, active: boolean, forTerm?: string) {
    if (!id || !active) return;
    const idx = historyIdx();
    const cur = history();
    if (idx < 0 || idx >= cur.length) return;
    if (forTerm !== undefined && cur[idx].term !== forTerm) return;
    if (cur[idx].viewId === id) return;
    const next = cur.slice();
    next[idx] = { ...next[idx], viewId: id };
    setHistory(next);
  }

  function hasEntries() {
    return historyIdx() >= 0 && history().length > 0;
  }

  function canBack(isCleared: boolean) {
    return isCleared ? hasEntries() : historyIdx() > 0;
  }

  function canForward() {
    return historyIdx() >= 0 && historyIdx() < history().length - 1;
  }

  function stepBack(isCleared: boolean): HistoryEntry | null {
    if (!canBack(isCleared)) return null;
    const nextIdx = isCleared ? historyIdx() : historyIdx() - 1;
    const entry = history()[nextIdx];
    if (!entry) return null;
    setHistoryIdx(nextIdx);
    return entry;
  }

  function stepForward(): HistoryEntry | null {
    if (!canForward()) return null;
    const nextIdx = historyIdx() + 1;
    const entry = history()[nextIdx];
    if (!entry) return null;
    setHistoryIdx(nextIdx);
    return entry;
  }

  return {
    history,
    historyIdx,
    pushHistory,
    recordHistoryView,
    hasEntries,
    canBack,
    canForward,
    stepBack,
    stepForward,
  };
}
