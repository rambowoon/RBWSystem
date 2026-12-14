use serde::{Deserialize, Serialize};

/// Top-level telemetry payload broadcast over UDP (port 9876) and rendered in the UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TelemetryPayload {
    pub cpu_load: u32,
    pub cpu_clock_ghz: f64,
    pub gpu_load: u32,
    pub gpu_temp: i32,
    pub gpu_power_w: i32,
    pub gpu_clock_mhz: i32,
    pub vram_used_gb: f64,
    pub vram_total_gb: f64,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub net_down_mbps: f64,
    pub net_up_mbps: f64,
    pub disks: Vec<DiskTelemetry>,
}

/// Aggregated telemetry for a single physical storage drive (`PhysicalDriveN`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiskTelemetry {
    pub index: u32,
    pub letters: String,
    pub bus: String,
    pub used_gb: u64,
    pub total_gb: u64,
    pub free_gb: u64,
    pub used_pct: u32,
    pub read_mbs: f64,
    pub write_mbs: f64,
    pub health_pct: u32,
    pub health_status: String,
}

/// Rounds a floating-point value to 1 decimal place, avoiding `-0.0`.
pub fn round1(v: f64) -> f64 {
    let res = (v * 10.0).round() / 10.0;
    if res == 0.0 {
        0.0
    } else {
        res
    }
}

/// Rounds a floating-point value to 2 decimal places, avoiding `-0.0`.
pub fn round2(v: f64) -> f64 {
    let res = (v * 100.0).round() / 100.0;
    if res == 0.0 {
        0.0
    } else {
        res
    }
}

/// Maps S.M.A.R.T. health percentage to `"Good"`, `"Warning"`, or `"Critical"`.
pub fn health_status_from_pct(pct: u32) -> &'static str {
    if pct >= 80 {
        "Good"
    } else if pct >= 50 {
        "Warning"
    } else {
        "Critical"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_serialization_matches_plan_schema() {
        let payload = TelemetryPayload {
            cpu_load: 28,
            cpu_clock_ghz: 4.12,
            gpu_load: 68,
            gpu_temp: 61,
            gpu_power_w: 64,
            gpu_clock_mhz: 1746,
            vram_used_gb: 2.6,
            vram_total_gb: 4.0,
            ram_used_gb: 12.8,
            ram_total_gb: 32.0,
            net_down_mbps: 68.4,
            net_up_mbps: 14.2,
            disks: vec![DiskTelemetry {
                index: 0,
                letters: "C:".to_string(),
                bus: "NVMe".to_string(),
                used_gb: 245,
                total_gb: 500,
                free_gb: 255,
                used_pct: 49,
                read_mbs: 412.5,
                write_mbs: 128.0,
                health_pct: 96,
                health_status: "Good".to_string(),
            }],
        };

        let value: serde_json::Value =
            serde_json::to_value(&payload).expect("serialize payload to JSON value");
        let obj = value.as_object().expect("top-level JSON object");
        let expected_keys = [
            "cpu_load",
            "cpu_clock_ghz",
            "gpu_load",
            "gpu_temp",
            "gpu_power_w",
            "gpu_clock_mhz",
            "vram_used_gb",
            "vram_total_gb",
            "ram_used_gb",
            "ram_total_gb",
            "net_down_mbps",
            "net_up_mbps",
            "disks",
        ];
        assert_eq!(obj.len(), expected_keys.len());
        for key in expected_keys {
            assert!(obj.contains_key(key), "missing key {key}");
        }

        let disk_obj = obj["disks"][0].as_object().expect("disk object");
        let expected_disk_keys = [
            "index",
            "letters",
            "bus",
            "used_gb",
            "total_gb",
            "free_gb",
            "used_pct",
            "read_mbs",
            "write_mbs",
            "health_pct",
            "health_status",
        ];
        assert_eq!(disk_obj.len(), expected_disk_keys.len());
        for key in expected_disk_keys {
            assert!(disk_obj.contains_key(key), "missing disk key {key}");
        }
    }

    #[test]
    fn health_status_thresholds() {
        assert_eq!(health_status_from_pct(100), "Good");
        assert_eq!(health_status_from_pct(80), "Good");
        assert_eq!(health_status_from_pct(79), "Warning");
        assert_eq!(health_status_from_pct(50), "Warning");
        assert_eq!(health_status_from_pct(49), "Critical");
        assert_eq!(health_status_from_pct(0), "Critical");
    }

    #[test]
    fn rounding_avoids_negative_zero() {
        assert_eq!(round1(-0.01).to_bits(), 0.0_f64.to_bits());
        assert_eq!(round2(-0.001).to_bits(), 0.0_f64.to_bits());
        assert_eq!(round1(12.84), 12.8);
        assert_eq!(round2(4.126), 4.13);
    }

    #[test]
    fn onboard_gpu_negative_one_serializes_cleanly() {
        let payload = TelemetryPayload {
            cpu_load: 12,
            cpu_clock_ghz: 3.45,
            gpu_load: 25,
            gpu_temp: -1,
            gpu_power_w: -1,
            gpu_clock_mhz: -1,
            vram_used_gb: 1.2,
            vram_total_gb: 8.0,
            ram_used_gb: 9.0,
            ram_total_gb: 16.0,
            net_down_mbps: 1.5,
            net_up_mbps: 0.4,
            disks: Vec::new(),
        };

        let json = serde_json::to_string(&payload).expect("serialize onboard payload");
        let decoded: TelemetryPayload = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded.gpu_temp, -1);
        assert_eq!(decoded.gpu_power_w, -1);
        assert_eq!(decoded.gpu_clock_mhz, -1);
    }
}

