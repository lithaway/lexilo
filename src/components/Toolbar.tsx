import { Show } from "solid-js";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { Theme } from "../theme";
import { t } from "../i18n";
import { Settings } from "./Settings";

const SUN = (
  <svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true">
    <path d="M12 17a5 5 0 1 0 0-10 5 5 0 0 0 0 10zm0 2a7 7 0 1 1 0-14 7 7 0 0 1 0 14zm0-17h.01v2H12V2zm0 18h.01v2H12v-2zM2 12h2v1H2v-1zm18 0h2v1h-2v-1zM4.93 3.52l1.41 1.41-.71.71-1.41-1.41.71-.71zm13.44 13.44 1.41 1.41-.71.71-1.41-1.41.71-.71zM3.52 19.07l1.41-1.41.71.71-1.41 1.41-.71-.71zM17.07 5.64l1.41-1.41.71.71-1.41 1.41-.71-.71z" />
  </svg>
);

const MOON = (
  <svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true">
    <path d="M21 12.79A9 9 0 1 1 11.21 3a7 7 0 0 0 9.79 9.79z" />
  </svg>
);

const MONITOR = (
  <svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true">
    <path d="M21 3H3a1 1 0 0 0-1 1v12a1 1 0 0 0 1 1h7v2H8v2h8v-2h-2v-2h7a1 1 0 0 0 1-1V4a1 1 0 0 0-1-1zm-1 12H4V5h16v10z" />
  </svg>
);

const SIDEBAR = (
  <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
    <rect x="3" y="4.5" width="18" height="15" rx="3.5" />
    <path d="M9.5 4.5v15" />
    <path d="M3 8h6.5M3 16h6.5" opacity="0.55" />
  </svg>
);

const X_GLYPH = (
  <svg viewBox="0 0 8 8" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true">
    <path d="M1.5 1.5l5 5M6.5 1.5l-5 5" />
  </svg>
);

const MIN_GLYPH = (
  <svg viewBox="0 0 8 8" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true">
    <path d="M1.2 4h5.6" />
  </svg>
);

const ZOOM_GLYPH = (
  <svg viewBox="0 0 8 8" fill="currentColor" aria-hidden="true">
    <path d="M1 1h2.6L1 3.6V1zm6 6H4.4L7 4.4V7z" />
  </svg>
);

const BACK_GLYPH = (
  <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="m15 18-6-6 6-6" />
  </svg>
);

const FWD_GLYPH = (
  <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="m9 18 6-6-6-6" />
  </svg>
);

let appWindow: ReturnType<typeof getCurrentWindow> | undefined;

export function Toolbar(props: {
  dictCount: number;
  selectedCount: number;
  activeGroupName?: string | null;
  sidebarOpen: boolean;
  /** True while the summoned stage hides the workspace; the toggle then reveals it. */
  spotlight: boolean;
  canBack: boolean;
  canForward: boolean;
  onBack: () => void;
  onForward: () => void;
  onToggleSidebar: () => void;
  onCloseToTray: () => void;
  theme: Theme;
  dblClickLookup: () => boolean;
  onToggleDblClickLookup: () => void;
}) {
  const themeIcon = () =>
    props.theme.mode() === "dark" ? MOON : props.theme.mode() === "light" ? SUN : MONITOR;

  const sidebarAction = () =>
    props.spotlight
      ? t().toolbar.showSidebar
      : props.sidebarOpen
        ? t().toolbar.collapseSidebar
        : t().toolbar.expandSidebar;

  return (
    <header class="lg-titlebar lg-liquid" data-tauri-drag-region>
      <Show when={props.dictCount > 0}>
        <button
          type="button"
          class="lg-icon-btn"
          onClick={props.onToggleSidebar}
          title={sidebarAction()}
          aria-label={sidebarAction()}
          aria-pressed={props.sidebarOpen && !props.spotlight}
        >
          {SIDEBAR}
        </button>
      </Show>

      <Show when={!props.spotlight && (props.canBack || props.canForward)}>
        <div class="lg-history-nav" role="group" aria-label={t().toolbar.historyNav}>
          <button
            type="button"
            class="lg-icon-btn lg-icon-btn--sm"
            disabled={!props.canBack}
            onClick={props.onBack}
            title={t().toolbar.prevWordTitle}
            aria-label={t().toolbar.prevWord}
          >
            {BACK_GLYPH}
          </button>
          <button
            type="button"
            class="lg-icon-btn lg-icon-btn--sm"
            disabled={!props.canForward}
            onClick={props.onForward}
            title={t().toolbar.nextWordTitle}
            aria-label={t().toolbar.nextWord}
          >
            {FWD_GLYPH}
          </button>
        </div>
      </Show>

      <div class="lg-brand" data-tauri-drag-region>
        <span class="lg-brand__orb" aria-hidden="true">
          <svg viewBox="0 0 24 24" width="16" height="16">
            <path d="M5.4 2v20C4 22 3 20.9 3 19.2V4.8C3 3.1 4 2 5.4 2Z" fill="var(--brand-l)" />
            <path
              d="M6.8 2h3.8v11a2.6 2.6 0 0 0 2.6 2.6H21v3.6a2.8 2.8 0 0 1-2.8 2.8H6.8V2Z"
              fill="var(--brand-l)"
            />
            <path
              d="M12.1 2h3v4.8a2.6 2.6 0 0 0 2.6 2.6H21v4.7h-7.8a1.1 1.1 0 0 1-1.1-1.1V2Z"
              fill="var(--brand-mid)"
            />
            <path
              d="M16.6 2h1.6A2.8 2.8 0 0 1 21 4.8v3.1h-3.3a1.1 1.1 0 0 1-1.1-1.1V2Z"
              fill="var(--brand-top)"
            />
          </svg>
        </span>
        <h1 class="lg-brand__name" aria-label="Lexilo" data-tauri-drag-region>
          <svg
            class="lg-brand__wordmark"
            viewBox="0 5 71 22"
            fill="currentColor"
            aria-hidden="true"
          >
            <path d="M 6.29 21.45 L 6.29 10.56 C 6.29 9.58 6.29 8.76 6.45 8.27 C 6.56 7.94 7.93 7.8 8.26 7.8 C 8.37 7.64 8.37 7.06 8.26 6.9 C 7.16 6.98 5.82 7.06 4.73 7.06 C 3.64 7.06 2.27 6.98 1.18 6.9 C 1.07 7.06 1.07 7.64 1.18 7.8 C 1.5 7.8 2.87 7.94 2.98 8.27 C 3.14 8.76 3.17 9.58 3.17 10.56 L 3.17 21.45 C 3.17 22.43 3.14 23.25 2.98 23.74 C 2.87 24.07 1.5 24.18 1.18 24.18 C 1.07 24.34 1.07 24.92 1.18 25.08 C 1.89 25.08 3.14 25.03 4.76 25.03 C 8.42 25.03 12.28 25.08 14.14 25.08 C 14.33 23.88 15.09 21.94 15.61 20.46 C 15.53 20.38 15.12 20.3 14.85 20.3 C 14.66 20.3 14.49 20.35 14.46 20.46 C 14.03 21.8 13.51 22.62 12.88 23.14 C 12.17 23.71 11.05 23.91 10.01 23.91 L 8.31 23.91 C 7.38 23.91 6.73 23.85 6.45 23.52 C 6.26 23.2 6.29 21.72 6.29 21.45 Z M 19.17 17.26 C 19.14 16.8 19.72 13.95 21.68 13.95 C 23.13 13.95 23.65 15.65 23.65 16.61 C 23.65 16.93 23.49 17.15 23.16 17.15 C 22.7 17.21 19.41 17.26 19.17 17.26 Z M 19.06 18.3 C 20.24 18.27 24.45 18.16 25.81 18.05 C 26.28 18.03 26.5 17.54 26.5 16.82 C 26.5 15.48 25.51 12.91 22.07 12.91 C 19.28 12.91 16.32 15.98 16.32 19.53 C 16.32 22.92 18.81 25.22 21.96 25.22 C 24.31 25.22 25.92 23.52 26.41 22.76 C 26.47 22.65 26.55 22.4 26.55 22.24 C 26.55 22.05 26.39 21.83 26.28 21.8 C 25.81 22.32 24.75 23.2 23.22 23.2 C 21.41 23.2 19 21.96 19.06 18.3 Z M 30.87 13.24 C 29.81 13.24 28.63 13.16 27.65 13.05 C 27.54 13.21 27.54 13.84 27.65 13.95 C 28.03 13.95 29.07 14.14 29.51 14.72 C 30.24 15.65 32.05 18.38 32.87 19.48 C 32.13 20.27 30.49 22.54 29.81 23.2 C 29.15 23.93 28.06 24.15 27.37 24.21 C 27.26 24.37 27.26 24.95 27.35 25.11 C 28.08 25.05 29.26 24.95 30.35 24.95 C 31.42 24.95 32.16 25.03 33.09 25.11 C 33.2 24.95 33.2 24.26 33.09 24.21 C 32.65 24.18 31.36 24.12 31.36 23.52 C 31.36 23.41 31.42 23.25 31.56 23.06 C 32.16 22.16 33.01 21.17 33.58 20.46 C 33.96 21.01 35.63 23.36 35.63 23.36 C 35.69 23.47 35.79 23.58 35.79 23.63 C 35.79 24.02 34.92 24.21 34.56 24.21 C 34.45 24.29 34.43 24.95 34.54 25.11 C 35.47 25.05 36.64 24.95 37.79 24.95 C 38.83 24.95 39.95 25 40.99 25.11 C 41.1 24.97 41.1 24.32 40.99 24.21 C 40.5 24.21 39.57 24.02 39.02 23.25 C 38.28 22.32 36.31 19.5 35.44 18.36 C 36.23 17.43 37.38 15.92 38.36 14.72 C 38.91 14.09 40.03 13.95 40.55 13.95 C 40.66 13.84 40.63 13.19 40.58 13.05 C 40.17 13.11 38.88 13.24 37.82 13.24 C 36.72 13.24 35.99 13.13 35 13.05 C 34.89 13.21 34.92 13.87 35.03 13.95 C 35.22 13.95 36.75 14.01 36.75 14.61 C 36.75 14.99 35.49 16.41 34.73 17.4 L 32.95 14.86 C 32.84 14.72 32.76 14.58 32.76 14.5 C 32.76 14.06 33.58 13.95 33.96 13.95 C 34.1 13.79 34.07 13.16 33.99 13.05 C 33.33 13.11 32.02 13.24 30.87 13.24 Z M 46.6 16.33 L 46.6 15.02 C 46.6 14.69 46.76 13.54 46.81 13.32 C 46.81 13.21 46.6 12.89 46.43 12.86 C 45.37 13.41 43.56 14.01 41.81 14.17 C 41.7 14.23 41.76 14.88 41.81 14.94 C 42 14.94 43.34 15.02 43.56 15.46 C 43.75 15.84 43.75 16.96 43.75 17.29 L 43.75 21.45 C 43.75 22.43 43.75 23.25 43.56 23.74 C 43.45 24.07 42.17 24.21 41.84 24.21 C 41.73 24.37 41.73 24.95 41.84 25.11 C 42.93 25.03 44.03 24.95 45.15 24.95 C 46.24 24.95 47.31 25.03 48.4 25.11 C 48.51 24.95 48.51 24.37 48.4 24.21 C 48.07 24.21 46.87 24.07 46.76 23.74 C 46.6 23.25 46.6 22.37 46.6 21.45 Z M 51.16 9.74 L 51.16 21.45 C 51.16 22.43 51.14 23.25 50.97 23.74 C 50.86 24.07 49.58 24.21 49.25 24.21 C 49.14 24.37 49.14 24.95 49.25 25.11 C 50.34 25.03 51.44 24.95 52.56 24.95 C 53.65 24.95 54.8 25.03 55.89 25.11 C 56 24.95 56 24.37 55.89 24.21 C 55.57 24.21 54.28 24.07 54.17 23.74 C 54.01 23.25 54.01 22.43 54.01 21.45 L 54.01 9.03 C 54.01 7.72 54.28 6.46 54.28 6.46 C 54.28 6.3 54.09 6.02 53.92 6.02 C 53.32 6.3 51.57 6.87 49.36 7.09 C 49.25 7.14 49.28 7.88 49.33 7.88 C 49.88 7.88 50.84 8.02 51 8.38 C 51.16 8.76 51.16 9.3 51.16 9.74 Z M 62.81 13.9 C 65.03 13.9 66.12 16.99 66.12 19.53 C 66.12 21.66 65.57 24.15 63.41 24.15 C 61.17 24.15 60.13 21.09 60.13 18.57 C 60.13 16.39 60.65 13.9 62.81 13.9 Z M 63.09 12.89 C 59.64 12.89 57.02 15.62 57.02 19.12 C 57.02 22.57 59.42 25.19 63.14 25.19 C 66.59 25.19 69.24 22.4 69.24 18.9 C 69.24 15.46 66.78 12.89 63.09 12.89 Z" />
            <path
              fill="var(--lg-accent)"
              d="M 43.26 8.48 C 43.26 9.41 44 10.12 44.93 10.12 C 45.86 10.12 46.62 9.41 46.62 8.48 C 46.62 7.55 45.86 6.79 44.93 6.79 C 44 6.79 43.26 7.55 43.26 8.48 Z"
            />
          </svg>
        </h1>
      </div>

      <span class="lg-titlebar__spacer" data-tauri-drag-region />

      <Show when={props.dictCount > 0}>
        <span class="lg-count-pill" data-tauri-drag-region>
          {props.activeGroupName ? `${props.activeGroupName} · ` : ""}
          {t().toolbar.dictCount(props.selectedCount, props.dictCount)}
        </span>
      </Show>

      <button
        type="button"
        class="lg-icon-btn"
        onClick={props.theme.next}
        aria-label={t().toolbar.appearance(props.theme.label())}
        title={t().toolbar.appearance(props.theme.label())}
      >
        {themeIcon()}
      </button>

      <Settings
        theme={props.theme}
        dblClickLookup={props.dblClickLookup}
        onToggleDblClickLookup={props.onToggleDblClickLookup}
      />

      <div class="lg-tlights">
        <button
          type="button"
          class="lg-tl lg-tl--min"
          onClick={() => (appWindow ??= getCurrentWindow()).minimize()}
          title={t().toolbar.minimize}
          aria-label={t().toolbar.minimizeAria}
        >
          {MIN_GLYPH}
        </button>
        <button
          type="button"
          class="lg-tl lg-tl--zoom"
          onClick={() => (appWindow ??= getCurrentWindow()).toggleMaximize()}
          title={t().toolbar.maximize}
          aria-label={t().toolbar.maximizeAria}
        >
          {ZOOM_GLYPH}
        </button>
        <button
          type="button"
          class="lg-tl lg-tl--close"
          onClick={props.onCloseToTray}
          title={t().toolbar.close}
          aria-label={t().toolbar.closeAria}
        >
          {X_GLYPH}
        </button>
      </div>
    </header>
  );
}
