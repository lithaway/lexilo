<div align="center">

<img src="src/assets/logo.svg" width="96" height="96" alt="Lexilo Logo" />

# Lexilo

**A modern offline MDict (`.mdx` / `.mdd`) dictionary reader built with Tauri 2, SolidJS, and Rust**

*Every ordinary book is read from page one. Only a dictionary is entered from the edge.*

[简体中文](README.md) · **English**

[![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-4658f0.svg)](LICENSE)
[![Tauri 2](https://img.shields.io/badge/Tauri-2-24c8db.svg)](https://v2.tauri.app/)
[![Rust](https://img.shields.io/badge/Rust-2024-e43717.svg)](https://www.rust-lang.org/)
[![SolidJS](https://img.shields.io/badge/SolidJS-1.9-4f88c6.svg)](https://www.solidjs.com/)

</div>

---

> [!NOTE]
> Lexilo provides the dictionary reader software only. It does not bundle or distribute any dictionary files—please use your own legally obtained `.mdx` / `.mdd` dictionaries.

## Screenshots

<p align="center">
  <img src="docs/screenshots/en-dark.png" alt="Lexilo dark mode lookup view" width="100%" />
</p>

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/screenshots/en-light.png" alt="Lexilo light mode" width="100%" />
      <br />
      <sub>Light frosted-glass theme and dictionary groups</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/screenshots/en-suggest.png" alt="Lexilo live suggestions" width="100%" />
      <br />
      <sub>Spotlight summon and live suggestions</sub>
    </td>
  </tr>
</table>

## Features

- **Fast Native MDict Engine**: Custom pure-Rust, MITNC-1.0-licensed, thread-safe (`Send + Sync`) MDict v1.2 / v2.0 parser ([`crates/mdx`](crates/mdx)) supporting `.mdx`, multi-volume `.mdd` (`.mdd` / `.1.mdd` / …), `@@@LINK=` redirects, compact stylesheet expansion, multiple encodings (UTF-8 / UTF-16LE / GBK / Big5), lock-free Unix `pread` positional I/O, and concurrent dictionary loading.
- **Case-Sensitive Lookup & Suggestions**: Preserves headwords that differ only by case (e.g. capitalized German nouns vs. lowercase verbs/adjectives), ranks exact-case matches first, and falls back gracefully when no exact match exists.
- **Dictionary Management & Groups**: Open individual `.mdx` files or recursively import folders, reorder by drag-and-drop or keyboard, toggle dictionaries on/off, undo removals, and organize custom **dictionary groups** (e.g. switching between English and German sets in one click).
- **Focused Reading Experience**:
  - Light / Dark / System themes, plus **Smart Dark Invert** to adapt light-theme classic dictionaries while keeping images in their original colors.
  - Inline sidecar and `.mdd`-embedded CSS stylesheets, `url(...)` rewriting inside `<style>`, audio pronunciation playback, and cross-entry `entry://word#anchor` navigation.
  - Optional **double-click lookup** inside entry content and forward/back lookup history.
- **Bilingual UI (English & 简体中文)**: Automatically follows the system language and supports live switching inside Settings, synced with the system tray menu.
- **Global Summon & System Tray**: Lives in the system tray (native SNI on Linux) with a configurable global shortcut that summons the window and looks up the clipboard word; Wayland compositors can bind `lexilo --toggle`.

## Installation

### Prebuilt Packages

Download Linux packages from [Releases](https://github.com/lithaway/lexilo/releases):

- **Arch Linux**: Download `.pkg.tar.zst` and install with:
  ```bash
  sudo pacman -U lexilo-*-x86_64.pkg.tar.zst
  ```
- **Debian / Ubuntu**: Download `.deb` and install with:
  ```bash
  sudo apt install ./lexilo_*_amd64.deb
  ```
- **Other Linux distros**: Download `.AppImage`, mark it executable, and run it directly.

> macOS and Windows are not currently maintained as prebuilt targets due to lack of test devices, though the codebase remains Tauri-based if you wish to build from source.

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl + Shift + Space` | Global summon & look up clipboard (customizable or unbindable in Settings) |
| `Enter` | Look up word / confirm highlighted suggestion |
| `↑` / `↓` / `Alt + J/K` | Move through suggestions (when popover is open) |
| `Esc` | Step back: close suggestions → clear search → hide to tray |
| `Ctrl + F` / `Ctrl + L` | Focus and select the search bar |
| `Ctrl + B` | Toggle the dictionary sidebar |
| `Alt + ↑/↓` / `Alt + K/J` (or mouse side buttons) | History back / forward (when suggestions are closed) |
| `Alt + ←/→` / `Alt + H/L` / `Ctrl + 1..9` / `Ctrl + Tab` | Switch matched dictionary tabs |
| `Ctrl + Q` | Quit the application |

### Wayland Global Hotkey

Wayland compositors (such as niri, Hyprland, and Sway) do not forward X11-style global grabs to apps. Bind this command in your window manager config instead:

```bash
lexilo --toggle
```

Single-instance forwarding shows the window and queries the clipboard when hidden, or hides it back to the tray when visible.

## Development & Build

### Prerequisites

- Node.js 24+ and `pnpm`
- Rust stable toolchain
- Linux build dependencies: `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libssl-dev`, `libxdo-dev`, `patchelf`

### Common Commands

```bash
# Install frontend dependencies
pnpm install --frozen-lockfile

# Start dev mode (Tauri + Vite hot reload)
pnpm tauri dev

# Run Rust unit tests (crates/mdx and backend)
cargo test --workspace

# Type-check and build the frontend
pnpm exec tsc --noEmit
pnpm build

# Package release installers
pnpm tauri build
```

CI checks and the Linux release workflow live in [`.github/workflows/`](.github/workflows/).

### Real-Dictionary Regression Tests

`crates/mdx` includes an ignored regression test suite that you can run against a local directory of `.mdx` files via `MDX_TEST_DICT_DIR`:

```bash
MDX_TEST_DICT_DIR=/path/to/dicts cargo test -p mdx --test real_dicts -- --ignored --nocapture
```

## Project Structure

```text
├── .github/workflows/   # GitHub Actions CI and Linux release workflow
├── crates/mdx/          # Pure-Rust thread-safe MDict (.mdx / .mdd) parser & HTML rewriter
├── docs/screenshots/    # Localized README screenshots
├── src-tauri/           # Tauri backend: DictManager, loopback HTTP server, config, tray & i18n
└── src/                 # SolidJS + TypeScript frontend & i18n
```

## License

[MIT + NO CLAUDE License (MITNC-1.0)](LICENSE) (`LicenseRef-MITNC-1.0`)
