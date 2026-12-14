pub mod cpu_mem_net;
pub mod gpu;
pub mod storage;

use crate::model::TelemetryPayload;
use cpu_mem_net::CpuMemNetCollector;
use gpu::GpuCollector;
use storage::StorageCollector;

/// Coordinates all hardware telemetry collectors into unified `TelemetryPayload` snapshots.
pub struct TelemetryCollector {
    cpu_mem_net: CpuMemNetCollector,
    gpu: GpuCollector,
    storage: StorageCollector,
}

impl TelemetryCollector {
    /// Initializes all platform telemetry collectors.
    pub fn new() -> Self {
        Self {
            cpu_mem_net: CpuMemNetCollector::new(),
            gpu: GpuCollector::new(),
            storage: StorageCollector::new(),
        }
    }

    /// Returns whether an NVIDIA GPU / NVML driver is active.
    pub fn gpu_available(&self) -> bool {
        self.gpu.is_available()
    }

    /// Collects one synchronized telemetry snapshot across CPU, GPU, RAM, Network, and Storage.
    pub fn collect(&mut self) -> TelemetryPayload {
        let sys = self.cpu_mem_net.sample();
        let gpu = self.gpu.sample();
        let disks = self.storage.sample();

        TelemetryPayload {
            cpu_load: sys.cpu_load,
            cpu_clock_ghz: sys.cpu_clock_ghz,
            gpu_load: gpu.gpu_load,
            gpu_temp: gpu.gpu_temp,
            gpu_power_w: gpu.gpu_power_w,
            gpu_clock_mhz: gpu.gpu_clock_mhz,
            vram_used_gb: gpu.vram_used_gb,
            vram_total_gb: gpu.vram_total_gb,
            ram_used_gb: sys.ram_used_gb,
            ram_total_gb: sys.ram_total_gb,
            net_down_mbps: sys.net_down_mbps,
            net_up_mbps: sys.net_up_mbps,
            disks,
        }
    }
}

impl Default for TelemetryCollector {
    fn default() -> Self {
        Self::new()
    }
}

