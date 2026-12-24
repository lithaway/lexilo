import { createEffect, createSignal, For, Show } from "solid-js";
import { t } from "../i18n";

/**
 * Suggestion dropdown anchored under the search capsule. Unlike the old sidebar
 * list this keeps focus in the input and uses aria-activedescendant, so ↑/↓ and
 * Enter work exactly like a combobox.
 */
export function SuggestionPopover(props: {
  items: () => string[];
  active: () => number;
  query: () => string;
  onSelect: (word: string, index: number) => void;
}) {
  let listRef: HTMLDivElement | undefined;
  const [pointerMoved, setPointerMoved] = createSignal(false);
  let initialPointer: { x: number; y: number } | null = null;

  function resetPointer() {
    initialPointer = null;
    setPointerMoved(false);
  }

  function onPointerMove(e: PointerEvent) {
    if (pointerMoved()) return;
    if (!initialPointer) {
      initialPointer = { x: e.clientX, y: e.clientY };
      return;
    }
    if (e.clientX !== initialPointer.x || e.clientY !== initialPointer.y) {
      setPointerMoved(true);
    }
  }

  // Clear hover state whenever the suggestion list refreshes so a stationary
  // cursor never triggers a hover tint on the newly rendered rows.
  createEffect(() => {
    props.items();
    resetPointer();
  });

  // Keep the keyboard-highlighted row inside the dropdown viewport by scrolling
  // only the list itself (avoids `scrollIntoView` scrolling outer containers in WebKitGTK).
  createEffect(() => {
    const i = props.active();
    resetPointer();
    if (i < 0 || !listRef) return;
    const el = document.getElementById(`lexilo-suggestion-${i}`);
    if (!el) return;
    const top = el.offsetTop - listRef.offsetTop;
    const bottom = top + el.offsetHeight;
    if (top < listRef.scrollTop) {
      listRef.scrollTop = top;
    } else if (bottom > listRef.scrollTop + listRef.clientHeight) {
      listRef.scrollTop = bottom - listRef.clientHeight;
    }
  });

  // Highlight the part of the suggestion that matches what the user typed,
  // preferring an exact case-sensitive match before falling back to case-folded.
  function parts(item: string) {
    const q = props.query().trim();
    if (!q) return { before: item, match: "", after: "" };
    let i = item.indexOf(q);
    if (i < 0) i = item.toLowerCase().indexOf(q.toLowerCase());
    if (i < 0) return { before: item, match: "", after: "" };
    return {
      before: item.slice(0, i),
      match: item.slice(i, i + q.length),
      after: item.slice(i + q.length),
    };
  }

  return (
    <div
      class={`lg-suggest ${pointerMoved() ? "is-pointer" : ""}`}
      onPointerMove={onPointerMove}
    >
      <div
        ref={listRef}
        class="lg-suggest__list"
        id="lexilo-suggestions"
        role="listbox"
        aria-label={t().suggest.listAria}
      >
        <For each={props.items()}>
        {(item, i) => {
          const p = () => parts(item);
          return (
            <div
              id={`lexilo-suggestion-${i()}`}
              role="option"
              aria-selected={i() === props.active()}
              class={`lg-suggest__item ${i() === props.active() ? "is-active" : ""}`}
              // Keep the caret in the input: selecting on mousedown would blur it.
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => props.onSelect(item, i())}
              title={item}
            >
              <span class="lg-suggest__word">
                {p().before}
                {p().match ? <mark>{p().match}</mark> : null}
                {p().after ? <span class="lg-suggest__rest">{p().after}</span> : null}
              </span>
              <Show when={i() === props.active()}>
                <kbd class="lg-suggest__enter">↵</kbd>
              </Show>
            </div>
          );
        }}
        </For>
      </div>
      <div class="lg-suggest__foot" aria-hidden="true">
        <span><kbd>↑</kbd><kbd>↓</kbd><kbd>Alt+J/K</kbd> {t().suggest.select}</span>
        <span><kbd>Enter</kbd> {t().suggest.lookup}</span>
        <span><kbd>Esc</kbd> {t().suggest.close}</span>
      </div>
    </div>
  );
}
