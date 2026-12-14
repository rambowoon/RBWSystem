use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::c_void;
use std::time::{Duration, Instant};

use sysinfo::Disks;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;

use crate::model::{health_status_from_pct, round1, DiskTelemetry};

const BYTES_PER_GIB: f64 = 1_073_741_824.0;
const BYTES_PER_MIB: f64 = 1_048_576.0;
const DISK_IO_REFRESH_INTERVAL: Duration = Duration::from_millis(950);
const SMART_REFRESH_INTERVAL: Duration = Duration::from_secs(30 * 60);

const GENERIC_READ_WRITE: u32 = 0x8000_0000 | 0x4000_0000;
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const IOCTL_DISK_PERFORMANCE: u32 = 0x0007_0020;
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const IOCTL_STORAGE_PREDICT_FAILURE: u32 = 0x002D_1100;
const IOCTL_SCSI_PASS_THROUGH_DIRECT: u32 = 0x0004_D014;
const SMART_RCV_DRIVE_DATA: u32 = 0x0007_C088;

const SCSI_IOCTL_DATA_IN: u8 = 1;

const STORAGE_BUS_USB: u8 = 7;
const STORAGE_BUS_NVME: u8 = 17;

const PROPERTY_ID_DEVICE: u32 = 0;
const PROPERTY_ID_SEEK_PENALTY: u32 = 7;
const PROPERTY_ID_ADAPTER_PROTOCOL_SPECIFIC: u32 = 49;
const PROPERTY_ID_DEVICE_PROTOCOL_SPECIFIC: u32 = 50;

const PROTOCOL_TYPE_NVME: u32 = 3;
const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;
const NVME_LOG_PAGE_HEALTH_INFO: u32 = 2;

const ATA_SMART_CMD: u8 = 0xB0;
const ATA_SMART_READ_ATTRIBUTES: u8 = 0xD0;

struct SafeHandle(HANDLE);

impl SafeHandle {
    fn as_raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for SafeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct IdeRegs {
    features: u8,
    sector_count: u8,
    sector_number: u8,
    cyl_low: u8,
    cyl_high: u8,
    drive_head: u8,
    command: u8,
    reserved: u8,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct SendCmdInParams {
    buffer_size: u32,
    drive_regs: IdeRegs,
    drive_number: u8,
    reserved: [u8; 3],
    dw_reserved: [u32; 4],
    buffer: [u8; 1],
}

#[repr(C, packed)]
struct SendCmdOutParams {
    buffer_size: u32,
    driver_error: u8,
    ide_error: u8,
    reserved: [u8; 2],
    dw_reserved: [u32; 2],
    buffer: [u8; 512],
}

#[repr(C)]
struct ScsiPassThroughDirect {
    length: u16,
    scsi_status: u8,
    path_id: u8,
    target_id: u8,
    lun: u8,
    cdb_length: u8,
    sense_info_length: u8,
    data_in: u8,
    data_transfer_length: u32,
    time_out_value: u32,
    data_buffer: *mut c_void,
    sense_info_offset: u32,
    cdb: [u8; 16],
}

#[repr(C)]
struct ScsiPassThroughDirectWithSense {
    sptd: ScsiPassThroughDirect,
    sense: [u8; 32],
}

#[derive(Debug, Clone)]
struct SmartCacheEntry {
    bus: String,
    health_pct: u32,
    health_status: String,
    updated_at: Instant,
}

#[derive(Debug, Clone, Copy)]
struct DiskIoState {
    read_bytes: u64,
    write_bytes: u64,
    instant: Instant,
    last_read_mbs: f64,
    last_write_mbs: f64,
}

#[derive(Debug, Clone, Copy)]
struct FallbackIoState {
    acc_read_bytes: u64,
    acc_write_bytes: u64,
    instant: Instant,
    last_read_mbs: f64,
    last_write_mbs: f64,
}

struct PartitionGroup {
    letters: Vec<String>,
    total_bytes: u64,
    free_bytes: u64,
    fallback_read_bytes: u64,
    fallback_write_bytes: u64,
}

/// Collects per-physical-disk capacity, I/O throughput, bus type, and S.M.A.R.T. health.
pub struct StorageCollector {
    disks: Disks,
    volume_map_cache: HashMap<String, Vec<u32>>,
    io_state: HashMap<u32, DiskIoState>,
    fallback_io_state: HashMap<u32, FallbackIoState>,
    smart_cache: HashMap<u32, SmartCacheEntry>,
    logged_drives: HashSet<u32>,
}

impl StorageCollector {
    /// Initializes storage collector and caches initial S.M.A.R.T. / bus information.
    pub fn new() -> Self {
        let disks = Disks::new_with_refreshed_list().unwrap_or_else(|_| {
            Disks::new().expect("failed to initialize sysinfo Disks")
        });

        let mut collector = Self {
            disks,
            volume_map_cache: HashMap::new(),
            io_state: HashMap::new(),
            fallback_io_state: HashMap::new(),
            smart_cache: HashMap::new(),
            logged_drives: HashSet::new(),
        };

        // Prime initial disk metrics and S.M.A.R.T. cache on startup.
        let _ = collector.sample();
        collector
    }

    /// Samples all physical disks, grouping logical volumes (`C:`, `D:`, ...) by `PhysicalDriveN`.
    pub fn sample(&mut self) -> Vec<DiskTelemetry> {
        let now = Instant::now();

        self.disks.refresh(true);

        let mut active_letters = Vec::new();
        for disk in &self.disks {
            if let Some(letter) = normalize_drive_letter(disk.mount_point()) {
                active_letters.push(letter);
            }
        }
        active_letters.sort();
        active_letters.dedup();

        // Refresh volume-to-physical-drive mapping whenever the set of mounted letters changes.
        let letters_changed = active_letters.len() != self.volume_map_cache.len()
            || active_letters
                .iter()
                .any(|l| !self.volume_map_cache.contains_key(l));
        if letters_changed {
            self.volume_map_cache.clear();
            for letter in &active_letters {
                let indices = query_volume_disk_extents(letter);
                if !indices.is_empty() {
                    eprintln!("[DISK MAP] {} -> PhysicalDrive {:?}", letter, indices);
                    self.volume_map_cache.insert(letter.clone(), indices);
                }
            }
        }

        let mut groups: BTreeMap<u32, PartitionGroup> = BTreeMap::new();
        for disk in &self.disks {
            let Some(letter) = normalize_drive_letter(disk.mount_point()) else {
                continue;
            };
            let Some(drive_indices) = self.volume_map_cache.get(&letter) else {
                continue;
            };

            let disk_usage = disk.usage();
            for &idx in drive_indices {
                let entry = groups.entry(idx).or_insert_with(|| PartitionGroup {
                    letters: Vec::new(),
                    total_bytes: 0,
                    free_bytes: 0,
                    fallback_read_bytes: 0,
                    fallback_write_bytes: 0,
                });
                if !entry.letters.contains(&letter) {
                    entry.letters.push(letter.clone());
                }
                entry.total_bytes = entry.total_bytes.saturating_add(disk.total_space());
                entry.free_bytes = entry.free_bytes.saturating_add(disk.available_space());
                entry.fallback_read_bytes = entry
                    .fallback_read_bytes
                    .saturating_add(disk_usage.read_bytes);
                entry.fallback_write_bytes = entry
                    .fallback_write_bytes
                    .saturating_add(disk_usage.written_bytes);
            }
        }

        let mut result = Vec::with_capacity(groups.len());
        for (index, mut group) in groups {
            group.letters.sort();
            let letters = group.letters.join(", ");

            let used_bytes = group.total_bytes.saturating_sub(group.free_bytes);
            let total_gb = (group.total_bytes as f64 / BYTES_PER_GIB).round() as u64;
            let free_gb = (group.free_bytes as f64 / BYTES_PER_GIB).round() as u64;
            let used_gb = total_gb.saturating_sub(free_gb);
            let used_pct = if group.total_bytes > 0 {
                ((used_bytes as f64 / group.total_bytes as f64) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u32
            } else {
                0
            };

            let (read_mbs, write_mbs) = self.sample_io_rates(
                index,
                now,
                group.fallback_read_bytes,
                group.fallback_write_bytes,
            );

            let smart = self.get_or_refresh_smart(index, &letters, now);

            result.push(DiskTelemetry {
                index,
                letters,
                bus: smart.bus,
                used_gb,
                total_gb,
                free_gb,
                used_pct,
                read_mbs,
                write_mbs,
                health_pct: smart.health_pct,
                health_status: smart.health_status,
            });
        }

        result
    }

    fn sample_io_rates(
        &mut self,
        disk_index: u32,
        now: Instant,
        fallback_read_bytes: u64,
        fallback_write_bytes: u64,
    ) -> (f64, f64) {
        if let Some((curr_read, curr_write)) = read_disk_performance(disk_index) {
            let mut slot = self.io_state.get(&disk_index).copied();
            let rates = update_cumulative_io_rate(&mut slot, curr_read, curr_write, now);
            if let Some(updated) = slot {
                self.io_state.insert(disk_index, updated);
            }
            return rates;
        }

        let mut slot = self.fallback_io_state.get(&disk_index).copied();
        let rates =
            update_fallback_io_rate(&mut slot, fallback_read_bytes, fallback_write_bytes, now);
        if let Some(updated) = slot {
            self.fallback_io_state.insert(disk_index, updated);
        }
        rates
    }

    fn get_or_refresh_smart(
        &mut self,
        disk_index: u32,
        letters: &str,
        now: Instant,
    ) -> SmartCacheEntry {
        let needs_refresh = match self.smart_cache.get(&disk_index) {
            Some(entry) => now.duration_since(entry.updated_at) >= SMART_REFRESH_INTERVAL,
            None => true,
        };

        if needs_refresh {
            let mut dev_info = query_device_info(disk_index);
            let probe = match dev_info.bus.as_str() {
                "NVMe" => read_nvme_health(disk_index, &dev_info.model),
                _ => read_sata_smart(disk_index, &dev_info.model, dev_info.is_hdd),
            };
            let (health_pct, nvme_log, ata_attrs) = match probe {
                Some(res) => {
                    if let Some(m) = res.real_model {
                        dev_info.model = m;
                    }
                    (res.health_pct, res.nvme_log, res.ata_attrs)
                }
                None => (100, None, Vec::new()),
            };
            let health_status = health_status_from_pct(health_pct).to_string();

            if self.logged_drives.insert(disk_index) {
                log_smart_summary(
                    disk_index,
                    letters,
                    &dev_info,
                    nvme_log.as_ref(),
                    &ata_attrs,
                    health_pct,
                    &health_status,
                );
            }

            let entry = SmartCacheEntry {
                bus: dev_info.bus,
                health_pct,
                health_status,
                updated_at: now,
            };
            self.smart_cache.insert(disk_index, entry.clone());
            entry
        } else {
            self.smart_cache
                .get(&disk_index)
                .cloned()
                .expect("cached entry checked above")
        }
    }
}

impl Default for StorageCollector {
    fn default() -> Self {
        Self::new()
    }
}

fn update_cumulative_io_rate(
    slot: &mut Option<DiskIoState>,
    curr_read: u64,
    curr_write: u64,
    now: Instant,
) -> (f64, f64) {
    match slot {
        None => {
            *slot = Some(DiskIoState {
                read_bytes: curr_read,
                write_bytes: curr_write,
                instant: now,
                last_read_mbs: 0.0,
                last_write_mbs: 0.0,
            });
            (0.0, 0.0)
        }
        Some(prev) => {
            let elapsed = now.saturating_duration_since(prev.instant);
            if elapsed < DISK_IO_REFRESH_INTERVAL {
                return (prev.last_read_mbs, prev.last_write_mbs);
            }
            let dt = elapsed.as_secs_f64().max(0.001);
            let delta_read = curr_read.saturating_sub(prev.read_bytes);
            let delta_write = curr_write.saturating_sub(prev.write_bytes);
            let r = round1(delta_read as f64 / (dt * BYTES_PER_MIB));
            let w = round1(delta_write as f64 / (dt * BYTES_PER_MIB));
            prev.read_bytes = curr_read;
            prev.write_bytes = curr_write;
            prev.instant = now;
            prev.last_read_mbs = r;
            prev.last_write_mbs = w;
            (r, w)
        }
    }
}

fn update_fallback_io_rate(
    slot: &mut Option<FallbackIoState>,
    delta_read: u64,
    delta_write: u64,
    now: Instant,
) -> (f64, f64) {
    match slot {
        None => {
            *slot = Some(FallbackIoState {
                acc_read_bytes: 0,
                acc_write_bytes: 0,
                instant: now,
                last_read_mbs: 0.0,
                last_write_mbs: 0.0,
            });
            (0.0, 0.0)
        }
        Some(prev) => {
            prev.acc_read_bytes = prev.acc_read_bytes.saturating_add(delta_read);
            prev.acc_write_bytes = prev.acc_write_bytes.saturating_add(delta_write);
            let elapsed = now.saturating_duration_since(prev.instant);
            if elapsed < DISK_IO_REFRESH_INTERVAL {
                return (prev.last_read_mbs, prev.last_write_mbs);
            }
            let dt = elapsed.as_secs_f64().max(0.001);
            let r = round1(prev.acc_read_bytes as f64 / (dt * BYTES_PER_MIB));
            let w = round1(prev.acc_write_bytes as f64 / (dt * BYTES_PER_MIB));
            prev.acc_read_bytes = 0;
            prev.acc_write_bytes = 0;
            prev.instant = now;
            prev.last_read_mbs = r;
            prev.last_write_mbs = w;
            (r, w)
        }
    }
}

fn normalize_drive_letter(mount_point: &std::path::Path) -> Option<String> {
    let s = mount_point.to_str()?;
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let upper = (bytes[0] as char).to_ascii_uppercase();
        Some(format!("{upper}:"))
    } else {
        None
    }
}

fn open_device(path: &str, desired_access: u32) -> Option<SafeHandle> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            desired_access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    match handle {
        Ok(h) if !h.is_invalid() && h != INVALID_HANDLE_VALUE => Some(SafeHandle(h)),
        _ => None,
    }
}

unsafe fn ioctl_call(
    handle: &SafeHandle,
    code: u32,
    in_buf: Option<&[u8]>,
    out_buf: &mut [u8],
) -> Option<u32> {
    let mut bytes_returned: u32 = 0;
    let (in_ptr, in_len) = match in_buf {
        Some(buf) => (Some(buf.as_ptr() as *const c_void), buf.len() as u32),
        None => (None, 0),
    };
    let ok = DeviceIoControl(
        handle.as_raw(),
        code,
        in_ptr,
        in_len,
        Some(out_buf.as_mut_ptr() as *mut c_void),
        out_buf.len() as u32,
        Some(&mut bytes_returned),
        None,
    );
    if ok.is_ok() {
        Some(bytes_returned)
    } else {
        None
    }
}

/// Maps a logical volume letter (e.g. `"C:"`) to its underlying `PhysicalDriveN` indices.
fn query_volume_disk_extents(letter: &str) -> Vec<u32> {
    let path = format!(r"\\.\{letter}");
    let Some(handle) = open_device(&path, 0) else {
        return Vec::new();
    };

    let mut out_buf = [0u8; 1024];
    let Some(ret) = (unsafe {
        ioctl_call(
            &handle,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            None,
            &mut out_buf,
        )
    }) else {
        return Vec::new();
    };

    if (ret as usize) < 8 {
        return Vec::new();
    }

    let count = u32::from_le_bytes(out_buf[0..4].try_into().unwrap()) as usize;
    let mut indices = Vec::with_capacity(count);
    for i in 0..count {
        // VOLUME_DISK_EXTENTS layout: NumberOfDiskExtents (4B) + padding (4B) + N * DISK_EXTENT (24B each).
        let offset = 8 + i * 24;
        if offset + 4 > ret as usize {
            break;
        }
        let disk_num = u32::from_le_bytes(out_buf[offset..offset + 4].try_into().unwrap());
        if !indices.contains(&disk_num) {
            indices.push(disk_num);
        }
    }
    indices
}

/// Queries cumulative read and written bytes for `PhysicalDriveN` via `IOCTL_DISK_PERFORMANCE`.
fn read_disk_performance(disk_index: u32) -> Option<(u64, u64)> {
    let path = format!(r"\\.\PhysicalDrive{disk_index}");
    let handle = open_device(&path, 0)?;
    let mut out_buf = [0u8; 88];
    let ret = unsafe { ioctl_call(&handle, IOCTL_DISK_PERFORMANCE, None, &mut out_buf) }?;
    if (ret as usize) < 16 {
        return None;
    }
    let bytes_read = i64::from_le_bytes(out_buf[0..8].try_into().ok()?).max(0) as u64;
    let bytes_written = i64::from_le_bytes(out_buf[8..16].try_into().ok()?).max(0) as u64;
    Some((bytes_read, bytes_written))
}

struct DeviceInfo {
    bus: String,
    is_hdd: bool,
    model: String,
}

fn read_cstr_at(buf: &[u8], offset_field_pos: usize) -> String {
    if offset_field_pos + 4 > buf.len() {
        return String::new();
    }
    let off = u32::from_le_bytes(buf[offset_field_pos..offset_field_pos + 4].try_into().unwrap())
        as usize;
    if off == 0 || off >= buf.len() {
        return String::new();
    }
    let end = buf[off..]
        .iter()
        .position(|&b| b == 0)
        .map(|p| off + p)
        .unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[off..end]).trim().to_string()
}

/// Determines bus label (`"NVMe"`, `"SATA"`, `"HDD"`, `"USB"`), HDD flag, and drive model name.
fn query_device_info(disk_index: u32) -> DeviceInfo {
    let path = format!(r"\\.\PhysicalDrive{disk_index}");
    let Some(handle) = open_device(&path, 0) else {
        return DeviceInfo {
            bus: "SATA".to_string(),
            is_hdd: false,
            model: "Unknown".to_string(),
        };
    };

    let mut bus_type: u8 = 0;
    let model;
    let mut query = [0u8; 12];
    query[0..4].copy_from_slice(&PROPERTY_ID_DEVICE.to_le_bytes());
    let mut dev_buf = [0u8; 1024];
    if let Some(ret) = unsafe {
        ioctl_call(
            &handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&query),
            &mut dev_buf,
        )
    } {
        let len = (ret as usize).min(dev_buf.len());
        if len >= 29 {
            bus_type = dev_buf[28];
        }
        let slice = &dev_buf[..len];
        let vendor = read_cstr_at(slice, 12);
        let product = read_cstr_at(slice, 16);
        model = match (vendor.is_empty(), product.is_empty()) {
            (true, true) => "Unknown".to_string(),
            (false, true) => vendor,
            (true, false) => product,
            (false, false) => {
                if product
                    .to_ascii_lowercase()
                    .starts_with(&vendor.to_ascii_lowercase())
                {
                    product
                } else {
                    format!("{vendor} {product}")
                }
            }
        };
    } else {
        model = "Unknown".to_string();
    }

    let mut incurs_seek: Option<bool> = None;
    query[0..4].copy_from_slice(&PROPERTY_ID_SEEK_PENALTY.to_le_bytes());
    let mut seek_buf = [0u8; 16];
    if let Some(ret) = unsafe {
        ioctl_call(
            &handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&query),
            &mut seek_buf,
        )
    } {
        if (ret as usize) >= 9 {
            incurs_seek = Some(seek_buf[8] != 0);
        }
    }

    let (bus, is_hdd) = if bus_type == STORAGE_BUS_NVME {
        ("NVMe".to_string(), false)
    } else if incurs_seek == Some(true) {
        ("HDD".to_string(), true)
    } else if bus_type == STORAGE_BUS_USB {
        ("USB".to_string(), false)
    } else {
        ("SATA".to_string(), false)
    };

    DeviceInfo { bus, is_hdd, model }
}

fn log_smart_summary(
    disk_index: u32,
    letters: &str,
    dev_info: &DeviceInfo,
    nvme_log: Option<&NvmeSmartLog>,
    attrs: &[AtaSmartAttr],
    health_pct: u32,
    health_status: &str,
) {
    eprintln!(
        "[SMART] PhysicalDrive{} ({}) | Model: {} | Bus: {}",
        disk_index, letters, dev_info.model, dev_info.bus
    );
    if let Some(log) = nvme_log {
        eprintln!(
            "  NVMe Health Log | Temp={}C | Spare={}% (Thresh={}% ) | Used={}% | CriticalWarning=0x{:02X}",
            log.temperature_c,
            log.available_spare,
            log.available_spare_threshold,
            log.percentage_used,
            log.critical_warning
        );
        eprintln!(
            "  => S.M.A.R.T. Health: {}% ({})",
            health_pct, health_status
        );
        return;
    }
    if attrs.is_empty() {
        eprintln!(
            "  (No ATA S.M.A.R.T. table) => Health: {}% ({})",
            health_pct, health_status
        );
        return;
    }
    for attr in attrs {
        eprintln!(
            "  ID=0x{:02X} | Current={:3} | Worst={:3} | Raw={} (0x{:012X})",
            attr.id, attr.current, attr.worst, attr.raw_u48, attr.raw_u48
        );
    }
    eprintln!(
        "  => S.M.A.R.T. Health: {}% ({})",
        health_pct, health_status
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NvmeSmartLog {
    pub critical_warning: u8,
    pub temperature_c: i32,
    pub available_spare: u8,
    pub available_spare_threshold: u8,
    pub percentage_used: u8,
}

struct SmartProbeResult {
    health_pct: u32,
    nvme_log: Option<NvmeSmartLog>,
    ata_attrs: Vec<AtaSmartAttr>,
    real_model: Option<String>,
}

/// Queries NVMe SMART / Health Information Log (page `0x02`) via `IOCTL_STORAGE_QUERY_PROPERTY`.
fn read_nvme_health(disk_index: u32, model: &str) -> Option<SmartProbeResult> {
    let path = format!(r"\\.\PhysicalDrive{disk_index}");
    if let Some(handle) = open_device(&path, GENERIC_READ_WRITE).or_else(|| open_device(&path, 0))
    {
        let attempts = [
            (PROPERTY_ID_DEVICE_PROTOCOL_SPECIFIC, 0u32),
            (PROPERTY_ID_ADAPTER_PROTOCOL_SPECIFIC, 0u32),
            (PROPERTY_ID_ADAPTER_PROTOCOL_SPECIFIC, u32::MAX),
        ];

        for (prop_id, sub_value) in attempts {
            // STORAGE_PROPERTY_QUERY header (8B) + STORAGE_PROTOCOL_SPECIFIC_DATA (40B) + Log Page (512B).
            let mut buf = [0u8; 8 + 40 + 512];
            buf[0..4].copy_from_slice(&prop_id.to_le_bytes());
            buf[4..8].copy_from_slice(&0u32.to_le_bytes()); // PropertyStandardQuery
            buf[8..12].copy_from_slice(&PROTOCOL_TYPE_NVME.to_le_bytes());
            buf[12..16].copy_from_slice(&NVME_DATA_TYPE_LOG_PAGE.to_le_bytes());
            buf[16..20].copy_from_slice(&NVME_LOG_PAGE_HEALTH_INFO.to_le_bytes());
            buf[20..24].copy_from_slice(&sub_value.to_le_bytes());
            buf[24..28].copy_from_slice(&40u32.to_le_bytes()); // ProtocolDataOffset
            buf[28..32].copy_from_slice(&512u32.to_le_bytes()); // ProtocolDataLength

            let in_buf = buf;
            if let Some(ret) = unsafe {
                ioctl_call(
                    &handle,
                    IOCTL_STORAGE_QUERY_PROPERTY,
                    Some(&in_buf),
                    &mut buf,
                )
            } {
                let data_offset = u32::from_le_bytes(buf[24..28].try_into().ok()?) as usize;
                let log_start = 8 + data_offset;
                if (ret as usize) >= log_start + 6 && log_start + 6 <= buf.len() {
                    let slice = &buf[log_start..];
                    let log = decode_nvme_health_log(slice);
                    let pct = parse_nvme_health_log(slice);
                    return Some(SmartProbeResult {
                        health_pct: pct,
                        nvme_log: Some(log),
                        ata_attrs: Vec::new(),
                        real_model: None,
                    });
                }
            }
        }
    }

    // Fallback for NVMe drivers or USB bridges exposing IOCTL_STORAGE_PREDICT_FAILURE / SAT.
    read_sata_smart(disk_index, model, false)
}

fn decode_nvme_health_log(log: &[u8]) -> NvmeSmartLog {
    let temp_kelvin = i16::from_le_bytes([log[1], log[2]]) as i32;
    NvmeSmartLog {
        critical_warning: log[0],
        temperature_c: temp_kelvin - 273,
        available_spare: log[3],
        available_spare_threshold: log[4],
        percentage_used: log[5],
    }
}

/// Parses NVMe SMART / Health Information Log bytes into a 0..=100 health percentage.
pub fn parse_nvme_health_log(log: &[u8]) -> u32 {
    if log.len() < 6 {
        return 100;
    }
    let decoded = decode_nvme_health_log(log);
    let mut health_pct = 100u32.saturating_sub(decoded.percentage_used as u32);
    let spare_low = decoded.available_spare_threshold > 0
        && decoded.available_spare < decoded.available_spare_threshold;
    if decoded.critical_warning != 0 || spare_low {
        health_pct = health_pct.min(40);
    }
    health_pct
}

/// Reads ATA SMART attributes via `SMART_RCV_DRIVE_DATA`, USB SAT Passthrough (`IOCTL_SCSI_PASS_THROUGH_DIRECT`),
/// or non-admin `IOCTL_STORAGE_PREDICT_FAILURE`.
fn read_sata_smart(disk_index: u32, model: &str, is_hdd: bool) -> Option<SmartProbeResult> {
    let path = format!(r"\\.\PhysicalDrive{disk_index}");

    let mut predict_failure = false;
    let mut predict_sector: Option<[u8; 512]> = None;

    if let Some(handle0) = open_device(&path, 0) {
        let mut pred_buf = [0u8; 516];
        if let Some(ret) = unsafe {
            ioctl_call(
                &handle0,
                IOCTL_STORAGE_PREDICT_FAILURE,
                None,
                &mut pred_buf,
            )
        } {
            if (ret as usize) >= 4 {
                predict_failure = u32::from_le_bytes(pred_buf[0..4].try_into().ok()?) != 0;
            }
            if (ret as usize) >= 516 {
                let mut sector = [0u8; 512];
                sector.copy_from_slice(&pred_buf[4..516]);
                predict_sector = Some(sector);
            }
        }
    }

    // Elevated path: try native ATA SMART_RCV_DRIVE_DATA first, then USB SAT Passthrough.
    if let Some(handle_rw) = open_device(&path, GENERIC_READ_WRITE) {
        if let Some(sector) = call_smart_rcv_drive_data(&handle_rw, disk_index) {
            let attrs = extract_ata_smart_attrs(&sector);
            if !attrs.is_empty() {
                let health = parse_ata_smart_health(model, &sector, predict_failure, is_hdd);
                return Some(SmartProbeResult {
                    health_pct: health,
                    nvme_log: None,
                    ata_attrs: attrs,
                    real_model: None,
                });
            }
        }

        // USB enclosures / SAT bridges: query real ATA Identify Device + SMART Read Data.
        let inner_model = call_sat_ata_in(&handle_rw, 0x00, 0x00, 0x00, 0x00, 0xEC)
            .and_then(|id_sector| parse_ata_identify_model(&id_sector));
        let effective_model = inner_model.as_deref().unwrap_or(model);

        if let Some(sector) =
            call_sat_ata_in(&handle_rw, ATA_SMART_READ_ATTRIBUTES, 1, 0x4F, 0xC2, ATA_SMART_CMD)
        {
            let attrs = extract_ata_smart_attrs(&sector);
            if !attrs.is_empty() {
                let health =
                    parse_ata_smart_health(effective_model, &sector, predict_failure, is_hdd);
                return Some(SmartProbeResult {
                    health_pct: health,
                    nvme_log: None,
                    ata_attrs: attrs,
                    real_model: inner_model,
                });
            }
        }
    }

    if let Some(sector) = predict_sector {
        let attrs = extract_ata_smart_attrs(&sector);
        let health = parse_ata_smart_health(model, &sector, predict_failure, is_hdd);
        return Some(SmartProbeResult {
            health_pct: health,
            nvme_log: None,
            ata_attrs: attrs,
            real_model: None,
        });
    }

    if predict_failure {
        Some(SmartProbeResult {
            health_pct: 40,
            nvme_log: None,
            ata_attrs: Vec::new(),
            real_model: None,
        })
    } else {
        None
    }
}

/// Sends an ATA PIO Data-In command over SCSI ATA Pass-Through (SAT-16 then SAT-12) for USB enclosures.
fn call_sat_ata_in(
    handle: &SafeHandle,
    features: u8,
    lba_low: u8,
    lba_mid: u8,
    lba_high: u8,
    command: u8,
) -> Option<[u8; 512]> {
    let mut cdb16 = [0u8; 16];
    cdb16[0] = 0x85; // ATA PASS-THROUGH (16)
    cdb16[1] = 0x08; // PIO Data-In
    cdb16[2] = 0x0E; // T_DIR=1 (from device), BYT_BLOK=1, T_LENGTH=2 (sector count)
    cdb16[4] = features;
    cdb16[6] = 1; // sector count
    cdb16[8] = lba_low;
    cdb16[10] = lba_mid;
    cdb16[12] = lba_high;
    cdb16[13] = 0xA0; // device
    cdb16[14] = command;

    if let Some(sector) = send_sat_cdb(handle, 16, cdb16) {
        return Some(sector);
    }

    let mut cdb12 = [0u8; 16];
    cdb12[0] = 0xA1; // ATA PASS-THROUGH (12)
    cdb12[1] = 0x08; // PIO Data-In
    cdb12[2] = 0x0E; // T_DIR=1, BYT_BLOK=1, T_LENGTH=2
    cdb12[3] = features;
    cdb12[4] = 1; // sector count
    cdb12[5] = lba_low;
    cdb12[6] = lba_mid;
    cdb12[7] = lba_high;
    cdb12[8] = 0xA0; // device
    cdb12[9] = command;

    send_sat_cdb(handle, 12, cdb12)
}

fn send_sat_cdb(handle: &SafeHandle, cdb_len: u8, cdb: [u8; 16]) -> Option<[u8; 512]> {
    let mut data_buf = [0u8; 512];
    let sense_offset = std::mem::offset_of!(ScsiPassThroughDirectWithSense, sense) as u32;

    let mut req = ScsiPassThroughDirectWithSense {
        sptd: ScsiPassThroughDirect {
            length: std::mem::size_of::<ScsiPassThroughDirect>() as u16,
            scsi_status: 0,
            path_id: 0,
            target_id: 0,
            lun: 0,
            cdb_length: cdb_len,
            sense_info_length: 32,
            data_in: SCSI_IOCTL_DATA_IN,
            data_transfer_length: 512,
            time_out_value: 10,
            data_buffer: data_buf.as_mut_ptr().cast::<c_void>(),
            sense_info_offset: sense_offset,
            cdb,
        },
        sense: [0u8; 32],
    };

    let buf_bytes = unsafe {
        std::slice::from_raw_parts_mut(
            (&mut req as *mut ScsiPassThroughDirectWithSense).cast::<u8>(),
            std::mem::size_of::<ScsiPassThroughDirectWithSense>(),
        )
    };

    let mut bytes_returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle.as_raw(),
            IOCTL_SCSI_PASS_THROUGH_DIRECT,
            Some(buf_bytes.as_ptr().cast::<c_void>()),
            buf_bytes.len() as u32,
            Some(buf_bytes.as_mut_ptr().cast::<c_void>()),
            buf_bytes.len() as u32,
            Some(&mut bytes_returned),
            None,
        )
    };

    if ok.is_ok() && data_buf.iter().any(|&b| b != 0) {
        Some(data_buf)
    } else {
        None
    }
}

/// Decodes ATA IDENTIFY DEVICE model string (bytes 54..94, byte-swapped per 16-bit word).
pub fn parse_ata_identify_model(sector: &[u8; 512]) -> Option<String> {
    let mut chars = Vec::with_capacity(40);
    let (pairs, _) = sector[54..94].as_chunks::<2>();
    for pair in pairs {
        chars.push(pair[1]);
        chars.push(pair[0]);
    }
    let model = String::from_utf8_lossy(&chars)
        .trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace())
        .to_string();
    if model.is_empty() || !model.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
        None
    } else {
        Some(model)
    }
}

fn call_smart_rcv_drive_data(handle: &SafeHandle, disk_index: u32) -> Option<[u8; 512]> {
    let in_params = SendCmdInParams {
        buffer_size: 512,
        drive_regs: IdeRegs {
            features: ATA_SMART_READ_ATTRIBUTES,
            sector_count: 1,
            sector_number: 1,
            cyl_low: 0x4F,
            cyl_high: 0xC2,
            drive_head: 0xA0 | (((disk_index as u8) & 1) << 4),
            command: ATA_SMART_CMD,
            reserved: 0,
        },
        drive_number: disk_index as u8,
        reserved: [0; 3],
        dw_reserved: [0; 4],
        buffer: [0; 1],
    };

    let in_bytes = unsafe {
        std::slice::from_raw_parts(
            (&in_params as *const SendCmdInParams) as *const u8,
            std::mem::size_of::<SendCmdInParams>(),
        )
    };

    let mut out_params = SendCmdOutParams {
        buffer_size: 0,
        driver_error: 0,
        ide_error: 0,
        reserved: [0; 2],
        dw_reserved: [0; 2],
        buffer: [0; 512],
    };
    let out_bytes = unsafe {
        std::slice::from_raw_parts_mut(
            (&mut out_params as *mut SendCmdOutParams) as *mut u8,
            std::mem::size_of::<SendCmdOutParams>(),
        )
    };

    let ret = unsafe { ioctl_call(handle, SMART_RCV_DRIVE_DATA, Some(in_bytes), out_bytes) }?;
    if (ret as usize) >= 16 + 362 {
        Some(out_params.buffer)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy)]
struct AtaSmartAttr {
    id: u8,
    current: u8,
    worst: u8,
    raw_u48: u64,
}

fn extract_ata_smart_attrs(sector: &[u8; 512]) -> Vec<AtaSmartAttr> {
    let mut attrs = Vec::new();
    for i in 0..30 {
        let off = 2 + i * 12;
        let id = sector[off];
        if id == 0x00 || id == 0xFF {
            continue;
        }
        let current = sector[off + 3];
        let worst = sector[off + 4];
        let raw_u48 = u64::from_le_bytes([
            sector[off + 5],
            sector[off + 6],
            sector[off + 7],
            sector[off + 8],
            sector[off + 9],
            sector[off + 10],
            0,
            0,
        ]);
        attrs.push(AtaSmartAttr {
            id,
            current,
            worst,
            raw_u48,
        });
    }
    attrs
}

fn decode_0xe6(current: i32, raw: u64) -> Option<u32> {
    if current > 0 && current < 100 {
        Some(current as u32)
    } else if raw <= 100 {
        Some(100u32.saturating_sub(raw as u32))
    } else {
        // WD Green / SanDisk 8.8 fixed-point: byte 1 holds integer % worn.
        let pct_worn = ((raw >> 8) & 0xFF) as u32;
        if pct_worn <= 100 {
            Some(100u32.saturating_sub(pct_worn))
        } else {
            None
        }
    }
}

fn first_valid_current(map: &HashMap<u8, (i32, u64)>, ids: &[u8]) -> Option<u32> {
    for &id in ids {
        if let Some(&(current, _)) = map.get(&id) {
            if (1..=100).contains(&current) {
                return Some(current as u32);
            }
        }
    }
    None
}

fn first_worn_below_100(map: &HashMap<u8, (i32, u64)>, ids: &[u8]) -> Option<u32> {
    for &id in ids {
        if let Some(&(current, _)) = map.get(&id) {
            if (1..100).contains(&current) {
                return Some(current as u32);
            }
        }
    }
    None
}

/// Resolves drives where `0xA9` can either be Remaining Life or Bad Block Count (fixed at 100).
fn pick_a9_aware(map: &HashMap<u8, (i32, u64)>, fallback_ids: &[u8]) -> Option<u32> {
    if let Some(&(a9_cur, _)) = map.get(&0xA9) {
        if (1..100).contains(&a9_cur) {
            return Some(a9_cur as u32);
        }
        if a9_cur == 100 {
            if let Some(worn) = first_worn_below_100(map, fallback_ids) {
                return Some(worn);
            }
            return Some(100);
        }
    }
    first_valid_current(map, fallback_ids)
}

/// Parses a 512-byte ATA SMART attribute sector into a 0..=100 health percentage using vendor rules.
pub fn parse_ata_smart_health(
    model: &str,
    sector: &[u8; 512],
    predict_failure: bool,
    is_hdd: bool,
) -> u32 {
    let attrs = extract_ata_smart_attrs(sector);
    let mut map: HashMap<u8, (i32, u64)> = HashMap::with_capacity(attrs.len());
    for a in &attrs {
        map.insert(a.id, (a.current as i32, a.raw_u48));
    }

    let has_ssd_wear_attr = [0xE6u8, 0xCA, 0xE7, 0xAD, 0xE9, 0xB1, 0xF5]
        .iter()
        .any(|id| map.contains_key(id));
    let looks_like_hdd =
        is_hdd || ((map.contains_key(&0x03) || map.contains_key(&0x0A)) && !has_ssd_wear_attr);

    if looks_like_hdd {
        let has_error = predict_failure
            || [0x05u8, 0xC5u8, 0xC6u8].iter().any(|id| {
                map.get(id)
                    .map(|&(cur, raw)| cur == 0 || raw > 100)
                    .unwrap_or(false)
            });
        return if has_error { 40 } else { 100 };
    }

    let m = model.to_ascii_lowercase();
    let health: Option<u32> = if m.contains("wd ")
        || m.contains("wdc")
        || m.contains("sandisk")
        || m.starts_with("wd")
    {
        map.get(&0xE6)
            .and_then(|&(cur, raw)| decode_0xe6(cur, raw))
            .or_else(|| first_valid_current(&map, &[0xE7, 0xCA, 0xAD, 0xE8]))
    } else if m.contains("lexar") {
        pick_a9_aware(&map, &[0xE7, 0xCA, 0xAD, 0xF5, 0xE9])
    } else if m.contains("samsung") {
        first_valid_current(&map, &[0xB1, 0xE7, 0xCA, 0xB3, 0xE9])
    } else if m.contains("crucial") || m.contains("micron") || m.starts_with("ct") {
        if let Some(&(cur, raw)) = map.get(&0xCA) {
            if (1..100).contains(&cur) {
                Some(cur as u32)
            } else if cur == 100 && (1..=100).contains(&raw) {
                Some(100u32.saturating_sub(raw as u32))
            } else {
                first_worn_below_100(&map, &[0xAD, 0xE7, 0xF5]).or(Some(100))
            }
        } else {
            first_valid_current(&map, &[0xAD, 0xE7, 0xF5])
        }
    } else if m.contains("intel") || m.contains("solidigm") {
        first_valid_current(&map, &[0xE9, 0xCA, 0xE8, 0xE7])
    } else if m.contains("kingston") {
        first_worn_below_100(&map, &[0xE7])
            .or_else(|| pick_a9_aware(&map, &[0xE7, 0xCA, 0xAD, 0xF5]))
    } else if m.contains("kioxia") || m.contains("toshiba") {
        pick_a9_aware(&map, &[0xF5, 0xE7, 0xAD, 0xCA])
    } else if m.contains("hynix") {
        first_valid_current(&map, &[0xE9, 0xE7, 0xAD, 0xCA])
    } else {
        // Generic SATA SSDs (ADATA, Patriot, TeamGroup, Transcend, Apacer, Colorful, Gigabyte, PNY, etc.)
        map.get(&0xE6)
            .and_then(|&(cur, raw)| decode_0xe6(cur, raw))
            .or_else(|| first_worn_below_100(&map, &[0xCA, 0xE7, 0xA9, 0xB1, 0xF5, 0xAD, 0xE9]))
            .or_else(|| first_valid_current(&map, &[0xCA, 0xE7, 0xA9, 0xB1, 0xF5, 0xAD, 0xE9]))
    };

    let mut pct = health.unwrap_or(if predict_failure { 40 } else { 100 });
    if predict_failure {
        pct = pct.min(40);
    }
    pct.min(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_attr(sector: &mut [u8; 512], slot: usize, id: u8, current: u8, raw_bytes: [u8; 6]) {
        let off = 2 + slot * 12;
        sector[off] = id;
        sector[off + 3] = current;
        sector[off + 4] = current;
        sector[off + 5..off + 11].copy_from_slice(&raw_bytes);
    }

    #[test]
    fn nvme_health_log_parsing() {
        let mut log = [0u8; 512];
        log[0] = 0; // no critical warning
        log[5] = 4; // 4% used
        assert_eq!(parse_nvme_health_log(&log), 96);

        log[0] = 1; // critical warning active
        assert_eq!(parse_nvme_health_log(&log), 40);
    }

    #[test]
    fn hdd_health_binary_rules() {
        let mut sector = [0u8; 512];
        put_attr(&mut sector, 0, 0x05, 100, [0, 0, 0, 0, 0, 0]);
        assert_eq!(parse_ata_smart_health("ST2000DM008", &sector, false, true), 100);
        assert_eq!(parse_ata_smart_health("ST2000DM008", &sector, true, true), 40);

        put_attr(&mut sector, 1, 0xC5, 100, [150, 0, 0, 0, 0, 0]);
        assert_eq!(parse_ata_smart_health("ST2000DM008", &sector, false, true), 40);
    }

    #[test]
    fn ssd_health_all_major_vendors() {
        // 1. WD Green 240GB: 0xE6 raw = 0x12440F141244 -> byte 1 = 0x12 (18% worn) -> 82% health.
        let mut wd_green = [0u8; 512];
        put_attr(&mut wd_green, 0, 0xE6, 100, [0x44, 0x12, 0x14, 0x0F, 0x44, 0x12]);
        put_attr(&mut wd_green, 1, 0xE8, 100, [96, 0, 0, 0, 0, 0]);
        put_attr(&mut wd_green, 2, 0xE9, 100, [0x7C, 0xE0, 0, 0, 0, 0]);
        assert_eq!(
            parse_ata_smart_health("WD Green 2.5 240GB", &wd_green, false, false),
            82
        );

        // 2. Lexar NS100 (Realtek/Maxio using 0xA9 directly).
        let mut lexar_a9 = [0u8; 512];
        put_attr(&mut lexar_a9, 0, 0xA9, 89, [0; 6]);
        put_attr(&mut lexar_a9, 1, 0xAD, 100, [120, 0, 0, 0, 0, 0]);
        assert_eq!(
            parse_ata_smart_health("Lexar 256GB SSD", &lexar_a9, false, false),
            89
        );

        // 3. Lexar NS100 (SMI where 0xA9 stays at 100 as bad block count and 0xE7 holds real wear).
        let mut lexar_smi = [0u8; 512];
        put_attr(&mut lexar_smi, 0, 0xA9, 100, [0; 6]);
        put_attr(&mut lexar_smi, 1, 0xE7, 91, [9, 0, 0, 0, 0, 0]);
        assert_eq!(
            parse_ata_smart_health("Lexar SSD NS100 512GB", &lexar_smi, false, false),
            91
        );

        // 4. Samsung 870 EVO (0xB1 Wear Leveling Count).
        let mut samsung = [0u8; 512];
        put_attr(&mut samsung, 0, 0xB1, 97, [25, 0, 0, 0, 0, 0]);
        assert_eq!(
            parse_ata_smart_health("Samsung SSD 870 EVO 500GB", &samsung, false, false),
            97
        );

        // 5. Crucial / Micron (0xCA current, or current=100 with raw percent used).
        let mut crucial = [0u8; 512];
        put_attr(&mut crucial, 0, 0xCA, 94, [6, 0, 0, 0, 0, 0]);
        assert_eq!(
            parse_ata_smart_health("CT500MX500SSD1", &crucial, false, false),
            94
        );
        let mut crucial_raw = [0u8; 512];
        put_attr(&mut crucial_raw, 0, 0xCA, 100, [12, 0, 0, 0, 0, 0]);
        assert_eq!(
            parse_ata_smart_health("Crucial MX500", &crucial_raw, false, false),
            88
        );

        // 6. Intel SSD (0xE9 Media Wearout Indicator).
        let mut intel = [0u8; 512];
        put_attr(&mut intel, 0, 0xE9, 93, [0; 6]);
        assert_eq!(
            parse_ata_smart_health("INTEL SSDSC2KW256G8", &intel, false, false),
            93
        );

        // 7. Kingston A400 (0xE7 SSD Life Left).
        let mut kingston = [0u8; 512];
        put_attr(&mut kingston, 0, 0xE7, 88, [0; 6]);
        assert_eq!(
            parse_ata_smart_health("KINGSTON SA400S37240G", &kingston, false, false),
            88
        );

        // 8. Generic SSD fallback.
        let mut generic = [0u8; 512];
        put_attr(&mut generic, 0, 0xCA, 91, [0; 6]);
        put_attr(&mut generic, 1, 0xE9, 55, [0; 6]);
        assert_eq!(
            parse_ata_smart_health("ADATA SU650", &generic, false, false),
            91
        );
    }

    #[test]
    fn win32_struct_sizes_match_expectations() {
        assert_eq!(
            std::mem::size_of::<windows::Win32::System::Ioctl::DISK_EXTENT>(),
            24
        );
        assert_eq!(
            std::mem::offset_of!(windows::Win32::System::Ioctl::VOLUME_DISK_EXTENTS, Extents),
            8
        );
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<ScsiPassThroughDirect>(), 56);
    }

    #[test]
    fn ata_identify_model_decodes_byte_swapped_string() {
        let mut sector = [0u8; 512];
        let raw_name = b"eLax r21G8 BSS D                        ";
        sector[54..94].copy_from_slice(raw_name);
        assert_eq!(
            parse_ata_identify_model(&sector).as_deref(),
            Some("Lexar 128GB SSD")
        );
    }

    #[test]
    fn disk_cumulative_io_rate_throttles_to_one_second() {
        let t0 = Instant::now();
        let mut slot = None;
        let mib = BYTES_PER_MIB as u64;

        // Initial tick initializes baseline at 0.0 MB/s.
        assert_eq!(update_cumulative_io_rate(&mut slot, 100 * mib, 50 * mib, t0), (0.0, 0.0));

        // 500ms tick returns cached rate without advancing baseline.
        let t500 = t0 + Duration::from_millis(500);
        assert_eq!(
            update_cumulative_io_rate(&mut slot, 150 * mib, 75 * mib, t500),
            (0.0, 0.0)
        );

        // 1000ms tick computes rate over the full 1s window: +100 MiB read, +40 MiB write.
        let t1000 = t0 + Duration::from_millis(1000);
        assert_eq!(
            update_cumulative_io_rate(&mut slot, 200 * mib, 90 * mib, t1000),
            (100.0, 40.0)
        );

        // 1500ms tick keeps cached (100.0, 40.0).
        let t1500 = t0 + Duration::from_millis(1500);
        assert_eq!(
            update_cumulative_io_rate(&mut slot, 210 * mib, 95 * mib, t1500),
            (100.0, 40.0)
        );

        // 2000ms tick updates to new 1s window rate: +20 MiB read, +10 MiB write.
        let t2000 = t0 + Duration::from_millis(2000);
        assert_eq!(
            update_cumulative_io_rate(&mut slot, 220 * mib, 100 * mib, t2000),
            (20.0, 10.0)
        );
    }

    #[test]
    fn disk_fallback_io_rate_accumulates_across_half_second_ticks() {
        let t0 = Instant::now();
        let mut slot = None;
        let mib = BYTES_PER_MIB as u64;

        assert_eq!(update_fallback_io_rate(&mut slot, 0, 0, t0), (0.0, 0.0));

        // 500ms delta is accumulated, cached rate remains (0.0, 0.0).
        let t500 = t0 + Duration::from_millis(500);
        assert_eq!(
            update_fallback_io_rate(&mut slot, 30 * mib, 10 * mib, t500),
            (0.0, 0.0)
        );

        // 1000ms delta combines with 500ms delta -> (30+20) MiB read, (10+15) MiB write over 1s.
        let t1000 = t0 + Duration::from_millis(1000);
        assert_eq!(
            update_fallback_io_rate(&mut slot, 20 * mib, 15 * mib, t1000),
            (50.0, 25.0)
        );

        // 1500ms tick accumulates and returns cached (50.0, 25.0).
        let t1500 = t0 + Duration::from_millis(1500);
        assert_eq!(
            update_fallback_io_rate(&mut slot, 5 * mib, 2 * mib, t1500),
            (50.0, 25.0)
        );

        // 2000ms tick computes new window rate: (5+5) MiB read, (2+8) MiB write over 1s.
        let t2000 = t0 + Duration::from_millis(2000);
        assert_eq!(
            update_fallback_io_rate(&mut slot, 5 * mib, 8 * mib, t2000),
            (10.0, 10.0)
        );
    }
}

