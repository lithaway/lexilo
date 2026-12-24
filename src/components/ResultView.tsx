import { createEffect, createMemo, untrack } from "solid-js";
import { t } from "../i18n";

function buildThemeCss(dark: boolean, invert: boolean): string {
  const scrollbar =
    "::-webkit-scrollbar{width:8px;height:8px}" +
    "::-webkit-scrollbar-track{background:transparent}" +
    "::-webkit-scrollbar-thumb{border-radius:8px;border:2px solid transparent;background-clip:padding-box;background:" +
    (dark && !invert ? "rgba(234,236,244,0.22)" : "rgba(23,25,33,0.22)") +
    "}" +
    "::-webkit-scrollbar-thumb:hover{background:" +
    (dark && !invert ? "rgba(234,236,244,0.36)" : "rgba(23,25,33,0.36)") +
    "}";

  if (!dark) {
    return `:root{color-scheme:light}html,body{background:#fafafd !important;color:#171921}${scrollbar}`;
  }
  if (invert) {
    // Classic MDX dictionaries hardcode dark text (#222/#333) and light panels.
    // Inverting with 180deg hue rotation preserves accent hues while making
    // every element legible on a #17181f-toned dark ground; raster media is
    // double-inverted back to original colors.
    return (
      `:root{color-scheme:light}` +
      `html{min-height:100%;background:#e8e7e0 !important;filter:invert(0.91) hue-rotate(180deg)}` +
      `body{background:transparent !important;color:#14151a}` +
      `img,picture,video,canvas{filter:invert(1) hue-rotate(180deg)}` +
      scrollbar
    );
  }
  return (
    `:root{color-scheme:dark}` +
    `html,body{background:#17181f !important;color:#e9ebf2 !important}` +
    `a{color:#93a5ff !important}` +
    scrollbar
  );
}

// Routed inside the entry iframe: cross-entry links load a new word in the app;
// external links open in the system browser; audio links ask the parent to
// fetch the pronunciation clip and return it as a data: URI (custom-scheme
// media isn't reliably playable across webviews).
// Theme is applied via postMessage so toggling light/dark never rebuilds the
// iframe (which would reset scroll position).
const BRIDGE = `
function lexiloQ(href) {
  var qi = href.indexOf('?');
  if (qi < 0) return {};
  var q = href.slice(qi + 1).split('#')[0];
  var o = {};
  q.split('&').forEach(function (pair) {
    if (!pair) return;
    var eq = pair.indexOf('=');
    var rawK = eq >= 0 ? pair.slice(0, eq) : pair;
    var rawV = eq >= 0 ? pair.slice(eq + 1) : '';
    try {
      var k = decodeURIComponent(rawK.replace(/\\+/g, ' '));
      var v = decodeURIComponent(rawV.replace(/\\+/g, ' '));
      if (k) o[k] = v;
    } catch (err) {
      if (rawK) o[rawK] = rawV;
    }
  });
  return o;
}

// Unlock audio playback: browsers only allow media play() if the user has
// interacted with the page. Audio is triggered later (after fetching the clip),
// so we resume an AudioContext during the click while the user activation is
// still active.
function lexiloUnlockAudio() {
  try {
    var AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) return;
    if (!window.__lexiloAC) window.__lexiloAC = new AC();
    if (window.__lexiloAC.state === 'suspended') window.__lexiloAC.resume();
  } catch (err) {}
}

function lexiloPlay(data, mime) {
  lexiloUnlockAudio();
  try {
    if (window.__lexiloAudio) { try { window.__lexiloAudio.pause(); } catch (err) {} }
    var au = new Audio('data:' + (mime || 'audio/mpeg') + ';base64,' + data);
    window.__lexiloAudio = au;
    var p = au.play();
    if (p && p.catch) p.catch(function () {});
  } catch (err) {}
}

function lexiloTheme(dark, css) {
  var root = document.documentElement;
  root.classList.toggle('dark', !!dark);
  var id = 'lexilo-theme-style';
  var style = document.getElementById(id);
  if (!style) {
    style = document.createElement('style');
    style.id = id;
    (document.head || document.documentElement).appendChild(style);
  }
  if (typeof css === 'string') {
    style.textContent = css;
  }
}

function lexiloScrollAnchor(anchor) {
  if (!anchor) return;
  var target = document.getElementById(anchor);
  if (!target) {
    var byName = document.getElementsByName(anchor);
    if (byName && byName.length > 0) target = byName[0];
  }
  if (target && target.scrollIntoView) {
    target.scrollIntoView({ behavior: 'auto', block: 'start' });
  }
}

function lexiloCleanWord(raw) {
  if (!raw) return '';
  var s = String(raw).trim();
  if (!s || /[\\r\\n]/.test(s)) return '';
  s = s.replace(/^[\\s"'\`.,;:!?()\\[\\]{}<>«»„“”‘’—–·•…，。；：！？（）《》【】、]+|[\\s"'\`.,;:!?()\\[\\]{}<>«»„“”‘’—–·•…，。；：！？（）《》【】、]+$/g, '');
  if (!s || s.length > 60) return '';
  if (/^https?:\\/\\//i.test(s) || /^[\\d\\s.,:%+-]+$/.test(s)) return '';
  return s;
}

document.addEventListener('pointerdown', function () {
  window.parent.postMessage({ source: 'lexilo', type: 'pointerdown' }, '*');
}, true);

document.addEventListener('dblclick', function (e) {
  if (!window.__lexiloDblClick) return;
  var t = e.target;
  if (t && t.closest && t.closest('a, button, input, textarea, select, label, .audio_play_button')) return;
  var sel = window.getSelection ? window.getSelection() : null;
  var word = lexiloCleanWord(sel ? sel.toString() : '');
  if (word) {
    window.parent.postMessage({ source: 'lexilo', type: 'navigate', key: word }, '*');
  }
});

document.addEventListener('click', function (e) {
  if (e.defaultPrevented) return;
  var a = e.target && e.target.closest ? e.target.closest('a') : null;
  if (!a) return;
  var href = a.getAttribute('href') || '';

  if (href.charAt(0) === '#') {
    if (href.length > 1) {
      var rawFrag = href.slice(1);
      var frag = rawFrag;
      try { frag = decodeURIComponent(rawFrag); } catch (err) {}
      e.preventDefault();
      lexiloScrollAnchor(frag);
    }
    return;
  }

  if (href.indexOf('/service/entry?') >= 0) {
    var obj = lexiloQ(href);
    if (obj.key) {
      e.preventDefault();
      e.stopPropagation();
      var hi = href.indexOf('#');
      var anchor = '';
      if (hi >= 0) {
        try { anchor = decodeURIComponent(href.slice(hi + 1)); } catch (err) { anchor = href.slice(hi + 1); }
      }
      window.parent.postMessage({ source: 'lexilo', type: 'navigate', dict: obj.dict, key: obj.key, anchor: anchor }, '*');
    }
    return;
  }

  var isAudio = (a.className && String(a.className).indexOf('audio_play_button') >= 0) || href.indexOf('/service/sound?') >= 0 || /^sound:\\/\\//i.test(href);
  if (isAudio) {
    var rawUrl = a.getAttribute('data-href') || href;
    var obj = lexiloQ(rawUrl);
    var key = obj.key || rawUrl.replace(/^sound:\\/\\//i, '').split('#')[0];
    e.preventDefault();
    e.stopPropagation();
    if (!key || /^javascript:/i.test(key)) return;
    lexiloUnlockAudio();
    window.parent.postMessage({ source: 'lexilo', type: 'audio', dict: obj.dict || '', key: key }, '*');
    return;
  }

  if (href.indexOf('/service/') >= 0) {
    e.preventDefault();
    return;
  }

  if (/^https?:\\/\\//i.test(href)) {
    e.preventDefault();
    e.stopPropagation();
    window.parent.postMessage({ source: 'lexilo', type: 'external', url: href }, '*');
  }
});

// Support mouse back/forward side buttons inside the entry iframe.
window.addEventListener('mouseup', function (e) {
  if (e.button === 3) {
    e.preventDefault();
    window.parent.postMessage({ source: 'lexilo', type: 'key', key: 'back' }, '*');
  } else if (e.button === 4) {
    e.preventDefault();
    window.parent.postMessage({ source: 'lexilo', type: 'key', key: 'forward' }, '*');
  }
});

window.addEventListener('message', function (e) {
  var d = e.data;
  if (!d || d.source !== 'lexilo') return;
  if (d.type === 'audio' && d.data) {
    lexiloPlay(d.data, d.mime);
  } else if (d.type === 'theme') {
    lexiloTheme(d.dark, d.css);
  } else if (d.type === 'prefs') {
    if (typeof d.dblClickLookup === 'boolean') window.__lexiloDblClick = d.dblClickLookup;
  } else if (d.type === 'scrollAnchor' && d.anchor) {
    lexiloScrollAnchor(d.anchor);
  }
});

// Forward global hotkeys to the host app so they work even when focus is inside
// this sandboxed iframe.
window.addEventListener('keydown', function (e) {
  if (e.isComposing || e.keyCode === 229) return;
  var k = (e.key || '').toLowerCase();
  var mod = e.ctrlKey || e.metaKey;
  if (mod && k === 'q') {
    e.preventDefault(); e.stopPropagation();
    window.parent.postMessage({ source: 'lexilo', type: 'key', key: 'quit' }, '*');
  } else if (e.key === 'Escape') {
    e.preventDefault(); e.stopPropagation();
    window.parent.postMessage({ source: 'lexilo', type: 'key', key: 'close' }, '*');
  } else if (mod && (k === 'f' || k === 'l')) {
    e.preventDefault(); e.stopPropagation();
    window.parent.postMessage({ source: 'lexilo', type: 'key', key: 'focus' }, '*');
  } else if (mod && k === 'b') {
    e.preventDefault(); e.stopPropagation();
    window.parent.postMessage({ source: 'lexilo', type: 'key', key: 'sidebar' }, '*');
  } else if (e.altKey && !mod && !e.shiftKey && !(e.getModifierState && e.getModifierState('AltGraph'))) {
    var al = /^[a-z]$/i.test(e.key || '') ? e.key.toLowerCase() : '';
    var act = (e.key === 'ArrowLeft' || al === 'h' || (!al && e.code === 'KeyH')) ? 'tab:prev'
            : (e.key === 'ArrowRight' || al === 'l' || (!al && e.code === 'KeyL')) ? 'tab:next'
            : (e.key === 'ArrowUp' || al === 'k' || (!al && e.code === 'KeyK')) ? 'back'
            : (e.key === 'ArrowDown' || al === 'j' || (!al && e.code === 'KeyJ')) ? 'forward'
            : '';
    if (act) {
      e.preventDefault(); e.stopPropagation();
      window.parent.postMessage({ source: 'lexilo', type: 'key', key: act }, '*');
    }
  } else if (mod && /^[1-9]$/.test(k)) {
    e.preventDefault(); e.stopPropagation();
    window.parent.postMessage({ source: 'lexilo', type: 'key', key: 'tab:' + k }, '*');
  } else if (e.ctrlKey && !e.altKey && !e.metaKey && e.key === 'Tab') {
    e.preventDefault(); e.stopPropagation();
    window.parent.postMessage({ source: 'lexilo', type: 'key', key: e.shiftKey ? 'tab:prev' : 'tab:next' }, '*');
  }
});
`;

function injectBridge(
  doc: string,
  isDark: boolean,
  invert: boolean,
  dblClickLookup: boolean
): string {
  const themeCss = `<style id="lexilo-theme-style">${buildThemeCss(isDark, invert)}</style>`;
  const initFlags = `window.__lexiloDblClick=${dblClickLookup ? "true" : "false"};`;
  const inject = themeCss + `<script>${initFlags}${BRIDGE}</script>`;
  if (/<\/head>/i.test(doc)) return doc.replace(/<\/head>/i, () => `${inject}</head>`);
  if (/<\/body>/i.test(doc)) return doc.replace(/<\/body>/i, () => `${inject}</body>`);
  return `${doc}${inject}`;
}

export function ResultView(props: {
  html: () => string;
  isDark: () => boolean;
  darkInvert: () => boolean;
  dblClickLookup: () => boolean;
  anchor?: () => { id: string; seq: number } | null;
  windowRef?: (el: HTMLIFrameElement) => void;
}) {
  let frame: HTMLIFrameElement | undefined;

  // Read the current theme/prefs with `untrack` so toggling them pushes updates
  // via postMessage (preserving scroll position), while every newly loaded entry
  // starts with the latest state immediately (no light-flash in dark mode).
  const doc = createMemo(() =>
    injectBridge(
      props.html() ?? "",
      untrack(props.isDark),
      untrack(props.darkInvert),
      untrack(props.dblClickLookup)
    )
  );

  function syncTheme() {
    const win = frame?.contentWindow;
    if (win) {
      const dark = props.isDark();
      const invert = props.darkInvert();
      win.postMessage(
        {
          source: "lexilo",
          type: "theme",
          dark,
          css: buildThemeCss(dark, invert),
        },
        "*"
      );
    }
  }

  function syncPrefs() {
    const win = frame?.contentWindow;
    if (win) {
      win.postMessage(
        {
          source: "lexilo",
          type: "prefs",
          dblClickLookup: props.dblClickLookup(),
        },
        "*"
      );
    }
  }

  function syncAnchor() {
    const a = props.anchor?.();
    const win = frame?.contentWindow;
    if (win && a?.id) {
      win.postMessage(
        {
          source: "lexilo",
          type: "scrollAnchor",
          anchor: a.id,
        },
        "*"
      );
    }
  }

  function onFrameLoad() {
    syncTheme();
    syncPrefs();
    syncAnchor();
    if (frame && document.activeElement === frame) {
      frame.contentWindow?.focus();
    }
  }

  createEffect(() => {
    props.isDark();
    props.darkInvert();
    // Runs after DOM refs are attached; harmless no-op until `frame` exists.
    syncTheme();
  });

  createEffect(() => {
    props.dblClickLookup();
    syncPrefs();
  });

  createEffect(() => {
    props.anchor?.();
    syncAnchor();
  });

  return (
    <iframe
      ref={(el) => {
        frame = el;
        props.windowRef?.(el);
      }}
      class="lg-entry-frame"
      title={t().result.frameTitle}
      srcdoc={doc()}
      sandbox="allow-scripts"
      onLoad={onFrameLoad}
    />
  );
}
