//! First-run portable engine bootstrapper (Prowlarr + qBittorrent) & `qBittorrent.ini` renderer.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::download_engine::qbittorrent::{
    qbittorrent_ini_path, sync_qb_categories, sync_qb_interface,
};
use crate::download_engine::DownloadEngineKind;
use crate::net_tuner::recommend_physical_nic;
use crate::state::LightingConfig;

const QB_INI_TEMPLATE: &str = include_str!("../../../templates/qbittorrent.ini.template");
const PROWLARR_LATEST_API: &str = "https://api.github.com/repos/Prowlarr/Prowlarr/releases/latest";
const SEVEN_ZIP_R_URL: &str = "https://www.7-zip.org/a/7zr.exe";
const QB_LATEST_URL: &str = "https://sourceforge.net/projects/qbittorrent/files/latest/download";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BootstrapPhase {
    Idle,
    Running,
    Done,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapStatus {
    pub phase: BootstrapPhase,
    pub percent: u8,
    pub step: String,
    pub message: String,
    pub logs: Vec<String>,
}

impl Default for BootstrapStatus {
    fn default() -> Self {
        Self {
            phase: BootstrapPhase::Idle,
            percent: 0,
            step: String::new(),
            message: String::new(),
            logs: Vec::new(),
        }
    }
}

pub struct BootstrapManager {
    status: RwLock<BootstrapStatus>,
}

impl BootstrapManager {
    pub fn new() -> Self {
        Self {
            status: RwLock::new(BootstrapStatus::default()),
        }
    }

    pub async fn snapshot(&self) -> BootstrapStatus {
        self.status.read().await.clone()
    }

    pub async fn try_begin(&self, step: &str) -> Result<(), String> {
        let mut guard = self.status.write().await;
        if guard.phase == BootstrapPhase::Running {
            return Err("已有便携引擎部署任务正在进行中，请稍候。".to_string());
        }
        *guard = BootstrapStatus {
            phase: BootstrapPhase::Running,
            percent: 4,
            step: step.to_string(),
            message: "正在准备便携目录结构...".to_string(),
            logs: vec![format!("[Bootstrap] {step}")],
        };
        Ok(())
    }

    async fn update(&self, percent: u8, step: &str, message: impl Into<String>) {
        let msg = message.into();
        let mut guard = self.status.write().await;
        guard.percent = percent;
        guard.step = step.to_string();
        guard.message = msg.clone();
        guard.logs.push(format!("[{percent:>3}%] {msg}"));
        if guard.logs.len() > 60 {
            let drain = guard.logs.len() - 60;
            guard.logs.drain(0..drain);
        }
    }

    async fn finish_ok(&self, message: impl Into<String>) {
        let msg = message.into();
        let mut guard = self.status.write().await;
        guard.phase = BootstrapPhase::Done;
        guard.percent = 100;
        guard.step = "部署完成".to_string();
        guard.message = msg.clone();
        guard.logs.push(format!("[100%] {msg}"));
    }

    async fn finish_err(&self, err: impl Into<String>) {
        let msg = err.into();
        let mut guard = self.status.write().await;
        guard.phase = BootstrapPhase::Error;
        guard.step = "部署中止".to_string();
        guard.message = msg.clone();
        guard.logs.push(format!("[ERR] {msg}"));
    }
}

impl Default for BootstrapManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Renders the embedded `qbittorrent.ini.template` with portable paths, port, and upload cap.
pub fn render_qbittorrent_ini(cfg: &LightingConfig) -> String {
    let dl_base = cfg
        .resolve_downloads_dir()
        .display()
        .to_string()
        .replace('\\', "/");
    let dl_temp = cfg
        .resolve_downloads_dir()
        .join("incomplete")
        .display()
        .to_string()
        .replace('\\', "/");
    let upload_bytes = u64::from(cfg.upload_limit_kb).saturating_mul(1024);

    QB_INI_TEMPLATE
        .replace("{{SAVE_PATH}}", &dl_base)
        .replace("{{TEMP_PATH}}", &dl_temp)
        .replace("{{UPLOAD_LIMIT_BYTES}}", &upload_bytes.to_string())
        .replace("{{QB_PORT}}", &cfg.ports.qbittorrent.to_string())
}

/// Initializes portable `qBittorrent.ini` from template if not already present (never clobbers existing INI).
/// Returns `Ok(true)` if newly created, `Ok(false)` if it already existed.
pub fn ensure_qb_ini_initialized(cfg: &LightingConfig) -> Result<bool, String> {
    let ini_path = qbittorrent_ini_path(cfg);
    if ini_path.is_file() {
        return Ok(false);
    }
    if let Some(parent) = ini_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建 qBittorrent 配置目录: {e}"))?;
    }
    let rendered = render_qbittorrent_ini(cfg);
    std::fs::write(&ini_path, rendered)
        .map_err(|e| format!("写入初始 qBittorrent.ini 失败: {e}"))?;
    Ok(true)
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

async fn download_to_file(client: &reqwest::Client, url: &str, dest: &Path) -> Result<(), String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("下载失败 ({url}): {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载失败 ({url}): HTTP {}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取下载流失败 ({url}): {e}"))?;
    tokio::fs::write(dest, &bytes)
        .await
        .map_err(|e| format!("写入文件 {} 失败: {e}", dest.display()))?;
    Ok(())
}

fn copy_dir_contents(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("创建目录 {} 失败: {e}", dst.display()))?;
    for entry in
        std::fs::read_dir(src).map_err(|e| format!("读取目录 {} 失败: {e}", src.display()))?
    {
        let entry = entry.map_err(|e| format!("遍历目录项失败: {e}"))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_contents(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)
                .map_err(|e| format!("复制文件 {} 失败: {e}", from.display()))?;
        }
    }
    Ok(())
}

/// Downloads and unpacks missing portable engines (`Prowlarr`, `qBittorrent`) and initializes `qBittorrent.ini`.
pub async fn run_bootstrap_install(
    manager: Arc<BootstrapManager>,
    mut cfg: LightingConfig,
    install_prowlarr: bool,
    install_qb: bool,
) {
    let result = run_bootstrap_inner(&manager, &mut cfg, install_prowlarr, install_qb).await;
    match result {
        Ok(summary) => manager.finish_ok(summary).await,
        Err(err) => manager.finish_err(err).await,
    }
}

async fn run_bootstrap_inner(
    manager: &BootstrapManager,
    cfg: &mut LightingConfig,
    install_prowlarr: bool,
    install_qb: bool,
) -> Result<String, String> {
    let use_embedded = cfg.download_engine == DownloadEngineKind::EmbeddedRqbit;
    let effective_install_qb = install_qb && !use_embedded;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .user_agent("LightingArrs/1.2")
        .build()
        .map_err(|e| format!("初始化下载客户端失败: {e}"))?;

    // 1. Prepare directory skeleton
    manager
        .update(
            10,
            "准备目录",
            format!("初始化便携目录 {}", cfg.install_dir.display()),
        )
        .await;
    let mut dirs = vec![
        cfg.install_dir.clone(),
        cfg.apps_dir().join("prowlarr"),
        cfg.resolve_config_dir().join("prowlarr"),
        cfg.resolve_rqbit_config_dir(),
        cfg.resolve_incomplete_dir(),
    ];
    if effective_install_qb {
        dirs.push(
            cfg.apps_dir()
                .join("qbittorrent")
                .join("profile")
                .join("qBittorrent")
                .join("config"),
        );
    }
    for dir in dirs {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("创建目录 {} 失败: {e}", dir.display()))?;
    }

    let tmp_root =
        std::env::temp_dir().join(format!("lighting-arrs-bootstrap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_root);
    std::fs::create_dir_all(&tmp_root).map_err(|e| format!("创建临时目录失败: {e}"))?;

    let outcome = async {
        // 2. Prowlarr portable package
        if install_prowlarr && !cfg.is_prowlarr_installed() {
            manager
                .update(
                    22,
                    "部署 Prowlarr",
                    "正在查询 Prowlarr 官方最新 Windows x64 便携包...",
                )
                .await;
            let rel: GitHubRelease = client
                .get(PROWLARR_LATEST_API)
                .send()
                .await
                .map_err(|e| format!("查询 Prowlarr Release 失败（请检查代理）: {e}"))?
                .json()
                .await
                .map_err(|e| format!("解析 Prowlarr Release JSON 失败: {e}"))?;
            let asset = rel
                .assets
                .into_iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with("win-core-x64.zip"))
                .ok_or_else(|| "未在 Prowlarr Release 中找到 win-core-x64.zip".to_string())?;

            let zip_path = tmp_root.join("prowlarr.zip");
            manager
                .update(34, "下载 Prowlarr", format!("正在下载 {} ...", asset.name))
                .await;
            download_to_file(&client, &asset.browser_download_url, &zip_path).await?;

            let ext_dir = tmp_root.join("ext_prowlarr");
            std::fs::create_dir_all(&ext_dir).map_err(|e| format!("创建解压目录失败: {e}"))?;
            manager
                .update(48, "解压 Prowlarr", "正在使用系统 tar.exe 解压 Prowlarr...")
                .await;
            let out = tokio::process::Command::new("tar.exe")
                .args([
                    "-xf",
                    &zip_path.display().to_string(),
                    "-C",
                    &ext_dir.display().to_string(),
                ])
                .output()
                .await
                .map_err(|e| format!("调用 tar.exe 解压 Prowlarr 失败: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "tar.exe 解压 Prowlarr 失败: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }

            let inner = std::fs::read_dir(&ext_dir)
                .ok()
                .and_then(|mut it| it.find_map(|e| e.ok().map(|x| x.path()).filter(|p| p.is_dir())))
                .unwrap_or(ext_dir);
            copy_dir_contents(&inner, &cfg.apps_dir().join("prowlarr"))?;
        } else {
            manager
                .update(50, "检查 Prowlarr", "Prowlarr 已就绪，跳过下载。")
                .await;
        }

        // 3. External qBittorrent portable extraction via 7zr.exe (skipped in EmbeddedRqbit mode)
        if use_embedded {
            manager
                .update(
                    78,
                    "跳过外置下载器",
                    "当前使用内置 BT 引擎（librqbit），无需下载 7zr.exe 与 qBittorrent。",
                )
                .await;
        } else if effective_install_qb && !cfg.is_qb_installed() {
            let seven_z = tmp_root.join("7zr.exe");
            manager
                .update(60, "部署 qBittorrent", "正在拉取临时解包工具 7zr.exe ...")
                .await;
            download_to_file(&client, SEVEN_ZIP_R_URL, &seven_z).await?;

            let qb_setup = tmp_root.join("qbittorrent_x64_setup.exe");
            manager
                .update(
                    70,
                    "下载 qBittorrent",
                    "正在下载官方 qBittorrent Windows x64 安装包...",
                )
                .await;
            download_to_file(&client, QB_LATEST_URL, &qb_setup).await?;

            let qb_dst: PathBuf = cfg.apps_dir().join("qbittorrent");
            manager
                .update(
                    82,
                    "便携解包 qBittorrent",
                    "正在以零污染便携模式解包 qBittorrent...",
                )
                .await;
            let out_arg = format!("-o{}", qb_dst.display());
            let out = tokio::process::Command::new(&seven_z)
                .args(["x", &qb_setup.display().to_string(), &out_arg, "-y"])
                .output()
                .await
                .map_err(|e| format!("调用 7zr.exe 解包 qBittorrent 失败: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "7zr.exe 解包 qBittorrent 失败: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }

            let _ = std::fs::remove_file(qb_dst.join("uninst.exe"));
            let _ = std::fs::remove_dir_all(qb_dst.join("$PLUGINSDIR"));
        } else {
            manager
                .update(85, "检查 qBittorrent", "qBittorrent 已就绪，跳过下载。")
                .await;
        }

        // 4. Initialize engine tuning & physical NIC binding
        if use_embedded {
            manager
                .update(
                    92,
                    "写入内置引擎配置",
                    "正在自动检测推荐物理网卡并保存配置...",
                )
                .await;
            if cfg
                .bound_nic
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            {
                if let Some(nic) = recommend_physical_nic() {
                    cfg.bound_nic = Some(nic.friendly_name);
                }
            }
            let _ = cfg.save();

            Ok::<String, String>(
                "Prowlarr 与内置 BT 引擎环境已就绪（零外置下载器），现在可直接搜片并下载。"
                    .to_string(),
            )
        } else {
            manager
                .update(
                    92,
                    "写入便携调优配置",
                    "正在初始化 qBittorrent.ini、分类目录与物理网卡...",
                )
                .await;
            let created_ini = ensure_qb_ini_initialized(cfg)?;
            let _ = sync_qb_categories(cfg);
            if created_ini {
                if let Some(nic) = recommend_physical_nic() {
                    let _ = sync_qb_interface(cfg, &nic.id, &nic.friendly_name);
                }
            }
            let _ = cfg.save();

            Ok::<String, String>(
                "便携引擎与默认调优配置已部署完毕，现在可直接搜片或唤醒服务。".to_string(),
            )
        }
    }
    .await;

    let _ = std::fs::remove_dir_all(&tmp_root);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_qbittorrent_ini_template_and_does_not_clobber_existing() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = LightingConfig::default_for_dir(dir.path().to_path_buf());
        cfg.ports.qbittorrent = 8092;
        cfg.upload_limit_kb = 600;

        let rendered = render_qbittorrent_ini(&cfg);
        assert!(rendered.contains("WebUI\\Port=8092"));
        assert!(rendered.contains("Session\\GlobalMaxUploadRate=614400"));
        assert!(rendered.contains("Session\\BTProtocol=TCP"));
        assert!(!rendered.contains("Session\\BTProtocol=Both"));
        assert!(rendered.contains("Session\\DiskIOType=Posix"));
        assert!(!rendered.contains("{{"));

        assert!(ensure_qb_ini_initialized(&cfg).unwrap());
        let ini_path = qbittorrent_ini_path(&cfg);
        std::fs::write(&ini_path, "[BitTorrent]\r\nCustomKey=keep\r\n").unwrap();

        // Must never overwrite existing user INI
        assert!(!ensure_qb_ini_initialized(&cfg).unwrap());
        let after = std::fs::read_to_string(&ini_path).unwrap();
        assert!(after.contains("CustomKey=keep"));
    }
}
