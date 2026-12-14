use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Persisted user preferences for theme and pinned MiniOverlay behavior.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppSettings {
    pub light_mode: bool,
    pub overlay_vertical: bool,
    pub overlay_click_through: bool,
    pub overlay_opacity: u8,
    pub run_as_admin: bool,
    pub start_with_windows: bool,
    pub start_minimized_to_tray: bool,
    pub pinned: bool,
    pub udp_enabled: bool,
    pub auto_switch: bool,
    pub overlay_pos: Option<(i32, i32)>,
    pub show_cpu: bool,
    pub show_cpu_clock: bool,
    pub show_gpu: bool,
    pub show_gpu_temp: bool,
    pub show_ram: bool,
    pub show_vram: bool,
    pub show_net: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            light_mode: false,
            overlay_vertical: false,
            overlay_click_through: false,
            overlay_opacity: 75,
            run_as_admin: false,
            start_with_windows: false,
            start_minimized_to_tray: false,
            pinned: false,
            udp_enabled: true,
            auto_switch: false,
            overlay_pos: None,
            show_cpu: true,
            show_cpu_clock: false,
            show_gpu: true,
            show_gpu_temp: false,
            show_ram: true,
            show_vram: false,
            show_net: true,
        }
    }
}

impl AppSettings {
    /// Clamps `overlay_opacity` into the supported `20..=100` range.
    pub fn normalized(mut self) -> Self {
        self.overlay_opacity = self.overlay_opacity.clamp(20, 100);
        self
    }

    /// Returns the settings file path under `%APPDATA%\RBWSystem\settings.json`.
    pub fn config_path() -> Option<PathBuf> {
        std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("RBWSystem").join("settings.json"))
    }

    /// Loads settings from `%APPDATA%\RBWSystem\settings.json`, falling back to defaults.
    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str::<Self>(&raw)
            .map(Self::normalized)
            .unwrap_or_default()
    }

    /// Saves settings to `%APPDATA%\RBWSystem\settings.json`.
    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(&path, json);
        }
    }

    /// Computes exact logical `(width, height)` in pixels for `MiniOverlay` based on visible items and orientation.
    pub fn overlay_logical_size(&self) -> (f32, f32) {
        if self.overlay_vertical {
            let mut rows = 0usize;
            if self.show_cpu {
                rows += 1;
            }
            if self.show_cpu_clock {
                rows += 1;
            }
            if self.show_gpu {
                rows += 1;
            }
            if self.show_gpu_temp {
                rows += 1;
            }
            if self.show_ram {
                rows += 1;
            }
            if self.show_vram {
                rows += 1;
            }
            if self.show_net {
                rows += 2;
            }
            let h = if rows == 0 {
                44.0
            } else {
                20.0 + (rows as f32) * 24.0 + ((rows - 1) as f32) * 4.0
            };
            (160.0, h.max(44.0))
        } else {
            let mut widths: Vec<f32> = Vec::new();
            if self.show_cpu {
                widths.push(60.0);
            }
            if self.show_cpu_clock {
                widths.push(70.0);
            }
            if self.show_gpu {
                widths.push(60.0);
            }
            if self.show_gpu_temp {
                widths.push(62.0);
            }
            if self.show_ram {
                widths.push(63.0);
            }
            if self.show_vram {
                widths.push(68.0);
            }
            if self.show_net {
                widths.push(104.0);
            }
            let total_w = if widths.is_empty() {
                100.0
            } else {
                let sum: f32 = widths.iter().sum();
                let gaps = ((widths.len() - 1) as f32) * 14.0;
                (20.0 + sum + gaps).max(100.0)
            };
            (total_w, 34.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_opacity_clamp() {
        let raw = r#"{"light_mode":true,"overlay_opacity":5,"overlay_click_through":true,"show_cpu_clock":true,"pinned":true,"udp_enabled":false,"auto_switch":true,"start_with_windows":true,"start_minimized_to_tray":true,"overlay_pos":[120,45]}"#;
        let parsed: AppSettings = serde_json::from_str::<AppSettings>(raw)
            .expect("parse settings")
            .normalized();
        assert!(parsed.light_mode);
        assert!(parsed.overlay_click_through);
        assert!(parsed.show_cpu_clock);
        assert!(parsed.pinned);
        assert!(!parsed.udp_enabled);
        assert!(parsed.auto_switch);
        assert!(parsed.start_with_windows);
        assert!(parsed.start_minimized_to_tray);
        assert_eq!(parsed.overlay_pos, Some((120, 45)));
        assert_eq!(parsed.overlay_opacity, 20);
        // Unspecified fields inherit Default values.
        assert!(parsed.show_cpu);
        assert!(parsed.show_net);
        assert!(!parsed.run_as_admin);
    }

    #[test]
    fn overlay_size_scales_with_orientation_and_items() {
        let mut s = AppSettings::default();
        let (hw, hh) = s.overlay_logical_size();
        // Default horizontal: CPU(60) + GPU(60) + RAM(63) + NET(104) + 3*14 + 20 = 349
        assert_eq!((hw, hh), (349.0, 34.0));

        s.overlay_vertical = true;
        let (vw, vh) = s.overlay_logical_size();
        // Default vertical: 5 rows -> 20 + 5*24 + 4*4 = 156
        assert_eq!((vw, vh), (160.0, 156.0));
    }
}

