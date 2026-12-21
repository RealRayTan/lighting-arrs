//! Windows IP Helper physical NIC discovery & qBittorrent anti-TUN leak binding.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::download_engine::qbittorrent::{
    read_qb_bound_interface, sync_qb_interface, sync_qb_upload_limit,
};
use crate::state::LightingConfig;

const VIRTUAL_NIC_PATTERNS: [&str; 16] = [
    "wintun",
    "mihomo",
    "clash",
    "meta",
    "wireguard",
    "tap-",
    "tunnel",
    "hyper-v",
    "vethernet",
    "loopback",
    "bluetooth",
    "tailscale",
    "zerotier",
    "vmware",
    "virtualbox",
    "npcap",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAdapterInfo {
    pub id: String,
    pub friendly_name: String,
    pub description: String,
    pub link_speed_mbps: u64,
    pub is_virtual: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAuditSnapshot {
    pub bound_interface: Option<String>,
    pub recommended_interface: Option<String>,
    pub proxy_tun_detected: bool,
    pub adapters: Vec<NetworkAdapterInfo>,
}

/// Returns `true` if the adapter name or hardware description matches known virtual/TUN adapters.
pub fn is_virtual_adapter(friendly_name: &str, description: &str) -> bool {
    let combined = format!(
        "{} {}",
        friendly_name.to_ascii_lowercase(),
        description.to_ascii_lowercase()
    );
    VIRTUAL_NIC_PATTERNS.iter().any(|p| combined.contains(p))
}

/// Marks the highest-speed active physical adapter as `recommended` and sorts adapters
/// (recommended physical first, then other physical, then virtual).
pub fn classify_and_sort_adapters(
    mut adapters: Vec<NetworkAdapterInfo>,
) -> Vec<NetworkAdapterInfo> {
    adapters.sort_by(|a, b| {
        a.is_virtual
            .cmp(&b.is_virtual)
            .then_with(|| b.link_speed_mbps.cmp(&a.link_speed_mbps))
            .then_with(|| a.friendly_name.cmp(&b.friendly_name))
    });

    if let Some(first_phys) = adapters.iter_mut().find(|a| !a.is_virtual) {
        first_phys.recommended = true;
    }

    adapters
}

/// Enumerates active Windows network adapters via `GetAdaptersAddresses`.
pub fn list_network_adapters() -> Vec<NetworkAdapterInfo> {
    #[cfg(windows)]
    {
        win_iphelper::enumerate_active_adapters()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Returns the best physical broadband adapter name, if one is active.
pub fn recommend_physical_nic() -> Option<NetworkAdapterInfo> {
    list_network_adapters()
        .into_iter()
        .find(|a| a.recommended && !a.is_virtual)
}

/// Produces a combined audit snapshot for the UI & preflight warnings.
pub fn audit_network_state(cfg: Option<&LightingConfig>) -> NetworkAuditSnapshot {
    let adapters = list_network_adapters();
    let bound_interface = cfg.and_then(read_qb_bound_interface);
    let recommended_interface = adapters
        .iter()
        .find(|a| a.recommended)
        .map(|a| a.friendly_name.clone());
    let proxy_tun_detected = adapters.iter().any(|a| {
        let lower = format!(
            "{} {}",
            a.friendly_name.to_ascii_lowercase(),
            a.description.to_ascii_lowercase()
        );
        lower.contains("wintun")
            || lower.contains("clash")
            || lower.contains("mihomo")
            || lower.contains("meta")
            || lower.contains("wireguard")
    });

    NetworkAuditSnapshot {
        bound_interface,
        recommended_interface,
        proxy_tun_detected,
        adapters,
    }
}

#[derive(Debug, Deserialize)]
struct QbNetInterface {
    #[serde(default)]
    name: String,
    #[serde(default)]
    value: String,
}

/// Pushes `up_limit` live to a running qBittorrent instance (best-effort; also synced to INI).
pub async fn apply_qb_live_upload_limit(
    http: &reqwest::Client,
    cfg: &LightingConfig,
) -> Result<(), String> {
    let _ = sync_qb_upload_limit(cfg);
    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let bytes = u64::from(cfg.upload_limit_kb).saturating_mul(1024);
    let payload = serde_json::json!({ "up_limit": bytes }).to_string();

    let resp = http
        .post(format!("{base}/api/v2/app/setPreferences"))
        .form(&[("json", payload)])
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .map_err(|e| format!("qBittorrent 在线更新限速跳过: {e}"))?;

    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!(
            "qBittorrent setPreferences 返回 HTTP {}",
            resp.status()
        ))
    }
}

/// Binds qBittorrent to the specified (or auto-recommended) physical NIC in `qBittorrent.ini`,
/// and applies it live via qBittorrent REST API if currently running.
pub async fn bind_qb_to_interface(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    requested_name_or_id: Option<&str>,
) -> Result<String, String> {
    let adapters = list_network_adapters();
    let target = match requested_name_or_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(req) => adapters
            .into_iter()
            .find(|a| a.friendly_name.eq_ignore_ascii_case(req) || a.id.eq_ignore_ascii_case(req))
            .ok_or_else(|| format!("未找到活动网卡: {req}"))?,
        None => adapters
            .into_iter()
            .find(|a| a.recommended && !a.is_virtual)
            .ok_or_else(|| "未检测到可用的活动物理宽带网卡".to_string())?,
    };

    sync_qb_interface(cfg, &target.id, &target.friendly_name)?;

    // Best-effort hot apply if qBittorrent is currently online
    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let mut applied_live = false;
    if let Ok(resp) = http
        .get(format!("{base}/api/v2/app/networkInterfaceList"))
        .timeout(Duration::from_secs(2))
        .send()
        .await
    {
        if let Ok(ifaces) = resp.json::<Vec<QbNetInterface>>().await {
            if let Some(matched) = ifaces.iter().find(|i| {
                i.name.eq_ignore_ascii_case(&target.friendly_name)
                    || i.value.eq_ignore_ascii_case(&target.id)
            }) {
                let prefs = serde_json::json!({
                    "current_network_interface": matched.value,
                    "current_network_interface_name": matched.name,
                })
                .to_string();
                if let Ok(set_resp) = http
                    .post(format!("{base}/api/v2/app/setPreferences"))
                    .form(&[("json", prefs)])
                    .timeout(Duration::from_secs(2))
                    .send()
                    .await
                {
                    applied_live = set_resp.status().is_success();
                }
            }
        }
    }

    if applied_live {
        Ok(format!(
            "已将 qBittorrent 绑定至物理网卡「{}」并热生效。",
            target.friendly_name
        ))
    } else {
        Ok(format!(
            "已将物理网卡「{}」写入 qBittorrent.ini，下次唤醒 qBittorrent 自动生效。",
            target.friendly_name
        ))
    }
}

#[cfg(windows)]
mod win_iphelper {
    use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::AF_INET;

    use super::{classify_and_sort_adapters, is_virtual_adapter, NetworkAdapterInfo};

    pub fn enumerate_active_adapters() -> Vec<NetworkAdapterInfo> {
        let mut buf_len: u32 = 16 * 1024;
        let mut buffer: Vec<u8>;
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;

        let mut attempts = 0;
        let status = loop {
            attempts += 1;
            buffer = vec![0u8; buf_len as usize];
            let ptr = buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
            let ret = unsafe {
                GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(ptr), &mut buf_len)
            };
            if ret == ERROR_BUFFER_OVERFLOW.0 && attempts < 4 {
                continue;
            }
            break ret;
        };

        if status != ERROR_SUCCESS.0 {
            return Vec::new();
        }

        let mut out = Vec::new();
        unsafe {
            let mut cur = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while !cur.is_null() {
                let adapter = &*cur;
                cur = adapter.Next;

                if adapter.OperStatus != IfOperStatusUp {
                    continue;
                }

                let id = if adapter.AdapterName.is_null() {
                    String::new()
                } else {
                    adapter.AdapterName.to_string().unwrap_or_default()
                };
                let friendly_name = if adapter.FriendlyName.is_null() {
                    String::new()
                } else {
                    adapter.FriendlyName.to_string().unwrap_or_default()
                };
                let description = if adapter.Description.is_null() {
                    String::new()
                } else {
                    adapter.Description.to_string().unwrap_or_default()
                };

                if friendly_name.is_empty() && id.is_empty() {
                    continue;
                }

                let link_speed_mbps = if adapter.TransmitLinkSpeed == u64::MAX {
                    0
                } else {
                    adapter.TransmitLinkSpeed / 1_000_000
                };
                let is_virtual = is_virtual_adapter(&friendly_name, &description);

                out.push(NetworkAdapterInfo {
                    id,
                    friendly_name,
                    description,
                    link_speed_mbps,
                    is_virtual,
                    recommended: false,
                });
            }
        }

        classify_and_sort_adapters(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_virtual_adapters_and_recommends_fastest_physical_nic() {
        assert!(is_virtual_adapter("Clash", "Wintun Userspace Tunnel"));
        assert!(is_virtual_adapter("Meta", "Mihomo TUN"));
        assert!(is_virtual_adapter(
            "vEthernet (WSL)",
            "Hyper-V Virtual Ethernet"
        ));
        assert!(!is_virtual_adapter(
            "以太网",
            "Realtek PCIe 2.5GbE Family Controller"
        ));

        let sorted = classify_and_sort_adapters(vec![
            NetworkAdapterInfo {
                id: "{TUN}".to_string(),
                friendly_name: "Clash".to_string(),
                description: "Wintun Userspace Tunnel".to_string(),
                link_speed_mbps: 100_000,
                is_virtual: true,
                recommended: false,
            },
            NetworkAdapterInfo {
                id: "{WIFI}".to_string(),
                friendly_name: "WLAN".to_string(),
                description: "Intel Wi-Fi 6E AX211".to_string(),
                link_speed_mbps: 1200,
                is_virtual: false,
                recommended: false,
            },
            NetworkAdapterInfo {
                id: "{ETH}".to_string(),
                friendly_name: "以太网".to_string(),
                description: "Realtek PCIe 2.5GbE".to_string(),
                link_speed_mbps: 2500,
                is_virtual: false,
                recommended: false,
            },
        ]);

        assert_eq!(sorted[0].friendly_name, "以太网");
        assert!(sorted[0].recommended);
        assert!(!sorted[1].recommended);
        assert!(sorted[2].is_virtual);
    }
}
