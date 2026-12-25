//! Замена стандартного Диспетчера задач (Ctrl+Shift+Esc, «Диспетчер задач» в меню панели задач).
//!
//! Работает так же, как «Replace Task Manager» в Process Explorer: в реестре для taskmgr.exe
//! прописывается Debugger = наша программа. Когда Windows запускает taskmgr.exe, вместо него
//! стартует Диспетчер Сраки (или показывается уже открытое окно).
//! Ключ лежит в HKLM, поэтому нужны права администратора: если их нет, программа
//! перезапускает саму себя с запросом UAC только для записи в реестр.

use serde::Serialize;

#[derive(Serialize)]
pub struct Status {
    /// Ctrl+Shift+Esc сейчас открывает Диспетчер Сраки
    pub replaced: bool,
    /// Если taskmgr.exe перехватывает другая программа (например, Process Explorer) — её команда
    pub other: Option<String>,
}

/// Аргумент, с которым программа перезапускает себя от администратора.
pub const ARG: &str = "--set-taskmgr";

#[cfg(windows)]
mod imp {
    use super::Status;
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE};
    use winreg::RegKey;

    const IFEO: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe";

    fn our_command() -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(format!("\"{}\"", exe.display()))
    }

    pub fn status() -> Status {
        let current: Option<String> = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(IFEO, KEY_READ)
            .and_then(|k| k.get_value::<String, _>("Debugger"))
            .ok()
            .filter(|s| !s.trim().is_empty());
        let exe_name = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        match current {
            None => Status { replaced: false, other: None },
            Some(cmd) if !exe_name.is_empty() && cmd.to_lowercase().contains(&exe_name) => {
                Status { replaced: true, other: None }
            }
            Some(cmd) => Status { replaced: false, other: Some(cmd) },
        }
    }

    /// Прямая запись в реестр (только от администратора).
    pub fn write_registry(on: bool) -> Result<(), String> {
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        if on {
            let (key, _) = hklm.create_subkey(IFEO).map_err(|e| e.to_string())?;
            key.set_value("Debugger", &our_command()?).map_err(|e| e.to_string())
        } else {
            match hklm.open_subkey_with_flags(IFEO, KEY_SET_VALUE) {
                Ok(key) => match key.delete_value("Debugger") {
                    Ok(_) => Ok(()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(e) => Err(e.to_string()),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.to_string()),
            }
        }
    }

    /// Запускает нашу же программу от администратора с `--set-taskmgr on|off` и ждёт её.
    fn run_elevated(on: bool) -> Result<(), String> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
        use windows::Win32::UI::Shell::{
            ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        };
        use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

        let wide = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let file = wide(exe.as_os_str());
        let verb = wide(std::ffi::OsStr::new("runas"));
        let params = wide(std::ffi::OsStr::new(&format!("{} {}", super::ARG, if on { "on" } else { "off" })));

        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        unsafe {
            if ShellExecuteExW(&mut info).is_err() {
                return Err("Нужно подтвердить запрос администратора (UAC) — без этого Windows не даст заменить Диспетчер задач".into());
            }
            if info.hProcess.is_invalid() {
                return Err("Не удалось запустить помощника с правами администратора".into());
            }
            WaitForSingleObject(info.hProcess, INFINITE);
            let mut code = 1u32;
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
            if code == 0 {
                Ok(())
            } else {
                Err("Не получилось записать в реестр".into())
            }
        }
    }

    pub fn set(on: bool) -> Result<(), String> {
        if crate::winsys::is_admin() {
            write_registry(on)
        } else {
            run_elevated(on)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Status;
    pub fn status() -> Status {
        Status { replaced: false, other: None }
    }
    pub fn write_registry(_: bool) -> Result<(), String> {
        Err("Только для Windows".into())
    }
    pub fn set(_: bool) -> Result<(), String> {
        Err("Только для Windows".into())
    }
}

pub use imp::*;

/// Вызывается в самом начале main(): если нас запустили помощником от администратора,
/// записываем реестр и сразу выходим, не открывая окно.
pub fn handle_elevated_args() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == ARG) {
        let on = args.get(i + 1).map(|v| v == "on").unwrap_or(false);
        let code = if write_registry(on).is_ok() { 0 } else { 1 };
        std::process::exit(code);
    }
}
