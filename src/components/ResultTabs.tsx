import { createEffect, createSignal, For, onCleanup, onMount } from "solid-js";
import type { DictEntryResult } from "../dictApi";
import { t } from "../i18n";

export function ResultTabs(props: {
  results: () => DictEntryResult[];
  viewId: () => string;
  onView: (id: string) => void;
}) {
  let listRef: HTMLDivElement | undefined;
  // With many dictionaries the tab strip scrolls; the mask + wheel handling only
  // turn on when it actually overflows, so a short strip keeps its clean edge.
  const [scrollable, setScrollable] = createSignal(false);
  const [edges, setEdges] = createSignal({ left: false, right: false });

  const ids = () => props.results().map((r) => r.id);

  function measure() {
    const el = listRef;
    if (!el) return;
    const max = el.scrollWidth - el.clientWidth;
    setScrollable(max > 1);
    // Fade only the sides that actually hide something, so a strip scrolled to
    // one end doesn't look faded on both edges.
    setEdges({ left: el.scrollLeft > 1, right: el.scrollLeft < max - 1 });
  }

  onMount(() => {
    const el = listRef;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    measure();
    onCleanup(() => ro.disconnect());
  });

  createEffect(() => {
    props.results();
    props.viewId();
    // Let the DOM update before measuring / revealing the active tab.
    requestAnimationFrame(() => {
      measure();
      const active = listRef?.querySelector<HTMLElement>('[aria-selected="true"]');
      if (listRef && active) {
        const left =
          active.offsetParent === listRef
            ? active.offsetLeft
            : active.offsetLeft - listRef.offsetLeft;
        const right = left + active.offsetWidth;
        if (left < listRef.scrollLeft) {
          listRef.scrollLeft = left;
        } else if (right > listRef.scrollLeft + listRef.clientWidth) {
          listRef.scrollLeft = right - listRef.clientWidth;
        }
        if (listRef.contains(document.activeElement) && document.activeElement !== active) {
          active.focus({ preventScroll: true });
        }
      }
    });
  });

  function onWheel(e: WheelEvent) {
    if (!scrollable() || !listRef) return;
    if (Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return;
    listRef.scrollLeft += e.deltaY;
    e.preventDefault();
  }

  function focusTab(index: number) {
    const tabs = listRef?.querySelectorAll<HTMLButtonElement>('[role="tab"]');
    tabs?.[index]?.focus({ preventScroll: true });
  }

  function onKeyDown(e: KeyboardEvent, index: number) {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    const len = ids().length;
    if (len === 0) return;
    let next: number | null = null;
    if (e.key === "ArrowRight") next = (index + 1) % len;
    else if (e.key === "ArrowLeft") next = (index - 1 + len) % len;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = len - 1;
    else return;

    e.preventDefault();
    props.onView(ids()[next]);
    focusTab(next);
  }

  return (
    <div
      class={`lg-seg ${scrollable() ? "is-scrollable" : ""} ${
        edges().left ? "can-left" : ""
      } ${edges().right ? "can-right" : ""}`}
      role="tablist"
      aria-label={t().result.tabsAria}
      ref={listRef}
      onWheel={onWheel}
      onScroll={measure}
    >
      <For each={props.results()}>
        {(r, i) => (
          <button
            type="button"
            role="tab"
            aria-selected={props.viewId() === r.id}
            tabIndex={props.viewId() === r.id ? 0 : -1}
            class={`lg-seg__item ${props.viewId() === r.id ? "is-active" : ""}`}
            onClick={() => props.onView(r.id)}
            onKeyDown={(e) => onKeyDown(e, i())}
            title={r.name}
          >
            {r.name}
          </button>
        )}
      </For>
    </div>
  );
}
