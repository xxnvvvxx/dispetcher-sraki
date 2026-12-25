//! Иконка и «человеческое» имя программы (FileDescription) по пути к exe,
//! а также список процессов, у которых есть видимые окна (это «Приложения»).

use serde::Serialize;

#[derive(Serialize, Clone, Default)]
pub struct Meta {
    /// data:image/png;base64,... или пусто
    pub icon: String,
    /// Описание файла, например «Google Chrome»
    pub desc: String,
    /// Издатель (CompanyName)
    pub company: String,
}

/// Кодирует RGBA-пиксели в data-URL с PNG.
#[allow(dead_code)]
fn png_data_url(w: u32, h: u32, rgba: &[u8]) -> Option<String> {
    use base64::Engine;
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(out)
    ))
}

#[cfg(windows)]
mod imp {
    use super::{png_data_url, Meta};
    use std::collections::HashSet;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{BOOL, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, FILE_FLAGS_AND_ATTRIBUTES,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, EnumWindows, GetIconInfo, GetWindow, GetWindowLongW, InternalGetWindowText,
        GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, HICON, ICONINFO,
        WS_EX_TOOLWINDOW,
    };

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn init_com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    }

    unsafe fn icon_to_png(hicon: HICON) -> Option<String> {
        let mut info = ICONINFO::default();
        GetIconInfo(hicon, &mut info).ok()?;
        let color = info.hbmColor;
        let mask = info.hbmMask;
        let mut result = None;
        if !color.is_invalid() {
            let mut bm = BITMAP::default();
            let got = GetObjectW(
                color.into(),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut BITMAP as *mut _),
            );
            if got != 0 && bm.bmWidth > 0 && bm.bmHeight > 0 {
                let (w, h) = (bm.bmWidth, bm.bmHeight);
                let mut bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h, // сверху вниз
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut buf = vec![0u8; (w * h * 4) as usize];
                let dc = CreateCompatibleDC(None);
                let lines = GetDIBits(
                    dc,
                    color,
                    0,
                    h as u32,
                    Some(buf.as_mut_ptr() as *mut _),
                    &mut bmi,
                    DIB_RGB_COLORS,
                );
                let _ = DeleteDC(dc);
                if lines > 0 {
                    // BGRA → RGBA; старые иконки без альфы делаем непрозрачными.
                    let has_alpha = buf.chunks_exact(4).any(|p| p[3] != 0);
                    for p in buf.chunks_exact_mut(4) {
                        p.swap(0, 2);
                        if !has_alpha {
                            p[3] = 255;
                        }
                    }
                    result = png_data_url(w as u32, h as u32, &buf);
                }
            }
            let _ = DeleteObject(color.into());
        }
        if !mask.is_invalid() {
            let _ = DeleteObject(mask.into());
        }
        result
    }

    fn icon(path: &str) -> String {
        let w = wide(path);
        unsafe {
            let mut sfi = SHFILEINFOW::default();
            let ok = SHGetFileInfoW(
                PCWSTR(w.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut sfi as *mut SHFILEINFOW),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if ok == 0 || sfi.hIcon.is_invalid() {
                return String::new();
            }
            let url = icon_to_png(sfi.hIcon).unwrap_or_default();
            let _ = DestroyIcon(sfi.hIcon);
            url
        }
    }

    fn version_strings(path: &str) -> (String, String) {
        let w = wide(path);
        unsafe {
            let size = GetFileVersionInfoSizeW(PCWSTR(w.as_ptr()), None);
            if size == 0 {
                return Default::default();
            }
            let mut data = vec![0u8; size as usize];
            if GetFileVersionInfoW(PCWSTR(w.as_ptr()), None, size, data.as_mut_ptr() as *mut _).is_err() {
                return Default::default();
            }
            let query = |sub: &str| -> Option<(*mut core::ffi::c_void, u32)> {
                let ws = wide(sub);
                let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
                let mut len = 0u32;
                VerQueryValueW(data.as_ptr() as *const _, PCWSTR(ws.as_ptr()), &mut ptr, &mut len)
                    .as_bool()
                    .then_some((ptr, len))
                    .filter(|(p, l)| !p.is_null() && *l > 0)
            };
            // Список языков/кодировок; если его нет — пробуем самые частые.
            let mut langs: Vec<(u16, u16)> = Vec::new();
            if let Some((p, len)) = query(r"\VarFileInfo\Translation") {
                let pairs = std::slice::from_raw_parts(p as *const u16, (len / 2) as usize);
                for c in pairs.chunks_exact(2) {
                    langs.push((c[0], c[1]));
                }
            }
            langs.extend([(0x0409, 0x04B0), (0x0409, 0x04E4), (0x0419, 0x04B0), (0x0000, 0x04B0)]);
            let read = |name: &str| -> String {
                for (lang, cp) in &langs {
                    if let Some((p, len)) = query(&format!(r"\StringFileInfo\{lang:04x}{cp:04x}\{name}")) {
                        let s = std::slice::from_raw_parts(p as *const u16, len as usize);
                        let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
                        let v = String::from_utf16_lossy(&s[..end]).trim().to_string();
                        if !v.is_empty() {
                            return v;
                        }
                    }
                }
                String::new()
            };
            (read("FileDescription"), read("CompanyName"))
        }
    }

    pub fn meta(path: &str) -> Meta {
        let (desc, company) = version_strings(path);
        Meta { icon: icon(path), desc, company }
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let set = &mut *(lp.0 as *mut HashSet<u32>);
        // InternalGetWindowText не шлёт сообщений окну, поэтому не виснет
        // на зависших программах (GetWindowTextLength под нагрузкой мог блокировать).
        let mut title = [0u16; 2];
        if IsWindowVisible(hwnd).as_bool()
            && InternalGetWindowText(hwnd, &mut title) > 0
            && GetWindow(hwnd, GW_OWNER).map(|h| h.is_invalid()).unwrap_or(true)
            && (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0) == 0
        {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
            if pid != 0 {
                set.insert(pid);
            }
        }
        BOOL(1)
    }

    /// PID процессов, у которых есть обычные видимые окна на панели задач.
    pub fn window_pids() -> HashSet<u32> {
        let mut set: HashSet<u32> = HashSet::new();
        unsafe {
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut set as *mut _ as isize));
        }
        set
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Meta;
    use std::collections::HashSet;
    pub fn init_com() {}
    pub fn meta(_: &str) -> Meta {
        Meta::default()
    }
    pub fn window_pids() -> HashSet<u32> {
        HashSet::new()
    }
}

pub use imp::*;
