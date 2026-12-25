//! Заряд беспроводных устройств: мыши, наушники, клавиатуры, геймпады.
//!
//! Источники:
//! * Bluetooth — тот же заряд, что Windows показывает в «Параметры → Bluetooth и устройства»
//!   (свойство устройства {104EA319-…} 2). Работает для всего, что подключено по Bluetooth
//!   и сообщает заряд системе.
//! * Xbox-геймпады — XInput (Windows отдаёт только уровни: мало / средне / полно).
//!
//! Заряд можно вывести на панель задач: отдельный значок в трее на каждое устройство,
//! с процентами на значке и цветом по уровню.

use serde::Serialize;

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Battery {
    /// Стабильный ключ (для настроек «прятать из трея»)
    pub id: String,
    pub name: String,
    /// mouse / keyboard / headphones / gamepad / other
    pub kind: String,
    /// 0–100
    pub level: u8,
    /// Уровень приблизительный (XInput, напряжение)
    pub approx: bool,
    /// Сейчас заряжается
    pub charging: bool,
    /// false — устройство спарено, но сейчас не подключено (заряд может быть старым)
    pub connected: bool,
    /// bluetooth / xbox / usb (свой приёмник 2.4 ГГц или провод)
    pub source: String,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn guess_kind(name: &str) -> &'static str {
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["mouse", "мыш", "mx master", "mx anywhere", "g pro", "g305", "g502", "viper", "deathadder", "basilisk", "pulsar", "model o", "model d"]) {
        "mouse"
    } else if has(&["keyboard", "клав", "keys", "mx mech"]) {
        "keyboard"
    } else if has(&["controller", "gamepad", "геймпад", "dualsense", "dualshock", "joy-con", "xbox"]) {
        "gamepad"
    } else if has(&["headset", "headphone", "наушник", "buds", "airpods", "earbuds", "wh-", "wf-", "jbl", "hyperx cloud", "arctis", "freebuds", "beats", "sound", "audio"]) {
        "headphones"
    } else {
        "other"
    }
}

#[cfg(windows)]
mod imp {
    use super::{guess_kind, Battery};
    use std::collections::HashMap;
    use windows::core::GUID;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDevicePropertyW,
        DIGCF_ALLCLASSES, DIGCF_PRESENT, SP_DEVINFO_DATA,
    };
    use windows::Win32::Devices::Properties::{DEVPKEY_Device_FriendlyName, DEVPKEY_NAME, DEVPROPTYPE};
    use windows::Win32::Foundation::DEVPROPKEY;

    /// Заряд Bluetooth-устройства (DEVPROP_TYPE_BYTE, 0–100)
    const BT_BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };
    /// Подключено ли устройство сейчас (DEVPROP_TYPE_BOOLEAN)
    const IS_CONNECTED: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x83da6326_97a6_4088_9453_a1923f573b29), pid: 15 };

    unsafe fn prop(set: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO, dev: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<Vec<u8>> {
        let mut ty = DEVPROPTYPE(0);
        let mut buf = vec![0u8; 512];
        let mut need = 0u32;
        SetupDiGetDevicePropertyW(set, dev, key, &mut ty, Some(buf.as_mut_slice()), Some(&mut need as *mut u32), 0).ok()?;
        buf.truncate(need as usize);
        Some(buf)
    }

    fn wide_str(b: &[u8]) -> String {
        let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        String::from_utf16_lossy(&w)
    }

    fn bluetooth() -> Vec<Battery> {
        let mut by_name: HashMap<String, Battery> = HashMap::new();
        unsafe {
            let Ok(set) = SetupDiGetClassDevsW(None, windows::core::PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) else {
                return vec![];
            };
            let mut i = 0u32;
            loop {
                let mut dev = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
                if SetupDiEnumDeviceInfo(set, i, &mut dev).is_err() {
                    break;
                }
                i += 1;
                let Some(level) = prop(set, &dev, &BT_BATTERY).and_then(|b| b.first().copied()) else {
                    continue;
                };
                if level > 100 {
                    continue;
                }
                let name = prop(set, &dev, &DEVPKEY_Device_FriendlyName)
                    .or_else(|| prop(set, &dev, &DEVPKEY_NAME))
                    .map(|b| wide_str(&b))
                    .unwrap_or_default();
                let name = name.trim().to_string();
                if name.is_empty() {
                    continue;
                }
                let connected = prop(set, &dev, &IS_CONNECTED).and_then(|b| b.first().copied()).map(|v| v != 0);
                let item = Battery {
                    id: format!("bt:{}", name.to_lowercase()),
                    kind: guess_kind(&name).into(),
                    name: name.clone(),
                    level,
                    approx: false,
                    charging: false,
                    connected: connected.unwrap_or(true),
                    source: "bluetooth".into(),
                };
                // Одно устройство часто видно несколько раз (сам девайс + его HID-часть) — берём подключённую запись.
                match by_name.get(&item.id) {
                    Some(old) if old.connected && !item.connected => {}
                    _ => {
                        by_name.insert(item.id.clone(), item);
                    }
                }
            }
            let _ = SetupDiDestroyDeviceInfoList(set);
        }
        by_name.into_values().collect()
    }

    fn xbox() -> Vec<Battery> {
        use windows::Win32::UI::Input::XboxController::{
            XInputGetBatteryInformation, XInputGetState, BATTERY_DEVTYPE_GAMEPAD, BATTERY_LEVEL_EMPTY, BATTERY_LEVEL_FULL,
            BATTERY_LEVEL_LOW, BATTERY_LEVEL_MEDIUM, BATTERY_TYPE_DISCONNECTED, BATTERY_TYPE_WIRED, XINPUT_BATTERY_INFORMATION,
            XINPUT_STATE,
        };
        let mut out = vec![];
        for slot in 0..4u32 {
            unsafe {
                let mut st = XINPUT_STATE::default();
                if XInputGetState(slot, &mut st) != 0 {
                    continue;
                }
                let mut bi = XINPUT_BATTERY_INFORMATION::default();
                if XInputGetBatteryInformation(slot, BATTERY_DEVTYPE_GAMEPAD, &mut bi) != 0 {
                    continue;
                }
                if bi.BatteryType == BATTERY_TYPE_DISCONNECTED || bi.BatteryType == BATTERY_TYPE_WIRED {
                    continue;
                }
                let level = match bi.BatteryLevel {
                    l if l == BATTERY_LEVEL_EMPTY => 5,
                    l if l == BATTERY_LEVEL_LOW => 25,
                    l if l == BATTERY_LEVEL_MEDIUM => 60,
                    l if l == BATTERY_LEVEL_FULL => 100,
                    _ => continue,
                };
                out.push(Battery {
                    id: format!("xbox:{slot}"),
                    name: format!("Геймпад Xbox {}", slot + 1),
                    kind: "gamepad".into(),
                    level,
                    approx: true,
                    charging: false,
                    connected: true,
                    source: "xbox".into(),
                });
            }
        }
        out
    }

    pub fn read_all() -> Vec<Battery> {
        let mut v = bluetooth();
        // Устройства на своём USB-приёмнике: Logitech, Razer, стандартный заряд HID.
        if let Ok(usb) = std::panic::catch_unwind(crate::hid::read_all) {
            v.extend(usb);
        }
        // Xbox-геймпад по Bluetooth уже есть в списке с точным процентом — XInput тогда не дублируем.
        let has_bt_pad = v.iter().any(|b| b.kind == "gamepad" && b.connected);
        if !has_bt_pad {
            v.extend(xbox());
        }
        v.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        v
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn read_all() -> Vec<super::Battery> {
        vec![]
    }
}

pub use imp::read_all;

/* ---------- значок для трея: проценты на цветной плашке ---------- */

const FONT: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

pub fn level_color(level: u8) -> [u8; 3] {
    if level > 50 {
        [0x2f, 0xb8, 0x7a]
    } else if level > 20 {
        [0xe0, 0x96, 0x2a]
    } else {
        [0xe5, 0x48, 0x4d]
    }
}

/// RGBA 32×32: скруглённая плашка цвета уровня и белые цифры.
pub fn render_icon(level: u8, connected: bool) -> Vec<u8> {
    const S: usize = 32;
    let mut px = vec![0u8; S * S * 4];
    let [r, g, b] = if connected { level_color(level) } else { [0x6b, 0x6f, 0x78] };
    let radius = 7.0f32;
    for y in 0..S {
        for x in 0..S {
            // расстояние до скруглённого прямоугольника — мягкий край
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let cx = fx.clamp(radius, S as f32 - radius);
            let cy = fy.clamp(radius, S as f32 - radius);
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let a = (radius - d + 0.5).clamp(0.0, 1.0);
            let i = (y * S + x) * 4;
            px[i] = r;
            px[i + 1] = g;
            px[i + 2] = b;
            px[i + 3] = (a * 255.0) as u8;
        }
    }
    let digits: Vec<usize> = level.min(100).to_string().bytes().map(|c| (c - b'0') as usize).collect();
    let (scale, gap) = if digits.len() >= 3 { (3usize, 1usize) } else { (4, 2) };
    let w = digits.len() * 3 * scale + (digits.len() - 1) * gap;
    let h = 5 * scale;
    let x0 = (S - w) / 2;
    let y0 = (S - h) / 2;
    for (k, d) in digits.iter().enumerate() {
        let dx = x0 + k * (3 * scale + gap);
        for (row, bits) in FONT[*d].iter().enumerate() {
            for col in 0..3 {
                if bits & (0b100 >> col) == 0 {
                    continue;
                }
                for yy in 0..scale {
                    for xx in 0..scale {
                        let x = dx + col * scale + xx;
                        let y = y0 + row * scale + yy;
                        let i = (y * S + x) * 4;
                        px[i] = 255;
                        px[i + 1] = 255;
                        px[i + 2] = 255;
                        px[i + 3] = 255;
                    }
                }
            }
        }
    }
    px
}

pub fn kind_label(kind: &str) -> &'static str {
    match kind {
        "mouse" => "Мышь",
        "keyboard" => "Клавиатура",
        "headphones" => "Наушники",
        "gamepad" => "Геймпад",
        _ => "Устройство",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn icon_sizes() {
        for l in [0u8, 7, 42, 99, 100] {
            assert_eq!(render_icon(l, true).len(), 32 * 32 * 4);
        }
    }
    #[test]
    fn kinds() {
        assert_eq!(guess_kind("MX Master 3S"), "mouse");
        assert_eq!(guess_kind("WH-1000XM4"), "headphones");
        assert_eq!(guess_kind("Xbox Wireless Controller"), "gamepad");
    }
}

#[cfg(test)]
mod dump {
    #[test]
    #[ignore]
    fn dump_icons() {
        for (l, c) in [(87u8, true), (42, true), (9, true), (100, true), (63, false)] {
            let px = super::render_icon(l, c);
            let f = std::fs::File::create(format!("/tmp/bat_{l}.png")).unwrap();
            let mut e = png::Encoder::new(f, 32, 32);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&px).unwrap();
        }
    }
}
