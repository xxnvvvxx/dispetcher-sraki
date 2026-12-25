//! Заряд устройств на своём USB-приёмнике (2.4 ГГц) и проводных HID-устройств.
//!
//! * Стандарт HID: значение «Battery Strength» (страница 0x06, usage 0x20) или
//!   «Remaining Capacity» (страница 0x85, usage 0x66) — так отдают заряд многие
//!   китайские мыши и гарнитуры.
//! * Logitech HID++ 2.0 (Lightspeed, Unifying, Bolt и напрямую по USB):
//!   функции UNIFIED_BATTERY 0x1004, BATTERY_STATUS 0x1000, BATTERY_VOLTAGE 0x1001.
//! * Razer: служебный feature-отчёт на 90 байт, команда 0x07/0x80 (заряд) и 0x07/0x84 (зарядка).
//!
//! Плюс список всех HID-устройств для диагностики: по нему видно VID/PID приёмника,
//! чтобы добавить протокол конкретной модели.

use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
pub struct HidInfo {
    pub vid: String,
    pub pid: String,
    pub product: String,
    pub usage_page: String,
    pub usage: String,
    pub input_len: u16,
    pub output_len: u16,
    pub feature_len: u16,
    /// Есть ли в описании стандартное значение заряда
    pub has_battery_usage: bool,
}

#[cfg(windows)]
mod imp {
    use super::HidInfo;
    use crate::battery::{guess_kind, Battery};
    use std::collections::{HashMap, HashSet};
    use std::time::{Duration, Instant};
    use windows::core::PCWSTR;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
        DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows::Win32::Devices::HumanInterfaceDevice::{
        HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid, HidD_GetInputReport,
        HidD_GetPreparsedData, HidD_GetProductString, HidD_SetFeature, HidP_Feature, HidP_GetCaps, HidP_GetUsageValue,
        HidP_GetValueCaps, HidP_Input, HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_REPORT_TYPE, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS,
        PHIDP_PREPARSED_DATA,
    };
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};

    /* ---------- открытие и перечисление ---------- */

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    #[derive(Clone)]
    pub struct Dev {
        path: Vec<u16>,
        vid: u16,
        pid: u16,
        product: String,
        usage_page: u16,
        usage: u16,
        in_len: u16,
        out_len: u16,
        feat_len: u16,
    }

    fn open(path: &[u16], rw: bool, overlapped: bool) -> Option<Handle> {
        let access = if rw { GENERIC_READ.0 | GENERIC_WRITE.0 } else { 0 };
        let flags = if overlapped { FILE_FLAG_OVERLAPPED } else { FILE_FLAGS_AND_ATTRIBUTES(0) };
        unsafe {
            CreateFileW(PCWSTR(path.as_ptr()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, flags, None)
                .ok()
                .filter(|h| !h.is_invalid())
                .map(Handle)
        }
    }

    struct Preparsed(PHIDP_PREPARSED_DATA);
    impl Drop for Preparsed {
        fn drop(&mut self) {
            unsafe {
                let _ = HidD_FreePreparsedData(self.0);
            }
        }
    }

    fn preparsed(h: &Handle) -> Option<Preparsed> {
        let mut pp = PHIDP_PREPARSED_DATA::default();
        unsafe { HidD_GetPreparsedData(h.0, &mut pp).then_some(Preparsed(pp)) }
    }

    pub fn enumerate() -> Vec<Dev> {
        let mut out = vec![];
        unsafe {
            let guid = HidD_GetHidGuid();
            let Ok(set) = SetupDiGetClassDevsW(Some(&guid as *const _), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) else {
                return out;
            };
            let mut i = 0u32;
            loop {
                let mut ifd = SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
                if SetupDiEnumDeviceInterfaces(set, None, &guid, i, &mut ifd).is_err() {
                    break;
                }
                i += 1;
                let mut need = 0u32;
                let _ = SetupDiGetDeviceInterfaceDetailW(set, &ifd, None, 0, Some(&mut need as *mut u32), None);
                if need < 8 {
                    continue;
                }
                // Буфер с выравниванием под u32: cbSize + путь в UTF-16.
                let mut buf = vec![0u32; (need as usize + 3) / 4 + 1];
                let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(set, &ifd, Some(detail), need, None, None).is_err() {
                    continue;
                }
                let p = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
                let mut len = 0usize;
                while *p.add(len) != 0 && len < 2048 {
                    len += 1;
                }
                let mut path: Vec<u16> = std::slice::from_raw_parts(p, len).to_vec();
                path.push(0);
                if let Some(d) = describe(path) {
                    out.push(d);
                }
            }
            let _ = SetupDiDestroyDeviceInfoList(set);
        }
        out
    }

    fn describe(path: Vec<u16>) -> Option<Dev> {
        let h = open(&path, false, false)?;
        unsafe {
            let mut attr = HIDD_ATTRIBUTES { Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32, ..Default::default() };
            if !HidD_GetAttributes(h.0, &mut attr) {
                return None;
            }
            let mut name = [0u16; 128];
            let product = if HidD_GetProductString(h.0, name.as_mut_ptr() as *mut _, (name.len() * 2) as u32) {
                let n = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                String::from_utf16_lossy(&name[..n]).trim().to_string()
            } else {
                String::new()
            };
            let pp = preparsed(&h)?;
            let mut caps = HIDP_CAPS::default();
            if HidP_GetCaps(pp.0, &mut caps) != HIDP_STATUS_SUCCESS {
                return None;
            }
            Some(Dev {
                path,
                vid: attr.VendorID,
                pid: attr.ProductID,
                product,
                usage_page: caps.UsagePage,
                usage: caps.Usage,
                in_len: caps.InputReportByteLength,
                out_len: caps.OutputReportByteLength,
                feat_len: caps.FeatureReportByteLength,
            })
        }
    }

    /* ---------- стандартный заряд HID ---------- */

    fn value_caps(pp: &Preparsed, kind: HIDP_REPORT_TYPE, count: u16) -> Vec<HIDP_VALUE_CAPS> {
        if count == 0 {
            return vec![];
        }
        let mut v = vec![HIDP_VALUE_CAPS::default(); count as usize];
        let mut n = count;
        unsafe {
            if HidP_GetValueCaps(kind, v.as_mut_ptr(), &mut n, pp.0) != HIDP_STATUS_SUCCESS {
                return vec![];
            }
        }
        v.truncate(n as usize);
        v
    }

    fn is_battery_usage(vc: &HIDP_VALUE_CAPS) -> Option<u16> {
        let (lo, hi) = unsafe {
            if vc.IsRange {
                (vc.Anonymous.Range.UsageMin, vc.Anonymous.Range.UsageMax)
            } else {
                (vc.Anonymous.NotRange.Usage, vc.Anonymous.NotRange.Usage)
            }
        };
        let want = match vc.UsagePage {
            0x06 => 0x20, // Generic Device Controls → Battery Strength
            0x85 => 0x66, // Battery System → Remaining Capacity
            _ => return None,
        };
        (lo <= want && want <= hi).then_some(want)
    }

    pub fn has_battery_usage(d: &Dev) -> bool {
        let Some(h) = open(&d.path, false, false) else { return false };
        let Some(pp) = preparsed(&h) else { return false };
        let mut caps = HIDP_CAPS::default();
        unsafe {
            if HidP_GetCaps(pp.0, &mut caps) != HIDP_STATUS_SUCCESS {
                return false;
            }
        }
        value_caps(&pp, HidP_Feature, caps.NumberFeatureValueCaps)
            .iter()
            .chain(value_caps(&pp, HidP_Input, caps.NumberInputValueCaps).iter())
            .any(|vc| is_battery_usage(vc).is_some())
    }

    fn generic_level(d: &Dev) -> Option<u8> {
        let h = open(&d.path, false, false)?;
        let pp = preparsed(&h)?;
        let mut caps = HIDP_CAPS::default();
        unsafe {
            if HidP_GetCaps(pp.0, &mut caps) != HIDP_STATUS_SUCCESS {
                return None;
            }
        }
        let tries = [
            (HidP_Feature, caps.NumberFeatureValueCaps, caps.FeatureReportByteLength),
            (HidP_Input, caps.NumberInputValueCaps, caps.InputReportByteLength),
        ];
        for (kind, count, len) in tries {
            if len == 0 {
                continue;
            }
            for vc in value_caps(&pp, kind, count) {
                let Some(usage) = is_battery_usage(&vc) else { continue };
                let mut buf = vec![0u8; len as usize];
                buf[0] = vc.ReportID;
                let ok = unsafe {
                    if kind == HidP_Feature {
                        HidD_GetFeature(h.0, buf.as_mut_ptr() as *mut _, len as u32)
                    } else {
                        HidD_GetInputReport(h.0, buf.as_mut_ptr() as *mut _, len as u32)
                    }
                };
                if !ok {
                    continue;
                }
                let mut val = 0u32;
                let st = unsafe { HidP_GetUsageValue(kind, vc.UsagePage, Some(vc.LinkCollection), usage, &mut val, pp.0, &buf) };
                if st != HIDP_STATUS_SUCCESS {
                    continue;
                }
                let (min, max) = (vc.LogicalMin as i64, vc.LogicalMax as i64);
                let v = val as i64;
                let pct = if max > min && max != 100 { (v - min) * 100 / (max - min) } else { v };
                if (0..=100).contains(&pct) {
                    return Some(pct as u8);
                }
            }
        }
        None
    }

    /* ---------- Logitech HID++ 2.0 ---------- */

    struct Hidpp {
        h: Handle,
        ev: Handle,
    }

    impl Hidpp {
        fn open(d: &Dev) -> Option<Self> {
            let h = open(&d.path, true, true)?;
            let ev = unsafe { CreateEventW(None, true, false, PCWSTR::null()).ok()? };
            Some(Self { h, ev: Handle(ev) })
        }

        fn read(&self, timeout: Duration) -> Option<[u8; 20]> {
            let mut buf = [0u8; 20];
            let mut ov = OVERLAPPED { hEvent: self.ev.0, ..Default::default() };
            unsafe {
                let _ = ReadFile(self.h.0, Some(&mut buf), None, Some(&mut ov));
                if WaitForSingleObject(self.ev.0, timeout.as_millis() as u32).0 != 0 {
                    let _ = CancelIo(self.h.0);
                    let mut n = 0;
                    let _ = GetOverlappedResult(self.h.0, &ov, &mut n, true);
                    return None;
                }
                let mut n = 0u32;
                GetOverlappedResult(self.h.0, &ov, &mut n, false).ok()?;
                (n >= 7).then_some(buf)
            }
        }

        /// Вызов функции `func` у функции-фичи с индексом `feat` на устройстве `idx`.
        fn call(&self, idx: u8, feat: u8, func: u8, params: &[u8]) -> Option<[u8; 16]> {
            let mut req = [0u8; 20];
            req[0] = 0x11;
            req[1] = idx;
            req[2] = feat;
            req[3] = (func << 4) | 0x0A;
            for (i, p) in params.iter().take(16).enumerate() {
                req[4 + i] = *p;
            }
            unsafe {
                let mut ov = OVERLAPPED { hEvent: self.ev.0, ..Default::default() };
                let _ = WriteFile(self.h.0, Some(&req), None, Some(&mut ov));
                if WaitForSingleObject(self.ev.0, 300).0 != 0 {
                    let _ = CancelIo(self.h.0);
                    return None;
                }
            }
            let deadline = Instant::now() + Duration::from_millis(400);
            while Instant::now() < deadline {
                let r = self.read(deadline.saturating_duration_since(Instant::now()))?;
                if r[1] != idx || (r[0] != 0x11 && r[0] != 0x10) {
                    continue;
                }
                if r[2] == 0x8F || (r[2] == 0xFF && r[3] == feat) {
                    return None; // ошибка или устройство выключено
                }
                if r[2] == feat && r[3] == req[3] {
                    let mut p = [0u8; 16];
                    p.copy_from_slice(&r[4..20]);
                    return Some(p);
                }
            }
            None
        }

        fn feature_index(&self, idx: u8, id: u16) -> Option<u8> {
            let r = self.call(idx, 0x00, 0, &[(id >> 8) as u8, id as u8])?;
            (r[0] != 0).then_some(r[0])
        }

        fn name(&self, idx: u8) -> Option<String> {
            let f = self.feature_index(idx, 0x0005)?;
            let len = self.call(idx, f, 0, &[])?[0] as usize;
            let mut s = Vec::new();
            while s.len() < len.min(64) {
                let part = self.call(idx, f, 1, &[s.len() as u8])?;
                let take = (len - s.len()).min(16);
                s.extend_from_slice(&part[..take]);
                if take == 0 {
                    break;
                }
            }
            let name = String::from_utf8_lossy(&s).trim_matches(char::from(0)).trim().to_string();
            (!name.is_empty()).then_some(name)
        }

        /// (процент, приблизительно?, заряжается)
        fn battery(&self, idx: u8) -> Option<(u8, bool, bool)> {
            if let Some(f) = self.feature_index(idx, 0x1004) {
                let r = self.call(idx, f, 1, &[])?;
                let charging = matches!(r[2], 1 | 2);
                if r[0] > 0 && r[0] <= 100 {
                    return Some((r[0], false, charging));
                }
                let lvl = match r[1] {
                    l if l & 8 != 0 => 100,
                    l if l & 4 != 0 => 60,
                    l if l & 2 != 0 => 25,
                    l if l & 1 != 0 => 5,
                    _ => return None,
                };
                return Some((lvl, true, charging));
            }
            if let Some(f) = self.feature_index(idx, 0x1000) {
                let r = self.call(idx, f, 0, &[])?;
                if r[0] > 0 && r[0] <= 100 {
                    return Some((r[0], false, matches!(r[2], 1..=3)));
                }
            }
            if let Some(f) = self.feature_index(idx, 0x1001) {
                let r = self.call(idx, f, 0, &[])?;
                let mv = ((r[0] as u32) << 8 | r[1] as u32) as f32;
                if mv > 2500.0 {
                    let pct = ((mv - 3500.0) / (4100.0 - 3500.0) * 100.0).clamp(0.0, 100.0);
                    return Some((pct as u8, true, r[2] & 0x80 != 0));
                }
            }
            None
        }
    }

    fn logitech(devs: &[Dev]) -> Vec<Battery> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        for d in devs.iter().filter(|d| d.vid == 0x046D && d.usage_page == 0xFF00 && d.usage == 0x0002) {
            if !seen.insert(d.pid) {
                continue;
            }
            let Some(io) = Hidpp::open(d) else { continue };
            let is_receiver = d.product.to_lowercase().contains("receiver");
            let slots: Vec<u8> = if is_receiver { (1..=6).collect() } else { vec![0xFF] };
            for idx in slots {
                let Some((level, approx, charging)) = io.battery(idx) else { continue };
                let name = io.name(idx).unwrap_or_else(|| {
                    if is_receiver { format!("Logitech (слот {idx})") } else { d.product.clone() }
                });
                out.push(Battery {
                    id: format!("logi:{:04x}:{idx}", d.pid),
                    kind: guess_kind(&name).into(),
                    name,
                    level,
                    approx,
                    charging,
                    connected: true,
                    source: "usb".into(),
                });
            }
        }
        out
    }

    /* ---------- Razer ---------- */

    fn razer_cmd(h: &Handle, tid: u8, class: u8, cmd: u8) -> Option<[u8; 80]> {
        let mut rep = [0u8; 91]; // [report id][90 байт]
        rep[2] = tid;
        rep[6] = 0x02; // размер данных
        rep[7] = class;
        rep[8] = cmd;
        let crc = rep[3..=88].iter().fold(0u8, |a, b| a ^ b);
        rep[89] = crc;
        unsafe {
            if !HidD_SetFeature(h.0, rep.as_ptr() as *const _, rep.len() as u32) {
                return None;
            }
            for _ in 0..4 {
                std::thread::sleep(Duration::from_millis(40));
                let mut resp = [0u8; 91];
                if !HidD_GetFeature(h.0, resp.as_mut_ptr() as *mut _, resp.len() as u32) {
                    return None;
                }
                match resp[1] {
                    0x02 if resp[7] == class && resp[8] == cmd => {
                        let mut a = [0u8; 80];
                        a.copy_from_slice(&resp[9..89]);
                        return Some(a);
                    }
                    0x01 => continue, // занято — ждём
                    _ => return None,
                }
            }
        }
        None
    }

    fn razer(devs: &[Dev]) -> Vec<Battery> {
        let mut out = vec![];
        let mut done = HashSet::new();
        for d in devs.iter().filter(|d| d.vid == 0x1532 && d.feat_len >= 91) {
            if done.contains(&d.pid) {
                continue;
            }
            let Some(h) = open(&d.path, false, false) else { continue };
            for tid in [0x1F, 0x3F, 0xFF] {
                let Some(a) = razer_cmd(&h, tid, 0x07, 0x80) else { continue };
                let level = ((a[1] as u32) * 100 / 255) as u8;
                if level == 0 {
                    continue;
                }
                let charging = razer_cmd(&h, tid, 0x07, 0x84).map(|c| c[1] == 1).unwrap_or(false);
                let name = if d.product.is_empty() { "Razer".to_string() } else { d.product.clone() };
                out.push(Battery {
                    id: format!("razer:{:04x}", d.pid),
                    kind: guess_kind(&name).into(),
                    name,
                    level,
                    approx: false,
                    charging,
                    connected: true,
                    source: "usb".into(),
                });
                done.insert(d.pid);
                break;
            }
        }
        out
    }

    /* ---------- всё вместе ---------- */

    pub fn read_all() -> Vec<Battery> {
        let devs = enumerate();
        let mut out = logitech(&devs);
        out.extend(razer(&devs));
        let taken: HashSet<u16> = out.iter().filter_map(|b| b.id.split(':').nth(1)).filter_map(|p| u16::from_str_radix(p, 16).ok()).collect();
        let mut generic: HashMap<(u16, u16), Battery> = HashMap::new();
        for d in &devs {
            if d.vid == 0x046D || taken.contains(&d.pid) || generic.contains_key(&(d.vid, d.pid)) {
                continue;
            }
            let Some(level) = generic_level(d) else { continue };
            let name = if d.product.is_empty() { format!("USB-устройство {:04X}:{:04X}", d.vid, d.pid) } else { d.product.clone() };
            generic.insert(
                (d.vid, d.pid),
                Battery {
                    id: format!("hid:{:04x}:{:04x}", d.vid, d.pid),
                    kind: guess_kind(&name).into(),
                    name,
                    level,
                    approx: false,
                    charging: false,
                    connected: true,
                    source: "usb".into(),
                },
            );
        }
        out.extend(generic.into_values());
        out
    }

    pub fn list() -> Vec<HidInfo> {
        let mut seen = HashSet::new();
        let mut v: Vec<HidInfo> = enumerate()
            .into_iter()
            .filter(|d| seen.insert((d.vid, d.pid, d.usage_page, d.usage)))
            .map(|d| HidInfo {
                has_battery_usage: has_battery_usage(&d),
                vid: format!("{:04X}", d.vid),
                pid: format!("{:04X}", d.pid),
                product: d.product.clone(),
                usage_page: format!("{:04X}", d.usage_page),
                usage: format!("{:04X}", d.usage),
                input_len: d.in_len,
                output_len: d.out_len,
                feature_len: d.feat_len,
            })
            .collect();
        v.sort_by(|a, b| (&a.vid, &a.pid, &a.usage_page).cmp(&(&b.vid, &b.pid, &b.usage_page)));
        v
    }
}

#[cfg(not(windows))]
mod imp {
    #[allow(dead_code)]
    pub fn read_all() -> Vec<crate::battery::Battery> {
        vec![]
    }
    pub fn list() -> Vec<super::HidInfo> {
        vec![]
    }
}

#[cfg_attr(not(windows), allow(unused_imports))]
pub use imp::{list, read_all};
