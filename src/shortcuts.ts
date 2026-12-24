export const IS_MAC = /Mac|iPhone|iPad/.test(navigator.platform);
export const MOD_KEY = IS_MAC ? "⌘" : "Ctrl";

export type ShortcutAction =
  | { type: "quit" }
  | { type: "focus" }
  | { type: "sidebar" }
  | { type: "tab"; delta?: number; index?: number }
  | { type: "history"; dir: "back" | "forward" }
  | { type: "suggestion"; delta: number }
  | { type: "escape" };

export function isSafeExternalUrl(raw: string): boolean {
  try {
    const parsed = new URL(raw);
    return (
      parsed.protocol === "http:" ||
      parsed.protocol === "https:" ||
      parsed.protocol === "mailto:"
    );
  } catch {
    return false;
  }
}

export function matchAppShortcut(
  e: KeyboardEvent,
  opts: { hasDict: boolean; pickingCandidate: boolean; resultCount: number }
): ShortcutAction | null {
  if (e.isComposing || e.keyCode === 229 || e.defaultPrevented) return null;
  const k = e.key.toLowerCase();
  const mod = e.ctrlKey || e.metaKey;

  if (mod && k === "q") return { type: "quit" };
  if (mod && (k === "f" || k === "l")) return { type: "focus" };
  if (mod && k === "b" && opts.hasDict) return { type: "sidebar" };

  if (e.altKey && !mod && !e.shiftKey && !e.getModifierState?.("AltGraph")) {
    const al = /^[a-z]$/i.test(e.key) ? e.key.toLowerCase() : "";
    const isH = al === "h" || (!al && e.code === "KeyH");
    const isL = al === "l" || (!al && e.code === "KeyL");
    const isK = al === "k" || (!al && e.code === "KeyK");
    const isJ = al === "j" || (!al && e.code === "KeyJ");

    if (e.key === "ArrowLeft" || isH) return { type: "tab", delta: -1 };
    if (e.key === "ArrowRight" || isL) return { type: "tab", delta: 1 };
    if ((isJ || isK) && opts.pickingCandidate) {
      return { type: "suggestion", delta: isJ ? 1 : -1 };
    }
    if (e.key === "ArrowUp" || isK) return { type: "history", dir: "back" };
    if (e.key === "ArrowDown" || isJ) return { type: "history", dir: "forward" };
  }

  if (mod && /^[1-9]$/.test(k)) {
    const index = Number(k) - 1;
    if (index < opts.resultCount) return { type: "tab", index };
  }
  if (e.ctrlKey && !e.altKey && !e.metaKey && e.key === "Tab") {
    return { type: "tab", delta: e.shiftKey ? -1 : 1 };
  }
  if (e.key === "Escape") return { type: "escape" };
  return null;
}
