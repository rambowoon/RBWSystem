/// Generates a crisp 32x32 RGBA icon shared by the System Tray and Slint window.
pub fn generate_app_icon_rgba() -> (Vec<u8>, u32, u32) {
    const SIZE: u32 = 32;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);

    for yi in 0..SIZE {
        let y = yi as f32 + 0.5;
        for xi in 0..SIZE {
            let x = xi as f32 + 0.5;
            rgba.extend_from_slice(&sample_pixel(x, y));
        }
    }

    (rgba, SIZE, SIZE)
}

/// Builds a `slint::Image` from the generated RGBA icon buffer.
pub fn generate_slint_window_icon() -> slint::Image {
    let (rgba, width, height) = generate_app_icon_rgba();
    let buffer =
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, width, height);
    slint::Image::from_rgba8(buffer)
}

fn sample_pixel(x: f32, y: f32) -> [u8; 4] {
    let cx = 16.0f32;
    let cy = 16.0f32;

    let rx = (x - cx).abs() - 9.0;
    let ry = (y - cy).abs() - 9.0;
    let outside = rx.max(0.0).hypot(ry.max(0.0)) + rx.max(ry).min(0.0) - 6.0;
    if outside > 0.75 {
        return [0, 0, 0, 0];
    }

    let bg_alpha = ((0.75 - outside) / 1.5).clamp(0.0, 1.0);
    let mut r = 0x15u8;
    let mut g = 0x1Bu8;
    let mut b = 0x26u8;

    if outside > -1.35 {
        r = 0x26;
        g = 0x31;
        b = 0x45;
    }

    let dx = x - cx;
    let dy = y - cy;
    let dist = dx.hypot(dy);
    let angle = dy.atan2(dx).to_degrees();
    let norm = (angle - 135.0).rem_euclid(360.0);

    if (7.2..=11.0).contains(&dist) && norm <= 270.0 {
        if norm <= 195.0 {
            r = 0x22;
            g = 0xC5;
            b = 0x5E;
        } else {
            r = 0x1E;
            g = 0x26;
            b = 0x34;
        }
    } else if dist <= 3.2 {
        r = 0x38;
        g = 0xBD;
        b = 0xF8;
    }

    [r, g, b, (bg_alpha * 255.0).round() as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_buffer_dimensions_and_transparency() {
        let (rgba, w, h) = generate_app_icon_rgba();
        assert_eq!(w, 32);
        assert_eq!(h, 32);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        // Corner pixel should be transparent outside rounded border.
        assert_eq!(rgba[3], 0);
        // Center pixel should be opaque sky-blue hub (#38BDF8).
        let center_idx = ((16 * 32 + 16) * 4) as usize;
        assert_eq!(&rgba[center_idx..center_idx + 4], &[0x38, 0xBD, 0xF8, 255]);
    }
}

