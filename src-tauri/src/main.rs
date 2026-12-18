// Без консольного окна в релизной сборке.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod gpu;
mod history;
mod ports;
mod procmeta;
mod sampler;
mod settings;
mod startup;
mod winsys;

use history::{History, TopRow, TotalPoint};
use sampler::{Shared, Snapshot};
use settings::Settings;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

struct AppState {
    snap: Shared,
    history: Arc<Mutex<History>>,
    settings: Mutex<Settings>,
    cfg_dir: PathBuf,
    interval: Arc<AtomicU64>,
    meta_cache: Mutex<HashMap<String, procmeta::Meta>>,
    hardware: Mutex<Option<serde_json::Value>>,
}

/* ---------- окно ---------- */

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn toggle_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let visible = w.is_visible().unwrap_or(false);
        let minimized = w.is_minimized().unwrap_or(false);
        let focused = w.is_focused().unwrap_or(false);
        if visible && !minimized && focused {
            let _ = w.hide();
        } else {
            show_main(app);
        }
    }
}

fn apply_hotkey(app: &AppHandle, hotkey: &str) -> Result<(), String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let hk = hotkey.trim();
    if hk.is_empty() {
        return Ok(());
    }
    gs.register(hk).map_err(|e| {
        format!("Не удалось назначить «{hk}»: сочетание занято другой программой или не поддерживается ({e})")
    })
}

/* ---------- команды ---------- */

#[tauri::command]
fn snapshot(state: State<AppState>) -> Snapshot {
    state.snap.read().map(|s| s.clone()).unwrap_or_default()
}

/// Завершить процесс (и при tree=true — всех его потомков).
#[tauri::command]
fn kill(pid: u32, tree: bool, state: State<AppState>) -> Result<u32, String> {
    let mut targets = vec![pid];
    if tree {
        let snap = state.snap.read().map_err(|e| e.to_string())?;
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for p in &snap.processes {
            if let Some(pp) = p.ppid {
                if pp != p.pid {
                    children.entry(pp).or_default().push(p.pid);
                }
            }
        }
        let mut seen = HashSet::from([pid]);
        let mut i = 0;
        while i < targets.len() {
            if let Some(ch) = children.get(&targets[i]) {
                for c in ch {
                    if seen.insert(*c) {
                        targets.push(*c);
                    }
                }
            }
            i += 1;
        }
    }
    let mut sys = System::new();
    let pids: Vec<Pid> = targets.iter().map(|p| Pid::from_u32(*p)).collect();
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), false, ProcessRefreshKind::nothing());
    let mut killed = 0;
    // Сначала потомков, потом родителя.
    for p in pids.iter().rev() {
        if let Some(proc_) = sys.process(*p) {
            if proc_.kill() {
                killed += 1;
            }
        }
    }
    if killed == 0 {
        return Err("Не получилось завершить: нет доступа (попробуй от администратора)".into());
    }
    Ok(killed)
}

#[tauri::command]
fn set_priority(pid: u32, level: String) -> Result<(), String> {
    winsys::set_priority(pid, &level)
}

#[tauri::command]
fn reveal(path: String) -> Result<(), String> {
    winsys::reveal(&path)
}

#[tauri::command]
fn is_admin() -> bool {
    winsys::is_admin()
}

#[tauri::command]
fn restart_as_admin() -> Result<(), String> {
    winsys::restart_as_admin()
}

#[tauri::command]
fn history_totals(from: i64, to: i64, points: i64, state: State<AppState>) -> Result<Vec<TotalPoint>, String> {
    let h = state.history.lock().map_err(|e| e.to_string())?;
    h.totals(from, to, points).map_err(|e| e.to_string())
}

#[tauri::command]
fn history_top(from: i64, to: i64, state: State<AppState>) -> Result<Vec<TopRow>, String> {
    let h = state.history.lock().map_err(|e| e.to_string())?;
    h.top(from, to).map_err(|e| e.to_string())
}

#[tauri::command]
async fn connections() -> Result<Vec<ports::Conn>, String> {
    ports::list()
}

#[tauri::command]
fn close_connection(local: String, lport: u16, remote: String, rport: u16) -> Result<(), String> {
    ports::close_tcp(&local, lport, &remote, rport)
}

#[tauri::command]
async fn lockers(path: String) -> Result<Vec<winsys::Locker>, String> {
    winsys::lockers(&path)
}

#[tauri::command]
fn startup_list() -> Vec<startup::StartupItem> {
    startup::list()
}

#[tauri::command]
fn startup_set(id: String, enabled: bool) -> Result<(), String> {
    startup::set_enabled(&id, enabled)
}

/// Иконки и описания для списка exe (с кэшем).
#[tauri::command]
async fn proc_meta(paths: Vec<String>, state: State<'_, AppState>) -> Result<HashMap<String, procmeta::Meta>, String> {
    procmeta::init_com();
    let mut out = HashMap::new();
    for p in paths {
        if let Some(m) = state.meta_cache.lock().map_err(|e| e.to_string())?.get(&p) {
            out.insert(p, m.clone());
            continue;
        }
        let m = procmeta::meta(&p);
        state.meta_cache.lock().map_err(|e| e.to_string())?.insert(p.clone(), m.clone());
        out.insert(p, m);
    }
    Ok(out)
}

#[tauri::command]
async fn hardware(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    if let Some(v) = state.hardware.lock().map_err(|e| e.to_string())?.clone() {
        return Ok(v);
    }
    let v = winsys::hardware_info();
    *state.hardware.lock().map_err(|e| e.to_string())? = Some(v.clone());
    Ok(v)
}

#[tauri::command]
fn get_settings(state: State<AppState>) -> Settings {
    state.settings.lock().map(|s| s.clone()).unwrap_or_default()
}

/// Сохранить настройки. Горячую клавишу и автозапуск применяем сразу.
#[tauri::command]
fn save_settings(new: Settings, app: AppHandle, state: State<AppState>) -> Result<Settings, String> {
    let old = state.settings.lock().map_err(|e| e.to_string())?.clone();
    if new.hotkey != old.hotkey {
        if let Err(e) = apply_hotkey(&app, &new.hotkey) {
            let _ = apply_hotkey(&app, &old.hotkey);
            return Err(e);
        }
    }
    if new.autostart != old.autostart {
        settings::set_autostart(new.autostart)?;
    }
    state.interval.store(new.refresh_ms, Ordering::Relaxed);
    settings::save(&state.cfg_dir, &new)?;
    *state.settings.lock().map_err(|e| e.to_string())? = new.clone();
    Ok(new)
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

/* ---------- запуск ---------- */

fn main() {
    tauri::Builder::default()
        // Второй запуск просто показывает уже открытое окно.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle_main(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let cfg_dir = app.path().app_config_dir()?;
            let cfg = settings::load(&cfg_dir);

            let history = Arc::new(Mutex::new(History::open(&data_dir)?));
            let snap: Shared = Default::default();
            let interval = Arc::new(AtomicU64::new(cfg.refresh_ms));
            sampler::start(app.handle().clone(), snap.clone(), history.clone(), interval.clone());

            if let Err(e) = apply_hotkey(app.handle(), &cfg.hotkey) {
                eprintln!("{e}");
            }

            // Трей: клик — показать/спрятать, меню — открыть/выйти.
            let open_i = MenuItem::with_id(app, "open", "Открыть", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_i, &quit_i])?;
            let mut tray = TrayIconBuilder::with_id("main")
                .tooltip("Диспетчер Сраки")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, ev| match ev.id().as_ref() {
                    "open" => show_main(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                        toggle_main(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            app.manage(AppState {
                snap,
                history,
                settings: Mutex::new(cfg),
                cfg_dir,
                interval,
                meta_cache: Mutex::new(HashMap::new()),
                hardware: Mutex::new(None),
            });

            // При автозапуске (--hidden) окно не показываем — только трей.
            if !std::env::args().any(|a| a == "--hidden") {
                show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let to_tray = window
                    .app_handle()
                    .state::<AppState>()
                    .settings
                    .lock()
                    .map(|s| s.close_to_tray)
                    .unwrap_or(true);
                if to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    window.app_handle().exit(0);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            kill,
            set_priority,
            reveal,
            is_admin,
            restart_as_admin,
            history_totals,
            history_top,
            connections,
            close_connection,
            lockers,
            startup_list,
            startup_set,
            proc_meta,
            hardware,
            get_settings,
            save_settings,
            quit_app
        ])
        .run(tauri::generate_context!())
        .expect("не удалось запустить приложение");
}
