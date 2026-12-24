import { createMemo, createSignal, onCleanup } from "solid-js";
import {
  closeDict,
  getDictConfig,
  openDict,
  openDicts,
  setDictConfig,
  type DictGroup,
  type DictInfo,
} from "../dictApi";
import { t } from "../i18n";

export interface RemovedDictSnapshot {
  id: string;
  name: string;
  index: number;
  wasSelected: boolean;
  groupIds: string[];
}

export function createDictStore(opts: {
  reportError: (msg: string) => void;
  setError: (msg: string) => void;
  setLoading: (loading: boolean) => void;
  onDictsAdded: (opened: number) => void;
  onDictRemoved: (id: string, remainingCount: number) => void;
  onSelectionChanged: () => void;
  onOrderChanged: (order: Map<string, number>) => void;
}) {
  const [dicts, setDicts] = createSignal<DictInfo[]>([]);
  const [selected, setSelected] = createSignal<string[]>([]);
  const [groups, setGroups] = createSignal<DictGroup[]>([]);
  const [activeGroupId, setActiveGroupId] = createSignal<string | null>(null);
  const [viewId, setViewId] = createSignal("");
  const [undoRemove, setUndoRemove] = createSignal<RemovedDictSnapshot | null>(null);
  const [booted, setBooted] = createSignal(false);

  let undoTimer: ReturnType<typeof setTimeout> | undefined;
  let persistChain: Promise<void> = Promise.resolve();

  const hasDict = () => dicts().length > 0;
  const activeGroup = createMemo(
    () => groups().find((g) => g.id === activeGroupId()) ?? null
  );
  const effectiveSelected = createMemo(() => {
    const g = activeGroup();
    if (!g) return selected();
    const set = new Set(g.dict_ids);
    return dicts()
      .filter((d) => set.has(d.id))
      .map((d) => d.id);
  });
  const selectedSet = createMemo(() => new Set(effectiveSelected()));
  const enabledOrderedIds = createMemo(() => {
    const sel = selectedSet();
    return dicts()
      .filter((d) => sel.has(d.id))
      .map((d) => d.id);
  });

  function clearUndoBanner() {
    clearTimeout(undoTimer);
    setUndoRemove(null);
  }

  onCleanup(() => clearTimeout(undoTimer));

  function reconcile(list: DictInfo[], disabledOverride?: Set<string>) {
    const prevIds = new Set(dicts().map((d) => d.id));
    const prevSel = new Set(selected());
    setDicts(list);
    setSelected(
      list
        .filter((d) => {
          if (disabledOverride) return !disabledOverride.has(d.id);
          return prevIds.has(d.id) ? prevSel.has(d.id) : true;
        })
        .map((d) => d.id)
    );
    setViewId((cur) => (list.some((d) => d.id === cur) ? cur : list[0]?.id ?? ""));
  }

  function persist(): Promise<void> {
    const allIds = dicts().map((d) => d.id);
    const sel = new Set(selected());
    const disabled = allIds.filter((id) => !sel.has(id));
    const snapGroups = groups();
    const snapActive = activeGroupId();

    const task = persistChain.then(async () => {
      try {
        await setDictConfig(allIds, disabled, snapGroups, snapActive);
      } catch (e) {
        opts.reportError(t().store.saveConfigErr(e));
      }
    });
    persistChain = task;
    return task;
  }

  async function loadInitialConfig() {
    try {
      const cfg = await getDictConfig();
      const disabledSet = new Set(cfg.disabled_dicts ?? []);
      let failures: { path: string; error: string }[] = [];
      if (cfg.dict_paths.length > 0) {
        const res = await openDicts(cfg.dict_paths);
        failures = res.failures;
        reconcile(res.dicts, disabledSet);
      }
      const loadedSet = new Set(dicts().map((d) => d.id));
      const loadedGroups = (cfg.groups ?? []).map((g) => ({
        ...g,
        dict_ids: g.dict_ids.filter((id) => loadedSet.has(id)),
      }));
      setGroups(loadedGroups);
      if (cfg.active_group && loadedGroups.some((g) => g.id === cfg.active_group)) {
        setActiveGroupId(cfg.active_group);
      }
      if (cfg.dict_paths.length > 0 && failures.length > 0) {
        await persist();
      }
      if (failures.length > 0) {
        opts.setError(t().store.loadFailures(failures));
      }
    } catch (e) {
      opts.reportError(String(e));
    }
    setBooted(true);
  }

  async function addDicts(paths: string[]) {
    if (paths.length === 0) return;
    opts.setLoading(true);
    let opened = 0;
    try {
      opts.setError("");
      clearUndoBanner();
      const prevIds = new Set(dicts().map((d) => d.id));
      const { dicts: list, failures } = await openDicts(paths);
      const newlyAdded = list.filter((d) => !prevIds.has(d.id)).map((d) => d.id);
      opened = paths.length - failures.length;
      if (list.length > 0 || newlyAdded.length > 0) {
        reconcile(list);
        const agId = activeGroupId();
        if (agId && newlyAdded.length > 0) {
          setGroups((gs) =>
            gs.map((g) =>
              g.id === agId
                ? { ...g, dict_ids: Array.from(new Set([...g.dict_ids, ...newlyAdded])) }
                : g
            )
          );
        }
      }
      if (opened > 0) {
        await persist();
      }
      if (failures.length > 0) {
        opts.reportError(t().store.loadFailures(failures));
      }
    } catch (e) {
      opts.reportError(String(e));
    } finally {
      opts.setLoading(false);
    }
    if (opened > 0) {
      opts.onDictsAdded(opened);
    }
  }

  async function removeDict(id: string) {
    const prevList = dicts();
    const index = prevList.findIndex((d) => d.id === id);
    const target = index >= 0 ? prevList[index] : undefined;
    const wasSelected = selected().includes(id);
    const groupIds = groups()
      .filter((g) => g.dict_ids.includes(id))
      .map((g) => g.id);

    try {
      const list = await closeDict(id);
      reconcile(list);
      if (groupIds.length > 0) {
        setGroups((gs) =>
          gs.map((g) => ({ ...g, dict_ids: g.dict_ids.filter((x) => x !== id) }))
        );
      }
      opts.onDictRemoved(id, list.length);
      await persist();
      if (target) {
        clearTimeout(undoTimer);
        setUndoRemove({ id, name: target.name, index, wasSelected, groupIds });
        undoTimer = setTimeout(() => setUndoRemove(null), 6000);
      }
    } catch (e) {
      opts.reportError(String(e));
    }
  }

  async function undoLastRemove() {
    const snap = undoRemove();
    if (!snap) return;
    clearUndoBanner();
    opts.setLoading(true);
    try {
      opts.setError("");
      const list = await openDict(snap.id);
      const curIdx = list.findIndex((d) => d.id === snap.id);
      const restored = [...list];
      if (curIdx >= 0) {
        const [item] = restored.splice(curIdx, 1);
        restored.splice(Math.min(snap.index, restored.length), 0, item);
      }
      reconcile(restored);
      if (!snap.wasSelected) {
        setSelected((s) => s.filter((x) => x !== snap.id));
      }
      if (snap.groupIds.length > 0) {
        const gSet = new Set(snap.groupIds);
        setGroups((gs) =>
          gs.map((g) =>
            gSet.has(g.id) && !g.dict_ids.includes(snap.id)
              ? { ...g, dict_ids: [...g.dict_ids, snap.id] }
              : g
          )
        );
      }
      await persist();
    } catch (e) {
      opts.reportError(t().store.undoErr(e));
    } finally {
      opts.setLoading(false);
    }
    opts.onSelectionChanged();
  }

  function toggleDict(id: string) {
    const ag = activeGroup();
    if (ag) {
      setGroups((gs) =>
        gs.map((g) => {
          if (g.id !== ag.id) return g;
          const nextIds = g.dict_ids.includes(id)
            ? g.dict_ids.filter((x) => x !== id)
            : [...g.dict_ids, id];
          return { ...g, dict_ids: nextIds };
        })
      );
    } else {
      const next = selected().includes(id)
        ? selected().filter((x) => x !== id)
        : [...selected(), id];
      setSelected(next);
    }
    void persist();
    opts.onSelectionChanged();
  }

  function setAllEnabled(enabled: boolean) {
    const allIds = enabled ? dicts().map((d) => d.id) : [];
    const ag = activeGroup();
    if (ag) {
      setGroups((gs) =>
        gs.map((g) => (g.id === ag.id ? { ...g, dict_ids: allIds } : g))
      );
    } else {
      setSelected(allIds);
    }
    void persist();
    opts.onSelectionChanged();
  }

  function selectGroup(id: string | null) {
    if (activeGroupId() === id) return;
    setActiveGroupId(id);
    void persist();
    opts.onSelectionChanged();
  }

  function createGroup(name: string) {
    const trimmed = name.trim();
    if (!trimmed) return;
    const id = `g-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
    const initialIds = enabledOrderedIds();
    setGroups((gs) => [...gs, { id, name: trimmed, dict_ids: initialIds }]);
    setActiveGroupId(id);
    void persist();
  }

  function renameGroup(id: string, name: string) {
    const trimmed = name.trim();
    if (!trimmed) return;
    setGroups((gs) => gs.map((g) => (g.id === id ? { ...g, name: trimmed } : g)));
    void persist();
  }

  function deleteGroup(id: string) {
    const wasActive = activeGroupId() === id;
    setGroups((gs) => gs.filter((g) => g.id !== id));
    if (wasActive) setActiveGroupId(null);
    void persist();
    if (wasActive) opts.onSelectionChanged();
  }

  function reorderDicts(from: number, to: number) {
    const prev = dicts();
    if (from === to || from < 0 || to < 0 || from >= prev.length || to >= prev.length) {
      return;
    }
    const next = [...prev];
    const [moved] = next.splice(from, 1);
    next.splice(to, 0, moved);
    const order = new Map(next.map((d, i) => [d.id, i] as const));
    setDicts(next);
    opts.onOrderChanged(order);
    void persist();
  }

  return {
    dicts,
    selected,
    groups,
    activeGroupId,
    viewId,
    setViewId,
    undoRemove,
    booted,
    hasDict,
    activeGroup,
    effectiveSelected,
    selectedSet,
    enabledOrderedIds,
    loadInitialConfig,
    persist,
    addDicts,
    removeDict,
    undoLastRemove,
    clearUndoBanner,
    toggleDict,
    setAllEnabled,
    selectGroup,
    createGroup,
    renameGroup,
    deleteGroup,
    reorderDicts,
  };
}
