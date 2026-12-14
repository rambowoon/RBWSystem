/// RGB color triplet used for telemetry status thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Converts to a `slint::Color`.
    pub fn to_slint_color(self) -> slint::Color {
        slint::Color::from_rgb_u8(self.r, self.g, self.b)
    }

    /// Converts to a theme-aware `slint::Color` (higher contrast shades in Light Mode).
    pub fn to_themed_slint_color(self, light_mode: bool) -> slint::Color {
        if !light_mode {
            return self.to_slint_color();
        }
        match self {
            COLOR_GREEN => slint::Color::from_rgb_u8(0x16, 0xA3, 0x4A),
            COLOR_YELLOW => slint::Color::from_rgb_u8(0xD9, 0x77, 0x06),
            COLOR_RED => slint::Color::from_rgb_u8(0xDC, 0x26, 0x26),
            _ => self.to_slint_color(),
        }
    }
}

pub const COLOR_GREEN: RgbColor = RgbColor::new(0x22, 0xC5, 0x5E);
pub const COLOR_YELLOW: RgbColor = RgbColor::new(0xF5, 0x9E, 0x0B);
pub const COLOR_RED: RgbColor = RgbColor::new(0xEF, 0x44, 0x44);

/// Color rule for CPU, GPU, RAM, and VRAM load percentages (`< 65`, `65..=84`, `>= 85`).
pub fn load_color(pct: u32) -> RgbColor {
    if pct < 65 {
        COLOR_GREEN
    } else if pct < 85 {
        COLOR_YELLOW
    } else {
        COLOR_RED
    }
}

/// Color rule for GPU temperature in °C (`< 70`, `70..=82`, `>= 83`).
pub fn gpu_temp_color(temp_c: u32) -> RgbColor {
    if temp_c < 70 {
        COLOR_GREEN
    } else if temp_c < 83 {
        COLOR_YELLOW
    } else {
        COLOR_RED
    }
}

/// Color rule for disk capacity used percentage (`< 75`, `75..=89`, `>= 90`).
pub fn disk_used_color(used_pct: u32) -> RgbColor {
    if used_pct < 75 {
        COLOR_GREEN
    } else if used_pct < 90 {
        COLOR_YELLOW
    } else {
        COLOR_RED
    }
}

/// Color rule for S.M.A.R.T. health percentage (`>= 80`, `50..=79`, `< 50`).
pub fn smart_health_color(health_pct: u32) -> RgbColor {
    if health_pct >= 80 {
        COLOR_GREEN
    } else if health_pct >= 50 {
        COLOR_YELLOW
    } else {
        COLOR_RED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_color_boundaries() {
        assert_eq!(load_color(0), COLOR_GREEN);
        assert_eq!(load_color(64), COLOR_GREEN);
        assert_eq!(load_color(65), COLOR_YELLOW);
        assert_eq!(load_color(84), COLOR_YELLOW);
        assert_eq!(load_color(85), COLOR_RED);
        assert_eq!(load_color(100), COLOR_RED);
    }

    #[test]
    fn gpu_temp_color_boundaries() {
        assert_eq!(gpu_temp_color(0), COLOR_GREEN);
        assert_eq!(gpu_temp_color(69), COLOR_GREEN);
        assert_eq!(gpu_temp_color(70), COLOR_YELLOW);
        assert_eq!(gpu_temp_color(82), COLOR_YELLOW);
        assert_eq!(gpu_temp_color(83), COLOR_RED);
        assert_eq!(gpu_temp_color(95), COLOR_RED);
    }

    #[test]
    fn disk_used_color_boundaries() {
        assert_eq!(disk_used_color(0), COLOR_GREEN);
        assert_eq!(disk_used_color(74), COLOR_GREEN);
        assert_eq!(disk_used_color(75), COLOR_YELLOW);
        assert_eq!(disk_used_color(89), COLOR_YELLOW);
        assert_eq!(disk_used_color(90), COLOR_RED);
        assert_eq!(disk_used_color(100), COLOR_RED);
    }

    #[test]
    fn smart_health_color_boundaries() {
        assert_eq!(smart_health_color(100), COLOR_GREEN);
        assert_eq!(smart_health_color(80), COLOR_GREEN);
        assert_eq!(smart_health_color(79), COLOR_YELLOW);
        assert_eq!(smart_health_color(50), COLOR_YELLOW);
        assert_eq!(smart_health_color(49), COLOR_RED);
        assert_eq!(smart_health_color(0), COLOR_RED);
    }
}

