//! Видеокарта NVIDIA через NVML (библиотека ставится вместе с драйвером).
//! Если NVML нет (другая видеокарта), просто ничего не показываем.

use crate::sampler::GpuInfo;
use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
use nvml_wrapper::Nvml;

pub struct Gpu {
    nvml: Nvml,
}

impl Gpu {
    pub fn new() -> Option<Self> {
        let nvml = Nvml::init().ok()?;
        nvml.device_by_index(0).ok()?;
        Some(Self { nvml })
    }

    pub fn read(&self) -> Option<GpuInfo> {
        let d = self.nvml.device_by_index(0).ok()?;
        let util = d.utilization_rates().map(|u| u.gpu).unwrap_or(0);
        let (mem_used, mem_total) = d
            .memory_info()
            .map(|m| (m.used, m.total))
            .unwrap_or((0, 0));
        Some(GpuInfo {
            name: d.name().unwrap_or_else(|_| "GPU".into()),
            util,
            mem_used,
            mem_total,
            temp: d.temperature(TemperatureSensor::Gpu).ok(),
            power_w: d.power_usage().ok().map(|mw| mw as f32 / 1000.0),
        })
    }
}
