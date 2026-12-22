use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::{info, warn};

/// Persisted metadata for an embedded `librqbit` task, stored in `<config_dir>/rqbit/meta.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskMeta {
    pub info_hash: String,
    pub title: String,
    pub category: String,
    pub target_dir: PathBuf,
    pub incomplete_dir: PathBuf,
    #[serde(default)]
    pub moved: bool,
    #[serde(default)]
    pub created_at_ms: u64,
    #[serde(default)]
    pub finished_at_ms: Option<u64>,
    #[serde(default)]
    pub imported_path: Option<PathBuf>,
}

/// Persistent map of `info_hash (lowercase hex) -> TaskMeta`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaStore {
    #[serde(default)]
    pub tasks: BTreeMap<String, TaskMeta>,
}

impl MetaStore {
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(raw.trim_start_matches('\u{feff}')).unwrap_or_default()
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建 rqbit 元数据目录 {}: {e}", parent.display()))?;
        }
        let payload = serde_json::to_string_pretty(self)
            .map_err(|e| format!("序列化 meta.json 失败: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, payload)
            .map_err(|e| format!("写入临时元数据文件 {} 失败: {e}", tmp.display()))?;
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        std::fs::rename(&tmp, path)
            .map_err(|e| format!("原子替换 meta.json {} 失败: {e}", path.display()))
    }

    pub fn upsert(&mut self, meta: TaskMeta) {
        self.tasks.insert(meta.info_hash.to_ascii_lowercase(), meta);
    }

    pub fn get(&self, info_hash: &str) -> Option<&TaskMeta> {
        self.tasks.get(&info_hash.to_ascii_lowercase())
    }

    pub fn get_mut(&mut self, info_hash: &str) -> Option<&mut TaskMeta> {
        self.tasks.get_mut(&info_hash.to_ascii_lowercase())
    }

    pub fn remove(&mut self, info_hash: &str) -> Option<TaskMeta> {
        self.tasks.remove(&info_hash.to_ascii_lowercase())
    }
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Computes `(file_count, total_bytes)` recursively for a file or directory.
fn measure_tree(path: &Path) -> std::io::Result<(u64, u64)> {
    let meta = std::fs::metadata(path)?;
    if meta.is_file() {
        return Ok((1, meta.len()));
    }
    let mut files = 0u64;
    let mut bytes = 0u64;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let p = entry.path();
        let (f, b) = measure_tree(&p)?;
        files = files.saturating_add(f);
        bytes = bytes.saturating_add(b);
    }
    Ok((files, bytes))
}

fn copy_tree_sync(src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = std::fs::metadata(src)?;
    if meta.is_file() {
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(src, dst)?;
        return Ok(());
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let child_src = entry.path();
        let child_dst = dst.join(entry.file_name());
        copy_tree_sync(&child_src, &child_dst)?;
    }
    Ok(())
}

fn remove_tree_sync(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let meta = std::fs::metadata(path)?;
    if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Picks a non-colliding destination path inside `target_dir`.
/// For directories (such as dotted release folders like `Movie.2024.4K`), always appends the
/// deduplication suffix to the full folder name rather than splitting on dots.
fn resolve_unique_dest(target_dir: &Path, name: &std::ffi::OsStr, is_dir: bool) -> PathBuf {
    let base = target_dir.join(name);
    if !base.exists() {
        return base;
    }
    let full = name.to_string_lossy().into_owned();
    let (stem, ext) = if is_dir {
        (full, None)
    } else {
        let p = Path::new(name);
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or(full);
        let ext = p.extension().map(|e| e.to_string_lossy().into_owned());
        (stem, ext)
    };

    for idx in 1..=999u32 {
        let candidate_name = match ext.as_deref() {
            Some(e) if !e.is_empty() => format!("{stem} ({idx}).{e}"),
            _ => format!("{stem} ({idx})"),
        };
        let candidate = target_dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    target_dir.join(format!("{stem}-{}", now_unix_ms()))
}

/// Moves a single file or directory from `src` to `dst`, preferring instant same-volume atomic
/// `rename`, and falling back to verified recursive copy + atomic staging rename + source delete
/// when crossing filesystems/drive letters (Windows `ERROR_NOT_SAME_DEVICE`).
pub async fn move_entry_with_cross_device_fallback(
    src: &Path,
    dst: &Path,
) -> Result<PathBuf, String> {
    if !src.exists() {
        return Err(format!("源路径不存在: {}", src.display()));
    }
    if let Some(parent) = dst.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("无法创建目标目录 {}: {e}", parent.display()))?;
    }

    match tokio::fs::rename(src, dst).await {
        Ok(()) => Ok(dst.to_path_buf()),
        Err(rename_err) => {
            // Fallback to safe cross-device copy -> verify -> atomic swap -> delete source
            let src_owned = src.to_path_buf();
            let dst_owned = dst.to_path_buf();
            tokio::task::spawn_blocking(move || {
                cross_device_copy_verify_and_remove(&src_owned, &dst_owned)
            })
            .await
            .map_err(|e| format!("跨盘搬运任务异常: {e} (原始 rename 错误: {rename_err})"))?
        }
    }
}

/// Executes the safe cross-device copy + integrity verification + staging rename + source cleanup.
/// Exposed as `pub(crate)` so unit tests can directly verify its safety invariants.
pub(crate) fn cross_device_copy_verify_and_remove(
    src: &Path,
    dst: &Path,
) -> Result<PathBuf, String> {
    let (src_files, src_bytes) =
        measure_tree(src).map_err(|e| format!("统计源文件 {} 失败: {e}", src.display()))?;

    let parent = dst
        .parent()
        .ok_or_else(|| format!("目标路径缺少父目录: {}", dst.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("创建目标父目录 {} 失败: {e}", parent.display()))?;

    let staging_name = format!(
        ".lighting_import_{}_{}",
        dst.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "payload".to_string()),
        now_unix_ms()
    );
    let staging = parent.join(staging_name);

    if let Err(e) = copy_tree_sync(src, &staging) {
        let _ = remove_tree_sync(&staging);
        return Err(format!(
            "跨盘复制 {} -> {} 失败（已保留源文件）: {e}",
            src.display(),
            staging.display()
        ));
    }

    let (dst_files, dst_bytes) = match measure_tree(&staging) {
        Ok(counts) => counts,
        Err(e) => {
            let _ = remove_tree_sync(&staging);
            return Err(format!("校验跨盘复制结果失败（已保留源文件）: {e}"));
        }
    };

    if dst_files != src_files || dst_bytes != src_bytes {
        let _ = remove_tree_sync(&staging);
        return Err(format!(
            "跨盘复制完整性校验不匹配（源 {src_files} 文件/{src_bytes}B vs 目标 {dst_files} 文件/{dst_bytes}B），已中止并保留源文件"
        ));
    }

    if let Err(e) = std::fs::rename(&staging, dst) {
        let _ = remove_tree_sync(&staging);
        return Err(format!(
            "将暂存目录重命名到 {} 失败（已保留源文件）: {e}",
            dst.display()
        ));
    }

    if let Err(e) = remove_tree_sync(src) {
        warn!(
            src = %src.display(),
            dst = %dst.display(),
            error = %e,
            "file imported to library but cleaning incomplete source failed"
        );
    }

    Ok(dst.to_path_buf())
}

/// Imports all downloaded payload entries from an isolated `incomplete_dir` (`incomplete/<hash>`)
/// into `target_dir` (`movies_dir` or `tv_dir`), then removes the now-empty `incomplete_dir`.
pub async fn import_completed_download(
    incomplete_dir: &Path,
    target_dir: &Path,
) -> Result<PathBuf, String> {
    if !incomplete_dir.exists() {
        return Err(format!(
            "未找到已完成下载目录: {}",
            incomplete_dir.display()
        ));
    }
    if target_dir.as_os_str().is_empty() {
        return Err("尚未配置目标媒体库目录（movies_dir / tv_dir）".to_string());
    }
    tokio::fs::create_dir_all(target_dir)
        .await
        .map_err(|e| format!("无法创建目标媒体库目录 {}: {e}", target_dir.display()))?;

    let mut entries = Vec::new();
    let mut rd = tokio::fs::read_dir(incomplete_dir)
        .await
        .map_err(|e| format!("读取下载目录 {} 失败: {e}", incomplete_dir.display()))?;
    while let Some(entry) = rd
        .next_entry()
        .await
        .map_err(|e| format!("遍历下载目录失败: {e}"))?
    {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        // Skip internal temporary/hidden control files if any
        if name_str.starts_with(".rqbit") || name_str.starts_with(".lighting_") {
            continue;
        }
        entries.push((entry.path(), name));
    }

    if entries.is_empty() {
        return Err(format!(
            "下载目录 {} 内没有可入库的媒体文件",
            incomplete_dir.display()
        ));
    }

    let mut first_dest: Option<PathBuf> = None;
    for (src_path, file_name) in entries {
        let is_dir = src_path.is_dir();
        let dest_path = resolve_unique_dest(target_dir, &file_name, is_dir);
        let moved = move_entry_with_cross_device_fallback(&src_path, &dest_path).await?;
        if first_dest.is_none() {
            first_dest = Some(moved);
        }
    }

    // Best-effort remove empty incomplete/<hash> directory
    let _ = tokio::fs::remove_dir(incomplete_dir).await;

    Ok(first_dest.unwrap_or_else(|| target_dir.to_path_buf()))
}

/// Triggers Jellyfin `POST http://127.0.0.1:{jellyfin_port}/Library/Refresh` with a 3-second
/// timeout and explicit `no_proxy()` so local Clash/Mihomo proxies never intercept loopback.
pub async fn notify_jellyfin_library_refresh(
    jellyfin_port: u16,
    api_key: &str,
) -> Result<(), String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Ok(());
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(|e| format!("构建 Jellyfin HTTP 客户端失败: {e}"))?;

    let url = format!("http://127.0.0.1:{jellyfin_port}/Library/Refresh");
    let resp = client
        .post(&url)
        .header("X-Emby-Token", key)
        .send()
        .await
        .map_err(|e| format!("通知 Jellyfin 刷新媒体库失败 ({url}): {e}"))?;

    if resp.status().is_success() {
        info!(port = jellyfin_port, "triggered Jellyfin Library/Refresh");
        Ok(())
    } else {
        Err(format!(
            "Jellyfin Library/Refresh 返回 HTTP {}",
            resp.status()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn meta_store_round_trips_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let meta_path = dir.path().join("rqbit").join("meta.json");

        let mut store = MetaStore::default();
        store.upsert(TaskMeta {
            info_hash: "ABCDEF1234567890ABCDEF1234567890ABCDEF12".to_string(),
            title: "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX".to_string(),
            category: "movies".to_string(),
            target_dir: dir.path().join("Movies"),
            incomplete_dir: dir
                .path()
                .join("downloads")
                .join("incomplete")
                .join("abcdef"),
            moved: false,
            created_at_ms: 1_700_000_000_000,
            finished_at_ms: None,
            imported_path: None,
        });
        store.save_atomic(&meta_path).unwrap();

        let reloaded = MetaStore::load(&meta_path);
        let entry = reloaded
            .get("abcdef1234567890abcdef1234567890abcdef12")
            .expect("lowercase lookup should succeed");
        assert_eq!(entry.category, "movies");
        assert!(!entry.moved);
    }

    #[tokio::test]
    async fn import_completed_download_moves_folder_and_avoids_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let inc1 = dir.path().join("incomplete").join("hash1");
        let payload1 = inc1.join("Movie.2024.4K");
        std::fs::create_dir_all(&payload1).unwrap();
        std::fs::write(payload1.join("movie.mkv"), b"fake-4k-remux-data").unwrap();

        let movies_dir = dir.path().join("Movies");
        let moved1 = import_completed_download(&inc1, &movies_dir).await.unwrap();
        assert_eq!(moved1, movies_dir.join("Movie.2024.4K"));
        assert!(moved1.join("movie.mkv").is_file());
        assert!(!inc1.exists());

        // Second import with identical name should deduplicate without clobbering first
        let inc2 = dir.path().join("incomplete").join("hash2");
        let payload2 = inc2.join("Movie.2024.4K");
        std::fs::create_dir_all(&payload2).unwrap();
        std::fs::write(payload2.join("movie.mkv"), b"second-copy").unwrap();

        let moved2 = import_completed_download(&inc2, &movies_dir).await.unwrap();
        assert_eq!(moved2, movies_dir.join("Movie.2024.4K (1)"));
        assert_eq!(
            std::fs::read(moved1.join("movie.mkv")).unwrap(),
            b"fake-4k-remux-data"
        );
        assert_eq!(
            std::fs::read(moved2.join("movie.mkv")).unwrap(),
            b"second-copy"
        );
    }

    #[test]
    fn cross_device_fallback_copies_verifies_and_removes_source() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src_release");
        std::fs::create_dir_all(src.join("BDMV")).unwrap();
        std::fs::write(src.join("BDMV").join("index.bdmv"), b"bdmv-header").unwrap();
        std::fs::write(src.join("feature.mkv"), vec![42u8; 4096]).unwrap();

        let dst = dir.path().join("target_lib").join("src_release");
        let out = cross_device_copy_verify_and_remove(&src, &dst).unwrap();
        assert_eq!(out, dst);
        assert!(!src.exists());
        assert_eq!(std::fs::read(dst.join("feature.mkv")).unwrap().len(), 4096);
        assert_eq!(
            std::fs::read(dst.join("BDMV").join("index.bdmv")).unwrap(),
            b"bdmv-header"
        );
    }

    #[tokio::test]
    async fn jellyfin_refresh_sends_token_header_and_handles_204() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let _ = sock
                .write_all(
                    b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            req
        });

        notify_jellyfin_library_refresh(port, "secret-jf-token-123")
            .await
            .unwrap();
        let req = server.await.unwrap();
        assert!(req.starts_with("POST /Library/Refresh "));
        assert!(req
            .to_ascii_lowercase()
            .contains("x-emby-token: secret-jf-token-123"));
    }
}
