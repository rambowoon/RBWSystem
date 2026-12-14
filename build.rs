use std::fs;
use std::path::PathBuf;

const MANIFEST_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="*" name="RBWSystem.Monitor" type="win32"/>
  <description>RBW System Monitor</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-changed=ui/app.slint");
    println!("cargo:rerun-if-changed=build.rs");

    slint_build::compile("ui/app.slint").expect("failed to compile ui/app.slint");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR missing"));
        let ico_path = out_dir.join("app.ico");
        fs::write(&ico_path, build_ico_bytes()).expect("failed to write app.ico");

        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().expect("valid UTF-8 ico path"));
        res.set_manifest(MANIFEST_XML);
        res.compile().expect("failed to compile Windows resources");
    }
}

/// Generates a 32x32 32-bpp BGRA Windows `.ico` matching the app's dark arc-gauge motif.
fn build_ico_bytes() -> Vec<u8> {
    const SIZE: usize = 32;
    let xor_bytes = SIZE * SIZE * 4;
    let and_bytes = SIZE * (SIZE / 8);
    let dib_size = 40 + xor_bytes + and_bytes;

    let mut out = Vec::with_capacity(22 + dib_size);
    // ICONDIR
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    // ICONDIRENTRY
    out.push(SIZE as u8);
    out.push(SIZE as u8);
    out.push(0);
    out.push(0);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&(dib_size as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());

    // BITMAPINFOHEADER
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(SIZE as i32).to_le_bytes());
    out.extend_from_slice(&((SIZE * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(xor_bytes as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    // Bottom-up BGRA pixel rows
    for y_rev in 0..SIZE {
        let y = (SIZE - 1 - y_rev) as f32 + 0.5;
        for x_i in 0..SIZE {
            let x = x_i as f32 + 0.5;
            let [r, g, b, a] = sample_icon_pixel(x, y);
            out.extend_from_slice(&[b, g, r, a]);
        }
    }

    // AND mask (zeros, alpha channel defines transparency)
    out.resize(out.len() + and_bytes, 0);
    out
}

fn sample_icon_pixel(x: f32, y: f32) -> [u8; 4] {
    let cx = 16.0f32;
    let cy = 16.0f32;

    // Rounded-rect signed distance for background badge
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

    // Subtle border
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

    // 270-deg arc gauge ring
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

