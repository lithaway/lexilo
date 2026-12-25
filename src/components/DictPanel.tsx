import { createEffect, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import type { DictGroup, DictInfo } from "../dictApi";
import { t } from "../i18n";

// Each icon is a component rather than a shared JSX constant: a JSX constant is a
// single DOM node, so reusing it inside <For> would move it from row to row and
// leave only the last row with a visible icon.
const GripIcon = () => (
  <svg viewBox="0 0 10 16" width="8" height="14" fill="currentColor" aria-hidden="true">
    <circle cx="2" cy="3" r="1.3" />
    <circle cx="8" cy="3" r="1.3" />
    <circle cx="2" cy="8" r="1.3" />
    <circle cx="8" cy="8" r="1.3" />
    <circle cx="2" cy="13" r="1.3" />
    <circle cx="8" cy="13" r="1.3" />
  </svg>
);

const PlusIcon = () => (
  <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
    <path d="M12 5v14M5 12h14" />
  </svg>
);

const FileIcon = () => (
  <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true">
    <path d="M13 3H6a1.5 1.5 0 0 0-1.5 1.5v15A1.5 1.5 0 0 0 6 21h12a1.5 1.5 0 0 0 1.5-1.5V9.5L13 3z" />
    <path d="M13 3v6.5h6.5" />
  </svg>
);

const FolderIcon = () => (
  <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true">
    <path d="M3 6a1.5 1.5 0 0 1 1.5-1.5h4.6l2 2.5H19.5A1.5 1.5 0 0 1 21 8.5V18a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18V6z" />
  </svg>
);

const XIcon = () => (
  <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true">
    <path d="M6 6l12 12M18 6L6 18" />
  </svg>
);

export function DictPanel(props: {
  dicts: () => DictInfo[];
  selectedIds: () => Set<string>;
  groups: () => DictGroup[];
  activeGroupId: () => string | null;
  matchedIds: () => Set<string>;
  activeId: () => string;
  revealActiveSeq: () => number;
  loading: () => boolean;
  onSelect: (id: string) => void;
  onToggle: (id: string) => void;
  onSetAllEnabled: (enabled: boolean) => void;
  onRemove: (id: string) => void;
  onReorder: (from: number, to: number) => void;
  onAddFiles: () => void;
  onAddFolder: () => void;
  onSelectGroup: (id: string | null) => void;
  onCreateGroup: (name: string) => void;
  onRenameGroup: (id: string, name: string) => void;
  onDeleteGroup: (id: string) => void;
}) {
  const [dragIndex, setDragIndex] = createSignal(-1);
  const [dropIndex, setDropIndex] = createSignal(-1);
  const [menuOpen, setMenuOpen] = createSignal(false);
  const [creatingGroup, setCreatingGroup] = createSignal(false);
  const [newGroupName, setNewGroupName] = createSignal("");
  const [editingGroupId, setEditingGroupId] = createSignal<string | null>(null);
  const [editGroupName, setEditGroupName] = createSignal("");
  let menuWrap: HTMLDivElement | undefined;
  let addBtnRef: HTMLButtonElement | undefined;
  let menuRef: HTMLDivElement | undefined;
  let dictListRef: HTMLDivElement | undefined;
  let newGroupInput: HTMLInputElement | undefined;
  let editGroupInput: HTMLInputElement | undefined;

  const allOn = () => {
    const list = props.dicts();
    const sel = props.selectedIds();
    return list.length > 0 && list.every((d) => sel.has(d.id));
  };

  function openCreateGroup() {
    setEditingGroupId(null);
    setNewGroupName("");
    setCreatingGroup(true);
    requestAnimationFrame(() => newGroupInput?.focus());
  }

  function commitCreateGroup() {
    if (!creatingGroup()) return;
    const name = newGroupName().trim();
    setNewGroupName("");
    setCreatingGroup(false);
    if (name) props.onCreateGroup(name);
  }

  function cancelCreateGroup() {
    setNewGroupName("");
    setCreatingGroup(false);
  }

  function startRenameGroup(g: DictGroup) {
    setCreatingGroup(false);
    setEditingGroupId(g.id);
    setEditGroupName(g.name);
    requestAnimationFrame(() => {
      editGroupInput?.focus();
      editGroupInput?.select();
    });
  }

  function commitRenameGroup(id: string) {
    if (editingGroupId() !== id) return;
    const name = editGroupName().trim();
    setEditGroupName("");
    setEditingGroupId(null);
    if (name) props.onRenameGroup(id, name);
  }

  function cancelRenameGroup() {
    setEditGroupName("");
    setEditingGroupId(null);
  }

  // Pointer-event drag reordering on the grip handle (works reliably on
  // Wayland/WebKitGTK where HTML5 drag-and-drop can misfire in frameless windows).
  let pointerDrag: {
    pointerId: number;
    from: number;
    startY: number;
    active: boolean;
    target: HTMLElement;
  } | null = null;

  function clearDrag() {
    pointerDrag = null;
    setDragIndex(-1);
    setDropIndex(-1);
  }

  function hitTestDropRow(clientY: number): number {
    if (!dictListRef) return -1;
    const rows = Array.from(dictListRef.querySelectorAll<HTMLElement>(".lg-dict-row"));
    if (rows.length === 0) return -1;
    for (let i = 0; i < rows.length; i++) {
      const rect = rows[i].getBoundingClientRect();
      if (clientY >= rect.top && clientY <= rect.bottom) return i;
    }
    const firstRect = rows[0].getBoundingClientRect();
    if (clientY < firstRect.top) return 0;
    return rows.length - 1;
  }

  function onGripPointerDown(index: number, e: PointerEvent) {
    if (e.button !== 0) return;
    e.stopPropagation();
    const target = e.currentTarget as HTMLElement;
    try {
      target.setPointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
    pointerDrag = {
      pointerId: e.pointerId,
      from: index,
      startY: e.clientY,
      active: false,
      target,
    };
  }

  function onGripPointerMove(e: PointerEvent) {
    const state = pointerDrag;
    if (!state || e.pointerId !== state.pointerId) return;
    if (!state.active) {
      if (Math.abs(e.clientY - state.startY) < 4) return;
      state.active = true;
      setDragIndex(state.from);
    }
    e.preventDefault();
    if (dictListRef) {
      const listRect = dictListRef.getBoundingClientRect();
      const edge = 36;
      if (e.clientY < listRect.top + edge) {
        dictListRef.scrollTop -= 8;
      } else if (e.clientY > listRect.bottom - edge) {
        dictListRef.scrollTop += 8;
      }
    }
    const targetIdx = hitTestDropRow(e.clientY);
    setDropIndex(targetIdx >= 0 && targetIdx !== state.from ? targetIdx : -1);
  }

  function onGripPointerUp(e: PointerEvent) {
    const state = pointerDrag;
    if (!state || e.pointerId !== state.pointerId) return;
    try {
      state.target.releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
    const from = state.from;
    const to = state.active ? hitTestDropRow(e.clientY) : -1;
    clearDrag();
    if (to >= 0 && to !== from) {
      props.onReorder(from, to);
    }
  }

  function onGripPointerCancel(e: PointerEvent) {
    if (pointerDrag && e.pointerId === pointerDrag.pointerId) {
      clearDrag();
    }
  }

  // Keyboard alternative to dragging: Alt+↑/↓ on the focused grip.
  function onGripKeyDown(index: number, e: KeyboardEvent) {
    if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    if (e.key === "ArrowUp") {
      e.preventDefault();
      e.stopPropagation();
      if (index > 0) props.onReorder(index, index - 1);
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      e.stopPropagation();
      if (index < props.dicts().length - 1) props.onReorder(index, index + 1);
    }
  }

  function onDocPointerDown(e: PointerEvent) {
    if (menuOpen() && menuWrap && !menuWrap.contains(e.target as Node)) {
      setMenuOpen(false);
    }
  }
  onMount(() => document.addEventListener("pointerdown", onDocPointerDown));
  onCleanup(() => document.removeEventListener("pointerdown", onDocPointerDown));

  function getMenuItems(): HTMLButtonElement[] {
    if (!menuRef) return [];
    return Array.from(menuRef.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)'));
  }

  createEffect(() => {
    if (!menuOpen()) return;
    requestAnimationFrame(() => getMenuItems()[0]?.focus());
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setMenuOpen(false);
        addBtnRef?.focus();
        return;
      }
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        const items = getMenuItems();
        if (items.length === 0) return;
        e.preventDefault();
        e.stopPropagation();
        const cur = items.indexOf(document.activeElement as HTMLButtonElement);
        const delta = e.key === "ArrowDown" ? 1 : -1;
        const next = cur < 0 ? (delta > 0 ? 0 : items.length - 1) : (cur + delta + items.length) % items.length;
        items[next]?.focus();
      }
    };
    document.addEventListener("keydown", onKeyDown, true);
    onCleanup(() => document.removeEventListener("keydown", onKeyDown, true));
  });

  createEffect(() => {
    if (props.revealActiveSeq() === 0) return;
    const raf = requestAnimationFrame(() => {
      if (!dictListRef || dictListRef.clientHeight === 0) return;
      const active = dictListRef.querySelector<HTMLElement>(".lg-dict-row.is-active");
      if (!active) return;
      const top =
        active.offsetParent === dictListRef
          ? active.offsetTop
          : active.offsetTop - dictListRef.offsetTop;
      const bottom = top + active.offsetHeight;
      if (top < dictListRef.scrollTop) {
        dictListRef.scrollTop = top;
      } else if (bottom > dictListRef.scrollTop + dictListRef.clientHeight) {
        dictListRef.scrollTop = bottom - dictListRef.clientHeight;
      }
    });
    onCleanup(() => cancelAnimationFrame(raf));
  });

  return (
    <>
      <div class="lg-sect-head">
        <span class="lg-sect-head__title">{t().dictPanel.title}</span>
        <div class="lg-sect-head__end" ref={menuWrap}>
          <Show when={props.dicts().length > 1}>
            <button
              type="button"
              class="lg-batch-btn"
              onClick={() => props.onSetAllEnabled(!allOn())}
              title={allOn() ? t().dictPanel.disableAllTitle : t().dictPanel.enableAllTitle}
            >
              {allOn() ? t().dictPanel.allOff : t().dictPanel.allOn}
            </button>
          </Show>
          <button
            ref={addBtnRef}
            type="button"
            class="lg-add-btn"
            onClick={() => setMenuOpen((v) => !v)}
            title={t().dictPanel.addTitle}
            aria-label={t().dictPanel.addTitle}
            aria-haspopup="menu"
            aria-expanded={menuOpen()}
          >
            <PlusIcon />
            <span>{t().dictPanel.add}</span>
          </button>
          <Show when={menuOpen()}>
            <div ref={menuRef} class="lg-menu lg-frost" role="menu">
              <button
                type="button"
                class="lg-menu__item"
                role="menuitem"
                disabled={props.loading()}
                onClick={() => {
                  setMenuOpen(false);
                  props.onAddFiles();
                }}
              >
                <FileIcon />
                {t().dictPanel.openFiles}
              </button>
              <button
                type="button"
                class="lg-menu__item"
                role="menuitem"
                disabled={props.loading()}
                onClick={() => {
                  setMenuOpen(false);
                  props.onAddFolder();
                }}
              >
                <FolderIcon />
                {t().dictPanel.importFolder}
              </button>
            </div>
          </Show>
        </div>
      </div>

      <Show when={props.dicts().length > 0}>
        <div class="lg-groups" role="tablist" aria-label={t().dictPanel.groupsAria}>
          <button
            type="button"
            role="tab"
            aria-selected={props.activeGroupId() === null}
            class={`lg-group-pill ${props.activeGroupId() === null ? "is-active" : ""}`}
            onClick={() => props.onSelectGroup(null)}
            title={t().dictPanel.allGroupTitle}
          >
            {t().dictPanel.allGroup}
          </button>

          <For each={props.groups()}>
            {(g) => {
              const isActive = () => props.activeGroupId() === g.id;
              return (
                <Show
                  when={editingGroupId() === g.id}
                  fallback={
                    <div
                      class={`lg-group-pill lg-group-pill--user ${isActive() ? "is-active" : ""}`}
                    >
                      <button
                        type="button"
                        role="tab"
                        aria-selected={isActive()}
                        class="lg-group-pill__btn"
                        onClick={() => props.onSelectGroup(g.id)}
                        onDblClick={(e) => {
                          e.stopPropagation();
                          startRenameGroup(g);
                        }}
                        title={t().dictPanel.groupRenameTitle(g.name)}
                      >
                        {g.name}
                      </button>
                      <button
                        type="button"
                        class="lg-group-pill__del"
                        onClick={(e) => {
                          e.stopPropagation();
                          props.onDeleteGroup(g.id);
                        }}
                        aria-label={t().dictPanel.deleteGroupAria(g.name)}
                        title={t().dictPanel.deleteGroupTitle}
                      >
                        <XIcon />
                      </button>
                    </div>
                  }
                >
                  <input
                    ref={editGroupInput}
                    type="text"
                    class="lg-group-input"
                    value={editGroupName()}
                    maxLength={24}
                    aria-label={t().dictPanel.renameGroupAria}
                    onInput={(e) => setEditGroupName(e.currentTarget.value)}
                    onBlur={() => commitRenameGroup(g.id)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        e.stopPropagation();
                        commitRenameGroup(g.id);
                      } else if (e.key === "Escape") {
                        e.preventDefault();
                        e.stopPropagation();
                        cancelRenameGroup();
                      }
                    }}
                  />
                </Show>
              );
            }}
          </For>

          <Show
            when={creatingGroup()}
            fallback={
              <button
                type="button"
                class="lg-group-add"
                onClick={openCreateGroup}
                title={t().dictPanel.newGroupTitle}
                aria-label={t().dictPanel.newGroupAria}
              >
                <PlusIcon />
              </button>
            }
          >
            <input
              ref={newGroupInput}
              type="text"
              class="lg-group-input"
              placeholder={t().dictPanel.newGroupPlaceholder}
              value={newGroupName()}
              maxLength={24}
              aria-label={t().dictPanel.newGroupNameAria}
              onInput={(e) => setNewGroupName(e.currentTarget.value)}
              onBlur={commitCreateGroup}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  e.stopPropagation();
                  commitCreateGroup();
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  e.stopPropagation();
                  cancelCreateGroup();
                }
              }}
            />
          </Show>
        </div>
      </Show>

      <div ref={dictListRef} class="lg-dict-list">
        <For each={props.dicts()}>
          {(d, i) => {
            const on = () => props.selectedIds().has(d.id);
            const matched = () => props.matchedIds().has(d.id);
            const active = () => matched() && props.activeId() === d.id;
            const dropDir = () => {
              const di = dropIndex();
              const src = dragIndex();
              if (di !== i() || src < 0 || src === di) return "";
              return src < di ? "is-drop-after" : "is-drop-before";
            };
            return (
              <div
                class={`lg-dict-row ${on() ? "" : "is-off"} ${
                  active() ? "is-active" : ""
                } ${matched() ? "is-matched" : ""} ${
                  dragIndex() === i() ? "is-dragging" : ""
                } ${dropDir()}`}
                onClick={() => {
                  if (matched()) props.onSelect(d.id);
                }}
              >
                <button
                  type="button"
                  class="lg-dict-row__grip"
                  onPointerDown={(e) => onGripPointerDown(i(), e)}
                  onPointerMove={onGripPointerMove}
                  onPointerUp={onGripPointerUp}
                  onPointerCancel={onGripPointerCancel}
                  onLostPointerCapture={onGripPointerCancel}
                  onKeyDown={(e) => onGripKeyDown(i(), e)}
                  onClick={(e) => e.stopPropagation()}
                  aria-label={t().dictPanel.reorderAria(d.name)}
                  title={t().dictPanel.reorderTitle}
                >
                  <GripIcon />
                </button>

                <div class="lg-dict-row__meta">
                  <span class="lg-dict-row__name" title={d.name}>
                    <Show when={matched()}>
                      <span class="lg-dict-row__dot" aria-hidden="true" />
                    </Show>
                    {d.name}
                  </span>
                  <span class="lg-dict-row__sub">{t().dictPanel.entryCount(d.entry_count)}</span>
                </div>

                <button
                  type="button"
                  class="lg-dict-row__del"
                  onClick={(e) => {
                    e.stopPropagation();
                    props.onRemove(d.id);
                  }}
                  onPointerDown={(e) => e.stopPropagation()}
                  aria-label={t().dictPanel.removeAria(d.name)}
                  title={t().dictPanel.removeTitle}
                >
                  <XIcon />
                </button>

                <button
                  type="button"
                  class={`lg-switch ${on() ? "is-on" : ""}`}
                  role="switch"
                  aria-checked={on()}
                  aria-label={t().dictPanel.toggleAria(d.name)}
                  title={on() ? t().dictPanel.enabledTitle : t().dictPanel.disabledTitle}
                  onClick={(e) => {
                    e.stopPropagation();
                    props.onToggle(d.id);
                  }}
                  onPointerDown={(e) => e.stopPropagation()}
                >
                  <span class="lg-switch__thumb" />
                </button>
              </div>
            );
          }}
        </For>
      </div>
    </>
  );
}
