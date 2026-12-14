use std::collections::HashMap;
use std::time::Instant;

use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};
use windows::core::PCWSTR;
use windows::Win32::Foundation::STATUS_BUFFER_TOO_SMALL;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};
use windows::Win32::System::Power::{CallNtPowerInformation, ProcessorInformation};

use crate::model::{round1, round2};

const BYTES_PER_GIB: f64 = 1_073_741_824.0;
const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const IF_TYPE_IEEE80211: u32 = 71;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorPowerInformation {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CpuMemNetSample {
    pub cpu_load: u32,
    pub cpu_clock_ghz: f64,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub net_down_mbps: f64,
    pub net_up_mbps: f64,
}

struct CpuPerfPdh {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl CpuPerfPdh {
    fn new() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status != 0 {
            return None;
        }

        let path: Vec<u16> = "\\Processor Information(_Total)\\% Processor Performance\0"
            .encode_utf16()
            .collect();
        let mut counter = PDH_HCOUNTER::default();
        let status =
            unsafe { PdhAddEnglishCounterW(query, PCWSTR(path.as_ptr()), 0, &mut counter) };
        if status != 0 {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return None;
        }

        unsafe {
            let _ = PdhCollectQueryData(query);
        }

        Some(Self { query, counter })
    }

    fn sample_performance_pct(&self) -> Option<f64> {
        let status = unsafe { PdhCollectQueryData(self.query) };
        if status != 0 {
            return None;
        }

        let mut value = PDH_FMT_COUNTERVALUE::default();
        let status = unsafe {
            PdhGetFormattedCounterValue(self.counter, PDH_FMT_DOUBLE, None, &mut value)
        };
        if status != 0 {
            return None;
        }

        let pct = unsafe { value.Anonymous.doubleValue };
        if pct.is_finite() && pct > 0.0 {
            Some(pct)
        } else {
            None
        }
    }
}

impl Drop for CpuPerfPdh {
    fn drop(&mut self) {
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

/// Collects CPU load & real-time clock speed, system RAM, and network throughput.
pub struct CpuMemNetCollector {
    system: System,
    cpu_perf_pdh: Option<CpuPerfPdh>,
    prev_net_octets: HashMap<u64, (u64, u64)>,
    last_net_refresh: Instant,
}

impl CpuMemNetCollector {
    /// Initializes system, PDH CPU clock, and network byte counters, priming initial diffs.
    pub fn new() -> Self {
        let mut system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::nothing().with_usage())
                .with_memory(MemoryRefreshKind::nothing().with_ram()),
        )
        .unwrap_or_else(|_| System::new().expect("failed to initialize sysinfo System"));

        system.refresh_cpu_usage();
        let cpu_perf_pdh = CpuPerfPdh::new();
        let initial_net = read_active_lan_octets();

        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);

        Self {
            system,
            cpu_perf_pdh,
            prev_net_octets: initial_net,
            last_net_refresh: Instant::now(),
        }
    }

    /// Samples current CPU, RAM, and Network telemetry.
    pub fn sample(&mut self) -> CpuMemNetSample {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();

        let cpu_load = self
            .system
            .global_cpu_usage()
            .round()
            .clamp(0.0, 100.0) as u32;
        let cpu_clock_ghz = read_real_cpu_clock_ghz(self.cpu_perf_pdh.as_ref());

        let ram_used_gb = round1(self.system.used_memory() as f64 / BYTES_PER_GIB);
        let ram_total_gb = round1(self.system.total_memory() as f64 / BYTES_PER_GIB);

        let now = Instant::now();
        let dt = now
            .duration_since(self.last_net_refresh)
            .as_secs_f64()
            .max(0.001);
        self.last_net_refresh = now;

        let curr_net = read_active_lan_octets();
        let mut total_rx_bytes: u64 = 0;
        let mut total_tx_bytes: u64 = 0;

        for (&luid, &(curr_in, curr_out)) in &curr_net {
            if let Some(&(prev_in, prev_out)) = self.prev_net_octets.get(&luid) {
                total_rx_bytes = total_rx_bytes.saturating_add(curr_in.saturating_sub(prev_in));
                total_tx_bytes = total_tx_bytes.saturating_add(curr_out.saturating_sub(prev_out));
            }
        }
        self.prev_net_octets = curr_net;

        let raw_down = (total_rx_bytes as f64 * 8.0) / (dt * 1_000_000.0);
        let raw_up = (total_tx_bytes as f64 * 8.0) / (dt * 1_000_000.0);

        CpuMemNetSample {
            cpu_load,
            cpu_clock_ghz,
            ram_used_gb,
            ram_total_gb,
            net_down_mbps: format_mbps(raw_down),
            net_up_mbps: format_mbps(raw_up),
        }
    }
}

impl Default for CpuMemNetCollector {
    fn default() -> Self {
        Self::new()
    }
}

fn format_mbps(mbps: f64) -> f64 {
    if mbps > 0.0 && mbps < 0.1 {
        round2(mbps)
    } else {
        round1(mbps)
    }
}

/// Computes actual CPU operating speed (GHz) via `MaxMhz * (% Processor Performance / 100)`.
fn read_real_cpu_clock_ghz(pdh: Option<&CpuPerfPdh>) -> f64 {
    let (base_mhz, fallback_current_mhz) = read_power_mhz();
    if let Some(perf_pct) = pdh.and_then(|p| p.sample_performance_pct()) {
        if base_mhz > 0 {
            return round2((base_mhz as f64 / 1000.0) * (perf_pct / 100.0));
        }
    }
    round2(fallback_current_mhz as f64 / 1000.0)
}

fn read_power_mhz() -> (u32, u32) {
    let mut count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    for _ in 0..4 {
        let mut buf = vec![ProcessorPowerInformation::default(); count];
        let out_bytes = (buf.len() * std::mem::size_of::<ProcessorPowerInformation>()) as u32;
        let status = unsafe {
            CallNtPowerInformation(
                ProcessorInformation,
                None,
                0,
                Some(buf.as_mut_ptr().cast()),
                out_bytes,
            )
        };

        if status.is_ok() {
            let max_base = buf.iter().map(|p| p.max_mhz).max().unwrap_or(0);
            let max_curr = buf.iter().map(|p| p.current_mhz).max().unwrap_or(0);
            return (max_base, max_curr);
        }

        if status == STATUS_BUFFER_TOO_SMALL && count < 512 {
            count = (count * 2).min(512);
            continue;
        }
        break;
    }

    (0, 0)
}

/// Reads `(InOctets, OutOctets)` keyed by `InterfaceLuid` via Win32 `GetIfTable2`.
fn read_active_lan_octets() -> HashMap<u64, (u64, u64)> {
    let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    let err = unsafe { GetIfTable2(&mut table_ptr) };
    if err.is_err() || table_ptr.is_null() {
        return HashMap::new();
    }

    let mut hw_rows = Vec::new();
    let mut non_filter_rows = Vec::new();

    unsafe {
        let table = &*table_ptr;
        let rows = std::slice::from_raw_parts(table.Table.as_ptr(), table.NumEntries as usize);
        for row in rows {
            if row.OperStatus != IfOperStatusUp || row.Type == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            if row.Type != IF_TYPE_ETHERNET_CSMACD && row.Type != IF_TYPE_IEEE80211 {
                continue;
            }
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            let is_hardware = (flags & 0x01) != 0;
            let is_filter = (flags & 0x02) != 0;
            if is_filter {
                continue;
            }

            let luid = row.InterfaceLuid.Value;
            let entry = (luid, row.InOctets, row.OutOctets);
            if is_hardware {
                hw_rows.push(entry);
            }
            non_filter_rows.push(entry);
        }
        FreeMibTable(table_ptr.cast());
    }

    let chosen = if !hw_rows.is_empty() {
        hw_rows
    } else {
        non_filter_rows
    };

    let mut map = HashMap::with_capacity(chosen.len());
    for (luid, in_octets, out_octets) in chosen {
        map.insert(luid, (in_octets, out_octets));
    }
    map
}
