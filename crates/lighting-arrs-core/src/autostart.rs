use std::path::Path;

#[cfg(windows)]
use tracing::{info, warn};

#[cfg(windows)]
const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const RUN_VALUE_NAME: &str = "LightingArrs";
#[cfg(windows)]
const LEGACY_RUN_NAMES: [&str; 2] = ["MediaStackTray", "MediaStack"];

/// Formats the Windows Run registry command line for silent tray autostart.
pub fn format_autostart_command(exe_path: &Path) -> String {
    format!("\"{}\" --minimized", exe_path.display())
}

/// Checks whether `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\LightingArrs` is configured.
pub fn is_autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(run_key) = hkcu.open_subkey_with_flags(RUN_SUBKEY, KEY_READ) {
            if let Ok(val) = run_key.get_value::<String, _>(RUN_VALUE_NAME) {
                return !val.trim().is_empty();
            }
        }
        false
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Removes legacy MediaStack Run registry keys so old trays never double-launch.
pub fn cleanup_legacy_autostart() {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(run_key) = hkcu.open_subkey_with_flags(RUN_SUBKEY, KEY_READ | KEY_WRITE) {
            for legacy in LEGACY_RUN_NAMES {
                if run_key.get_value::<String, _>(legacy).is_ok() {
                    match run_key.delete_value(legacy) {
                        Ok(()) => info!(key = legacy, "removed legacy Run key"),
                        Err(e) => {
                            warn!(key = legacy, error = %e, "failed to remove legacy Run key")
                        }
                    }
                }
            }
        }
    }
}

/// Enables or disables `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\LightingArrs`
/// pointing to `"<current_exe>" --minimized`.
pub fn set_autostart_enabled(enabled: bool) -> Result<bool, String> {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (run_key, _) = hkcu
            .create_subkey_with_flags(RUN_SUBKEY, KEY_READ | KEY_WRITE)
            .map_err(|e| format!("无法打开开机自启注册表项: {e}"))?;

        if enabled {
            cleanup_legacy_autostart();
            let exe = std::env::current_exe().map_err(|e| format!("无法获取当前程序路径: {e}"))?;
            let cmd = format_autostart_command(&exe);
            run_key
                .set_value(RUN_VALUE_NAME, &cmd)
                .map_err(|e| format!("写入开机自启失败: {e}"))?;
        } else {
            match run_key.delete_value(RUN_VALUE_NAME) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("关闭开机自启失败: {e}")),
            }
        }

        Ok(is_autostart_enabled())
    }
    #[cfg(not(windows))]
    {
        Ok(enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_quoted_minimized_command() {
        let p = Path::new(r"D:\MediaStack\lighting-arrs.exe");
        assert_eq!(
            format_autostart_command(p),
            "\"D:\\MediaStack\\lighting-arrs.exe\" --minimized"
        );
    }
}
