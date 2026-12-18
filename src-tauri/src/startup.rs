//! Автозагрузка: ключи реестра Run и папки «Автозагрузка».
//! Включение/выключение — так же, как это делает сам Диспетчер задач Windows:
//! через ключи ...\Explorer\StartupApproved (первый байт 02 — вкл., 03 — выкл.).

use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct StartupItem {
    /// Уникальный идентификатор для переключения: "<место>|<имя>"
    pub id: String,
    pub name: String,
    pub command: String,
    pub location: String,
    pub enabled: bool,
    /// Нужны права администратора, чтобы переключить
    pub needs_admin: bool,
}

#[cfg(windows)]
mod imp {
    use super::StartupItem;
    use winreg::enums::*;
    use winreg::types::FromRegValue;
    use winreg::{RegKey, RegValue, HKEY};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

    struct Src {
        code: &'static str,
        label: &'static str,
        hive: HKEY,
        /// Где лежат записи (None — папка «Автозагрузка»)
        run_key: Option<&'static str>,
        approved_hive: HKEY,
        approved_sub: &'static str,
        folder: Option<fn() -> Option<std::path::PathBuf>>,
        admin: bool,
    }

    fn user_folder() -> Option<std::path::PathBuf> {
        std::env::var_os("APPDATA").map(|a| {
            std::path::Path::new(&a).join(r"Microsoft\Windows\Start Menu\Programs\Startup")
        })
    }
    fn common_folder() -> Option<std::path::PathBuf> {
        std::env::var_os("ProgramData").map(|a| {
            std::path::Path::new(&a).join(r"Microsoft\Windows\Start Menu\Programs\Startup")
        })
    }

    fn sources() -> Vec<Src> {
        vec![
            Src { code: "hkcu", label: "Реестр: текущий пользователь", hive: HKEY_CURRENT_USER, run_key: Some(RUN), approved_hive: HKEY_CURRENT_USER, approved_sub: "Run", folder: None, admin: false },
            Src { code: "hklm", label: "Реестр: все пользователи", hive: HKEY_LOCAL_MACHINE, run_key: Some(RUN), approved_hive: HKEY_LOCAL_MACHINE, approved_sub: "Run", folder: None, admin: true },
            Src { code: "hklm32", label: "Реестр: все пользователи (32-бит)", hive: HKEY_LOCAL_MACHINE, run_key: Some(RUN32), approved_hive: HKEY_LOCAL_MACHINE, approved_sub: "Run32", folder: None, admin: true },
            Src { code: "ufold", label: "Папка «Автозагрузка» пользователя", hive: HKEY_CURRENT_USER, run_key: None, approved_hive: HKEY_CURRENT_USER, approved_sub: "StartupFolder", folder: Some(user_folder), admin: false },
            Src { code: "cfold", label: "Папка «Автозагрузка» для всех", hive: HKEY_LOCAL_MACHINE, run_key: None, approved_hive: HKEY_LOCAL_MACHINE, approved_sub: "StartupFolder", folder: Some(common_folder), admin: true },
        ]
    }

    fn approved_enabled(src: &Src, name: &str) -> bool {
        RegKey::predef(src.approved_hive)
            .open_subkey(format!(r"{APPROVED}\{}", src.approved_sub))
            .and_then(|k| k.get_raw_value(name))
            .map(|v| v.bytes.first().map(|b| b % 2 == 0).unwrap_or(true))
            .unwrap_or(true)
    }

    pub fn list() -> Vec<StartupItem> {
        let mut out = Vec::new();
        for src in sources() {
            if let Some(run) = src.run_key {
                let Ok(key) = RegKey::predef(src.hive).open_subkey_with_flags(run, KEY_READ) else { continue };
                for (name, val) in key.enum_values().flatten() {
                    let command = String::from_reg_value(&val).unwrap_or_default();
                    out.push(StartupItem {
                        id: format!("{}|{}", src.code, name),
                        enabled: approved_enabled(&src, &name),
                        name,
                        command,
                        location: src.label.into(),
                        needs_admin: src.admin,
                    });
                }
            } else if let Some(dir) = src.folder.and_then(|f| f()) {
                let Ok(rd) = std::fs::read_dir(&dir) else { continue };
                for e in rd.flatten() {
                    let fname = e.file_name().to_string_lossy().into_owned();
                    if fname.eq_ignore_ascii_case("desktop.ini") {
                        continue;
                    }
                    out.push(StartupItem {
                        id: format!("{}|{}", src.code, fname),
                        enabled: approved_enabled(&src, &fname),
                        name: fname.trim_end_matches(".lnk").to_string(),
                        command: e.path().to_string_lossy().into_owned(),
                        location: src.label.into(),
                        needs_admin: src.admin,
                    });
                }
            }
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        out
    }

    pub fn set_enabled(id: &str, enabled: bool) -> Result<(), String> {
        let (code, name) = id.split_once('|').ok_or("Неверный id")?;
        let src = sources().into_iter().find(|s| s.code == code).ok_or("Неизвестное место")?;
        let (key, _) = RegKey::predef(src.approved_hive)
            .create_subkey(format!(r"{APPROVED}\{}", src.approved_sub))
            .map_err(|_| {
                if src.admin {
                    "Нужны права администратора".to_string()
                } else {
                    "Не удалось открыть раздел реестра".to_string()
                }
            })?;
        let mut bytes = vec![0u8; 12];
        bytes[0] = if enabled { 0x02 } else { 0x03 };
        if !enabled {
            // Время отключения в формате FILETIME — как пишет Windows.
            let ft = (crate::sampler::now_ts() as u64 + 11_644_473_600) * 10_000_000;
            bytes[4..12].copy_from_slice(&ft.to_le_bytes());
        }
        key.set_raw_value(name, &RegValue { bytes, vtype: REG_BINARY })
            .map_err(|_| if src.admin { "Нужны права администратора".to_string() } else { "Не удалось записать в реестр".to_string() })
    }
}

#[cfg(not(windows))]
mod imp {
    use super::StartupItem;
    pub fn list() -> Vec<StartupItem> {
        Vec::new()
    }
    pub fn set_enabled(_: &str, _: bool) -> Result<(), String> {
        Err("Только для Windows".into())
    }
}

pub use imp::*;
