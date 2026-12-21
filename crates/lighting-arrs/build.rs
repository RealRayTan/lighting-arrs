fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=web/index.html");
    println!("cargo:rerun-if-changed=web/app.css");
    println!("cargo:rerun-if-changed=web/app.js");

    #[cfg(windows)]
    {
        let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let ico_path = out_dir.join("lighting-arrs.ico");
        write_lightning_ico(&ico_path).expect("failed to generate lighting-arrs.ico");

        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().unwrap());
        res.set("ProductName", "LightingArrs");
        res.set(
            "FileDescription",
            "LightingArrs — Ultra-lightweight 4K Blu-ray Cinema Discovery & Download Controller",
        );
        res.set("LegalCopyright", "MIT License");
        res.set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>"#,
        );
        if let Err(err) = res.compile() {
            println!("cargo:warning=winresource compile skipped: {err}");
        }
    }
}

/// Writes a valid 32x32 32-bit BGRA BMP-encoded Windows ICO with an electric lightning emblem.
#[cfg(windows)]
fn write_lightning_ico(path: &std::path::Path) -> std::io::Result<()> {
    const W: usize = 32;
    const H: usize = 32;

    let mut dib = Vec::with_capacity(40 + W * H * 4 + (W * H / 8));
    // BITMAPINFOHEADER (40 bytes)
    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&(W as i32).to_le_bytes()); // biWidth
    dib.extend_from_slice(&((H * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    dib.extend_from_slice(&((W * H * 4) as u32).to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());

    // Bottom-up BGRA pixels
    for row in (0..H).rev() {
        let y = row as f32;
        for col in 0..W {
            let x = col as f32;
            let dx = x - 15.5;
            let dy = y - 15.5;
            let r = (dx * dx + dy * dy).sqrt();
            let (rr, gg, bb, aa) = if r <= 14.5 {
                let in_bolt = (y >= 5.5
                    && y <= 16.5
                    && x >= 17.5 - (y - 5.5) * 0.72
                    && x <= 22.8 - (y - 5.5) * 0.55)
                    || (y >= 14.0 && y <= 17.2 && x >= 10.0 && x <= 22.0)
                    || (y >= 15.5
                        && y <= 26.5
                        && x >= 14.8 - (y - 15.5) * 0.55
                        && x <= 20.0 - (y - 15.5) * 0.72);
                if in_bolt {
                    (255u8, 214u8, 10u8, 255u8)
                } else if r >= 12.8 {
                    (255u8, 69u8, 58u8, 255u8)
                } else {
                    (18u8, 18u8, 22u8, 255u8)
                }
            } else {
                (0u8, 0u8, 0u8, 0u8)
            };
            dib.extend_from_slice(&[bb, gg, rr, aa]);
        }
    }
    // AND mask (all 0 because alpha channel handles transparency)
    dib.resize(dib.len() + (W * H / 8), 0);

    let mut ico = Vec::with_capacity(22 + dib.len());
    // ICONDIR
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    // ICONDIRENTRY
    ico.push(W as u8);
    ico.push(H as u8);
    ico.push(0);
    ico.push(0);
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&(dib.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&dib);

    std::fs::write(path, ico)
}
