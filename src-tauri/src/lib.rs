mod config;
mod dict;
mod http_server;
mod i18n;
mod query;

use std::sync::Arc;

use tauri::{Emitter, Manager, WindowEvent};

#[cfg(not(target_os = "linux"))]
use tauri::menu::{Menu, MenuItem};
#[cfg(not(target_os = "linux"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use config::ConfigState;
use dict::DictState;
use dict::mdict::DictManager;
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

#[cfg(target_os = "windows")]
use window_vibrancy::apply_acrylic;
#[cfg(target_os = "macos")]
use window_vibrancy::{NSVisualEffectMaterial, NSVisualEffectState, apply_vibrancy};

/// Create the system tray icon and let the app keep running in the background.
#[cfg(not(target_os = "linux"))]
fn build_tray_menu(app: &tauri::AppHandle, locale: i18n::Locale) -> tauri::Result<Menu<tauri::Wry>> {
    let show = MenuItem::with_id(app, "show", locale.tray_show(), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", locale.tray_quit(), true, None::<&str>)?;
    Menu::with_items(app, &[&show, &quit])
}

#[cfg(not(target_os = "linux"))]
fn setup_tray(app: &tauri::App, locale: i18n::Locale) -> tauri::Result<()> {
    let menu = build_tray_menu(app.handle(), locale)?;

    let mut builder = TrayIconBuilder::with_id("lexilo-tray")
        .tooltip("Lexilo")
        .menu(&menu)
        // Left click summons the window (handled below); right click opens the menu.
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn update_tray_locale(app: &tauri::AppHandle, locale: i18n::Locale) {
    if let Some(tray) = app.tray_by_id("lexilo-tray")
        && let Ok(menu) = build_tray_menu(app, locale)
    {
        let _ = tray.set_menu(Some(menu));
    }
}

/// StatusNotifierItem tray implemented directly over DBus via `ksni`.
///
/// Tauri's Linux tray backend (libappindicator) hands clicks to the desktop
/// shell and never reports them to the app, so left-click toggling is wired up
/// here through the SNI `Activate` method instead.
#[cfg(target_os = "linux")]
struct KsniTray {
    app: tauri::AppHandle,
    icon: ksni::Icon,
    locale: i18n::Locale,
}

#[cfg(target_os = "linux")]
struct TrayHandleState(Option<ksni::blocking::Handle<KsniTray>>);

#[cfg(target_os = "linux")]
impl ksni::Tray for KsniTray {
    fn id(&self) -> String {
        "lexilo".into()
    }

    fn title(&self) -> String {
        "Lexilo".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            icon_name: String::new(),
            icon_pixmap: vec![self.icon.clone()],
            title: "Lexilo".into(),
            description: self.locale.tray_description().into(),
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        toggle_main_window(&self.app);
    }

    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        show_window(&self.app);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem {
                label: self.locale.tray_show().into(),
                activate: Box::new(|tray: &mut KsniTray| show_window(&tray.app)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: self.locale.tray_quit().into(),
                activate: Box::new(|tray: &mut KsniTray| tray.app.exit(0)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Spawn the SNI tray service in the background (Linux only).
#[cfg(target_os = "linux")]
fn setup_tray(app: &tauri::App, locale: i18n::Locale) -> tauri::Result<()> {
    use ksni::blocking::TrayMethods;

    let icon = app
        .default_window_icon()
        .map(|icon| ksni::Icon {
            width: icon.width() as i32,
            height: icon.height() as i32,
            data: rgba_to_argb32(icon.rgba()),
        })
        .unwrap_or(ksni::Icon {
            width: 0,
            height: 0,
            data: Vec::new(),
        });

    let handle = match (KsniTray {
        app: app.handle().clone(),
        icon,
        locale,
    })
    .spawn()
    {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("failed to spawn SNI tray: {e}");
            None
        }
    };
    app.manage(TrayHandleState(handle));
    Ok(())
}

#[cfg(target_os = "linux")]
fn update_tray_locale(app: &tauri::AppHandle, locale: i18n::Locale) {
    if let Some(state) = app.try_state::<TrayHandleState>()
        && let Some(handle) = state.0.clone()
    {
        tauri::async_runtime::spawn_blocking(move || {
            handle.update(|tray| tray.locale = locale);
        });
    }
}

/// Convert RGBA8 pixel data to ARGB32 in network byte order (SNI pixmap format).
#[cfg(target_os = "linux")]
fn rgba_to_argb32(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|px| [px[3], px[0], px[1], px[2]])
        .collect()
}

fn trim_dict_caches(app: &tauri::AppHandle) {
    if let Some(state) = app.try_state::<DictState>() {
        let mgr = Arc::clone(&state.0);
        tauri::async_runtime::spawn_blocking(move || mgr.trim_caches());
    }
}

fn show_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Summoned by the global hotkey: bring the window to the foreground (it may be
/// hidden in the tray) and ask the frontend to focus the search box, prefilling
/// the clipboard text so the user can look it up immediately.
///
/// The shortcut is a "signal to open and query", so we read the clipboard here
/// (while the webview isn't necessarily focused) and forward it as an event.
const SUMMON_EVENT: &str = "lexilo:summon";

/// Sanitize clipboard text before using it as a summon query: skip multi-line
/// snippets, overly long text, and URLs/paths; trim surrounding punctuation.
fn clean_clipboard_word(raw: &str) -> Option<String> {
    const MAX_LEN: usize = 80;
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(['\n', '\r']) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
    {
        return None;
    }
    let cleaned = trimmed.trim_matches(|c: char| {
        matches!(
            c,
            '"' | '\''
                | '`'
                | ','
                | '.'
                | ';'
                | ':'
                | '!'
                | '?'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '“'
                | '”'
                | '‘'
                | '’'
                | '，'
                | '。'
                | '；'
                | '：'
                | '！'
                | '？'
                | '（'
                | '）'
                | '《'
                | '》'
        )
    });
    let cleaned = cleaned.trim();
    if cleaned.is_empty() || cleaned.chars().count() > MAX_LEN {
        return None;
    }
    Some(cleaned.to_string())
}

fn read_clipboard_word(app: &tauri::AppHandle) -> Option<String> {
    app.clipboard()
        .read_text()
        .ok()
        .and_then(|raw| clean_clipboard_word(&raw))
}

fn handle_global_shortcut(app: &tauri::AppHandle, word: Option<String>) {
    show_window(app);
    let _ = app.emit(SUMMON_EVENT, word);
}

fn bind_shortcut_handler(app: &tauri::AppHandle, shortcut: &str) -> Result<(), String> {
    let gs = app.global_shortcut();
    gs.on_shortcut(shortcut, |app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            let word = read_clipboard_word(app);
            handle_global_shortcut(app, word);
        }
    })
    .map_err(|e| {
        let locale = app
            .try_state::<i18n::LocaleState>()
            .map(|s| s.get())
            .unwrap_or_else(i18n::Locale::detect_system);
        locale.err_register_hotkey(shortcut, e)
    })
}

/// Register the global summon shortcut (replacing any current one) and wire its
/// handler. An empty string unregisters all shortcuts and leaves the summon
/// hotkey unbound. If binding a non-empty shortcut fails, roll back to
/// `previous` so the user is never left without a working hotkey.
fn register_shortcut(
    app: &tauri::AppHandle,
    shortcut: &str,
    previous: Option<&str>,
) -> Result<(), String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    if shortcut.is_empty() {
        return Ok(());
    }

    match bind_shortcut_handler(app, shortcut) {
        Ok(()) => Ok(()),
        Err(err) => {
            if let Some(prev) = previous.filter(|p| !p.is_empty() && *p != shortcut) {
                let _ = bind_shortcut_handler(app, prev);
            }
            Err(err)
        }
    }
}

/// Rebind the global summon hotkey and persist the choice. An empty string
/// unregisters all shortcuts and persists the hotkey as explicitly unbound.
/// Returns the shortcut that took effect (so a frontend conflicts-check can
/// confirm the same value).
#[tauri::command]
fn set_global_shortcut(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigState>,
    shortcut: String,
) -> Result<String, String> {
    let trim = shortcut.trim().to_string();
    let previous = config.get_hotkey();
    register_shortcut(&app, &trim, Some(&previous))?;
    config.set_hotkey(&app, trim.clone())?;
    Ok(trim)
}

/// Restore the default global summon hotkey.
#[tauri::command]
fn reset_global_shortcut(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigState>,
) -> Result<String, String> {
    set_global_shortcut(app, config, config::DEFAULT_HOTKEY.to_string())
}

/// Left-clicking the tray icon toggles the main window: hidden when visible,
/// shown (and focused) when hidden. When `summon` is true (e.g. compositor
/// `--toggle` binding on Wayland), showing the window also reads the clipboard
/// and focuses the search bar to match the global hotkey experience.
fn toggle_main_window_inner(app: &tauri::AppHandle, summon: bool) {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
            trim_dict_caches(app);
        } else if summon {
            let word = read_clipboard_word(app);
            handle_global_shortcut(app, word);
        } else {
            show_window(app);
        }
    }
}

fn toggle_main_window(app: &tauri::AppHandle) {
    toggle_main_window_inner(app, false);
}

/// Update the active backend locale and refresh the system tray menu labels.
#[tauri::command]
fn set_locale(
    app: tauri::AppHandle,
    state: tauri::State<'_, i18n::LocaleState>,
    locale: String,
) {
    let next = i18n::Locale::parse(&locale);
    if state.set(next) {
        update_tray_locale(&app, next);
    }
}

/// True under a Wayland session, where X11-style global grabs (what the
/// global-shortcut plugin uses) never receive real keypresses. The settings
/// UI shows a compositor-binding hint instead of pretending it works.
#[tauri::command]
fn is_wayland() -> bool {
    matches!(std::env::var("XDG_SESSION_TYPE").as_deref(), Ok("wayland"))
        || std::env::var("WAYLAND_DISPLAY").is_ok()
}

/// Quit the application entirely (unlike the window close, which hides to tray).
#[tauri::command]
fn quit(app: tauri::AppHandle) {
    app.exit(0);
}

/// Hide the main window to the tray (same effect as the window ✕), without
/// destroying it so it can always be summoned back from the tray.
#[tauri::command]
fn close_window(app: tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        trim_dict_caches(&app);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be the first plugin: a second launch forwards its args to the
        // primary instance and exits. Plain launches summon the window; a
        // launch with --toggle comes from compositor-level hotkey bindings
        // (X11 grabs don't work under Wayland compositors like niri) and
        // toggles instead, mirroring the tray-click behaviour.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if args.iter().any(|arg| arg == "--toggle") {
                toggle_main_window_inner(app, true);
            } else {
                show_window(app);
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            // Global hotkey: summon the window from anywhere and prefill the
            // search box with the clipboard text. Read the clipboard here (not in
            // the webview) so it works even while another app is focused.
            let initial_locale = i18n::Locale::detect_system();
            app.manage(i18n::LocaleState::new(initial_locale));
            let config_state = ConfigState::load(app.handle());
            let persisted = config_state.get_hotkey();
            app.manage(config_state);
            if !persisted.is_empty()
                && let Err(e) = register_shortcut(&app.handle().clone(), &persisted, None)
            {
                eprintln!("[hotkey] {e}");
            }

            // System-level frosted-glass background: the OS blurs whatever is
            // behind the transparent window (other windows / desktop). This makes
            // the tinted liquid-glass look read as real "毛玻璃" instead of the
            // desktop showing through unblurred. Fall back gracefully.
            if let Some(_window) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                // Neutral acrylic: the OS blur is a faint frosted hint only. The
                // theme tinting is done by the frontend's --lg-base overlay, so the
                // desktop never bleeds through as a muddy colour wash.
                if let Err(e) = apply_acrylic(&_window, Some((0, 0, 0, 10))) {
                    eprintln!("[vibrancy] acrylic unavailable: {e}");
                }
                #[cfg(target_os = "macos")]
                if let Err(e) = apply_vibrancy(
                    &_window,
                    NSVisualEffectMaterial::HudWindow,
                    Some(NSVisualEffectState::Active),
                    Some(16.0),
                ) {
                    eprintln!("[vibrancy] vibrancy unavailable: {e}");
                }
            }

            // Dictionary assets are served over a real loopback HTTP server because
            // WebView2 (Windows) can't route requests from inside the sandboxed
            // entry iframe to a custom URI scheme. Bind first to learn the port and
            // session prefix, create the thread-safe DictManager, then spawn the
            // HTTP worker pool backed directly by `Arc<DictManager>`.
            let bound_server = http_server::BoundResourceServer::bind()
                .map_err(|e| Box::new(std::io::Error::other(e)) as Box<dyn std::error::Error>)?;
            let manager = Arc::new(DictManager::new(bound_server.base_url().to_string()));
            bound_server.spawn(Arc::clone(&manager));
            app.manage(DictState(manager));

            // Closing the window keeps the app running in the background (tray).
            if let Some(window) = app.get_webview_window("main") {
                let w = window.clone();
                let app_handle = app.handle().clone();
                window.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = w.hide();
                        trim_dict_caches(&app_handle);
                    }
                });
            }

            setup_tray(app, initial_locale)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            config::get_dict_config,
            config::set_dict_config,
            config::get_hotkey,
            query::open_dict,
            query::open_dicts,
            query::close_dict,
            query::scan_mdx,
            query::query,
            query::suggest,
            query::get_asset,
            quit,
            close_window,
            set_global_shortcut,
            reset_global_shortcut,
            set_locale,
            is_wayland
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::clean_clipboard_word;

    #[test]
    fn clipboard_cleaning_trims_and_filters() {
        assert_eq!(clean_clipboard_word("  liquid, "), Some("liquid".into()));
        assert_eq!(clean_clipboard_word("“serendipity”."), Some("serendipity".into()));
        assert_eq!(clean_clipboard_word("ice cream"), Some("ice cream".into()));
        assert_eq!(clean_clipboard_word(""), None);
        assert_eq!(clean_clipboard_word("   "), None);
        assert_eq!(clean_clipboard_word("line1\nline2"), None);
        assert_eq!(clean_clipboard_word("https://example.com/word"), None);
        assert_eq!(clean_clipboard_word(&"a".repeat(81)), None);
    }
}
