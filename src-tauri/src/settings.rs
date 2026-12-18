//! Настройки программы: settings.json в папке настроек приложения.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    /// Сочетание клавиш для открытия окна, например "Ctrl+Alt+D". Пусто — выключено.
    pub hotkey: String,
    /// Готовая тема ("graphite", "sraka", ...) или "custom"
    pub theme: String,
    /// Цвета своей темы (ключ CSS-переменной → цвет)
    pub custom: serde_json::Map<String, serde_json::Value>,
    /// Запускать вместе с Windows (свёрнутым в трей)
    pub autostart: bool,
    /// Крестик прячет окно в трей, а не закрывает программу
    pub close_to_tray: bool,
    /// Как часто обновлять данные, мс
    pub refresh_ms: u64,
    /// Показывать панель сведений справа
    pub details: bool,
    /// Вид списка процессов: groups / tree / flat
    pub view: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: "Ctrl+Alt+D".into(),
            theme: "graphite".into(),
            custom: Default::default(),
            autostart: false,
            close_to_tray: true,
            refresh_ms: 1000,
            details: true,
            view: "groups".into(),
        }
    }
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

pub fn load(dir: &Path) -> Settings {
    std::fs::read_to_string(path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(dir: &Path, s: &Settings) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(path(dir), json).map_err(|e| e.to_string())
}

/// Автозапуск через HKCU\...\Run (права администратора не нужны).
#[cfg(windows)]
pub fn set_autostart(on: bool) -> Result<(), String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "DispetcherSraki";
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(RUN)
        .map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_value(NAME, &format!("\"{}\" --hidden", exe.display()))
            .map_err(|e| e.to_string())
    } else {
        match key.delete_value(NAME) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(not(windows))]
pub fn set_autostart(_: bool) -> Result<(), String> {
    Ok(())
}
