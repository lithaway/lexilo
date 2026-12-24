import { createEffect, createSignal, onCleanup } from "solid-js";
import { t } from "./i18n";

export type ThemeMode = "light" | "dark" | "system";

const STORAGE_KEY = "lexilo-theme";
const INVERT_STORAGE_KEY = "lexilo-dark-invert";
const ORDER: ThemeMode[] = ["light", "dark", "system"];

function systemPrefersDark(): boolean {
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

const THEME_MODES: ThemeMode[] = ["light", "dark", "system"];

export function loadTheme(): ThemeMode {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw && (THEME_MODES as string[]).includes(raw)) return raw as ThemeMode;
  } catch {
    /* localStorage unavailable: fall through to system */
  }
  return "system";
}

function loadDarkInvert(): boolean {
  try {
    const raw = localStorage.getItem(INVERT_STORAGE_KEY);
    if (raw === "0" || raw === "false") return false;
  } catch {
    /* localStorage unavailable: default on */
  }
  return true;
}

export function createTheme() {
  const [mode, setMode] = createSignal<ThemeMode>(loadTheme());
  const [systemDark, setSystemDark] = createSignal(systemPrefersDark());
  const [darkInvert, setDarkInvert] = createSignal<boolean>(loadDarkInvert());

  const media = window.matchMedia("(prefers-color-scheme: dark)");
  const onMedia = (e: MediaQueryListEvent) => setSystemDark(e.matches);
  media.addEventListener("change", onMedia);
  onCleanup(() => media.removeEventListener("change", onMedia));

  const effective = (): "light" | "dark" => {
    const m = mode();
    return m === "system" ? (systemDark() ? "dark" : "light") : m;
  };

  createEffect(() => {
    const isDark = effective() === "dark";
    document.documentElement.classList.toggle("dark", isDark);
    document.documentElement.style.colorScheme = isDark ? "dark" : "light";
  });

  const next = () => {
    const i = ORDER.indexOf(mode());
    const m = ORDER[(i + 1) % ORDER.length];
    try {
      localStorage.setItem(STORAGE_KEY, m);
    } catch {
      /* ignore */
    }
    setMode(m);
  };

  const toggleDarkInvert = () => {
    setDarkInvert((prev) => {
      const nextVal = !prev;
      try {
        localStorage.setItem(INVERT_STORAGE_KEY, nextVal ? "1" : "0");
      } catch {
        /* ignore */
      }
      return nextVal;
    });
  };

  const label = () => t().theme[mode()];

  return { mode, effective, next, label, darkInvert, toggleDarkInvert };
}

export type Theme = ReturnType<typeof createTheme>;
