fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    println!("cargo:rerun-if-changed=assets/icons/icon-256.png");
    println!("cargo:rerun-if-changed=assets/icons/tray-32.rgba");
    println!("cargo:rerun-if-changed=web-dist/index.html.gz");
    println!("cargo:rerun-if-changed=web-dist/app.css.gz");
    println!("cargo:rerun-if-changed=web-dist/app.js.gz");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icons/icon.ico");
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
