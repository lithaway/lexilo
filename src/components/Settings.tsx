import { createEffect, createSignal, onCleanup, onMount, Show } from "solid-js";
import {
  clearGlobalShortcut,
  getHotkey,
  isWayland,
  resetGlobalShortcut,
  setGlobalShortcut,
} from "../dictApi";
import type { Theme } from "../theme";
import { localeMode, setLocaleMode, t, type LocaleMode } from "../i18n";

const GEAR = (
  <svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true">
    <path d="M19.14 12.94c.04-.3.06-.61.06-.94 0-.32-.02-.64-.07-.94l2.03-1.58a.49.49 0 0 0 .12-.61l-1.92-3.32a.49.49 0 0 0-.59-.22l-2.39.96c-.5-.38-1.03-.7-1.62-.94l-.36-2.54a.49.49 0 0 0-.48-.41h-3.84a.49.49 0 0 0-.47.41l-.36 2.54c-.59.24-1.13.57-1.62.94l-2.39-.96a.49.49 0 0 0-.59.22L2.73 8.87c-.12.21-.08.47.12.61l2.03 1.58c-.05.3-.09.63-.09.94s.02.64.07.94l-2.03 1.58a.49.49 0 0 0-.12.61l1.92 3.32c.12.22.37.29.59.22l2.39-.96c.5.38 1.03.7 1.62.94l.36 2.54c.05.24.24.41.48.41h3.84c.24 0 .44-.17.47-.41l.36-2.54c.59-.24 1.13-.56 1.62-.94l2.39.96c.22.08.47 0 .59-.22l1.92-3.32c.12-.22.07-.47-.12-.61l-2.01-1.58zM12 15.6a3.6 3.6 0 1 1 0-7.2 3.6 3.6 0 0 1 0 7.2z" />
  </svg>
);

const CLEAR_ICON = (
  <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
    <path d="M6 6l12 12M18 6L6 18" />
  </svg>
);

const MODIFIER_CODES = new Set([
  "ControlLeft",
  "ControlRight",
  "ShiftLeft",
  "ShiftRight",
  "AltLeft",
  "AltRight",
  "MetaLeft",
  "MetaRight",
  "OSLeft",
  "OSRight",
]);

const ALLOWED_NAMED_CODES = new Set([
  "Space",
  "Comma",
  "Period",
  "Semicolon",
  "Quote",
  "BracketLeft",
  "BracketRight",
  "Backslash",
  "Slash",
  "Minus",
  "Equal",
  "Backquote",
  "Enter",
  "Tab",
  "Backspace",
  "Delete",
  "Home",
  "End",
  "PageUp",
  "PageDown",
  "Insert",
  "ArrowUp",
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
]);

// Map a browser KeyboardEvent to the string form accepted by the global-shortcut
// plugin using physical `e.code` (avoids broken Shift+punctuation like "!" and
// macOS Option+letter dead/Unicode chars).
function comboFromEvent(e: KeyboardEvent): string | null {
  if (MODIFIER_CODES.has(e.code)) return null;
  if (["Control", "Shift", "Alt", "Meta", "OS"].includes(e.key)) return null;
  if (e.code === "Escape" || e.code === "F1" || e.key === "Escape") return null;

  const mods: string[] = [];
  if (e.ctrlKey || e.metaKey) mods.push("CommandOrControl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (mods.length === 0) return null;

  const code = e.code;
  let main: string | null = null;
  if (/^Key[A-Z]$/.test(code) || /^Digit[0-9]$/.test(code)) {
    main = code;
  } else if (/^F([2-9]|1[0-2])$/.test(code)) {
    main = code;
  } else if (ALLOWED_NAMED_CODES.has(code)) {
    main = code;
  }
  if (!main) return null;

  return [...mods, main].join("+");
}

// Human-facing display of a raw plugin shortcut string.
function prettyShortcut(s: string): string {
  return s
    .replace(/CommandOrControl|CmdOrCtrl|Ctrl/gi, () =>
      /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl"
    )
    .replace(/Alt/gi, "Alt")
    .replace(/Shift/gi, "Shift")
    .replace(/\+(Key|Digit)/g, "+")
    .replace("+Space", "+Space");
}

export function Settings(props: {
  theme: Theme;
  dblClickLookup: () => boolean;
  onToggleDblClickLookup: () => void;
}) {
  const [open, setOpen] = createSignal(false);
  const [recording, setRecording] = createSignal(false);
  const [current, setCurrent] = createSignal("");
  const [wayland, setWayland] = createSignal(false);
  const [status, setStatus] = createSignal<
    { kind: "ok" | "err" | "info"; text: () => string } | null
  >(null);
  let root: HTMLDivElement | undefined;
  let gearRef: HTMLButtonElement | undefined;
  let dialogRef: HTMLDivElement | undefined;
  let recorderRef: HTMLButtonElement | undefined;

  createEffect(() => {
    if (!open()) return;
    setStatus(null);
    getHotkey()
      .then((h) => setCurrent(prettyShortcut(h)))
      .catch((e) => setStatus({ kind: "err", text: () => t().settings.statusLoadErr(e) }));
    isWayland().then(setWayland).catch(() => setWayland(false));
  });

  // Closing the popover must drop an in-progress recording; otherwise the
  // capture listener stays armed and the next modifier combo typed in the app
  // silently becomes the global hotkey.
  createEffect(() => {
    if (open()) return;
    setRecording(false);
    setStatus(null);
  });

  // Escape closes the popover instead of reaching the window handler (which
  // would clear the search or hide the window). While recording, the recorder's
  // own capture listener runs first and cancels the recording.
  createEffect(() => {
    if (!open()) return;
    requestAnimationFrame(() => recorderRef?.focus());
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || recording()) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setOpen(false);
        gearRef?.focus();
        return;
      }
      if (e.key === "Tab" && dialogRef) {
        const focusables = Array.from(
          dialogRef.querySelectorAll<HTMLElement>(
            'button:not(:disabled), [href], input:not(:disabled), [tabindex]:not([tabindex="-1"])'
          )
        );
        if (focusables.length === 0) return;
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        const active = document.activeElement;
        if (e.shiftKey && (active === first || !dialogRef.contains(active))) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && (active === last || !dialogRef.contains(active))) {
          e.preventDefault();
          first.focus();
        }
      }
    };
    document.addEventListener("keydown", onKeyDown, true);
    onCleanup(() => document.removeEventListener("keydown", onKeyDown, true));
  });

  function startRecord() {
    setRecording(true);
    setStatus({ kind: "info", text: () => t().settings.statusRecordHint });
  }

  function clearShortcut() {
    setRecording(false);
    clearGlobalShortcut()
      .then(() => {
        setCurrent("");
        setStatus({ kind: "ok", text: () => t().settings.statusCleared });
      })
      .catch((err) => {
        setStatus({ kind: "err", text: () => t().settings.statusClearErr(err) });
      });
  }

  function restoreDefault() {
    setRecording(false);
    resetGlobalShortcut()
      .then((applied) => {
        setCurrent(prettyShortcut(applied));
        setStatus({
          kind: "ok",
          text: () => t().settings.statusResetOk(prettyShortcut(applied)),
        });
      })
      .catch((err) => {
        setStatus({ kind: "err", text: () => t().settings.statusResetErr(err) });
      });
  }

  function onKeyDown(e: KeyboardEvent) {
    if (!recording()) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      setRecording(false);
      setStatus(null);
      return;
    }
    if (
      (e.code === "Backspace" ||
        e.code === "Delete" ||
        e.key === "Backspace" ||
        e.key === "Delete") &&
      !e.ctrlKey &&
      !e.metaKey &&
      !e.altKey &&
      !e.shiftKey
    ) {
      clearShortcut();
      return;
    }
    const combo = comboFromEvent(e);
    if (!combo) return;
    setGlobalShortcut(combo)
      .then((applied) => {
        setCurrent(prettyShortcut(applied));
        setRecording(false);
        setStatus({
          kind: "ok",
          text: () => t().settings.statusSetOk(prettyShortcut(applied)),
        });
      })
      .catch((err) => {
        setRecording(false);
        setStatus({ kind: "err", text: () => t().settings.statusSetErr(err) });
      });
  }

  function onDocPointerDown(e: PointerEvent) {
    if (open() && root && !root.contains(e.target as Node)) setOpen(false);
  }
  onMount(() => document.addEventListener("pointerdown", onDocPointerDown));
  onCleanup(() => document.removeEventListener("pointerdown", onDocPointerDown));

  // Capture the next key combo while recording, and make sure the listener is
  // removed when the popover closes.
  createEffect(() => {
    if (!recording()) return;
    document.addEventListener("keydown", onKeyDown, true);
    onCleanup(() => document.removeEventListener("keydown", onKeyDown, true));
  });

  return (
    <div class="lg-settings" ref={root}>
      <button
        type="button"
        class="lg-icon-btn"
        ref={gearRef}
        onClick={() => setOpen((v) => !v)}
        title={t().settings.title}
        aria-label={t().settings.title}
        aria-expanded={open()}
        aria-haspopup="dialog"
        aria-controls={open() ? "lexilo-settings" : undefined}
      >
        {GEAR}
      </button>

      <Show when={open()}>
        <div
          id="lexilo-settings"
          ref={dialogRef}
          class="lg-settings__pop lg-frost"
          role="dialog"
          aria-label={t().settings.title}
        >
          <div class="lg-settings__head">
            <div class="lg-settings__title">{t().settings.hotkeyTitle}</div>
            <button
              type="button"
              class="lg-settings__reset"
              onClick={restoreDefault}
              title={t().settings.resetTitle}
            >
              {t().settings.reset}
            </button>
          </div>
          <p class="lg-settings__desc">{t().settings.hotkeyDesc}</p>

          <div class="lg-settings__row">
            <span class="lg-settings__label">{t().settings.summonLabel}</span>
            <div class="lg-keyrec-wrap">
              <button
                ref={recorderRef}
                type="button"
                class={`lg-keyrec ${recording() ? "is-recording" : ""} ${!recording() && !current() ? "is-empty" : ""}`}
                onClick={startRecord}
                disabled={recording()}
                title={t().settings.recorderTitle}
              >
                {recording() ? t().settings.pressKeys : current() || t().settings.unbound}
              </button>
              <Show when={!recording() && current()}>
                <button
                  type="button"
                  class="lg-keyrec-clear"
                  onClick={clearShortcut}
                  title={t().settings.unbindTitle}
                  aria-label={t().settings.unbindTitle}
                >
                  {CLEAR_ICON}
                </button>
              </Show>
            </div>
          </div>

          <Show when={status()}>
            <p class={`lg-settings__status is-${status()!.kind}`}>{status()!.text()}</p>
          </Show>

          <Show when={wayland()}>
            <p class="lg-settings__hint">
              {t().settings.waylandPrefix}
              <code>lexilo --toggle</code>
              {t().settings.waylandSuffix}
            </p>
          </Show>

          <div class="lg-settings__divider" />

          <div class="lg-settings__title">{t().settings.readingTitle}</div>
          <div class="lg-settings__row lg-settings__row--toggle">
            <div class="lg-settings__col">
              <span class="lg-settings__label">{t().settings.darkInvertLabel}</span>
              <span class="lg-settings__sub">{t().settings.darkInvertSub}</span>
            </div>
            <button
              type="button"
              class={`lg-switch ${props.theme.darkInvert() ? "is-on" : ""}`}
              role="switch"
              aria-checked={props.theme.darkInvert()}
              aria-label={t().settings.darkInvertAria}
              onClick={props.theme.toggleDarkInvert}
            >
              <span class="lg-switch__thumb" />
            </button>
          </div>

          <div class="lg-settings__row lg-settings__row--toggle">
            <div class="lg-settings__col">
              <span class="lg-settings__label">{t().settings.dblClickLabel}</span>
              <span class="lg-settings__sub">{t().settings.dblClickSub}</span>
            </div>
            <button
              type="button"
              class={`lg-switch ${props.dblClickLookup() ? "is-on" : ""}`}
              role="switch"
              aria-checked={props.dblClickLookup()}
              aria-label={t().settings.dblClickAria}
              onClick={props.onToggleDblClickLookup}
            >
              <span class="lg-switch__thumb" />
            </button>
          </div>

          <div class="lg-settings__divider" />

          <div class="lg-settings__row">
            <span class="lg-settings__label">{t().settings.languageLabel}</span>
            <div
              class="lg-lang-seg"
              role="radiogroup"
              aria-label={t().settings.languageGroupAria}
            >
              {(
                [
                  {
                    value: "system",
                    label: () => t().settings.langAuto,
                    title: () => t().settings.langAutoTitle,
                    aria: () => t().settings.langAutoTitle,
                  },
                  { value: "en", label: () => "EN", title: () => "English", aria: () => "English" },
                  { value: "zh-CN", label: () => "中文", title: () => "简体中文", aria: () => "简体中文" },
                ] as const
              ).map((opt) => (
                <button
                  type="button"
                  role="radio"
                  aria-checked={localeMode() === opt.value}
                  aria-label={opt.aria()}
                  title={opt.title()}
                  class={`lg-lang-seg__item ${localeMode() === opt.value ? "is-active" : ""}`}
                  onClick={() => setLocaleMode(opt.value as LocaleMode)}
                >
                  {opt.label()}
                </button>
              ))}
            </div>
          </div>
        </div>
      </Show>
    </div>
  );
}
