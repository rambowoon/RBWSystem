use std::collections::HashMap;

use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::Nvml;
use windows::core::PCWSTR;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};

use crate::model::round1;

const BYTES_PER_GIB: f64 = 1_073_741_824.0;
const PDH_MORE_DATA: u32 = 0x8000_07D2;

#[derive(Debug, Clone, Copy)]
pub struct GpuSample {
    pub gpu_load: u32,
    pub gpu_temp: i32,
    pub gpu_power_w: i32,
    pub gpu_clock_mhz: i32,
    pub vram_used_gb: f64,
    pub vram_total_gb: f64,
}

impl Default for GpuSample {
    fn default() -> Self {
        Self {
            gpu_load: 0,
            gpu_temp: -1,
            gpu_power_w: -1,
            gpu_clock_mhz: -1,
            vram_used_gb: 0.0,
            vram_total_gb: 0.0,
        }
    }
}

struct DxgiPdhGpuFallback {
    luid_prefix: String,
    is_integrated: bool,
    total_vram_bytes: u64,
    query: PDH_HQUERY,
    engine_counter: PDH_HCOUNTER,
    dedicated_counter: PDH_HCOUNTER,
    shared_counter: PDH_HCOUNTER,
}

impl DxgiPdhGpuFallback {
    fn new() -> Option<Self> {
        let (luid_prefix, is_integrated, total_vram_bytes) = select_primary_dxgi_adapter()?;

        let mut query = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }

        let engine_path: Vec<u16> = "\\GPU Engine(*)\\Utilization Percentage\0"
            .encode_utf16()
            .collect();
        let dedicated_path: Vec<u16> = "\\GPU Adapter Memory(*)\\Dedicated Usage\0"
            .encode_utf16()
            .collect();
        let shared_path: Vec<u16> = "\\GPU Adapter Memory(*)\\Shared Usage\0"
            .encode_utf16()
            .collect();

        let mut engine_counter = PDH_HCOUNTER::default();
        let mut dedicated_counter = PDH_HCOUNTER::default();
        let mut shared_counter = PDH_HCOUNTER::default();

        let ok = unsafe {
            PdhAddEnglishCounterW(query, PCWSTR(engine_path.as_ptr()), 0, &mut engine_counter)
                == 0
                && PdhAddEnglishCounterW(
                    query,
                    PCWSTR(dedicated_path.as_ptr()),
                    0,
                    &mut dedicated_counter,
                ) == 0
                && PdhAddEnglishCounterW(
                    query,
                    PCWSTR(shared_path.as_ptr()),
                    0,
                    &mut shared_counter,
                ) == 0
        };

        if !ok {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return None;
        }

        unsafe {
            let _ = PdhCollectQueryData(query);
        }

        Some(Self {
            luid_prefix,
            is_integrated,
            total_vram_bytes,
            query,
            engine_counter,
            dedicated_counter,
            shared_counter,
        })
    }

    fn sample(&self) -> GpuSample {
        let vram_total_gb = round1(self.total_vram_bytes as f64 / BYTES_PER_GIB);

        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return GpuSample {
                vram_total_gb,
                ..GpuSample::default()
            };
        }

        let mut engine_totals: HashMap<String, f64> = HashMap::new();
        for (name, val) in read_pdh_counter_array(self.engine_counter) {
            if !name.contains(&self.luid_prefix) || !val.is_finite() || val < 0.0 {
                continue;
            }
            let engtype = extract_engtype(&name);
            *engine_totals.entry(engtype).or_insert(0.0) += val;
        }

        let gpu_load = engine_totals
            .values()
            .copied()
            .fold(0.0f64, f64::max)
            .round()
            .clamp(0.0, 100.0) as u32;

        let dedicated_used: u64 = read_pdh_counter_array(self.dedicated_counter)
            .into_iter()
            .filter(|(name, val)| name.contains(&self.luid_prefix) && val.is_finite() && *val >= 0.0)
            .map(|(_, val)| val as u64)
            .sum();

        let shared_used: u64 = read_pdh_counter_array(self.shared_counter)
            .into_iter()
            .filter(|(name, val)| name.contains(&self.luid_prefix) && val.is_finite() && *val >= 0.0)
            .map(|(_, val)| val as u64)
            .sum();

        let used_bytes = if self.is_integrated {
            dedicated_used.saturating_add(shared_used)
        } else {
            dedicated_used
        };

        GpuSample {
            gpu_load,
            gpu_temp: -1,
            gpu_power_w: -1,
            gpu_clock_mhz: -1,
            vram_used_gb: round1(used_bytes as f64 / BYTES_PER_GIB),
            vram_total_gb,
        }
    }
}

impl Drop for DxgiPdhGpuFallback {
    fn drop(&mut self) {
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

/// Collects NVIDIA GPU metrics via `nvml-wrapper`, or falls back to Windows DXGI + PDH.
pub struct GpuCollector {
    nvml: Option<Nvml>,
    fallback: Option<DxgiPdhGpuFallback>,
}

impl GpuCollector {
    /// Initializes NVML first; if unavailable, initializes DXGI + PDH for integrated/other GPUs.
    pub fn new() -> Self {
        let nvml = Nvml::init().ok();
        let fallback = if nvml.is_none() {
            DxgiPdhGpuFallback::new()
        } else {
            None
        };
        Self { nvml, fallback }
    }

    /// Returns `true` when NVIDIA NVML was initialized successfully.
    pub fn is_available(&self) -> bool {
        self.nvml.is_some()
    }

    /// Reads GPU load, temperature, power draw, clock, and VRAM usage.
    pub fn sample(&self) -> GpuSample {
        if let Some(ref nvml) = self.nvml {
            if let Ok(dev) = nvml.device_by_index(0) {
                let gpu_load = dev
                    .utilization_rates()
                    .map(|u| u.gpu.min(100))
                    .unwrap_or(0);
                let gpu_temp = dev
                    .temperature(TemperatureSensor::Gpu)
                    .map(|t| t as i32)
                    .unwrap_or(-1);
                let gpu_power_w = dev
                    .power_usage()
                    .map(|mw| (mw as f64 / 1000.0).round() as i32)
                    .unwrap_or(-1);
                let gpu_clock_mhz = dev
                    .clock_info(Clock::Graphics)
                    .map(|c| c as i32)
                    .unwrap_or(-1);
                let (vram_used_gb, vram_total_gb) = dev
                    .memory_info()
                    .map(|m| {
                        (
                            round1(m.used as f64 / BYTES_PER_GIB),
                            round1(m.total as f64 / BYTES_PER_GIB),
                        )
                    })
                    .unwrap_or((0.0, 0.0));

                return GpuSample {
                    gpu_load,
                    gpu_temp,
                    gpu_power_w,
                    gpu_clock_mhz,
                    vram_used_gb,
                    vram_total_gb,
                };
            }
        }

        if let Some(ref fb) = self.fallback {
            return fb.sample();
        }

        GpuSample::default()
    }
}

impl Default for GpuCollector {
    fn default() -> Self {
        Self::new()
    }
}

fn select_primary_dxgi_adapter() -> Option<(String, bool, u64)> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let mut best: Option<(u64, u64, String, bool, u64)> = None;

    let mut idx = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(idx) } {
        idx += 1;
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0 {
            continue;
        }

        let dedicated = desc.DedicatedVideoMemory as u64;
        let shared = desc.SharedSystemMemory as u64;
        let is_integrated = dedicated < 512 * 1024 * 1024;
        let total = if is_integrated {
            dedicated.saturating_add(shared)
        } else {
            dedicated
        };

        let luid_prefix = format!(
            "luid_0x{:08x}_0x{:08x}",
            desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart
        );

        let replace = match best {
            None => true,
            Some((best_ded, best_shared, _, _, _)) => (dedicated, shared) > (best_ded, best_shared),
        };
        if replace {
            best = Some((dedicated, shared, luid_prefix, is_integrated, total));
        }
    }

    best.map(|(_, _, luid, is_int, total)| (luid, is_int, total))
}

fn read_pdh_counter_array(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    let mut buf_size: u32 = 0;
    let mut item_count: u32 = 0;

    let status = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            None,
        )
    };

    if status != PDH_MORE_DATA || buf_size == 0 {
        return Vec::new();
    }

    let mut buffer = vec![0u8; buf_size as usize];
    let item_ptr = buffer.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    let status = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            Some(item_ptr),
        )
    };

    if status != 0 || item_count == 0 {
        return Vec::new();
    }

    let items = unsafe { std::slice::from_raw_parts(item_ptr, item_count as usize) };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let name = if item.szName.is_null() {
            String::new()
        } else {
            unsafe { item.szName.to_string().unwrap_or_default() }.to_ascii_lowercase()
        };
        let val = unsafe { item.FmtValue.Anonymous.doubleValue };
        out.push((name, val));
    }
    out
}

fn extract_engtype(instance_name: &str) -> String {
    if let Some(pos) = instance_name.find("engtype_") {
        instance_name[pos + 8..].to_string()
    } else {
        "default".to_string()
    }
}
