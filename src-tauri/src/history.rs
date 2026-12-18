//! История нагрузки в SQLite: общие показатели и самые прожорливые процессы
//! каждые 5 секунд. Хранится 30 дней.

use crate::sampler::{now_ts, Snapshot};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::Path;

const KEEP_DAYS: i64 = 30;

pub struct History {
    db: Connection,
    last_cleanup: i64,
}

#[derive(Serialize)]
pub struct TotalPoint {
    pub ts: i64,
    pub cpu: f64,
    pub mem: f64,
    pub disk: f64,
    pub net: f64,
    pub gpu: f64,
}

#[derive(Serialize)]
pub struct TopRow {
    pub name: String,
    pub avg_cpu: f64,
    pub max_cpu: f64,
    pub avg_mem: f64,
    pub max_mem: f64,
    pub seen: i64,
}

impl History {
    pub fn open(dir: &Path) -> rusqlite::Result<Self> {
        let _ = std::fs::create_dir_all(dir);
        let db = Connection::open(dir.join("history.db"))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS totals(
                ts INTEGER PRIMARY KEY, cpu REAL, mem_used INTEGER, mem_total INTEGER,
                disk INTEGER, net INTEGER, gpu REAL);
             CREATE TABLE IF NOT EXISTS top(
                ts INTEGER, name TEXT, cpu REAL, mem INTEGER);
             CREATE INDEX IF NOT EXISTS top_ts ON top(ts);",
        )?;
        Ok(Self { db, last_cleanup: 0 })
    }

    pub fn record(&mut self, s: &Snapshot) {
        let tx = match self.db.transaction() {
            Ok(t) => t,
            Err(_) => return,
        };
        let _ = tx.execute(
            "INSERT OR REPLACE INTO totals VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                s.ts,
                s.cpu_total as f64,
                s.mem_used as i64,
                s.mem_total as i64,
                (s.disk_read_bps + s.disk_write_bps) as i64,
                (s.net_rx_bps + s.net_tx_bps) as i64,
                s.gpu.as_ref().map(|g| g.util as f64).unwrap_or(0.0)
            ],
        );

        // По 8 самых тяжёлых процессов по CPU и по памяти (одноимённые склеиваем).
        let mut agg: std::collections::HashMap<&str, (f32, u64)> = Default::default();
        for p in &s.processes {
            if p.pid == 0 {
                continue;
            }
            let e = agg.entry(p.name.as_str()).or_insert((0.0, 0));
            e.0 += p.cpu;
            e.1 += p.mem;
        }
        let mut v: Vec<_> = agg.into_iter().collect();
        let mut keep: std::collections::HashSet<&str> = Default::default();
        v.sort_by(|a, b| b.1 .0.partial_cmp(&a.1 .0).unwrap_or(std::cmp::Ordering::Equal));
        keep.extend(v.iter().take(8).map(|x| x.0));
        v.sort_by(|a, b| b.1 .1.cmp(&a.1 .1));
        keep.extend(v.iter().take(8).map(|x| x.0));
        if let Ok(mut st) = tx.prepare_cached("INSERT INTO top VALUES (?1,?2,?3,?4)") {
            for (name, (cpu, mem)) in v.iter().filter(|x| keep.contains(x.0)) {
                let _ = st.execute(params![s.ts, name, *cpu as f64, *mem as i64]);
            }
        }
        let _ = tx.commit();

        if s.ts - self.last_cleanup > 3600 {
            self.last_cleanup = s.ts;
            let cut = now_ts() - KEEP_DAYS * 86400;
            let _ = self.db.execute("DELETE FROM totals WHERE ts < ?1", [cut]);
            let _ = self.db.execute("DELETE FROM top WHERE ts < ?1", [cut]);
        }
    }

    /// Точки для графика, усреднённые до `points` штук.
    pub fn totals(&self, from: i64, to: i64, points: i64) -> rusqlite::Result<Vec<TotalPoint>> {
        let bucket = ((to - from) / points.max(1)).max(5);
        let mut st = self.db.prepare(
            "SELECT (ts/?3)*?3 AS b, AVG(cpu), AVG(100.0*mem_used/mem_total), AVG(disk), AVG(net), AVG(gpu)
             FROM totals WHERE ts BETWEEN ?1 AND ?2 GROUP BY b ORDER BY b",
        )?;
        let rows = st.query_map(params![from, to, bucket], |r| {
            Ok(TotalPoint {
                ts: r.get(0)?,
                cpu: r.get(1)?,
                mem: r.get(2)?,
                disk: r.get(3)?,
                net: r.get(4)?,
                gpu: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    /// Кто грузил компьютер за период.
    pub fn top(&self, from: i64, to: i64) -> rusqlite::Result<Vec<TopRow>> {
        let total: i64 = self.db.query_row(
            "SELECT COUNT(*) FROM totals WHERE ts BETWEEN ?1 AND ?2",
            params![from, to],
            |r| r.get(0),
        )?;
        let total = total.max(1) as f64;
        let mut st = self.db.prepare(
            "SELECT name, SUM(cpu), MAX(cpu), SUM(mem), MAX(mem), COUNT(*)
             FROM top WHERE ts BETWEEN ?1 AND ?2 GROUP BY name
             ORDER BY SUM(cpu) DESC LIMIT 25",
        )?;
        let rows = st.query_map(params![from, to], |r| {
            let sum_cpu: f64 = r.get(1)?;
            let sum_mem: f64 = r.get(3)?;
            Ok(TopRow {
                name: r.get(0)?,
                avg_cpu: sum_cpu / total,
                max_cpu: r.get(2)?,
                avg_mem: sum_mem / total,
                max_mem: r.get(4)?,
                seen: r.get(5)?,
            })
        })?;
        rows.collect()
    }
}
