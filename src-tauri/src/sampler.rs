//! Сбор данных о системе раз в секунду: процессы, CPU, память, диск, сеть, GPU.

use crate::gpu::Gpu;
use crate::history::History;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{
    Components, Networks, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind,
};
use tauri::{AppHandle, Emitter};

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

pub fn start(app: AppHandle, shared: Shared, history: Arc<Mutex<History>>, interval_ms: Arc<AtomicU64>) {
    std::thread::spawn(move || {
        let mut sys = System::new();
        let mut nets = Networks::new_with_refreshed_list();
        let mut comps = Components::new_with_refreshed_list();
        let mut disks = sysinfo::Disks::new_with_refreshed_list();
        let gpu = Gpu::new();
        let kind = ProcessRefreshKind::nothing()
            .with_cpu()
            .with_memory()
            .with_disk_usage()
            .with_exe(UpdateKind::OnlyIfNotSet);

        sys.refresh_cpu_all();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        std::thread::sleep(Duration::from_millis(500));

        let mut mem_hist: HashMap<u32, VecDeque<u64>> = HashMap::new();
        let mut win_pids = crate::procmeta::window_pids();
        let mut last_hist = 0i64;
        let mut last_leak = 0i64;
        let mut tick: u64 = 0;
        let mut last = Instant::now();

        loop {
            let started = Instant::now();
            let dt = last.elapsed().as_secs_f64().max(0.2);
            last = Instant::now();

            sys.refresh_cpu_all();
            sys.refresh_memory();
            sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
            nets.refresh(true);
            if tick % 5 == 0 {
                comps.refresh(true);
                disks.refresh(true);
            }

            let ncpu = sys.cpus().len().max(1) as f32;
            let mut disk_r = 0u64;
            let mut disk_w = 0u64;
            let now = now_ts();
            let sample_leak = now - last_leak >= 10;
            if sample_leak {
                last_leak = now;
            }
            if tick % 2 == 0 {
                win_pids = crate::procmeta::window_pids();
            }

            let mut processes: Vec<ProcInfo> = sys
                .processes()
                .values()
                .map(|p| {
                    let du = p.disk_usage();
                    disk_r += du.read_bytes;
                    disk_w += du.written_bytes;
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
                        cpu: (p.cpu_usage() / ncpu).min(100.0),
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
                let alive: std::collections::HashSet<u32> =
                    processes.iter().map(|p| p.pid).collect();
                mem_hist.retain(|pid, _| alive.contains(pid));
            }
            for p in processes.iter_mut() {
                if let Some(h) = mem_hist.get(&p.pid) {
                    if h.len() == LEAK_WINDOW {
                        let grows = h.iter().zip(h.iter().skip(1)).all(|(a, b)| b >= a);
                        let first = *h.front().unwrap();
                        let lastv = *h.back().unwrap();
                        p.leak = grows && lastv.saturating_sub(first) >= LEAK_MIN_GROWTH;
                    }
                }
            }
            processes.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));

            let (mut rx, mut tx) = (0u64, 0u64);
            for (_, d) in nets.iter() {
                rx += d.received();
                tx += d.transmitted();
            }

            let cpus = sys.cpus();
            let snap = Snapshot {
                ts: now_ts(),
                cpu_total: sys.global_cpu_usage(),
                cpu_cores: cpus.iter().map(|c| c.cpu_usage()).collect(),
                cpu_freq_mhz: cpus.iter().map(|c| c.frequency()).max().unwrap_or(0),
                cpu_brand: cpus.first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
                mem_used: sys.used_memory(),
                mem_total: sys.total_memory(),
                swap_used: sys.used_swap(),
                swap_total: sys.total_swap(),
                disk_read_bps: (disk_r as f64 / dt) as u64,
                disk_write_bps: (disk_w as f64 / dt) as u64,
                net_rx_bps: (rx as f64 / dt) as u64,
                net_tx_bps: (tx as f64 / dt) as u64,
                gpu: gpu.as_ref().and_then(|g| g.read()),
                disks: disks
                    .iter()
                    .map(|d| DiskSpace {
                        mount: d.mount_point().to_string_lossy().into_owned(),
                        total: d.total_space(),
                        free: d.available_space(),
                    })
                    .collect(),
                temps: comps
                    .iter()
                    .filter_map(|c| {
                        c.temperature()
                            .filter(|t| t.is_finite() && *t > 0.0)
                            .map(|t| Temp { label: c.label().to_string(), celsius: t })
                    })
                    .collect(),
                uptime: System::uptime(),
                processes,
            };

            if snap.ts - last_hist >= 5 {
                last_hist = snap.ts;
                if let Ok(mut h) = history.lock() {
                    h.record(&snap);
                }
            }

            let _ = app.emit("snapshot", &snap);
            if let Ok(mut w) = shared.write() {
                *w = snap;
            }

            tick = tick.wrapping_add(1);
            let period = Duration::from_millis(interval_ms.load(Ordering::Relaxed).clamp(250, 10_000));
            let spent = started.elapsed();
            if spent < period {
                std::thread::sleep(period - spent);
            }
        }
    });
}
