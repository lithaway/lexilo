mod config;
mod dict;
mod http_server;
mod i18n;
mod query;

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use tauri::{Emitter, Manager, WebviewWindow, WindowEvent};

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

const DEFAULT_IDLE_UNLOAD_SECS: u64 = 120;

fn parse_idle_unload_timeout() -> Duration {
    let secs = std::env::var("LEXILO_IDLE_UNLOAD_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_IDLE_UNLOAD_SECS);
    Duration::from_secs(secs)
}

struct IdleState {
    deadline: Option<Instant>,
    generation: u64,
    shutdown: bool,
}

/// Manages idle WebView destruction & recreation while keeping dictionaries and
/// the system tray alive in the main process.
struct WindowLifecycleState {
    idle_timeout: Duration,
    idle: Arc<(Mutex<IdleState>, Condvar)>,
    last_logical_size: Mutex<Option<(f64, f64)>>,
    pending_summon: Mutex<Option<String>>,
    recreate_lock: Mutex<()>,
}

impl WindowLifecycleState {
    fn new(idle_timeout: Duration) -> Self {
        Self {
            idle_timeout,
            idle: Arc::new((
                Mutex::new(IdleState {
                    deadline: None,
                    generation: 0,
                    shutdown: false,
                }),
                Condvar::new(),
            )),
            last_logical_size: Mutex::new(None),
            pending_summon: Mutex::new(None),
            recreate_lock: Mutex::new(()),
        }
    }

    fn spawn_watchdog(&self, app: tauri::AppHandle) {
        if self.idle_timeout.is_zero() {
            return;
        }
        let idle = Arc::clone(&self.idle);
        let _ = std::thread::Builder::new()
            .name("lexilo-idle-watchdog".into())
            .spawn(move || {
                loop {
                    let fired_gen = {
                        let mut guard = match idle.0.lock() {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                        loop {
                            if guard.shutdown {
                                return;
                            }
                            let Some(deadline) = guard.deadline else {
                                guard = match idle.1.wait(guard) {
                                    Ok(g) => g,
                                    Err(_) => return,
                                };
                                continue;
                            };
                            let now = Instant::now();
                            if now >= deadline {
                                let fired = guard.generation;
                                guard.deadline = None;
                                break fired;
                            }
                            guard = match idle.1.wait_timeout(guard, deadline - now) {
                                Ok((g, _)) => g,
                                Err(_) => return,
                            };
                        }
                    };
                    let app_inner = app.clone();
                    let _ = app.run_on_main_thread(move || {
                        destroy_main_window_if_idle(&app_inner, fired_gen);
                    });
                }
            });
    }

    fn arm_idle_destroy(&self) {
        if self.idle_timeout.is_zero() {
            return;
        }
        if let Ok(mut guard) = self.idle.0.lock() {
            guard.generation = guard.generation.wrapping_add(1);
            guard.deadline = Some(Instant::now() + self.idle_timeout);
            self.idle.1.notify_one();
        }
    }

    fn cancel_idle_destroy(&self) {
        if let Ok(mut guard) = self.idle.0.lock() {
            guard.generation = guard.generation.wrapping_add(1);
            guard.deadline = None;
            self.idle.1.notify_one();
        }
    }

    fn shutdown_watchdog(&self) {
        if let Ok(mut guard) = self.idle.0.lock() {
            guard.shutdown = true;
            guard.deadline = None;
            self.idle.1.notify_all();
        }
    }

    fn current_generation(&self) -> u64 {
        self.idle.0.lock().map(|g| g.generation).unwrap_or(0)
    }

    fn set_pending_summon(&self, word: Option<String>) {
        if let Ok(mut guard) = self.pending_summon.lock() {
            *guard = word;
        }
    }

    fn take_pending_summon(&self) -> Option<String> {
        self.pending_summon.lock().ok().and_then(|mut g| g.take())
    }

    fn save_size(&self, w: f64, h: f64) {
        if let Ok(mut guard) = self.last_logical_size.lock() {
            *guard = Some((w, h));
        }
    }

    fn saved_size(&self) -> Option<(f64, f64)> {
        self.last_logical_size.lock().ok().and_then(|g| *g)
    }
}

fn trim_dict_caches(app: &tauri::AppHandle) {
    if let Some(state) = app.try_state::<DictState>() {
        let mgr = Arc::clone(&state.0);
        tauri::async_runtime::spawn_blocking(move || mgr.trim_caches());
    }
}

fn configure_main_window(app: &tauri::AppHandle, window: &WebviewWindow) {
    // System-level frosted-glass background: the OS blurs whatever is behind the
    // transparent window (other windows / desktop). Fall back gracefully.
    #[cfg(target_os = "windows")]
    if let Err(e) = apply_acrylic(window, Some((0, 0, 0, 10))) {
        eprintln!("[vibrancy] acrylic unavailable: {e}");
    }
    #[cfg(target_os = "macos")]
    if let Err(e) = apply_vibrancy(
        window,
        NSVisualEffectMaterial::HudWindow,
        Some(NSVisualEffectState::Active),
        Some(16.0),
    ) {
        eprintln!("[vibrancy] vibrancy unavailable: {e}");
    }

    let app_handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            hide_main_window(&app_handle);
        }
    });
}

fn hide_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    trim_dict_caches(app);
    if let Some(lifecycle) = app.try_state::<WindowLifecycleState>() {
        lifecycle.arm_idle_destroy();
    }
}

fn destroy_main_window_if_idle(app: &tauri::AppHandle, fired_gen: u64) {
    let Some(lifecycle) = app.try_state::<WindowLifecycleState>() else {
        return;
    };
    let Ok(_guard) = lifecycle.recreate_lock.try_lock() else {
        return;
    };
    if lifecycle.current_generation() != fired_gen {
        return;
    }
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.is_visible().unwrap_or(true) {
        return;
    }
    if let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor())
        && scale > 0.0
    {
        lifecycle.save_size(size.width as f64 / scale, size.height as f64 / scale);
    }
    let _ = window.destroy();
    tauri::async_runtime::spawn_blocking(|| {
        std::thread::sleep(Duration::from_millis(500));
        dict::mdict::trim_os_allocator();
    });
}

fn ensure_main_window(app: &tauri::AppHandle) -> Result<(WebviewWindow, bool), String> {
    let lifecycle = app
        .try_state::<WindowLifecycleState>()
        .ok_or_else(|| "window lifecycle state unavailable".to_string())?;
    lifecycle.cancel_idle_destroy();
    let _guard = lifecycle
        .recreate_lock
        .lock()
        .map_err(|_| "window lifecycle lock poisoned".to_string())?;
    if let Some(window) = app.get_webview_window("main") {
        return Ok((window, false));
    }
    let cfg = app
        .config()
        .app
        .windows
        .first()
        .ok_or_else(|| "missing main window config".to_string())?
        .clone();
    let mut builder = tauri::WebviewWindowBuilder::from_config(app, &cfg)
        .map_err(|e| format!("failed to build window config: {e}"))?;
    if let Some((w, h)) = lifecycle.saved_size() {
        builder = builder.inner_size(w, h);
    }
    let window = builder
        .build()
        .map_err(|e| format!("failed to recreate main window: {e}"))?;
    configure_main_window(app, &window);
    Ok((window, true))
}

fn present_window(window: &WebviewWindow) {
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

fn show_window(app: &tauri::AppHandle) {
    match ensure_main_window(app) {
        Ok((window, _)) => present_window(&window),
        Err(e) => eprintln!("[window] {e}"),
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
    let lifecycle = app.try_state::<WindowLifecycleState>();
    let already_exists = app.get_webview_window("main").is_some();
    if !already_exists
        && let Some(lc) = lifecycle.as_ref()
    {
        lc.set_pending_summon(word.clone());
    }
    match ensure_main_window(app) {
        Ok((window, created)) => {
            present_window(&window);
            if created {
                if already_exists
                    && let Some(lc) = lifecycle.as_ref()
                {
                    lc.set_pending_summon(word);
                }
            } else {
                if let Some(lc) = lifecycle.as_ref() {
                    lc.set_pending_summon(None);
                }
                let _ = app.emit(SUMMON_EVENT, word);
            }
        }
        Err(e) => eprintln!("[window] {e}"),
    }
}

#[tauri::command]
fn take_pending_summon(state: tauri::State<'_, WindowLifecycleState>) -> Option<String> {
    state.take_pending_summon()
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
    if let Some(window) = app.get_webview_window("main")
        && window.is_visible().unwrap_or(false)
    {
        hide_main_window(app);
    } else if summon {
        let word = read_clipboard_word(app);
        handle_global_shortcut(app, word);
    } else {
        show_window(app);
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
    hide_main_window(&app);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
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

            let lifecycle = WindowLifecycleState::new(parse_idle_unload_timeout());
            lifecycle.spawn_watchdog(app.handle().clone());
            app.manage(lifecycle);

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
                configure_main_window(app.handle(), &window);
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
            take_pending_summon,
            set_global_shortcut,
            reset_global_shortcut,
            set_locale,
            is_wayland
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| match event {
        // Keep the app alive in the tray when the idle watchdog destroys the WebView.
        tauri::RunEvent::ExitRequested { code: None, api, .. } => {
            api.prevent_exit();
        }
        tauri::RunEvent::Exit => {
            if let Some(lifecycle) = app_handle.try_state::<WindowLifecycleState>() {
                lifecycle.shutdown_watchdog();
            }
        }
        _ => {}
    });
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
