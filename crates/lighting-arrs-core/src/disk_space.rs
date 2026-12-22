use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Thresholds tailored for 4K Blu-ray / Remux downloads (often 40–90 GB per title).
pub const DISK_LOW_BYTES: u64 = 100 * 1024 * 1024 * 1024; // 100 GiB
pub const DISK_CRITICAL_BYTES: u64 = 30 * 1024 * 1024 * 1024; // 30 GiB

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskVolumeInfo {
    pub label: String,
    pub path: String,
    pub root: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub used_percent: f32,
    pub low_space: bool,
    pub critical_space: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskSpaceSummary {
    pub movies: Option<DiskVolumeInfo>,
    pub tv: Option<DiskVolumeInfo>,
    pub volumes: Vec<DiskVolumeInfo>,
}

/// Extracts a normalized volume root key (e.g., `D:\` on Windows, `/` on Unix).
fn volume_root_key(path: &Path) -> String {
    let s = path.to_string_lossy();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let drive = (bytes[0] as char).to_ascii_uppercase();
        return format!("{drive}:\\");
    }
    if s.starts_with(r"\\") {
        // UNC share \\server\share
        let parts: Vec<&str> = s.trim_start_matches('\\').split('\\').collect();
        if parts.len() >= 2 {
            return format!(r"\\{}\{}", parts[0], parts[1]);
        }
    }
    "/".to_string()
}

/// Finds the nearest existing ancestor directory (or drive root) so `GetDiskFreeSpaceExW`
/// succeeds even when a user configures a not-yet-created media subfolder.
fn probe_anchor_path(path: &Path) -> PathBuf {
    let mut cur = Some(path);
    while let Some(p) = cur {
        if p.exists() {
            return p.to_path_buf();
        }
        cur = p.parent();
    }
    PathBuf::from(volume_root_key(path))
}

#[cfg(windows)]
fn query_free_and_total(path: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let anchor = probe_anchor_path(path);
    let mut wide: Vec<u16> = anchor.as_os_str().encode_wide().collect();
    wide.push(0);

    let mut free_avail: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut total_free: u64 = 0;

    let ok = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut free_avail),
            Some(&mut total_bytes),
            Some(&mut total_free),
        )
    };
    if ok.is_ok() && total_bytes > 0 {
        Some((free_avail, total_bytes))
    } else {
        None
    }
}

#[cfg(not(windows))]
fn query_free_and_total(_path: &Path) -> Option<(u64, u64)> {
    None
}

pub fn probe_disk_volume(label: &str, path: &Path) -> Option<DiskVolumeInfo> {
    if path.as_os_str().is_empty() {
        return None;
    }
    let (free_bytes, total_bytes) = query_free_and_total(path)?;
    let used_bytes = total_bytes.saturating_sub(free_bytes);
    let used_percent = if total_bytes > 0 {
        ((used_bytes as f64 / total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32
    } else {
        0.0
    };

    Some(DiskVolumeInfo {
        label: label.to_string(),
        path: path.display().to_string(),
        root: volume_root_key(path),
        free_bytes,
        total_bytes,
        used_bytes,
        used_percent,
        low_space: free_bytes < DISK_LOW_BYTES,
        critical_space: free_bytes < DISK_CRITICAL_BYTES,
    })
}

pub fn probe_media_disk_space(movies_dir: &Path, tv_dir: &Path) -> DiskSpaceSummary {
    let movies = probe_disk_volume("电影库", movies_dir);
    let tv = probe_disk_volume("剧集库", tv_dir);

    let mut by_root: HashMap<String, DiskVolumeInfo> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    for vol in [&movies, &tv].into_iter().flatten() {
        if let Some(existing) = by_root.get_mut(&vol.root) {
            if !existing.label.contains(&vol.label) {
                existing.label = format!("{} · {}", existing.label, vol.label);
            }
            if !existing.path.contains(&vol.path) {
                existing.path = format!("{} / {}", existing.path, vol.path);
            }
        } else {
            order.push(vol.root.clone());
            by_root.insert(vol.root.clone(), vol.clone());
        }
    }

    let volumes = order
        .into_iter()
        .filter_map(|k| by_root.remove(&k))
        .collect();

    DiskSpaceSummary {
        movies,
        tv,
        volumes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_root_key_normalizes_windows_drives() {
        assert_eq!(volume_root_key(Path::new(r"d:\电影")), r"D:\");
        assert_eq!(volume_root_key(Path::new(r"C:\Users\test")), r"C:\");
    }

    #[cfg(windows)]
    #[test]
    fn probe_current_dir_returns_positive_total_bytes() {
        let cwd = std::env::current_dir().unwrap();
        let info = probe_disk_volume("测试盘", &cwd).expect("current volume should be readable");
        assert!(info.total_bytes > 0);
        assert!(info.free_bytes <= info.total_bytes);
    }

    #[cfg(windows)]
    #[test]
    fn same_drive_movies_and_tv_deduplicate_into_single_volume() {
        let cwd = std::env::current_dir().unwrap();
        let summary = probe_media_disk_space(&cwd.join("movies"), &cwd.join("tv"));
        assert_eq!(summary.volumes.len(), 1);
        assert!(summary.volumes[0].label.contains("电影库"));
        assert!(summary.volumes[0].label.contains("剧集库"));
    }
}
