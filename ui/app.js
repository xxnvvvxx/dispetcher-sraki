"use strict";

/* =====================================================================
   Общее
   ===================================================================== */

const T = window.__TAURI__;
const invoke = (cmd, args) => (T ? T.core.invoke(cmd, args) : Promise.reject("Tauri не найден"));
const listen = (ev, cb) => (T ? T.event.listen(ev, cb) : Promise.resolve());
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];

const UNITS = ["Б", "КБ", "МБ", "ГБ", "ТБ"];
function splitB(b) {
  let i = 0, v = +b || 0;
  while (v >= 1024 && i < UNITS.length - 1) { v /= 1024; i++; }
  return [v >= 100 || i === 0 ? v.toFixed(0) : v.toFixed(1), UNITS[i]];
}
const fmtB = (b) => (b == null || isNaN(b) ? "—" : splitB(b).join(" "));
const fmtR = (b) => fmtB(b) + "/с";
const fmtP = (p) => (p == null || isNaN(p) ? "—" : (p < 10 ? p.toFixed(1) : p.toFixed(0)) + "%");
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const fmtTime = (ts, withDate) => {
  const d = new Date(ts * 1000);
  const t = d.toLocaleTimeString("ru-RU", { hour: "2-digit", minute: "2-digit" });
  return withDate ? d.toLocaleDateString("ru-RU", { day: "2-digit", month: "2-digit" }) + " " + t : t;
};
const fmtUptime = (s) => {
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
  return (d ? d + " д " : "") + h + " ч " + m + " мин";
};
const plural = (n, one, few, many) => {
  const a = n % 10, b = n % 100;
  return a === 1 && b !== 11 ? one : a >= 2 && a <= 4 && (b < 12 || b > 14) ? few : many;
};

let toastTimer;
function toast(msg, err) {
  const t = $("#toast");
  t.textContent = msg;
  t.className = "toast show" + (err ? " err" : "");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.className = "toast"), 3500);
}
const fail = (e) => toast(String(e), true);

const cssVar = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();
function rgba(color, a) {
  const c = color.replace("#", "");
  if (c.length === 6 || c.length === 3) {
    const f = c.length === 3 ? c.split("").map((x) => x + x).join("") : c;
    const n = parseInt(f, 16);
    return `rgba(${(n >> 16) & 255},${(n >> 8) & 255},${n & 255},${a})`;
  }
  return color;
}

/* =====================================================================
   Темы
   ===================================================================== */

const THEME_KEYS = [
  ["--bg", "Фон окна"], ["--bg2", "Панели"], ["--bg3", "Кнопки и выделения"], ["--text", "Текст"],
  ["--accent", "Акцент"], ["--heat", "Подсветка нагрузки"], ["--c-cpu", "ЦП"], ["--c-mem", "Память"],
  ["--c-disk", "Диск"], ["--c-net", "Сеть"], ["--c-gpu", "Видеокарта"],
];

const PRESETS = {
  graphite: { name: "Графит", v: { "--bg": "#1c1d21", "--bg2": "#24262b", "--bg3": "#2e3137", "--text": "#e8e9ec", "--accent": "#4cc2ff", "--heat": "#c58a2e", "--c-cpu": "#36b4e6", "--c-mem": "#9d8cff", "--c-disk": "#f0a63a", "--c-net": "#3fd08f", "--c-gpu": "#ff5c8a" } },
  sraka: { name: "Срака", v: { "--bg": "#16110e", "--bg2": "#1f1915", "--bg3": "#2a221c", "--text": "#efe6dc", "--accent": "#f0753f", "--heat": "#b4622c", "--c-cpu": "#f2a541", "--c-mem": "#e9576b", "--c-disk": "#c98bff", "--c-net": "#7ce28c", "--c-gpu": "#ff8f5a" } },
  midnight: { name: "Полночь", v: { "--bg": "#0d1220", "--bg2": "#131a2c", "--bg3": "#1c2640", "--text": "#e3e9f7", "--accent": "#6c8cff", "--heat": "#3d5bd1", "--c-cpu": "#5aa9ff", "--c-mem": "#b28cff", "--c-disk": "#ffb35c", "--c-net": "#4fd1c5", "--c-gpu": "#ff6b9a" } },
  neon: { name: "Неон", v: { "--bg": "#09090f", "--bg2": "#11111a", "--bg3": "#1b1b2a", "--text": "#f1f0ff", "--accent": "#ff2bd6", "--heat": "#8a2be2", "--c-cpu": "#00e5ff", "--c-mem": "#ff2bd6", "--c-disk": "#ffe600", "--c-net": "#39ff88", "--c-gpu": "#ff6a00" } },
  forest: { name: "Лес", v: { "--bg": "#0f1511", "--bg2": "#162019", "--bg3": "#1f2b23", "--text": "#e4efe6", "--accent": "#5fd38a", "--heat": "#3e8a5a", "--c-cpu": "#5fd38a", "--c-mem": "#a7d86a", "--c-disk": "#e8b65a", "--c-net": "#4fb4d3", "--c-gpu": "#d36a8f" } },
  light: { name: "Светлая", v: { "--bg": "#f1f2f5", "--bg2": "#ffffff", "--bg3": "#e9ebf0", "--text": "#1d2026", "--accent": "#0b6bde", "--heat": "#f2b74a", "--c-cpu": "#0a84d6", "--c-mem": "#7a5af5", "--c-disk": "#e08a00", "--c-net": "#12a36b", "--c-gpu": "#e0446c" } },
};

function themeVars(s) {
  if (s.theme === "custom") return Object.assign({}, PRESETS.graphite.v, s.custom || {});
  return (PRESETS[s.theme] || PRESETS.graphite).v;
}
function isLight(hex) {
  const c = rgba(hex, 1).match(/\d+/g);
  if (!c) return false;
  return 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2] > 150;
}
function applyTheme() {
  const v = themeVars(S);
  for (const [k, val] of Object.entries(v)) document.documentElement.style.setProperty(k, val);
  document.documentElement.classList.toggle("light", isLight(v["--bg"]));
  redrawAll();
}

/* =====================================================================
   Настройки
   ===================================================================== */

let S = { hotkey: "Ctrl+Alt+D", theme: "graphite", custom: {}, autostart: false, close_to_tray: true, refresh_ms: 1000, details: true, view: "groups", high_priority: true, battery_bar: true, battery_bar_offset: 0, battery_tray: false, battery_hidden: [], battery_low: 15, auto_update: true };

async function saveSettings(patch) {
  const next = Object.assign({}, S, patch);
  try {
    S = await invoke("save_settings", { new: next });
  } catch (e) {
    if (!T) { S = next; } else { fail(e); throw e; }
  }
  applySettings();
}

function applySettings() {
  applyTheme();
  P.view = S.view || "groups";
  $$("#view button").forEach((b) => b.classList.toggle("on", b.dataset.v === P.view));
  $("#details").classList.toggle("hidden", !S.details);
  $("#toggle-details").classList.toggle("on", !!S.details);
  const sec = S.refresh_ms / 1000;
  $("#st-refresh-label").textContent = `Обновление каждые ${String(sec).replace(".", ",")} с`;
  renderSettings();
  renderProcs();
}

/* =====================================================================
   Окно и вкладки
   ===================================================================== */

const win = T && T.window && T.window.getCurrentWindow ? T.window.getCurrentWindow() : null;
$("#w-min").onclick = () => win && win.minimize();
$("#w-max").onclick = () => win && win.toggleMaximize();
$("#w-close").onclick = () => win && win.close();

let activeTab = "procs";
function openTab(name) {
  activeTab = name;
  $$(".tab").forEach((x) => x.classList.toggle("on", x.dataset.tab === name));
  $$(".page").forEach((p) => p.classList.toggle("on", p.id === name));
  $("#proc-tools").style.visibility = name === "procs" ? "visible" : "hidden";
  hideMenu();
  if (name === "procs") renderProcs();
  if (name === "perf") drawPerf();
  if (name === "hist") loadHistory();
  if (name === "net") loadNet();
  if (name === "startup") loadStartup();
  if (name === "devices") loadBatteries();
}
$$(".tab").forEach((b) => b.addEventListener("click", () => openTab(b.dataset.tab)));

let Q = "";
$("#q").addEventListener("input", (e) => {
  Q = e.target.value;
  if (activeTab === "procs") renderProcs();
  if (activeTab === "net") renderNet();
  if (activeTab === "startup") renderStartup();
});
document.addEventListener("keydown", (e) => {
  if (HK.recording) return;
  if (e.ctrlKey && e.key.toLowerCase() === "f" || e.ctrlKey && e.code === "KeyF") {
    e.preventDefault();
    $("#q").focus();
    $("#q").select();
  }
  if (e.key === "Escape") { hideMenu(); if (document.activeElement === $("#q")) { $("#q").value = ""; Q = ""; renderProcs(); } }
  if (activeTab === "procs" && e.key === "Delete" && document.activeElement.tagName !== "INPUT") killSel(false);
});

/* =====================================================================
   График на canvas
   ===================================================================== */

class Chart {
  constructor(canvas, opts = {}) {
    this.c = canvas;
    this.h = +canvas.getAttribute("height") || 120;
    canvas.style.height = this.h + "px";
    this.o = Object.assign({ max: 100, colors: ["--c-cpu"], fmt: fmtP, timeAxis: false, minMax: 1, grid: true, label: true }, opts);
    this.series = [];
    this.xs = null;
    this.hover = -1;
    if (this.o.onHover || this.o.onClick) {
      canvas.addEventListener("mousemove", (e) => this._move(e));
      canvas.addEventListener("mouseleave", () => { this.hover = -1; $("#tip").style.display = "none"; this.draw(); });
      canvas.addEventListener("click", () => { if (this.hover >= 0 && this.o.onClick) this.o.onClick(this.hover); });
    }
  }
  set(series, xs) { this.series = series; this.xs = xs || null; this.draw(); }
  maxValue() {
    if (this.o.max != null) return this.o.max;
    let m = this.o.minMax;
    for (const s of this.series) for (const v of s) if (v > m) m = v;
    return m * 1.15;
  }
  _move(e) {
    const n = this.series[0]?.length || 0;
    if (!n) return;
    const r = this.c.getBoundingClientRect();
    this.hover = Math.max(0, Math.min(n - 1, Math.round(((e.clientX - r.left) / r.width) * (n - 1))));
    this.draw();
    if (this.o.onHover) {
      const tip = $("#tip");
      tip.innerHTML = this.o.onHover(this.hover);
      tip.style.display = "block";
      tip.style.left = Math.min(e.clientX + 14, innerWidth - tip.offsetWidth - 8) + "px";
      tip.style.top = e.clientY + 14 + "px";
    }
  }
  draw() {
    const c = this.c, dpr = devicePixelRatio || 1;
    const w = c.clientWidth, h = this.h;
    if (!w) return;
    if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) { c.width = Math.round(w * dpr); c.height = Math.round(h * dpr); }
    const g = c.getContext("2d");
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);
    const text = cssVar("--text") || "#ddd";
    const bottom = this.o.timeAxis ? h - 16 : h;
    const max = this.maxValue();

    if (this.o.grid) {
      g.strokeStyle = rgba(text, 0.07);
      g.lineWidth = 1;
      for (let i = 1; i < 4; i++) {
        const y = Math.round((bottom * i) / 4) + 0.5;
        g.beginPath(); g.moveTo(0, y); g.lineTo(w, y); g.stroke();
      }
    }
    if (this.o.label) {
      g.fillStyle = rgba(text, 0.45);
      g.font = "11px Segoe UI, sans-serif";
      g.fillText(this.o.fmt(max), 4, 12);
    }

    this.series.forEach((s, si) => {
      const n = s.length;
      if (n < 2) return;
      const col = cssVar(this.o.colors[si % this.o.colors.length]) || "#4cc2ff";
      const X = (i) => (i / (n - 1)) * w;
      const Y = (v) => bottom - Math.min(1, (v || 0) / max) * (bottom - 3) - 1;
      g.beginPath();
      g.moveTo(X(0), Y(s[0]));
      for (let i = 1; i < n; i++) g.lineTo(X(i), Y(s[i]));
      g.strokeStyle = col;
      g.lineWidth = 1.5;
      g.lineJoin = "round";
      g.stroke();
      g.lineTo(w, bottom); g.lineTo(0, bottom); g.closePath();
      const grad = g.createLinearGradient(0, 0, 0, bottom);
      grad.addColorStop(0, rgba(col, si === 0 ? 0.32 : 0.18));
      grad.addColorStop(1, rgba(col, 0.02));
      g.fillStyle = grad;
      g.fill();
    });

    if (this.o.timeAxis && this.xs && this.xs.length > 1) {
      const n = this.xs.length, span = this.xs[n - 1] - this.xs[0];
      g.fillStyle = rgba(text, 0.45);
      for (let k = 0; k <= 5; k++) {
        const i = Math.round((k / 5) * (n - 1));
        const txt = fmtTime(this.xs[i], span > 86400);
        const x = (i / (n - 1)) * w;
        const tw = g.measureText(txt).width;
        g.fillText(txt, Math.max(0, Math.min(w - tw, x - tw / 2)), h - 3);
      }
    }
    if (this.hover >= 0 && this.series[0]) {
      const n = this.series[0].length;
      const x = Math.round((this.hover / (n - 1)) * w) + 0.5;
      g.strokeStyle = rgba(text, 0.35);
      g.beginPath(); g.moveTo(x, 0); g.lineTo(x, bottom); g.stroke();
    }
  }
}

/* =====================================================================
   Снимки системы
   ===================================================================== */

let snap = null;
const N = 120;
const ring = { cpu: [], mem: [], gpu: [], dr: [], dw: [], nr: [], nt: [], disk: [], net: [] };
const push = (k, v) => { ring[k].push(v); if (ring[k].length > N) ring[k].shift(); };

const spark = {};
$$(".metric").forEach((m) => {
  const k = m.dataset.k;
  spark[k] = new Chart($("canvas", m), { colors: ["--c-" + k], grid: false, label: false, max: k === "cpu" || k === "gpu" ? 100 : null, minMax: k === "mem" ? 1 : 64 * 1024 });
  m.addEventListener("click", () => openTab("perf"));
});

function onSnap(s) {
  snap = s;
  const memPct = s.mem_total ? (100 * s.mem_used) / s.mem_total : 0;
  push("cpu", s.cpu_total); push("mem", memPct); push("gpu", s.gpu ? s.gpu.util : 0);
  push("dr", s.disk_read_bps); push("dw", s.disk_write_bps);
  push("nr", s.net_rx_bps); push("nt", s.net_tx_bps);
  push("disk", s.disk_read_bps + s.disk_write_bps); push("net", s.net_rx_bps + s.net_tx_bps);
  requestMeta(s.processes);
  renderStrip();
  renderStatus();
  if (activeTab === "procs") renderProcs();
  if (activeTab === "perf") drawPerf();
}

function setMetric(k, val, unit, sub, scale) {
  const m = $(`.metric[data-k="${k}"]`);
  $(".m-v b", m).textContent = val;
  $(".m-v small", m).textContent = unit;
  $(".m-sub", m).textContent = sub;
  if (scale != null) $(".m-scale", m).textContent = scale;
}
function renderStrip() {
  const s = snap;
  if (!s) return;
  const cpuSub = [s.cpu_freq_mhz ? (s.cpu_freq_mhz / 1000).toFixed(2) + " ГГц" : "", s.cpu_cores.length + " " + plural(s.cpu_cores.length, "поток", "потока", "потоков")].filter(Boolean).join(" · ");
  setMetric("cpu", Math.round(s.cpu_total), "%", cpuSub);
  const [u] = splitB(s.mem_used), [t, tu] = splitB(s.mem_total);
  setMetric("mem", u, "/ " + t + " " + tu, fmtP((100 * s.mem_used) / s.mem_total) + " занято", t + " " + tu);
  const [dv, du] = splitB(s.disk_read_bps + s.disk_write_bps);
  setMetric("disk", dv, du + "/с", `Чтение ${fmtR(s.disk_read_bps)} · Запись ${fmtR(s.disk_write_bps)}`, fmtR(spark.disk.maxValue()));
  const [nv, nu] = splitB(s.net_rx_bps + s.net_tx_bps);
  setMetric("net", nv, nu + "/с", `↓ ${fmtR(s.net_rx_bps)}  ↑ ${fmtR(s.net_tx_bps)}`, fmtR(spark.net.maxValue()));
  if (s.gpu) {
    const g = s.gpu;
    setMetric("gpu", g.util, "%", [g.temp != null ? g.temp + " °C" : "", g.power_w != null ? g.power_w.toFixed(0) + " Вт" : "", fmtB(g.mem_used) + " видеопамяти"].filter(Boolean).join(" · "));
  } else setMetric("gpu", "—", "", "NVIDIA не найдена");
  spark.cpu.set([ring.cpu]); spark.mem.set([ring.mem]); spark.gpu.set([ring.gpu]);
  spark.disk.set([ring.disk]); spark.net.set([ring.net]);
}

function renderStatus() {
  const s = snap;
  $("#st-procs").textContent = `Процессов: ${s.processes.length}`;
  const apps = new Set(s.processes.filter((p) => p.window).map((p) => p.name)).size;
  $("#st-apps").textContent = `Приложений: ${apps}`;
  $("#st-up").textContent = `Время работы: ${fmtUptime(s.uptime)}`;
}

/* Забираем данные сами, а не ждём, пока их пришлют: следующий запрос уходит только
   после того, как предыдущий снимок отрисован. Раньше снимки приходили каждую секунду
   независимо от того, успевает ли окно, и под полной нагрузкой копились в очереди —
   окно зависало, а потом падало. */
let lastSeq = 0;
let polling = false;
async function poll() {
  if (polling) return;
  polling = true;
  const hidden = document.hidden;
  try {
    if (!hidden) {
      const s = await invoke("snapshot", { since: lastSeq });
      if (s) {
        lastSeq = s.seq;
        const t0 = performance.now();
        onSnap(s);
        renderCost = performance.now() - t0;
      }
    }
  } catch (e) {
    console.error(e);
  } finally {
    polling = false;
    // Если отрисовка тяжёлая (слабый ПК или полная нагрузка), сами сбавляем темп.
    const base = Math.max(250, (S.refresh_ms || 1000) / 2);
    const delay = hidden ? 1500 : Math.max(base, renderCost * 3);
    setTimeout(poll, delay);
  }
}
let renderCost = 0;
document.addEventListener("visibilitychange", () => { if (!document.hidden) { lastSeq = 0; } });
poll();

/* =====================================================================
   Иконки и описания процессов
   ===================================================================== */

const META = new Map(); // exe → { url, desc, company } | "pending"
let metaBusy = false;
function dataUrlToObjectUrl(d) {
  try {
    const bin = atob(d.split(",")[1]);
    const arr = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
    return URL.createObjectURL(new Blob([arr], { type: "image/png" }));
  } catch { return ""; }
}
async function requestMeta(procs) {
  if (metaBusy || !T) return;
  const want = [];
  for (const p of procs) if (p.exe && !META.has(p.exe) && !want.includes(p.exe)) { want.push(p.exe); if (want.length >= 40) break; }
  if (!want.length) return;
  metaBusy = true;
  want.forEach((w) => META.set(w, "pending"));
  try {
    const res = await invoke("proc_meta", { paths: want });
    for (const [exe, m] of Object.entries(res)) META.set(exe, { url: m.icon ? dataUrlToObjectUrl(m.icon) : "", desc: m.desc, company: m.company });
  } catch {
    want.forEach((w) => META.set(w, { url: "", desc: "", company: "" }));
  }
  metaBusy = false;
  if (activeTab === "procs") renderProcs();
}
const metaOf = (exe) => { const m = exe && META.get(exe); return m && m !== "pending" ? m : null; };
function iconHtml(exe, name, big) {
  const m = metaOf(exe);
  const sz = big ? ' style="width:32px;height:32px"' : "";
  if (m && m.url) return `<img src="${m.url}" alt=""${sz}>`;
  return `<span class="noicon"${sz}>${esc((name || "?")[0].toUpperCase())}</span>`;
}
const baseName = (n) => n.replace(/\.exe$/i, "");
function titleOf(exe, name) {
  const m = metaOf(exe);
  return m && m.desc ? m.desc : baseName(name);
}

/* =====================================================================
   Процессы
   ===================================================================== */

const P = { view: "groups", sort: { k: "cpu", asc: false }, sel: null, open: new Set(), closed: new Set(), catClosed: new Set(), rows: [] };

const CATS = [
  { key: "apps", label: "Приложения", color: "var(--accent)" },
  { key: "bg", label: "Фоновые процессы", color: "var(--c-gpu)" },
  { key: "win", label: "Процессы Windows", color: "var(--c-mem)" },
];
const isWinProc = (p) => !p.exe || /^[a-z]:\\windows\\/i.test(p.exe);

function sortFn() {
  const { k, asc } = P.sort, m = asc ? 1 : -1;
  return (a, b) => {
    let r;
    if (k === "name") r = a.title.localeCompare(b.title, "ru", { sensitivity: "base" });
    else r = (a[k] || 0) - (b[k] || 0);
    return r * m || a.pid - b.pid;
  };
}
function heat(kind, v) {
  const t = { cpu: [1.5, 8, 25], mem: [200 * 2 ** 20, 700 * 2 ** 20, 2 * 2 ** 30], io: [100 * 1024, 2 * 2 ** 20, 20 * 2 ** 20] }[kind];
  return v >= t[2] ? "h3" : v >= t[1] ? "h2" : v >= t[0] ? "h1" : "";
}
const sum = (list, k) => list.reduce((a, p) => a + (p[k] || 0), 0);

function decorate(p) {
  return { ...p, type: "proc", read: p.read_bps, write: p.write_bps, io: p.read_bps + p.write_bps, title: titleOf(p.exe, p.name) };
}
function matchQ(p, q) {
  return !q || p.name.toLowerCase().includes(q) || p.title.toLowerCase().includes(q) || String(p.pid) === q || (p.exe || "").toLowerCase().includes(q);
}

function buildRows() {
  if (!snap) return [];
  const q = Q.trim().toLowerCase();
  const procs = snap.processes.map(decorate);
  const cmp = sortFn();
  const rows = [];

  if (P.view === "flat") {
    procs.filter((p) => matchQ(p, q)).sort(cmp).forEach((p) => rows.push({ ...p, depth: 0 }));
    return rows;
  }

  if (P.view === "tree") {
    const byPid = new Map(procs.map((p) => [p.pid, p]));
    const kids = new Map(), roots = [];
    for (const p of procs) {
      if (p.ppid != null && p.ppid !== p.pid && byPid.has(p.ppid)) {
        if (!kids.has(p.ppid)) kids.set(p.ppid, []);
        kids.get(p.ppid).push(p);
      } else roots.push(p);
    }
    let keep = null;
    if (q) {
      keep = new Set();
      for (const p of procs) if (matchQ(p, q)) {
        let cur = p, guard = 0;
        while (cur && !keep.has(cur.pid) && guard++ < 64) { keep.add(cur.pid); cur = byPid.get(cur.ppid); }
      }
    }
    const seen = new Set();
    const walk = (list, depth) => {
      for (const p of list.sort(cmp)) {
        if ((keep && !keep.has(p.pid)) || seen.has(p.pid)) continue;
        seen.add(p.pid);
        const ch = kids.get(p.pid) || [];
        rows.push({ ...p, depth, hasKids: ch.length > 0 });
        if (ch.length && !P.closed.has(p.pid)) walk(ch, depth + 1);
      }
    };
    walk(roots, 0);
    return rows;
  }

  // Группы по имени, разложенные по категориям.
  const groups = new Map();
  for (const p of procs) {
    if (!groups.has(p.name)) groups.set(p.name, []);
    groups.get(p.name).push(p);
  }
  const buckets = { apps: [], bg: [], win: [] };
  for (const [name, list] of groups) {
    const cat = list.some((p) => p.window) ? "apps" : isWinProc(list[0]) ? "win" : "bg";
    const visible = q ? list.filter((p) => matchQ(p, q)) : list;
    if (!visible.length) continue;
    const item = list.length === 1
      ? { ...list[0], depth: 1 }
      : {
          type: "group", name, list, pid: list[0].pid, exe: list[0].exe, title: list[0].title, depth: 1,
          cpu: sum(list, "cpu"), mem: sum(list, "mem"), read: sum(list, "read"), write: sum(list, "write"), io: sum(list, "io"),
          leak: list.some((p) => p.leak),
        };
    buckets[cat].push(item);
  }
  for (const c of CATS) {
    const items = buckets[c.key].sort(cmp);
    if (!items.length) continue;
    const all = items.flatMap((i) => (i.type === "group" ? i.list : [i]));
    rows.push({ type: "cat", key: c.key, label: c.label, color: c.color, count: items.length, cpu: sum(all, "cpu"), mem: sum(all, "mem"), read: sum(all, "read"), write: sum(all, "write"), io: sum(all, "io") });
    if (P.catClosed.has(c.key) && !q) continue;
    for (const it of items) {
      rows.push(it);
      if (it.type === "group" && (P.open.has(it.name) || q)) it.list.sort(cmp).forEach((p) => rows.push({ ...p, depth: 2 }));
    }
  }
  return rows;
}

const selKey = (r) => (r.type === "group" ? "g:" + r.name : r.type === "proc" ? "p:" + r.pid : null);
const isSel = (r) => P.sel && selKey(r) === P.sel;

function cells(r) {
  const memPct = snap.mem_total ? (100 * r.mem) / snap.mem_total : 0;
  return (
    `<td class="muted">${r.type === "proc" ? r.pid : ""}</td>` +
    `<td class="${r.type === "cat" ? "" : heat("cpu", r.cpu)}">${fmtP(r.cpu)}</td>` +
    `<td class="${r.type === "cat" ? "" : heat("mem", r.mem)}" title="${fmtP(memPct)} памяти">${fmtB(r.mem)}</td>` +
    `<td class="${r.type === "cat" ? "" : heat("io", r.read)}">${r.read ? fmtR(r.read) : "0"}</td>` +
    `<td class="${r.type === "cat" ? "" : heat("io", r.write)}">${r.write ? fmtR(r.write) : "0"}</td>` +
    `<td class="${r.type === "cat" ? "" : heat("io", r.io)}">${r.io ? fmtR(r.io) : "0"}</td>`
  );
}

let mouseDown = false;
addEventListener("mousedown", () => (mouseDown = true), true);
addEventListener("mouseup", () => { mouseDown = false; }, true);
function renderProcs(force) {
  if (!snap) return;
  if (!force && (mouseDown || $("#ctx").style.display === "block")) return;
  const rows = (P.rows = buildRows());
  const html = [];
  rows.forEach((r, i) => {
    if (r.type === "cat") {
      const open = !P.catClosed.has(r.key) || Q;
      html.push(
        `<tr class="cat" data-i="${i}" style="--cc:${r.color}"><td class="l"><span class="nm"><span class="tw">${open ? "▾" : "▸"}</span><span class="sq"></span>${r.label}<span class="badge">${r.count}</span><span class="rule"></span></span></td>${cells(r)}</tr>`
      );
      return;
    }
    let tw = "";
    if (r.type === "group") tw = P.open.has(r.name) || Q ? "▾" : "▸";
    else if (P.view === "tree" && r.hasKids) tw = P.closed.has(r.pid) ? "▸" : "▾";
    const indent = P.view === "groups" ? (r.depth - 1) * 22 : r.depth * 18;
    const cnt = r.type === "group" ? `<span class="badge">${r.list.length}</span>` : "";
    const leak = r.leak ? `<span class="leak" title="Память растёт без остановки последние 5 минут">утечка?</span>` : "";
    const exeName = r.title !== baseName(r.name) ? `<span class="exe">${esc(r.name)}</span>` : "";
    html.push(
      `<tr data-i="${i}" class="${isSel(r) ? "sel" : ""}">` +
        `<td class="l name" title="${esc(r.exe || r.name)}"><span class="nm" style="padding-left:${indent}px"><span class="tw" data-tw="1">${tw}</span>${iconHtml(r.exe, r.name)}<span class="t">${esc(r.title)}${exeName}</span>${cnt}${leak}</span></td>` +
        cells(r) +
        `</tr>`
    );
  });
  $("#p-table tbody").innerHTML = html.join("");

  // Итоги в шапке
  const s = snap;
  const n = s.processes.length;
  const leaks = s.processes.filter((p) => p.leak).length;
  $("#t-count").innerHTML = `${n} ${plural(n, "процесс", "процесса", "процессов")}${leaks ? ` <span class="leak" title="Возможные утечки памяти">⚠ ${leaks}</span>` : ""}`;
  $("#t-cpu").textContent = fmtP(s.cpu_total);
  $("#t-mem").textContent = fmtP((100 * s.mem_used) / s.mem_total);
  $("#t-read").textContent = fmtR(s.disk_read_bps);
  $("#t-write").textContent = fmtR(s.disk_write_bps);
  $("#t-io").textContent = fmtR(s.disk_read_bps + s.disk_write_bps);
  renderDetails();
}

function selectedProcs() {
  if (!P.sel || !snap) return [];
  if (P.sel.startsWith("g:")) { const name = P.sel.slice(2); return snap.processes.filter((p) => p.name === name); }
  const pid = +P.sel.slice(2);
  return snap.processes.filter((p) => p.pid === pid);
}

$("#p-table tbody").addEventListener("click", (e) => {
  const tr = e.target.closest("tr");
  if (!tr) return;
  const r = P.rows[+tr.dataset.i];
  if (!r) return;
  if (r.type === "cat") {
    P.catClosed.has(r.key) ? P.catClosed.delete(r.key) : P.catClosed.add(r.key);
    renderProcs(true);
    return;
  }
  if (e.target.closest("[data-tw]")) {
    if (r.type === "group") P.open.has(r.name) ? P.open.delete(r.name) : P.open.add(r.name);
    else if (r.hasKids) P.closed.has(r.pid) ? P.closed.delete(r.pid) : P.closed.add(r.pid);
  }
  const k = selKey(r);
  P.sel = P.sel === k && !e.target.closest("[data-tw]") ? null : k;
  renderProcs(true);
});
$("#p-table tbody").addEventListener("dblclick", (e) => {
  const tr = e.target.closest("tr");
  const r = tr && P.rows[+tr.dataset.i];
  if (r && r.type === "group") { P.open.has(r.name) ? P.open.delete(r.name) : P.open.add(r.name); renderProcs(true); }
});

$("#p-table thead").addEventListener("click", (e) => {
  const th = e.target.closest("th");
  if (!th || !th.dataset.k) return;
  const k = th.dataset.k;
  P.sort = P.sort.k === k ? { k, asc: !P.sort.asc } : { k, asc: k === "name" || k === "pid" };
  $$("#p-table th").forEach((x) => { x.classList.toggle("sorted", x.dataset.k === P.sort.k); x.classList.toggle("asc", x.dataset.k === P.sort.k && P.sort.asc); });
  renderProcs(true);
});
$(`#p-table th[data-k="cpu"]`).classList.add("sorted");

$("#view").addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (b) saveSettings({ view: b.dataset.v });
});
$("#toggle-details").onclick = () => saveSettings({ details: !S.details });

async function killPids(pids, tree) {
  let ok = 0, err = null;
  for (const pid of pids) {
    try { ok += await invoke("kill", { pid, tree }); } catch (e) { err = e; }
  }
  if (ok) toast(`Завершено: ${ok} ${plural(ok, "процесс", "процесса", "процессов")}`);
  else if (err) fail(err);
}
async function killSel(tree) {
  const list = selectedProcs();
  if (!list.length) return;
  if (list.length > 1 && !confirm(`Завершить все процессы «${list[0].name}» (${list.length})?`)) return;
  if (tree && !confirm("Завершить процесс и всех его потомков?")) return;
  killPids(list.map((p) => p.pid), tree);
}
async function setPrio(level) {
  if (!level) return;
  if (level === "realtime" && !confirm("Приоритет «Реального времени» может подвесить систему. Точно?")) return;
  let ok = 0, err = null;
  for (const p of selectedProcs()) {
    try { await invoke("set_priority", { pid: p.pid, level }); ok++; } catch (x) { err = x; }
  }
  ok ? toast("Приоритет изменён") : fail(err);
}
const revealSel = () => { const p = selectedProcs()[0]; if (p && p.exe) invoke("reveal", { path: p.exe }).catch(fail); };

/* ---------- контекстное меню ---------- */

const PRIO = [["realtime", "Реального времени"], ["high", "Высокий"], ["above", "Выше среднего"], ["normal", "Обычный"], ["below", "Ниже среднего"], ["idle", "Низкий"]];
function hideMenu() { $("#ctx").style.display = "none"; }
document.addEventListener("click", (e) => { if (!e.target.closest("#ctx")) hideMenu(); });
$("#p-table tbody").addEventListener("contextmenu", (e) => {
  e.preventDefault();
  const tr = e.target.closest("tr");
  const r = tr && P.rows[+tr.dataset.i];
  if (!r || r.type === "cat") return;
  P.sel = selKey(r);
  renderProcs(true);
  const list = selectedProcs();
  const one = list.length === 1;
  const m = $("#ctx");
  m.innerHTML =
    `<button data-a="kill" class="danger">${one ? "Завершить" : "Завершить все (" + list.length + ")"}<span class="hint">Del</span></button>` +
    (one ? `<button data-a="tree">Завершить дерево процессов</button>` : "") +
    `<hr><button data-a="folder"${list[0] && list[0].exe ? "" : " disabled"}>Открыть расположение файла</button>` +
    `<button data-a="copy">Копировать путь</button>` +
    `<hr><div class="lbl">Приоритет</div>` +
    PRIO.map(([v, n]) => `<button data-p="${v}">${n}</button>`).join("");
  m.style.display = "block";
  const x = Math.min(e.clientX, innerWidth - m.offsetWidth - 6), y = Math.min(e.clientY, innerHeight - m.offsetHeight - 6);
  m.style.left = x + "px";
  m.style.top = y + "px";
});
$("#ctx").addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (!b) return;
  hideMenu();
  if (b.dataset.p) return setPrio(b.dataset.p);
  const a = b.dataset.a;
  if (a === "kill") killSel(false);
  if (a === "tree") killSel(true);
  if (a === "folder") revealSel();
  if (a === "copy") { const p = selectedProcs()[0]; if (p && p.exe) navigator.clipboard.writeText(p.exe).then(() => toast("Путь скопирован")); }
});

/* ---------- панель сведений ---------- */

const ICONS = {
  pc: '<svg viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/></svg>',
  cpu: '<svg viewBox="0 0 24 24"><rect x="6" y="6" width="12" height="12" rx="2"/><rect x="9.5" y="9.5" width="5" height="5"/><path d="M9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3"/></svg>',
  ram: '<svg viewBox="0 0 24 24"><rect x="3" y="7" width="18" height="10" rx="1.5"/><path d="M7 11v2M11 11v2M15 11v2M6 17v2M18 17v2"/></svg>',
  disk: '<svg viewBox="0 0 24 24"><rect x="3" y="6" width="18" height="12" rx="2"/><path d="M7 14h4"/><circle cx="17" cy="14" r="1"/></svg>',
  gpu: '<svg viewBox="0 0 24 24"><rect x="2.5" y="7" width="19" height="10" rx="2"/><circle cx="9" cy="12" r="2.5"/><circle cx="16" cy="12" r="2.5"/></svg>',
  net: '<svg viewBox="0 0 24 24"><path d="M2.5 9a14 14 0 0 1 19 0M5.5 12.5a9.5 9.5 0 0 1 13 0M8.5 16a5 5 0 0 1 7 0"/><circle cx="12" cy="19" r="1"/></svg>',
  os: '<svg viewBox="0 0 24 24"><path d="M3 5.5l7.5-1v7H3zM12.5 4.2L21 3v8.5h-8.5zM3 12.5h7.5v7L3 18.5zM12.5 12.5H21V21l-8.5-1.2z"/></svg>',
};
const hwCard = (ic, color, k, v, s) =>
  `<div class="hw"><div class="ic" style="--c:${color}">${ICONS[ic]}</div><div><div class="k">${esc(k)}</div><div class="v">${esc(v)}</div>${s ? `<div class="s">${s}</div>` : ""}</div></div>`;

let HW = null, hwLoading = false;
const MEMTYPE = { 20: "DDR", 21: "DDR2", 24: "DDR3", 26: "DDR4", 30: "LPDDR4", 34: "DDR5", 35: "LPDDR5" };
const arr = (x) => (x == null ? [] : Array.isArray(x) ? x : [x]);

function hardwareHtml() {
  if (!HW) {
    if (!hwLoading && T) {
      hwLoading = true;
      invoke("hardware").then((v) => { HW = v || {}; detailsKey = null; renderDetails(); }).catch(() => { HW = {}; });
    }
    return `<div class="d-tip">Собираю сведения о компьютере…</div>`;
  }
  const out = [];
  const cpu = arr(HW.cpu)[0];
  if (cpu) out.push(hwCard("cpu", "var(--c-cpu)", "Процессор", cpu.Name?.trim(), `${cpu.NumberOfCores} ${plural(cpu.NumberOfCores, "ядро", "ядра", "ядер")} · ${cpu.NumberOfLogicalProcessors} ${plural(cpu.NumberOfLogicalProcessors, "поток", "потока", "потоков")} · до ${(cpu.MaxClockSpeed / 1000).toFixed(2)} ГГц`));
  else if (snap) out.push(hwCard("cpu", "var(--c-cpu)", "Процессор", snap.cpu_brand, `${snap.cpu_cores.length} потоков`));

  const mem = arr(HW.mem);
  if (mem.length) {
    const total = mem.reduce((a, m) => a + (+m.Capacity || 0), 0);
    const type = MEMTYPE[mem[0].SMBIOSMemoryType] || "";
    const speed = mem[0].ConfiguredClockSpeed || mem[0].Speed;
    const slots = HW.slots || mem.length;
    let s = `${speed ? speed + " МТ/с · " : ""}Занято разъёмов: ${mem.length} из ${slots}`;
    if (mem.length === 1) s += `<br><span style="color:#ffb347">Одна планка — память работает в одноканальном режиме</span>`;
    out.push(hwCard("ram", "var(--c-mem)", "Память", `${Math.round(total / 2 ** 30)} ГБ ${type}`, s));
  } else if (snap) out.push(hwCard("ram", "var(--c-mem)", "Память", fmtB(snap.mem_total), ""));

  for (const d of arr(HW.disks)) {
    const kind = [d.MediaType && d.MediaType !== "Unspecified" ? d.MediaType : "", d.BusType].filter(Boolean).join(" · ");
    out.push(hwCard("disk", "var(--c-disk)", "Накопитель", d.FriendlyName, `${fmtB(+d.Size)}${kind ? " · " + esc(kind) : ""}`));
  }
  for (const g of arr(HW.gpu)) out.push(hwCard("gpu", "var(--c-gpu)", "Видеокарта", g.Name, g.DriverVersion ? "Драйвер " + esc(g.DriverVersion) : ""));
  for (const n of arr(HW.net)) out.push(hwCard("net", "var(--c-net)", "Сеть", n.InterfaceDescription || n.Name, esc([n.Name, n.LinkSpeed].filter(Boolean).join(" · "))));
  if (HW.os) out.push(hwCard("os", "var(--accent)", "Система", HW.os.Caption, `Сборка ${esc(HW.os.BuildNumber)}`));
  return out.join("");
}

let detailsKey = null;
function renderDetails() {
  const box = $("#details");
  if (!S.details || !snap) return;
  const list = selectedProcs();
  if (!list.length) {
    if (detailsKey !== "pc" || !HW) {
      detailsKey = "pc";
      box.innerHTML =
        `<div class="d-head">${ICONS.pc}<h2>Этот компьютер</h2></div>` +
        `<div class="d-tip">Щёлкни процесс, чтобы увидеть сведения о нём. Правый щелчок — меню действий. Повторный щелчок снимает выделение.</div>` +
        hardwareHtml();
    }
    return;
  }
  const p = list[0];
  const key = P.sel + ":" + list.length + ":" + !!metaOf(p.exe);
  if (detailsKey !== key) {
    detailsKey = key;
    const m = metaOf(p.exe) || {};
    const group = list.length > 1;
    box.innerHTML =
      `<div class="d-head">${iconHtml(p.exe, p.name, true)}<h2 title="${esc(titleOf(p.exe, p.name))}">${esc(titleOf(p.exe, p.name))}</h2></div>` +
      (m.company ? `<div class="hint">${esc(m.company)}</div>` : "") +
      `<div class="warn-box" data-f="leak" hidden>Память этого процесса растёт без остановки последние 5 минут — возможна утечка.</div>` +
      `<div class="kv">` +
      `<span>Файл</span><span>${esc(p.name)}</span>` +
      (group ? `<span>Процессов</span><span data-f="count"></span>` : `<span>PID</span><span>${p.pid}</span><span>Родитель</span><span>${p.ppid ?? "—"}</span>`) +
      `<span>ЦП</span><span data-f="cpu"></span><span>Память</span><span data-f="mem"></span>` +
      `<span>Чтение</span><span data-f="read"></span><span>Запись</span><span data-f="write"></span>` +
      (!group && p.start_time ? `<span>Запущен</span><span>${new Date(p.start_time * 1000).toLocaleString("ru-RU")}</span>` : "") +
      `<span>Путь</span><span>${esc(p.exe || "нет доступа")}</span>` +
      `</div>` +
      `<div class="d-actions">` +
      `<button class="btn danger" data-a="kill">${group ? "Завершить все" : "Завершить"}</button>` +
      `<button class="btn" data-a="tree"${group ? " disabled" : ""}>Завершить дерево</button>` +
      `<button class="btn wide" data-a="folder"${p.exe ? "" : " disabled"}>Открыть расположение файла</button>` +
      `<select class="wide" data-a="prio"><option value="">Изменить приоритет…</option>${PRIO.map(([v, n]) => `<option value="${v}">${n}</option>`).join("")}</select>` +
      `</div>`;
  }
  const f = (k) => $(`[data-f="${k}"]`, box);
  const memPct = (100 * sum(list, "mem")) / snap.mem_total;
  if (f("count")) f("count").textContent = list.length;
  f("cpu").textContent = fmtP(sum(list, "cpu"));
  f("mem").textContent = `${fmtB(sum(list, "mem"))} (${fmtP(memPct)})`;
  f("read").textContent = fmtR(sum(list, "read_bps"));
  f("write").textContent = fmtR(sum(list, "write_bps"));
  f("leak").hidden = !list.some((x) => x.leak);
}
$("#details").addEventListener("click", (e) => {
  const b = e.target.closest("button[data-a]");
  if (!b) return;
  if (b.dataset.a === "kill") killSel(false);
  if (b.dataset.a === "tree") killSel(true);
  if (b.dataset.a === "folder") revealSel();
});
$("#details").addEventListener("change", (e) => {
  if (e.target.dataset.a === "prio") { setPrio(e.target.value); e.target.value = ""; }
});

/* =====================================================================
   Производительность
   ===================================================================== */

const charts = {
  cpu: new Chart($("#c-cpu"), { colors: ["--c-cpu"] }),
  mem: new Chart($("#c-mem"), { colors: ["--c-mem"] }),
  gpu: new Chart($("#c-gpu"), { colors: ["--c-gpu"] }),
  disk: new Chart($("#c-disk"), { max: null, minMax: 1024 * 1024, colors: ["--c-disk", "--accent"], fmt: fmtR }),
  net: new Chart($("#c-net"), { max: null, minMax: 128 * 1024, colors: ["--c-net", "--accent"], fmt: fmtR }),
};

function drawPerf() {
  if (!snap) return;
  const s = snap;
  charts.cpu.set([ring.cpu]);
  charts.mem.set([ring.mem]);
  charts.gpu.set([ring.gpu]);
  charts.disk.set([ring.dr, ring.dw]);
  charts.net.set([ring.nr, ring.nt]);
  $("#cpu-now").textContent = fmtP(s.cpu_total);
  $("#cpu-brand").textContent = s.cpu_brand;
  $("#cpu-freq").textContent = s.cpu_freq_mhz ? `Частота: ${(s.cpu_freq_mhz / 1000).toFixed(2)} ГГц` : "";
  $("#cpu-up").textContent = `Работает: ${fmtUptime(s.uptime)}`;
  const cores = $("#cores");
  if (cores.children.length !== s.cpu_cores.length) cores.innerHTML = s.cpu_cores.map(() => `<div class="core"><div class="f"></div><span></span></div>`).join("");
  s.cpu_cores.forEach((v, i) => {
    const el = cores.children[i];
    el.firstChild.style.height = Math.min(100, v) + "%";
    el.lastChild.textContent = Math.round(v) + "%";
  });
  const memPct = s.mem_total ? (100 * s.mem_used) / s.mem_total : 0;
  $("#mem-now").textContent = fmtP(memPct);
  $("#mem-detail").textContent = `Занято ${fmtB(s.mem_used)} из ${fmtB(s.mem_total)}`;
  $("#swap-detail").textContent = s.swap_total ? `Файл подкачки: ${fmtB(s.swap_used)} из ${fmtB(s.swap_total)}` : "";
  if (s.gpu) {
    const g = s.gpu;
    $("#gpu-name").textContent = g.name;
    $("#gpu-now").textContent = g.util + "%";
    $("#gpu-detail").textContent = `Видеопамять ${fmtB(g.mem_used)} из ${fmtB(g.mem_total)}` + (g.temp != null ? ` · ${g.temp} °C` : "") + (g.power_w != null ? ` · ${g.power_w.toFixed(0)} Вт` : "");
  }
  $("#disk-now").textContent = fmtR(s.disk_read_bps + s.disk_write_bps);
  $("#net-now").textContent = fmtR(s.net_rx_bps + s.net_tx_bps);
  $("#volumes").innerHTML = s.disks.filter((d) => d.total > 0).map((d) => {
    const used = d.total - d.free;
    return `<div class="vol"><span>${esc(d.mount)}</span><div class="b"><i style="width:${(100 * used) / d.total}%"></i></div><span>свободно ${fmtB(d.free)}</span></div>`;
  }).join("");
  const temps = [...s.temps];
  if (s.gpu && s.gpu.temp != null) temps.unshift({ label: "Видеокарта", celsius: s.gpu.temp });
  $("#temps").innerHTML = temps.length
    ? temps.map((t) => `<div class="temp"><span>${esc(t.label)}</span><b>${t.celsius.toFixed(0)} °C</b></div>`).join("")
    : `<div class="temp"><span>Температуру процессора Windows без отдельного драйвера не отдаёт</span></div>`;
}

function redrawAll() {
  Object.values(spark).forEach((c) => c.draw());
  if (activeTab === "perf") drawPerf();
  if (activeTab === "hist") drawHistory();
}
addEventListener("resize", redrawAll);

/* =====================================================================
   История
   ===================================================================== */

const H = { range: 3600, data: [], from: 0, to: 0 };
const hLoad = new Chart($("#h-load"), {
  colors: ["--c-cpu", "--c-mem", "--c-gpu"], timeAxis: true,
  onHover: (i) => { const d = H.data[i]; return d ? `<b>${fmtTime(d.ts, H.range > 86400)}</b><br>ЦП ${fmtP(d.cpu)} · Память ${fmtP(d.mem)} · GPU ${fmtP(d.gpu)}` : ""; },
  onClick: (i) => topAt(i),
});
const hIo = new Chart($("#h-io"), {
  max: null, minMax: 1024 * 1024, colors: ["--c-disk", "--c-net"], fmt: fmtR, timeAxis: true,
  onHover: (i) => { const d = H.data[i]; return d ? `<b>${fmtTime(d.ts, H.range > 86400)}</b><br>Диск ${fmtR(d.disk)} · Сеть ${fmtR(d.net)}` : ""; },
  onClick: (i) => topAt(i),
});
async function loadHistory() {
  const to = Math.floor(Date.now() / 1000), from = to - H.range;
  H.from = from; H.to = to;
  try {
    H.data = await invoke("history_totals", { from, to, points: 300 });
    drawHistory();
    loadTop(from, to, "Кто грузил за период");
  } catch (e) { fail(e); }
}
function drawHistory() {
  if (!H.data.length) { hLoad.set([]); hIo.set([]); return; }
  const xs = H.data.map((d) => d.ts);
  hLoad.set([H.data.map((d) => d.cpu), H.data.map((d) => d.mem), H.data.map((d) => d.gpu)], xs);
  hIo.set([H.data.map((d) => d.disk), H.data.map((d) => d.net)], xs);
}
async function loadTop(from, to, title) {
  $("#h-top-title").textContent = title;
  $("#h-top-reset").hidden = title === "Кто грузил за период";
  try {
    const rows = await invoke("history_top", { from, to });
    $("#h-top tbody").innerHTML = rows.length
      ? rows.map((r) => `<tr><td class="l">${esc(r.name)}</td><td class="${heat("cpu", r.avg_cpu)}">${fmtP(r.avg_cpu)}</td><td>${fmtP(r.max_cpu)}</td><td class="${heat("mem", r.avg_mem)}">${fmtB(r.avg_mem)}</td><td>${fmtB(r.max_mem)}</td></tr>`).join("")
      : `<tr><td class="l muted" colspan="5">Пока пусто — история копится, пока программа запущена</td></tr>`;
  } catch (e) { fail(e); }
}
function topAt(i) {
  const d = H.data[i];
  if (!d) return;
  const step = H.data.length > 1 ? H.data[1].ts - H.data[0].ts : 60;
  const half = Math.max(30, step / 2);
  loadTop(d.ts - half, d.ts + half, `Кто грузил около ${fmtTime(d.ts, H.range > 86400)}`);
}
$("#h-top-reset").onclick = () => loadTop(H.from, H.to, "Кто грузил за период");
$("#h-range").addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (!b) return;
  H.range = +b.dataset.s;
  $$("#h-range button").forEach((x) => x.classList.toggle("on", x === b));
  loadHistory();
});
let histBusy = false;
setInterval(async () => {
  if (activeTab !== "hist" || document.hidden || histBusy) return;
  histBusy = true;
  try { await loadHistory(); } finally { histBusy = false; }
}, 30000);

/* =====================================================================
   Подключения
   ===================================================================== */

const NET = { list: [], listen: false, nolocal: false };
const isLocal = (a) => /^(127\.|::1$|0\.0\.0\.0$|::$)/.test(a);
async function loadNet() {
  try { NET.list = await invoke("connections"); renderNet(); } catch (e) { fail(e); }
}
function procOf(pid) { return snap && snap.processes.find((x) => x.pid === pid); }
function renderNet() {
  const q = Q.trim().toLowerCase();
  const rows = NET.list
    .map((c) => { const p = procOf(c.pid); return { ...c, p, pname: c.pid ? (p ? titleOf(p.exe, p.name) : "PID " + c.pid) : "Система" }; })
    .filter((c) => !NET.listen || c.state === "LISTEN" || c.proto.startsWith("UDP"))
    .filter((c) => !NET.nolocal || !(c.remote_addr && isLocal(c.remote_addr) && c.state !== "LISTEN"))
    .filter((c) => !q || [c.local_port, c.remote_port, c.local_addr, c.remote_addr, c.pname, c.pid, c.p && c.p.name].some((v) => String(v ?? "").toLowerCase().includes(q)))
    .sort((a, b) => a.pname.localeCompare(b.pname) || a.local_port - b.local_port);
  $("#n-count").textContent = `Соединений: ${rows.length}`;
  $("#n-table tbody").innerHTML = rows.map((c) => {
    const closable = c.proto === "TCP" && c.state === "ESTABLISHED";
    const rem = c.remote_addr && c.remote_port ? `${esc(c.remote_addr)}:${c.remote_port}` : `<span class="muted">—</span>`;
    return `<tr><td class="l"><span class="nm">${iconHtml(c.p && c.p.exe, c.pname)}<span class="t">${esc(c.pname)}</span><span class="exe">${c.pid || ""}</span></span></td>` +
      `<td class="l">${c.proto}</td><td class="l">${esc(c.local_addr)}:<b>${c.local_port}</b></td><td class="l">${rem}</td><td class="l muted">${esc(c.state)}</td>` +
      `<td>${closable ? `<button class="btn small" data-close='${esc(JSON.stringify([c.local_addr, c.local_port, c.remote_addr, c.remote_port]))}'>Разорвать</button>` : ""}</td></tr>`;
  }).join("");
}
$("#n-table tbody").addEventListener("click", async (e) => {
  const b = e.target.closest("[data-close]");
  if (!b) return;
  const [local, lport, remote, rport] = JSON.parse(b.dataset.close);
  try { await invoke("close_connection", { local, lport, remote, rport }); toast("Соединение разорвано"); loadNet(); } catch (x) { fail(x); }
});
$("#n-listen").addEventListener("change", (e) => { NET.listen = e.target.checked; renderNet(); });
$("#n-nolocal").addEventListener("change", (e) => { NET.nolocal = e.target.checked; renderNet(); });
let netBusy = false;
setInterval(async () => {
  if (activeTab !== "net" || document.hidden || netBusy) return;
  netBusy = true;
  try { await loadNet(); } finally { netBusy = false; }
}, 3000);

/* =====================================================================
   Занятые файлы
   ===================================================================== */

async function checkPath(path) {
  path = path.trim().replace(/^"|"$/g, "");
  if (!path) return;
  $("#f-path").value = path;
  $("#f-result").hidden = false;
  $("#f-title").textContent = "Проверяю…";
  $("#f-table tbody").innerHTML = "";
  try {
    const list = await invoke("lockers", { path });
    $("#f-title").textContent = list.length ? `Держат: ${path}` : `Никто не держит: ${path}`;
    $("#f-table tbody").innerHTML = list.map((l) => {
      const p = procOf(l.pid);
      return `<tr><td class="l"><span class="nm">${iconHtml(p && p.exe, l.app)}<span class="t">${esc(l.app || (p && p.name) || "PID " + l.pid)}</span></span></td><td>${l.pid}</td><td class="l muted">${esc(l.service)}</td><td><button class="btn small danger" data-kill="${l.pid}">Завершить</button></td></tr>`;
    }).join("");
  } catch (e) { $("#f-title").textContent = "Ошибка"; fail(e); }
}
$("#f-check").onclick = () => checkPath($("#f-path").value);
$("#f-path").addEventListener("keydown", (e) => { if (e.key === "Enter") checkPath(e.target.value); });
$("#f-table tbody").addEventListener("click", async (e) => {
  const b = e.target.closest("[data-kill]");
  if (!b) return;
  try { await invoke("kill", { pid: +b.dataset.kill, tree: false }); toast("Процесс завершён"); checkPath($("#f-path").value); } catch (x) { fail(x); }
});
listen("tauri://drag-enter", () => $("#drop").classList.add("over"));
listen("tauri://drag-leave", () => $("#drop").classList.remove("over"));
listen("tauri://drag-drop", (e) => {
  $("#drop").classList.remove("over");
  const paths = e.payload && e.payload.paths;
  if (!paths || !paths.length) return;
  openTab("files");
  checkPath(paths[0]);
});

/* =====================================================================
   Автозагрузка
   ===================================================================== */

let STARTUP = [];
async function loadStartup() {
  try { STARTUP = await invoke("startup_list"); renderStartup(); } catch (e) { fail(e); }
}
function renderStartup() {
  const q = Q.trim().toLowerCase();
  const list = STARTUP.filter((s) => !q || s.name.toLowerCase().includes(q) || s.command.toLowerCase().includes(q));
  $("#st-table tbody").innerHTML = list.length
    ? list.map((s) =>
        `<tr><td class="l"><label class="sw"><input type="checkbox" data-id="${esc(s.id)}" ${s.enabled ? "checked" : ""}><i></i></label></td>` +
        `<td class="l">${esc(s.name)}${s.needs_admin ? ' <span class="badge" title="Чтобы переключить, нужны права администратора">админ</span>' : ""}</td>` +
        `<td class="l muted name" title="${esc(s.command)}" style="max-width:420px">${esc(s.command)}</td><td class="l muted">${esc(s.location)}</td></tr>`).join("")
    : `<tr><td class="l muted" colspan="4">Ничего не найдено</td></tr>`;
}
$("#st-table tbody").addEventListener("change", async (e) => {
  const cb = e.target.closest("input[data-id]");
  if (!cb) return;
  try {
    await invoke("startup_set", { id: cb.dataset.id, enabled: cb.checked });
    const it = STARTUP.find((s) => s.id === cb.dataset.id);
    if (it) it.enabled = cb.checked;
    toast(cb.checked ? "Включено в автозагрузке" : "Убрано из автозагрузки");
  } catch (x) { cb.checked = !cb.checked; fail(x); }
});
$("#st-refresh").onclick = loadStartup;

/* =====================================================================
   Параметры
   ===================================================================== */

const HK = { recording: false };
const prettyHk = (s) => (s ? s.split("+").map((x) => x.trim()).join(" + ") : "Отключено");

function codeToKey(code) {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit\d$/.test(code)) return code.slice(5);
  if (/^F\d{1,2}$/.test(code)) return code;
  const map = { Space: "Space", Enter: "Enter", Tab: "Tab", Backspace: "Backspace", Delete: "Delete", Insert: "Insert", Home: "Home", End: "End", PageUp: "PageUp", PageDown: "PageDown", ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", Minus: "-", Period: ".", Slash: "/", Semicolon: ";", Quote: "'", Backquote: "Backquote", BracketLeft: "BracketLeft", BracketRight: "BracketRight", Backslash: "Backslash", Equal: "Equal", Comma: "Comma", PrintScreen: "PrintScreen", Pause: "Pause", ScrollLock: "ScrollLock" };
  if (/^Numpad\d$/.test(code)) return code;
  return map[code] || null;
}

function stopRec() {
  HK.recording = false;
  $("#hk-view").classList.remove("rec");
  $("#hk-view").textContent = prettyHk(S.hotkey);
  $("#hk-rec").textContent = "Изменить";
  $("#hk-hint").textContent = "";
}
$("#hk-rec").onclick = () => {
  if (HK.recording) return stopRec();
  HK.recording = true;
  $("#hk-view").classList.add("rec");
  $("#hk-view").textContent = "Нажми сочетание…";
  $("#hk-rec").textContent = "Отмена";
  $("#hk-hint").textContent = "Нужна хотя бы одна клавиша-модификатор: Ctrl, Alt, Shift или Win. Esc — отмена.";
  $("#hk-view").focus();
};
$("#hk-clear").onclick = () => saveSettings({ hotkey: "" }).then(stopRec).catch(() => {});
window.addEventListener("keydown", async (e) => {
  if (!HK.recording) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.key === "Escape") return stopRec();
  if (["Control", "Alt", "Shift", "Meta", "OS"].includes(e.key)) {
    const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean);
    $("#hk-view").textContent = mods.join(" + ") + " + …";
    return;
  }
  const key = codeToKey(e.code);
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean);
  if (!key) return;
  if (!mods.length && !/^F\d+$/.test(key)) { $("#hk-hint").textContent = "Добавь Ctrl, Alt, Shift или Win."; return; }
  const combo = [...mods, key].join("+");
  try {
    await saveSettings({ hotkey: combo });
    stopRec();
    toast(`Горячая клавиша: ${prettyHk(combo)}`);
  } catch { stopRec(); }
}, true);

function renderSettings() {
  if (!HK.recording) $("#hk-view").textContent = prettyHk(S.hotkey);
  $("#o-autostart").checked = !!S.autostart;
  $("#o-tray").checked = !!S.close_to_tray;
  $("#o-prio").checked = S.high_priority !== false;
  $("#o-refresh").value = String(S.refresh_ms);
  $("#o-autoupd").checked = S.auto_update !== false;
  $("#o-battray").checked = !!S.battery_tray;
  $("#o-batbar").checked = S.battery_bar !== false;
  $("#o-batoff").value = String(S.battery_bar_offset || 0);
  $("#o-batlow").value = String(S.battery_low || 15);

  $("#themes").innerHTML = Object.entries(PRESETS).map(([k, t]) => {
    const v = t.v;
    return `<div class="theme${S.theme === k ? " on" : ""}" data-t="${k}"><div class="pv" style="background:${v["--bg"]}">` +
      `<i style="background:${v["--bg2"]};border:1px solid ${rgba(v["--text"], 0.1)}"></i>` +
      `<div class="bars">${["--c-cpu", "--c-mem", "--c-disk", "--c-net", "--c-gpu"].map((c, i) => `<i style="background:${v[c]};height:${[60, 85, 40, 70, 50][i]}%"></i>`).join("")}</div>` +
      `</div><b>${t.name}</b></div>`;
  }).join("") +
    `<div class="theme${S.theme === "custom" ? " on" : ""}" data-t="custom"><div class="pv" style="background:conic-gradient(from 90deg, #ff5c8a, #f0a63a, #3fd08f, #36b4e6, #9d8cff, #ff5c8a)"></div><b>Своя</b></div>`;

  const cur = themeVars(S);
  $("#pickers").innerHTML = THEME_KEYS.map(([k, label]) =>
    `<label class="picker"><input type="color" data-k="${k}" value="${cur[k]}"><span>${label}</span><code>${cur[k]}</code></label>`).join("");
}
$("#themes").addEventListener("click", (e) => {
  const t = e.target.closest("[data-t]");
  if (!t) return;
  const theme = t.dataset.t;
  const patch = { theme };
  if (theme === "custom" && (!S.custom || !Object.keys(S.custom).length)) patch.custom = { ...themeVars(S) };
  saveSettings(patch);
});
let pickTimer;
$("#pickers").addEventListener("input", (e) => {
  const k = e.target.dataset.k;
  if (!k) return;
  const custom = { ...themeVars(S), [k]: e.target.value };
  e.target.nextElementSibling.nextElementSibling.textContent = e.target.value;
  // Сразу показываем, сохраняем с небольшой задержкой.
  document.documentElement.style.setProperty(k, e.target.value);
  S = { ...S, theme: "custom", custom };
  clearTimeout(pickTimer);
  pickTimer = setTimeout(() => saveSettings({ theme: "custom", custom }), 300);
});
$("#o-autostart").onchange = (e) => saveSettings({ autostart: e.target.checked }).catch(() => (e.target.checked = !e.target.checked));
$("#o-tray").onchange = (e) => saveSettings({ close_to_tray: e.target.checked });
$("#o-prio").onchange = (e) => saveSettings({ high_priority: e.target.checked });
$("#o-refresh").onchange = (e) => saveSettings({ refresh_ms: +e.target.value });
$("#o-autoupd").onchange = (e) => saveSettings({ auto_update: e.target.checked });
$("#o-battray").onchange = (e) => saveSettings({ battery_tray: e.target.checked }).then(() => renderBatteries());
$("#o-batbar").onchange = (e) => saveSettings({ battery_bar: e.target.checked }).then(() => renderBatteries());
$("#o-batoff").onchange = (e) => saveSettings({ battery_bar_offset: +e.target.value });
$("#o-batlow").onchange = (e) => saveSettings({ battery_low: +e.target.value });
$("#o-admin").onclick = () => invoke("restart_as_admin").catch(fail);
$("#o-quit").onclick = () => invoke("quit_app");

/* =====================================================================
   Права администратора и запуск
   ===================================================================== */

invoke("is_admin").then((admin) => {
  $("#st-admin").innerHTML = admin
    ? `<span class="pill adm">Администратор</span>`
    : `<button class="adm-btn" id="elevate" title="Нужно для системных процессов, служб и разрыва соединений">Перезапустить от администратора</button>`;
  const b = $("#elevate");
  if (b) b.onclick = () => invoke("restart_as_admin").catch(fail);
}).catch(() => {});

invoke("get_settings").then((s) => { if (s) S = s; applySettings(); }).catch(() => applySettings());
openTab("procs");


/* =====================================================================
   Устройства: заряд беспроводных мышек, наушников, геймпадов
   ===================================================================== */

const BAT_ICONS = {
  mouse: '<rect x="6.5" y="3" width="11" height="18" rx="5.5"/><path d="M12 7v3"/>',
  keyboard: '<rect x="2.5" y="6" width="19" height="12" rx="2"/><path d="M6 10h1M9.5 10h1M13 10h1M16.5 10h1M7 14h10"/>',
  headphones: '<path d="M4 15v-3a8 8 0 0 1 16 0v3"/><rect x="3" y="14" width="4" height="6" rx="1.5"/><rect x="17" y="14" width="4" height="6" rx="1.5"/>',
  gamepad: '<path d="M7 8h10a4 4 0 0 1 4 4.5l-.6 3.6a2.5 2.5 0 0 1-4.4 1.1L14.5 15h-5L8 17.2a2.5 2.5 0 0 1-4.4-1.1L3 12.5A4 4 0 0 1 7 8z"/><path d="M8 11v3M6.5 12.5h3"/><circle cx="16" cy="12" r=".6"/><circle cx="17.5" cy="13.5" r=".6"/>',
  other: '<rect x="3" y="7" width="16" height="10" rx="2"/><path d="M21 10.5v3"/>',
};
const BAT_KIND = { mouse: "Мышь", keyboard: "Клавиатура", headphones: "Наушники", gamepad: "Геймпад", other: "Устройство" };
const batColor = (b) => (!b.connected ? "var(--muted)" : b.level > 50 ? "#2fb87a" : b.level > 20 ? "#e0962a" : "#e5484d");
let BAT = [];

async function loadBatteries(kick) {
  try {
    if (kick) { await invoke("refresh_batteries"); await new Promise((r) => setTimeout(r, 1600)); }
    BAT = (await invoke("batteries")) || [];
  } catch { /* в браузере без Tauri */ }
  renderBatteries();
}

function renderBatteries() {
  const hidden = new Set(S.battery_hidden || []);
  const grid = $("#bat-grid");
  if (grid) {
    grid.innerHTML = BAT.length ? BAT.map((b) => {
      const lc = batColor(b);
      return `<div class="bat${b.connected ? "" : " off"}" style="--lc:${lc}">
        <div class="bat-h"><div class="bat-ic"><svg viewBox="0 0 24 24">${BAT_ICONS[b.kind] || BAT_ICONS.other}</svg></div>
          <div class="bat-name"><b title="${esc(b.name)}">${esc(b.name)}</b><span>${BAT_KIND[b.kind] || "Устройство"} · ${b.source === "xbox" ? "Xbox" : b.source === "usb" ? "USB-приёмник" : "Bluetooth"}</span></div>
          <div class="bat-lvl">${b.charging ? "⚡" : ""}${b.approx ? "≈" : ""}${b.level}%</div></div>
        <div class="bat-meter"><i style="width:${b.level}%"></i></div>
        <div class="bat-f"><span>${b.connected ? (b.charging ? "Заряжается" : b.level <= (S.battery_low || 15) ? "Пора заряжать" : "Подключено") : "Не подключено — последнее значение"}</span>
          ${b.connected && (S.battery_bar !== false || S.battery_tray) ? `<label><span class="sw"><input type="checkbox" data-bat="${esc(b.id)}" ${hidden.has(b.id) ? "" : "checked"}><i></i></span>показывать</label>` : ""}</div>
      </div>`;
    }).join("") : `<div class="bat-empty"><b>Беспроводных устройств с зарядом не видно</b>Подключи мышку, наушники или геймпад по Bluetooth — заряд появится здесь и на панели задач.</div>`;
  }
  const on = BAT.filter((b) => b.connected).slice(0, 3);
  $("#st-bat").innerHTML = on.map((b) => `<span style="--lc:${batColor(b)}" title="${esc(b.name)}">${BAT_KIND[b.kind] || "Устр."} ${b.level}%</span>`).join("");
}

$("#bat-refresh").onclick = () => loadBatteries(true);
$("#bat-diag").onclick = async () => {
  const card = $("#bat-diag-card");
  card.hidden = !card.hidden;
  if (card.hidden) return;
  $("#bat-diag-out").textContent = "Ищу…";
  try {
    const list = (await invoke("hid_devices")) || [];
    $("#bat-diag-out").textContent = list.length
      ? "VID:PID     Page:Usage  In/Out/Feat  Заряд  Название\n" + list.map((d) =>
          `${d.vid}:${d.pid}   ${d.usage_page}:${d.usage}   ${String(d.input_len).padStart(3)}/${String(d.output_len).padStart(3)}/${String(d.feature_len).padStart(3)}  ${d.has_battery_usage ? "да   " : "—    "}  ${d.product || "(без имени)"}`).join("\n")
      : "HID-устройств не найдено";
  } catch (e) { $("#bat-diag-out").textContent = String(e); }
};
$("#bat-diag-copy").onclick = () => navigator.clipboard.writeText($("#bat-diag-out").textContent).then(() => toast("Скопировано — кидай в чат"), fail);
$("#bat-grid").addEventListener("change", (e) => {
  const id = e.target.dataset.bat;
  if (!id) return;
  const hidden = new Set(S.battery_hidden || []);
  e.target.checked ? hidden.delete(id) : hidden.add(id);
  saveSettings({ battery_hidden: [...hidden] });
});
loadBatteries();
setInterval(() => { if (!document.hidden) loadBatteries(); }, 30000);

/* =====================================================================
   Обновления
   ===================================================================== */

const UPD = { info: null, busy: false };

function renderUpdate(msg) {
  const i = UPD.info;
  $$(".cur-ver").forEach((x) => (x.textContent = $("#ver").textContent));
  $("#upd-sub").textContent = msg || (i ? `Доступна версия ${i.version}` : "");
  $("#upd-install").hidden = !i || UPD.busy;
  $("#upd-install").textContent = i ? `Обновить до ${i.version}` : "Обновить";
  $("#upd-check").disabled = UPD.busy;
  const pill = $("#st-upd");
  pill.hidden = !i;
  if (i) pill.textContent = `Обновление ${i.version}`;
}

async function checkUpdate(silent) {
  if (UPD.busy) return;
  UPD.busy = true; renderUpdate(silent ? "" : "Проверяю…");
  try {
    UPD.info = await invoke("check_update");
    UPD.busy = false;
    renderUpdate(UPD.info ? "" : "Стоит последняя версия");
    if (UPD.info && silent) toast(`Вышла версия ${UPD.info.version} — обновиться можно в «Параметрах»`);
  } catch (e) {
    UPD.busy = false;
    renderUpdate(silent ? "" : String(e));
  }
}

async function installUpdate() {
  if (!UPD.info || UPD.busy) return;
  UPD.busy = true; renderUpdate("Скачиваю…");
  const bar = $("#upd-bar"); bar.hidden = false;
  const t = setInterval(async () => {
    try {
      const [done, total] = await invoke("update_progress");
      if (total) { bar.firstElementChild.style.width = Math.min(100, (done / total) * 100).toFixed(0) + "%"; $("#upd-sub").textContent = `Скачиваю… ${fmtB(done)} из ${fmtB(total)}`; }
    } catch {}
  }, 300);
  try {
    await invoke("install_update");
    $("#upd-sub").textContent = "Устанавливаю, программа перезапустится…";
  } catch (e) {
    clearInterval(t); bar.hidden = true; UPD.busy = false;
    renderUpdate(String(e));
  }
}

$("#upd-check").onclick = () => checkUpdate(false);
$("#upd-install").onclick = installUpdate;
$("#st-upd").onclick = () => { openTab("settings"); installUpdate(); };
renderUpdate();
setTimeout(() => { if (S.auto_update !== false && T) checkUpdate(true); }, 4000);

/* =====================================================================
   Замена Диспетчера задач (Ctrl+Shift+Esc)
   ===================================================================== */

function renderTaskmgr(st) {
  $("#o-taskmgr").checked = !!(st && st.replaced);
  $("#tm-hint").textContent = st && st.other
    ? `Сейчас Ctrl+Shift+Esc перехватывает другая программа: ${st.other}. Включишь — будет открываться Диспетчер Сраки.`
    : "Перед удалением программы выключи этот пункт, иначе Ctrl+Shift+Esc перестанет открывать что-либо.";
}
invoke("taskmgr_status").then(renderTaskmgr).catch(() => {});
$("#o-taskmgr").onchange = async (e) => {
  const want = e.target.checked;
  e.target.disabled = true;
  try {
    const st = await invoke("set_taskmgr", { on: want });
    renderTaskmgr(st);
    toast(want ? "Готово: Ctrl+Shift+Esc теперь открывает Диспетчер Сраки" : "Ctrl+Shift+Esc снова открывает стандартный Диспетчер задач");
  } catch (err) {
    e.target.checked = !want;
    fail(err);
  } finally {
    e.target.disabled = false;
  }
};
