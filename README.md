<div align="center">

<img src="src/assets/logo.svg" width="96" height="96" alt="Lexilo Logo" />

# Lexilo

**一款基于 Tauri 2 + SolidJS + Rust 构建的现代离线 MDict（`.mdx` / `.mdd`）词典阅读器**

*普通书从第一页读到最后一页，只有词典从侧面一指直达。*

**简体中文** · [English](README.en.md)

[![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-4658f0.svg)](LICENSE)
[![Tauri 2](https://img.shields.io/badge/Tauri-2-24c8db.svg)](https://v2.tauri.app/)
[![Rust](https://img.shields.io/badge/Rust-2024-e43717.svg)](https://www.rust-lang.org/)
[![SolidJS](https://img.shields.io/badge/SolidJS-1.9-4f88c6.svg)](https://www.solidjs.com/)

</div>

---

> [!NOTE]
> 本项目仅提供词典阅读器软件，不附带、也不分发任何词典数据文件，请使用你合法获取的本地 `.mdx` / `.mdd` 词典。

## 界面预览

<p align="center">
  <img src="docs/screenshots/dark.png" alt="Lexilo 深色模式查词界面" width="100%" />
</p>

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/screenshots/light.png" alt="Lexilo 浅色模式" width="100%" />
      <br />
      <sub>浅色毛玻璃主题与词典分组</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/screenshots/suggest.png" alt="Lexilo 候选词联想" width="100%" />
      <br />
      <sub>全局呼出与实时候选联想</sub>
    </td>
  </tr>
</table>

## 特性

- **原生高速 MDict 引擎**：自研纯 Rust、MITNC-1.0 协议、线程安全（`Send + Sync`）的 MDict v1.2 / v2.0 解析库（[`crates/mdx`](crates/mdx)），支持 `.mdx`、多卷 `.mdd`（`.mdd` / `.1.mdd` / …）、`@@@LINK=` 重定向、紧凑样式表展开、多编码（UTF-8 / UTF-16LE / GBK / Big5）、Unix `pread` 无锁定位 I/O 与多词典并发加载。
- **大小写敏感的查词与候选联想**：保留仅大小写不同的词条（适配德语名词大写、动词/形容词小写等场景），精确大小写优先排序并在无精确匹配时自动回退。
- **词典管理与分组**：支持单文件或整文件夹递归导入 `.mdx`、拖拽 / 键盘排序、启用开关、撤销移除，以及自定义**词典分组**（如按语种一键切换英语、德语词典）。
- **沉浸式阅读体验**：
  - 支持浅色 / 深色 / 跟随系统主题，以及**深色智能反色**（自动适配白底黑字的经典词典并保持图片原色）。
  - 支持同目录与 `.mdd` 内嵌 CSS 样式表、`<style>` 内 `url(...)` 资源重写、音频发音播放、跨词条 `entry://word#anchor` 锚点跳转。
  - 支持**双击词条正文取词跳转**（可在设置中开关）与查词历史前进 / 后退。
- **中英双语界面**：自动跟随系统语言，支持在设置中实时切换并同步系统托盘菜单。
- **全局呼出与系统托盘**：后台驻留托盘（Linux 使用原生 SNI 协议），支持全局快捷键呼出并自动查询剪贴板单词；Wayland 桌面环境支持通过窗口管理器绑定 `lexilo --toggle`。

## 安装

### 预编译安装包

前往 [Releases](https://github.com/lithaway/lexilo/releases) 下载对应 Linux 发行版的安装包：

- **Arch Linux**：下载 `.pkg.tar.zst` 后执行：
  ```bash
  sudo pacman -U lexilo-*-x86_64.pkg.tar.zst
  ```
- **Debian / Ubuntu**：下载 `.deb` 后执行：
  ```bash
  sudo apt install ./lexilo_*_amd64.deb
  ```
- **其他 Linux 发行版**：下载 `.AppImage`，赋予可执行权限后直接运行。

> 因缺少测试设备，暂不维护 macOS 与 Windows 的预编译发布包；如需在对应平台使用可自行从源码构建。

## 快捷键

| 快捷键 | 功能 |
| --- | --- |
| `Ctrl + Shift + Space` | 全局呼出并查剪贴板（可在设置中自定义或取消绑定） |
| `Enter` | 查词 / 确认当前高亮候选词 |
| `↑` / `↓` / `Alt + J/K` | 切换候选词（候选框展开时） |
| `Esc` | 逐级返回：关闭候选框 → 清空搜索 → 隐藏到托盘 |
| `Ctrl + F` / `Ctrl + L` | 聚焦并全选搜索框 |
| `Ctrl + B` | 展开 / 收起左侧词典边栏 |
| `Alt + ↑/↓` / `Alt + K/J`（或鼠标侧键） | 查词历史后退 / 前进（候选框收起时） |
| `Alt + ←/→` / `Alt + H/L` / `Ctrl + 1..9` / `Ctrl + Tab` | 切换命中词典标签页 |
| `Ctrl + Q` | 完全退出应用 |

### Wayland 全局热键

在 Wayland 会话（如 niri、Hyprland、Sway）下，应用无法注册 X11 风格的全局热键。推荐在窗口管理器配置中直接绑定：

```bash
lexilo --toggle
```

单实例机制会在主窗口隐藏时将其唤起并自动查询剪贴板，在主窗口可见时将其隐藏到托盘。

## 开发与构建

### 环境要求

- Node.js 24+ 与 `pnpm`
- Rust stable 工具链
- Linux 构建依赖：`libwebkit2gtk-4.1-dev`、`libgtk-3-dev`、`libayatana-appindicator3-dev`、`librsvg2-dev`、`libssl-dev`、`libxdo-dev`、`patchelf`

### 常用命令

```bash
# 安装前端依赖
pnpm install --frozen-lockfile

# 启动开发模式（Tauri + Vite 热重载）
pnpm tauri dev

# 运行 Rust 单元测试（含 crates/mdx 与后端逻辑）
cargo test --workspace

# 前端类型检查与构建
pnpm exec tsc --noEmit
pnpm build

# 打包发布
pnpm tauri build
```

CI 检查与 Linux 发布流水线位于 [`.github/workflows/`](.github/workflows/)。

### 真实词典回归测试

`crates/mdx` 内置了一个默认忽略的真实词典回归测试，可通过 `MDX_TEST_DICT_DIR` 指定本地词典目录运行：

```bash
MDX_TEST_DICT_DIR=/path/to/dicts cargo test -p mdx --test real_dicts -- --ignored --nocapture
```

## 项目结构

```text
├── .github/workflows/   # GitHub Actions CI 与 Linux 发布流水线
├── crates/mdx/          # 纯 Rust 线程安全 MDict (.mdx / .mdd) 解析与 HTML 重写库
├── docs/screenshots/    # README 双语展示截图
├── src-tauri/           # Tauri 后端：并发 DictManager、本地资源 HTTP 服务、配置、托盘与国际化
└── src/                 # SolidJS + TypeScript 前端界面与国际化
```

## License

[MIT + NO CLAUDE License (MITNC-1.0)](LICENSE)（`LicenseRef-MITNC-1.0`）
