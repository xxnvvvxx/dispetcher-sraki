// Без консольного окна в релизной сборке.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod battery;
mod gpu;
mod hid;
mod history;
mod ports;
mod procmeta;
mod sampler;
mod settings;
mod startup;
mod taskbar;
mod taskmgr;
mod winsys;

use history::{History, TopRow, TotalPoint};
use sampler::{Shared, Snapshot};
use settings::Settings;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_updater::UpdaterExt;

struct AppState {
    snap: Shared,
    history: Arc<Mutex<History>>,
    settings: Mutex<Settings>,
    cfg_dir: PathBuf,
    interval: Arc<AtomicU64>,
    high_priority: Arc<AtomicBool>,
    meta_cache: Arc<Mutex<HashMap<String, procmeta::Meta>>>,
    hardware: Mutex<Option<serde_json::Value>>,
    batteries: Arc<RwLock<Vec<battery::Battery>>>,
    battery_kick: Arc<AtomicBool>,
    update: Mutex<Option<tauri_plugin_updater::Update>>,
    upd_done: Arc<AtomicU64>,
    upd_total: Arc<AtomicU64>,
    bar_width: Arc<AtomicI32>,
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

/* ---------- команды ----------
   Все тяжёлые команды асинхронные и уходят в отдельный пул потоков
   (spawn_blocking). Синхронные команды в Tauri выполняются в потоке окна,
   и под полной нагрузкой из-за них интерфейс замирал. */

fn blocking<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> impl std::future::Future<Output = Result<R, String>> {
    let h = tauri::async_runtime::spawn_blocking(f);
    async move { h.await.map_err(|e| format!("внутренняя ошибка: {e}")) }
}

/// Последний снимок, если он новее `since` (иначе null — интерфейс ничего не перерисовывает).
#[tauri::command]
async fn snapshot(since: u64, state: State<'_, AppState>) -> Result<Option<Snapshot>, String> {
    let guard = match state.snap.read() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    Ok(if guard.seq > since { Some(guard.clone()) } else { None })
}

fn kill_impl(pid: u32, tree: bool, snap: Shared) -> Result<u32, String> {
    let mut targets = vec![pid];
    if tree {
        let snap = match snap.read() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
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
    if targets.contains(&std::process::id()) {
        return Err("Себя завершать не буду 🙂 Для выхода есть кнопка в «Параметрах» или в трее".into());
    }
    let mut sys = System::new();
    let pids: Vec<Pid> = targets.iter().map(|p| Pid::from_u32(*p)).collect();
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), false, ProcessRefreshKind::nothing());
    let mut killed = 0;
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
async fn kill(pid: u32, tree: bool, state: State<'_, AppState>) -> Result<u32, String> {
    let snap = state.snap.clone();
    blocking(move || kill_impl(pid, tree, snap)).await?
}

#[tauri::command]
async fn set_priority(pid: u32, level: String) -> Result<(), String> {
    blocking(move || winsys::set_priority(pid, &level)).await?
}

#[tauri::command]
async fn reveal(path: String) -> Result<(), String> {
    blocking(move || winsys::reveal(&path)).await?
}

#[tauri::command]
async fn is_admin() -> Result<bool, String> {
    Ok(winsys::is_admin())
}

#[tauri::command]
fn restart_as_admin() -> Result<(), String> {
    winsys::restart_as_admin()
}

#[tauri::command]
async fn history_totals(from: i64, to: i64, points: i64, state: State<'_, AppState>) -> Result<Vec<TotalPoint>, String> {
    let h = state.history.clone();
    blocking(move || {
        let h = h.lock().map_err(|e| e.to_string())?;
        h.totals(from, to, points).map_err(|e| e.to_string())
    })
    .await?
}

#[tauri::command]
async fn history_top(from: i64, to: i64, state: State<'_, AppState>) -> Result<Vec<TopRow>, String> {
    let h = state.history.clone();
    blocking(move || {
        let h = h.lock().map_err(|e| e.to_string())?;
        h.top(from, to).map_err(|e| e.to_string())
    })
    .await?
}

#[tauri::command]
async fn connections() -> Result<Vec<ports::Conn>, String> {
    blocking(ports::list).await?
}

#[tauri::command]
async fn close_connection(local: String, lport: u16, remote: String, rport: u16) -> Result<(), String> {
    blocking(move || ports::close_tcp(&local, lport, &remote, rport)).await?
}

#[tauri::command]
async fn lockers(path: String) -> Result<Vec<winsys::Locker>, String> {
    blocking(move || winsys::lockers(&path)).await?
}

#[tauri::command]
async fn startup_list() -> Result<Vec<startup::StartupItem>, String> {
    blocking(startup::list).await
}

#[tauri::command]
async fn startup_set(id: String, enabled: bool) -> Result<(), String> {
    blocking(move || startup::set_enabled(&id, enabled)).await?
}

/// Иконки и описания для списка exe (с кэшем).
#[tauri::command]
async fn proc_meta(paths: Vec<String>, state: State<'_, AppState>) -> Result<HashMap<String, procmeta::Meta>, String> {
    let cache = state.meta_cache.clone();
    blocking(move || {
        procmeta::init_com();
        let mut out = HashMap::new();
        for p in paths.into_iter().take(40) {
            let hit = cache.lock().ok().and_then(|c| c.get(&p).cloned());
            let m = match hit {
                Some(m) => m,
                None => {
                    let m = procmeta::meta(&p);
                    if let Ok(mut c) = cache.lock() {
                        c.insert(p.clone(), m.clone());
                    }
                    m
                }
            };
            out.insert(p, m);
        }
        out
    })
    .await
}

#[tauri::command]
async fn hardware(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    if let Some(v) = state.hardware.lock().map_err(|e| e.to_string())?.clone() {
        return Ok(v);
    }
    let v = blocking(winsys::hardware_info).await?;
    *state.hardware.lock().map_err(|e| e.to_string())? = Some(v.clone());
    Ok(v)
}

/* ---------- обновления ---------- */

#[derive(serde::Serialize)]
struct UpdateInfo {
    version: String,
    current: String,
    notes: Option<String>,
    date: Option<String>,
}

/// Есть ли новая версия на GitHub. null — уже последняя.
#[tauri::command]
async fn check_update(app: AppHandle, state: State<'_, AppState>) -> Result<Option<UpdateInfo>, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let found = updater.check().await.map_err(|e| format!("Не удалось проверить обновления: {e}"))?;
    let info = found.as_ref().map(|u| UpdateInfo {
        version: u.version.clone(),
        current: u.current_version.clone(),
        notes: u.body.clone(),
        date: u.date.map(|d| d.to_string()),
    });
    *state.update.lock().map_err(|e| e.to_string())? = found;
    Ok(info)
}

/// Скачать и поставить найденное обновление. Установщик сам закроет программу и запустит новую версию.
#[tauri::command]
async fn install_update(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let upd = state
        .update
        .lock()
        .map_err(|e| e.to_string())?
        .take()
        .ok_or("Сначала проверь обновления")?;
    let done = state.upd_done.clone();
    let total = state.upd_total.clone();
    done.store(0, Ordering::Relaxed);
    total.store(0, Ordering::Relaxed);
    upd.download_and_install(
        move |chunk, len| {
            done.fetch_add(chunk as u64, Ordering::Relaxed);
            if let Some(l) = len {
                total.store(l, Ordering::Relaxed);
            }
        },
        || {},
    )
    .await
    .map_err(|e| format!("Обновление не установилось: {e}"))?;
    app.restart();
}

#[tauri::command]
fn update_progress(state: State<AppState>) -> (u64, u64) {
    (state.upd_done.load(Ordering::Relaxed), state.upd_total.load(Ordering::Relaxed))
}

/* ---------- замена Диспетчера задач ---------- */

#[tauri::command]
async fn taskmgr_status() -> Result<taskmgr::Status, String> {
    blocking(taskmgr::status).await
}

#[tauri::command]
async fn set_taskmgr(on: bool) -> Result<taskmgr::Status, String> {
    blocking(move || {
        taskmgr::set(on)?;
        Ok(taskmgr::status())
    })
    .await?
}

/* ---------- батарейки ---------- */

#[tauri::command]
fn batteries(state: State<AppState>) -> Vec<battery::Battery> {
    state.batteries.read().map(|b| b.clone()).unwrap_or_default()
}

#[derive(serde::Serialize)]
struct BarData {
    items: Vec<battery::Battery>,
    light: bool,
}

/// Что показать на панели задач: подключённые устройства, не спрятанные в настройках.
#[tauri::command]
fn bar_data(state: State<AppState>) -> BarData {
    let cfg = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    let items = state
        .batteries
        .read()
        .map(|b| b.iter().filter(|b| b.connected && !cfg.battery_hidden.contains(&b.id)).cloned().collect())
        .unwrap_or_default();
    BarData { items, light: taskbar::place(0, 0).map(|p| p.light).unwrap_or(false) }
}

/// Ширина надписи на панели задач (CSS-пиксели → физические).
#[tauri::command]
fn taskbar_width(width: f64, window: tauri::WebviewWindow, state: State<AppState>) {
    let scale = window.scale_factor().unwrap_or(1.0);
    state.bar_width.store((width * scale).ceil() as i32, Ordering::Relaxed);
}

#[tauri::command]
fn show_main_window(app: AppHandle) {
    show_main(&app);
}

/// Поток надписи на панели задач: раз в секунду ставит окно на место поверх панели.
fn start_taskbar_thread(app: AppHandle, store: Arc<RwLock<Vec<battery::Battery>>>, width: Arc<AtomicI32>) {
    std::thread::Builder::new()
        .name("taskbar".into())
        .spawn(move || {
            let mut shown = false;
            loop {
                let cfg = app.state::<AppState>().settings.lock().map(|s| s.clone()).unwrap_or_default();
                let any = store
                    .read()
                    .map(|b| b.iter().any(|b| b.connected && !cfg.battery_hidden.contains(&b.id)))
                    .unwrap_or(false);
                let w = width.load(Ordering::Relaxed);
                let target = if cfg.battery_bar && any && w > 0 && !taskbar::fullscreen_app() {
                    taskbar::place(w, cfg.battery_bar_offset).map(|p| (p, w))
                } else {
                    None
                };
                if target.is_some() || shown {
                    let _ = std::panic::catch_unwind(|| taskbar::apply(target));
                }
                shown = target.is_some();
                std::thread::sleep(std::time::Duration::from_millis(1000));
            }
        })
        .ok();
}

/// Все HID-устройства (для диагностики: VID/PID приёмника, есть ли стандартный заряд).
#[tauri::command]
async fn hid_devices() -> Result<Vec<hid::HidInfo>, String> {
    blocking(hid::list).await
}

#[tauri::command]
fn refresh_batteries(state: State<AppState>) {
    state.battery_kick.store(true, Ordering::Relaxed);
}

/// Значки заряда в трее: по одному на устройство. Вызывается из потока батареек.
fn sync_battery_trays(app: &AppHandle, list: &[battery::Battery], cfg: &Settings, shown: &mut HashSet<String>) {
    let want: Vec<&battery::Battery> = if cfg.battery_tray {
        list.iter().filter(|b| b.connected && !cfg.battery_hidden.contains(&b.id)).collect()
    } else {
        vec![]
    };
    let want_ids: HashSet<String> = want.iter().map(|b| format!("bat|{}", b.id)).collect();
    for old in shown.iter().filter(|id| !want_ids.contains(*id)) {
        let _ = app.remove_tray_by_id(old.as_str());
    }
    shown.retain(|id| want_ids.contains(id));
    for b in want {
        let id = format!("bat|{}", b.id);
        let px = battery::render_icon(b.level, b.connected);
        let tip = format!(
            "{} — {}{}%",
            b.name,
            if b.approx { "≈" } else { "" },
            b.level
        );
        let img = tauri::image::Image::new(&px, 32, 32).to_owned();
        if let Some(t) = app.tray_by_id(id.as_str()) {
            let _ = t.set_icon(Some(img));
            let _ = t.set_tooltip(Some(&tip));
        } else {
            let built = TrayIconBuilder::with_id(id.as_str())
                .icon(img)
                .tooltip(&tip)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                        show_main(tray.app_handle());
                    }
                })
                .build(app);
            if built.is_ok() {
                shown.insert(id);
            }
        }
    }
}

/// Поток батареек: опрос раз в 30 с (или сразу по кнопке), значки в трее и предупреждение о низком заряде.
fn start_battery_thread(app: AppHandle, store: Arc<RwLock<Vec<battery::Battery>>>, kick: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("battery".into())
        .spawn(move || {
            let mut shown: HashSet<String> = HashSet::new();
            let mut warned: HashSet<String> = HashSet::new();
            let mut last_cfg = String::new();
            let mut tick = 0u32;
            loop {
                let cfg = app.state::<AppState>().settings.lock().map(|s| s.clone()).unwrap_or_default();
                let cfg_key = format!("{}|{:?}", cfg.battery_tray, cfg.battery_hidden);
                let due = tick % 30 == 0 || kick.swap(false, Ordering::Relaxed);
                if due || cfg_key != last_cfg {
                    let list = if due {
                        std::panic::catch_unwind(battery::read_all).unwrap_or_default()
                    } else {
                        store.read().map(|b| b.clone()).unwrap_or_default()
                    };
                    for b in &list {
                        let low = b.connected && b.level <= cfg.battery_low;
                        if low && warned.insert(b.id.clone()) {
                            let _ = app
                                .notification()
                                .builder()
                                .title(format!("{} садится", battery::kind_label(&b.kind)))
                                .body(format!("{}: осталось {}%. Поставь на зарядку.", b.name, b.level))
                                .show();
                        } else if !low && b.level > cfg.battery_low + 5 {
                            warned.remove(&b.id);
                        }
                    }
                    if let Ok(mut w) = store.write() {
                        *w = list.clone();
                    }
                    let app2 = app.clone();
                    let (tx, rx) = std::sync::mpsc::channel();
                    let mut shown_now = std::mem::take(&mut shown);
                    let _ = app.run_on_main_thread(move || {
                        sync_battery_trays(&app2, &list, &cfg, &mut shown_now);
                        let _ = tx.send(shown_now);
                    });
                    shown = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or_default();
                    last_cfg = cfg_key;
                }
                tick = tick.wrapping_add(1);
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        })
        .ok();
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
    if new.high_priority && !old.high_priority {
        winsys::boost_self();
    }
    state.interval.store(new.refresh_ms, Ordering::Relaxed);
    state.high_priority.store(new.high_priority, Ordering::Relaxed);
    settings::save(&state.cfg_dir, &new)?;
    *state.settings.lock().map_err(|e| e.to_string())? = new.clone();
    Ok(new)
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

/// Пишем причину падения в crash.log, чтобы в следующий раз было что разбирать.
fn install_panic_log(dir: PathBuf) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::create_dir_all(&dir);
        let bt = std::backtrace::Backtrace::force_capture();
        let line = format!(
            "[{}] поток {:?}: {}\n{}\n\n",
            sampler::now_ts(),
            std::thread::current().name().unwrap_or("?"),
            info,
            bt
        );
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("crash.log")) {
            use std::io::Write;
            let _ = f.write_all(line.as_bytes());
        }
        default(info);
    }));
}

/* ---------- запуск ---------- */

fn main() {
    // Запуск помощником от администратора: только записать реестр и выйти.
    taskmgr::handle_elevated_args();

    tauri::Builder::default()
        // Второй запуск (в том числе Ctrl+Shift+Esc, если Диспетчер задач заменён) показывает уже открытое окно.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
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

            install_panic_log(data_dir.clone());
            if cfg.high_priority {
                winsys::boost_self();
            }

            let history = Arc::new(Mutex::new(History::open(&data_dir)?));
            let snap: Shared = Default::default();
            let batteries: Arc<RwLock<Vec<battery::Battery>>> = Default::default();
            let battery_kick = Arc::new(AtomicBool::new(true));
            let bar_width = Arc::new(AtomicI32::new(0));
            let interval = Arc::new(AtomicU64::new(cfg.refresh_ms));
            let high_priority = Arc::new(AtomicBool::new(cfg.high_priority));
            sampler::start(snap.clone(), history.clone(), interval.clone(), high_priority.clone());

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
                high_priority,
                meta_cache: Arc::new(Mutex::new(HashMap::new())),
                hardware: Mutex::new(None),
                batteries: batteries.clone(),
                battery_kick: battery_kick.clone(),
                update: Mutex::new(None),
                upd_done: Arc::new(AtomicU64::new(0)),
                upd_total: Arc::new(AtomicU64::new(0)),
                bar_width: bar_width.clone(),
            });
            start_taskbar_thread(app.handle().clone(), batteries.clone(), bar_width);
            start_battery_thread(app.handle().clone(), batteries, battery_kick);

            // При автозапуске (--hidden) окно не показываем — только трей.
            if !std::env::args().any(|a| a == "--hidden") {
                show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() != "main" {
                    api.prevent_close();
                    return;
                }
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
            check_update,
            install_update,
            update_progress,
            taskmgr_status,
            set_taskmgr,
            batteries,
            refresh_batteries,
            hid_devices,
            bar_data,
            taskbar_width,
            show_main_window,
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
