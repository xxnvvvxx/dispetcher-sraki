//! Сбор данных о системе раз в секунду: процессы, CPU, память, диск, сеть, GPU.

use crate::gpu::Gpu;
use crate::history::History;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::AtomicBool;
use sysinfo::{Networks, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Serialize, Clone, Default)]
pub struct ProcInfo {
    pub pid: u32,
    pub ppid: Option<u32>,
    pub name: String,
    pub exe: Option<String>,
    /// Доля от всей машины, 0..100
    pub cpu: f32,
    /// Байты
    pub mem: u64,
    /// Байт/с
    pub read_bps: u64,
    pub write_bps: u64,
    pub status: String,
    pub start_time: u64,
    /// Память растёт без остановки последние несколько минут
    pub leak: bool,
    /// У процесса есть обычное видимое окно (раздел «Приложения»)
    pub window: bool,
}

#[derive(Serialize, Clone, Default)]
pub struct GpuInfo {
    pub name: String,
    pub util: u32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub temp: Option<u32>,
    pub power_w: Option<f32>,
}

#[derive(Serialize, Clone, Default)]
pub struct DiskSpace {
    pub mount: String,
    pub total: u64,
    pub free: u64,
}

#[derive(Serialize, Clone, Default)]
pub struct Temp {
    pub label: String,
    pub celsius: f32,
}

#[derive(Serialize, Clone, Default)]
pub struct Snapshot {
    /// Номер снимка: интерфейс забирает только новые
    pub seq: u64,
    pub ts: i64,
    pub cpu_total: f32,
    pub cpu_cores: Vec<f32>,
    pub cpu_freq_mhz: u64,
    pub cpu_brand: String,
    pub mem_used: u64,
    pub mem_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub net_rx_bps: u64,
    pub net_tx_bps: u64,
    pub gpu: Option<GpuInfo>,
    pub disks: Vec<DiskSpace>,
    pub temps: Vec<Temp>,
    pub uptime: u64,
    pub processes: Vec<ProcInfo>,
}

pub type Shared = Arc<RwLock<Snapshot>>;

/// Сколько замеров памяти (раз в 10 с) держим для поиска утечек: 30 = 5 минут.
const LEAK_WINDOW: usize = 30;
const LEAK_MIN_GROWTH: u64 = 150 * 1024 * 1024;

pub fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Всё, что живёт между замерами.
struct Ctx {
    sys: System,
    nets: Networks,
    disks: sysinfo::Disks,
    gpu: Option<Gpu>,
    kind: ProcessRefreshKind,
    mem_hist: HashMap<u32, VecDeque<u64>>,
    win_pids: HashSet<u32>,
    boosted: HashSet<u32>,
    last_hist: i64,
    last_leak: i64,
    tick: u64,
    seq: u64,
    last: Instant,
}

pub fn start(
    shared: Shared,
    history: Arc<Mutex<History>>,
    interval_ms: Arc<AtomicU64>,
    high_priority: Arc<AtomicBool>,
) {
    std::thread::Builder::new()
        .name("sampler".into())
        .spawn(move || {
            // Сборщик данных должен работать, даже когда процессор загружен на 100%.
            crate::winsys::boost_current_thread();

            let kind = ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage()
                .with_exe(UpdateKind::OnlyIfNotSet);
            let mut ctx = Ctx {
                sys: System::new(),
                nets: Networks::new_with_refreshed_list(),
                disks: sysinfo::Disks::new_with_refreshed_list(),
                gpu: Gpu::new(),
                kind,
                mem_hist: HashMap::new(),
                win_pids: crate::procmeta::window_pids(),
                boosted: HashSet::new(),
                last_hist: 0,
                last_leak: 0,
                tick: 0,
                seq: 0,
                last: Instant::now(),
            };
            ctx.sys.refresh_cpu_all();
            ctx.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
            std::thread::sleep(Duration::from_millis(500));

            loop {
                let started = Instant::now();
                // Если в каком-то замере что-то пошло не так, пропускаем его, а не роняем поток.
                let res = catch_unwind(AssertUnwindSafe(|| {
                    let snap = sample(&mut ctx);
                    if snap.ts - ctx.last_hist >= 5 {
                        ctx.last_hist = snap.ts;
                        if let Ok(mut h) = history.lock() {
                            h.record(&snap);
                        }
                    }
                    if high_priority.load(Ordering::Relaxed) && ctx.tick % 10 == 1 {
                        boost_own_tree(&snap, &mut ctx.boosted);
                    }
                    match shared.write() {
                        Ok(mut w) => *w = snap,
                        Err(poisoned) => *poisoned.into_inner() = snap,
                    }
                }));
                if res.is_err() {
                    eprintln!("sampler: ошибка в замере, пропускаю");
                }
                ctx.tick = ctx.tick.wrapping_add(1);
                let period = Duration::from_millis(interval_ms.load(Ordering::Relaxed).clamp(250, 10_000));
                let spent = started.elapsed();
                if spent < period {
                    std::thread::sleep(period - spent);
                }
            }
        })
        .expect("не удалось запустить поток сбора данных");
}

/// Поднимает приоритет нашему окну WebView2 (это дочерние процессы msedgewebview2),
/// иначе под полной нагрузкой интерфейс не успевает перерисовываться.
fn boost_own_tree(snap: &Snapshot, boosted: &mut HashSet<u32>) {
    let me = std::process::id();
    let mut tree: HashSet<u32> = HashSet::from([me]);
    // Несколько проходов хватает: глубина дерева WebView2 — 2–3 уровня.
    for _ in 0..4 {
        for p in &snap.processes {
            if let Some(pp) = p.ppid {
                if tree.contains(&pp) {
                    tree.insert(p.pid);
                }
            }
        }
    }
    boosted.retain(|pid| tree.contains(pid));
    for pid in tree {
        if pid != me && boosted.insert(pid) {
            let _ = crate::winsys::set_priority(pid, "above");
        }
    }
}

fn sample(c: &mut Ctx) -> Snapshot {
    let dt = c.last.elapsed().as_secs_f64().max(0.2);
    c.last = Instant::now();

    c.sys.refresh_cpu_all();
    c.sys.refresh_memory();
    c.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, c.kind);
    c.nets.refresh(true);
    if c.tick % 10 == 0 {
        c.disks.refresh(true);
    }

    let ncpu = c.sys.cpus().len().max(1) as f32;
    let mut disk_r = 0u64;
    let mut disk_w = 0u64;
    let now = now_ts();
    let sample_leak = now - c.last_leak >= 10;
    if sample_leak {
        c.last_leak = now;
    }
    if c.tick % 3 == 0 {
        c.win_pids = crate::procmeta::window_pids();
    }

    let fin = |v: f32| if v.is_finite() { v } else { 0.0 };
    let mem_hist = &mut c.mem_hist;
    let win_pids = &c.win_pids;
    let mut processes: Vec<ProcInfo> = c
        .sys
        .processes()
        .values()
        .map(|p| {
            let du = p.disk_usage();
            disk_r = disk_r.saturating_add(du.read_bytes);
            disk_w = disk_w.saturating_add(du.written_bytes);
            let pid = p.pid().as_u32();
            let mem = p.memory();
            if sample_leak {
                let h = mem_hist.entry(pid).or_default();
                h.push_back(mem);
                if h.len() > LEAK_WINDOW {
                    h.pop_front();
                }
            }
            ProcInfo {
                pid,
                ppid: p.parent().map(|x| x.as_u32()),
                name: p.name().to_string_lossy().into_owned(),
                exe: p.exe().map(|e| e.to_string_lossy().into_owned()),
                cpu: fin(p.cpu_usage() / ncpu).clamp(0.0, 100.0),
                mem,
                read_bps: (du.read_bytes as f64 / dt) as u64,
                write_bps: (du.written_bytes as f64 / dt) as u64,
                status: format!("{:?}", p.status()),
                start_time: p.start_time(),
                leak: false,
                window: win_pids.contains(&pid),
            }
        })
        .collect();

    if sample_leak {
        let alive: HashSet<u32> = processes.iter().map(|p| p.pid).collect();
        mem_hist.retain(|pid, _| alive.contains(pid));
    }
    for p in processes.iter_mut() {
        if let Some(h) = mem_hist.get(&p.pid) {
            if h.len() == LEAK_WINDOW {
                let grows = h.iter().zip(h.iter().skip(1)).all(|(a, b)| b >= a);
                if let (Some(first), Some(lastv)) = (h.front(), h.back()) {
                    p.leak = grows && lastv.saturating_sub(*first) >= LEAK_MIN_GROWTH;
                }
            }
        }
    }
    processes.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));

    let (mut rx, mut tx) = (0u64, 0u64);
    for (_, d) in c.nets.iter() {
        rx = rx.saturating_add(d.received());
        tx = tx.saturating_add(d.transmitted());
    }

    c.seq += 1;
    let cpus = c.sys.cpus();
    Snapshot {
        seq: c.seq,
        ts: now_ts(),
        cpu_total: fin(c.sys.global_cpu_usage()).clamp(0.0, 100.0),
        cpu_cores: cpus.iter().map(|x| fin(x.cpu_usage()).clamp(0.0, 100.0)).collect(),
        cpu_freq_mhz: cpus.iter().map(|x| x.frequency()).max().unwrap_or(0),
        cpu_brand: cpus.first().map(|x| x.brand().trim().to_string()).unwrap_or_default(),
        mem_used: c.sys.used_memory(),
        mem_total: c.sys.total_memory(),
        swap_used: c.sys.used_swap(),
        swap_total: c.sys.total_swap(),
        disk_read_bps: (disk_r as f64 / dt) as u64,
        disk_write_bps: (disk_w as f64 / dt) as u64,
        net_rx_bps: (rx as f64 / dt) as u64,
        net_tx_bps: (tx as f64 / dt) as u64,
        gpu: c.gpu.as_ref().and_then(|g| g.read()),
        disks: c
            .disks
            .iter()
            .map(|d| DiskSpace {
                mount: d.mount_point().to_string_lossy().into_owned(),
                total: d.total_space(),
                free: d.available_space(),
            })
            .collect(),
        // Датчики температуры Windows отдаёт через WMI, а он под нагрузкой может
        // зависать на секунды — поэтому их не опрашиваем (температура GPU есть через NVML).
        temps: Vec::new(),
        uptime: System::uptime(),
        processes,
    }
}
