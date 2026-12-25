//! Заряд устройств прямо на панели задач Windows (как в TrafficMonitor):
//! маленькое прозрачное окно без рамки стоит поверх панели, слева от значков трея.
//!
//! Раз в секунду окно заново встаёт поверх панели задач (панель сама любит вылезать наверх),
//! подстраивается под её высоту и положение и прячется, когда открыта игра или видео на весь экран.

use serde::Serialize;

/// Заголовок окна — по нему находим его HWND.
#[cfg_attr(not(windows), allow(dead_code))]
pub const TITLE: &str = "DispetcherSrakiBatBar";

#[derive(Serialize, Clone, Copy, Default, Debug)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub h: i32,
    /// Панель задач светлая (тогда текст тёмный)
    pub light: bool,
}

#[cfg(windows)]
mod imp {
    use super::Place;
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, FindWindowW, GetClassNameW, GetForegroundWindow, GetWindowRect, SetWindowPos, HWND_TOPMOST,
        SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    };

    fn rect(h: HWND) -> Option<RECT> {
        let mut r = RECT::default();
        unsafe { GetWindowRect(h, &mut r).ok()? };
        (r.right > r.left && r.bottom > r.top).then_some(r)
    }

    fn light_taskbar() -> bool {
        use winreg::enums::HKEY_CURRENT_USER;
        winreg::RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|k| k.get_value::<u32, _>("SystemUsesLightTheme"))
            .map(|v| v == 1)
            .unwrap_or(false)
    }

    /// Где поставить окно шириной `width` (физические пиксели). None — панель вертикальная/не найдена.
    pub fn place(width: i32, offset: i32) -> Option<Place> {
        unsafe {
            let tb = FindWindowW(w!("Shell_TrayWnd"), windows::core::PCWSTR::null()).ok()?;
            let r = rect(tb)?;
            let (tw, th) = (r.right - r.left, r.bottom - r.top);
            if tw < th {
                return None; // панель сбоку — туда не лезем
            }
            // Правый край — левая граница области трея; если её не видно (бывает на Windows 11) — прикидываем.
            let tray_left = FindWindowExW(Some(tb), None, w!("TrayNotifyWnd"), windows::core::PCWSTR::null())
                .ok()
                .and_then(rect)
                .filter(|t| t.left > r.left + tw / 2 && t.left < r.right)
                .map(|t| t.left)
                .unwrap_or(r.right - th * 7);
            Some(Place { x: tray_left - width - 6 - offset, y: r.top, h: th, light: light_taskbar() })
        }
    }

    /// Открыта ли программа на весь экран (игра, видео) на том же мониторе, что и панель.
    pub fn fullscreen_app() -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_invalid() {
                return false;
            }
            let mut cls = [0u16; 64];
            let n = GetClassNameW(fg, &mut cls) as usize;
            let cls = String::from_utf16_lossy(&cls[..n.min(64)]);
            if matches!(cls.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                return false;
            }
            let Some(r) = rect(fg) else { return false };
            let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(mon, &mut mi).as_bool() {
                return false;
            }
            let m = mi.rcMonitor;
            r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
        }
    }

    fn own_hwnd() -> Option<HWND> {
        let title: Vec<u16> = super::TITLE.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { FindWindowW(windows::core::PCWSTR::null(), windows::core::PCWSTR(title.as_ptr())).ok() }
    }

    /// Поставить окно на место поверх панели задач (или спрятать).
    pub fn apply(p: Option<(Place, i32)>) {
        let Some(h) = own_hwnd() else { return };
        unsafe {
            match p {
                Some((p, w)) => {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), p.x, p.y, w, p.h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                }
                None => {
                    let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_HIDEWINDOW | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE);
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Place;
    pub fn place(_: i32, _: i32) -> Option<Place> {
        None
    }
    pub fn fullscreen_app() -> bool {
        false
    }
    pub fn apply(_: Option<(Place, i32)>) {}
}

pub use imp::*;
