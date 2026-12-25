//! Всё, что напрямую трогает Windows: приоритет, права администратора,
//! «кто держит файл» (Restart Manager).

use serde::Serialize;

#[derive(Serialize)]
pub struct Locker {
    pub pid: u32,
    pub app: String,
    pub service: String,
}

#[cfg(windows)]
mod imp {
    use super::Locker;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows::Win32::System::RestartManager::{
        RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY,
        RM_PROCESS_INFO,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, OpenProcess, SetPriorityClass, SetThreadPriority,
        ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
        IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_SET_INFORMATION,
        REALTIME_PRIORITY_CLASS, THREAD_PRIORITY_HIGHEST,
    };
    use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn set_priority(pid: u32, level: &str) -> Result<(), String> {
        let class = match level {
            "idle" => IDLE_PRIORITY_CLASS,
            "below" => BELOW_NORMAL_PRIORITY_CLASS,
            "normal" => NORMAL_PRIORITY_CLASS,
            "above" => ABOVE_NORMAL_PRIORITY_CLASS,
            "high" => HIGH_PRIORITY_CLASS,
            "realtime" => REALTIME_PRIORITY_CLASS,
            _ => return Err("Неизвестный приоритет".into()),
        };
        unsafe {
            let h = OpenProcess(PROCESS_SET_INFORMATION, false, pid)
                .map_err(|_| "Нет доступа к процессу (попробуй от администратора)".to_string())?;
            let r = SetPriorityClass(h, class).map_err(|e| e.message().to_string());
            let _ = CloseHandle(h);
            r
        }
    }

    pub fn is_admin() -> bool {
        unsafe { IsUserAnAdmin().as_bool() }
    }

    /// Высокий приоритет самой программе — как у стандартного Диспетчера задач.
    pub fn boost_self() {
        unsafe {
            let _ = SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        }
    }

    pub fn boost_current_thread() {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        }
    }

    pub fn restart_as_admin() -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let file = wide(exe.as_os_str());
        let verb = wide(std::ffi::OsStr::new("runas"));
        let r = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(verb.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (r.0 as isize) > 32 {
            std::process::exit(0);
        }
        Err("Запуск от администратора отменён".into())
    }

    fn collect_files(p: &Path, out: &mut Vec<PathBuf>, limit: usize) {
        if out.len() >= limit {
            return;
        }
        if p.is_file() {
            out.push(p.to_path_buf());
        } else if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                collect_files(&e.path(), out, limit);
                if out.len() >= limit {
                    return;
                }
            }
        }
    }

    pub fn lockers(path: &str) -> Result<Vec<Locker>, String> {
        let mut files = Vec::new();
        collect_files(Path::new(path), &mut files, 3000);
        if files.is_empty() {
            return Err("Файл или папка не найдены (или папка пустая)".into());
        }
        let wides: Vec<Vec<u16>> = files.iter().map(|f| wide(f.as_os_str())).collect();
        let ptrs: Vec<PCWSTR> = wides.iter().map(|w| PCWSTR(w.as_ptr())).collect();

        unsafe {
            let mut session = 0u32;
            let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
            if RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())) != ERROR_SUCCESS {
                return Err("Не удалось запустить Restart Manager".into());
            }
            let result = (|| {
                if RmRegisterResources(session, Some(ptrs.as_slice()), None, None) != ERROR_SUCCESS {
                    return Err("Не удалось зарегистрировать файлы".to_string());
                }
                let mut needed = 0u32;
                let mut count = 0u32;
                let mut reasons = 0u32;
                let mut infos: Vec<RM_PROCESS_INFO> = Vec::new();
                loop {
                    let rc = RmGetList(
                        session,
                        &mut needed,
                        &mut count,
                        if infos.is_empty() { None } else { Some(infos.as_mut_ptr()) },
                        &mut reasons,
                    );
                    if rc == ERROR_SUCCESS {
                        infos.truncate(count as usize);
                        break;
                    }
                    if rc == ERROR_MORE_DATA {
                        infos = vec![RM_PROCESS_INFO::default(); needed as usize + 4];
                        count = infos.len() as u32;
                        continue;
                    }
                    return Err(format!("RmGetList вернул ошибку {}", rc.0));
                }
                if needed == 0 {
                    infos.clear();
                }
                Ok(infos
                    .iter()
                    .map(|i| Locker {
                        pid: i.Process.dwProcessId,
                        app: from_wide(&i.strAppName),
                        service: from_wide(&i.strServiceShortName),
                    })
                    .collect())
            })();
            let _ = RmEndSession(session);
            result
        }
    }

    fn from_wide(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Locker;
    pub fn set_priority(_: u32, _: &str) -> Result<(), String> {
        Err("Только для Windows".into())
    }
    pub fn is_admin() -> bool {
        false
    }
    pub fn boost_self() {}
    pub fn boost_current_thread() {}
    pub fn restart_as_admin() -> Result<(), String> {
        Err("Только для Windows".into())
    }
    pub fn lockers(_: &str) -> Result<Vec<Locker>, String> {
        Err("Только для Windows".into())
    }
}

pub use imp::*;

/// Показать файл в Проводнике.
pub fn reveal(path: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(format!("/select,{path}"))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Только для Windows".into())
    }
}

/// Сведения о железе для панели «Этот компьютер» (через PowerShell/CIM, один раз).
#[cfg(windows)]
pub fn hardware_info() -> serde_json::Value {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const SCRIPT: &str = r#"
[Console]::OutputEncoding=[Text.Encoding]::UTF8
$ErrorActionPreference='SilentlyContinue'
$cpu=Get-CimInstance Win32_Processor | Select-Object Name,NumberOfCores,NumberOfLogicalProcessors,MaxClockSpeed
$mem=Get-CimInstance Win32_PhysicalMemory | Select-Object Capacity,Speed,ConfiguredClockSpeed,Manufacturer,PartNumber,DeviceLocator,SMBIOSMemoryType,FormFactor
$slots=(Get-CimInstance Win32_PhysicalMemoryArray | Measure-Object -Property MemoryDevices -Sum).Sum
$disks=Get-PhysicalDisk | Select-Object FriendlyName,@{n='MediaType';e={"$($_.MediaType)"}},@{n='BusType';e={"$($_.BusType)"}},Size
$gpu=Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion
$net=Get-NetAdapter -Physical | Where-Object Status -eq 'Up' | Select-Object Name,InterfaceDescription,LinkSpeed
$os=Get-CimInstance Win32_OperatingSystem | Select-Object Caption,Version,BuildNumber
[pscustomobject]@{cpu=@($cpu);mem=@($mem);slots=$slots;disks=@($disks);gpu=@($gpu);net=@($net);os=$os} | ConvertTo-Json -Depth 4 -Compress
"#;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", SCRIPT])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match out {
        Ok(o) => {
            let text = String::from_utf8_lossy(&o.stdout);
            let text = text.trim_start_matches('\u{feff}').trim();
            serde_json::from_str(text).unwrap_or(serde_json::Value::Null)
        }
        Err(_) => serde_json::Value::Null,
    }
}

#[cfg(not(windows))]
pub fn hardware_info() -> serde_json::Value {
    serde_json::Value::Null
}
