use std::time::Duration;

use reqwest::{Client, NoProxy, Proxy};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::models::{AppSettings, ProxyMode};

const USER_AGENT: &str = concat!("CanvasBridgePS/", env!("CARGO_PKG_VERSION"));
const LOCAL_BYPASS: &str = "127.0.0.1,localhost,::1";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyStatus {
    pub mode: ProxyMode,
    pub effective_proxy: Option<String>,
    pub system_proxy: Option<String>,
    pub source: String,
}

/// 规范化代理地址：补齐协议头，空值返回 None
pub fn normalize_proxy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("socks5://")
        || lower.starts_with("socks5h://")
        || lower.starts_with("socks4://")
        || lower.starts_with("socks4a://")
    {
        return Some(trimmed.to_string());
    }
    Some(format!("http://{}", trimmed))
}

/// 解析 Windows 注册表 `Internet Settings\ProxyServer` 的各种格式：
/// - `127.0.0.1:7890`
/// - `http://127.0.0.1:7897`
/// - `http=127.0.0.1:7890;https=127.0.0.1:7890;socks=127.0.0.1:7891`
/// - `socks=127.0.0.1:10808`
pub fn parse_windows_proxy_server(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.contains('=') {
        return normalize_proxy_url(trimmed);
    }

    let mut https_val: Option<String> = None;
    let mut http_val: Option<String> = None;
    let mut socks_val: Option<String> = None;

    for part in trimmed.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((k, v)) = part.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if val.is_empty() {
                continue;
            }
            match key.as_str() {
                "https" => https_val = normalize_proxy_url(val),
                "http" => http_val = normalize_proxy_url(val),
                "socks" | "socks5" => {
                    let lower = val.to_ascii_lowercase();
                    if lower.starts_with("socks") || lower.starts_with("http") {
                        socks_val = Some(val.to_string());
                    } else {
                        socks_val = Some(format!("socks5h://{}", val));
                    }
                }
                _ => {}
            }
        }
    }

    https_val.or(http_val).or(socks_val)
}

#[cfg(windows)]
fn read_windows_registry_proxy() -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
        REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
    let mut hkey = HKEY::default();
    let open_res = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if open_res.is_err() {
        return None;
    }

    let result = (|| {
        // 1. 检查 ProxyEnable == 1
        let enable_name = to_wide("ProxyEnable");
        let mut val_type = REG_VALUE_TYPE::default();
        let mut enable_buf = [0u8; 4];
        let mut enable_len = enable_buf.len() as u32;
        let q1 = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(enable_name.as_ptr()),
                None,
                Some(&mut val_type),
                Some(enable_buf.as_mut_ptr()),
                Some(&mut enable_len),
            )
        };
        if q1.is_err() || val_type != REG_DWORD || enable_len < 4 {
            return None;
        }
        let enabled = u32::from_le_bytes(enable_buf) != 0;
        if !enabled {
            return None;
        }

        // 2. 读取 ProxyServer 字符串
        let server_name = to_wide("ProxyServer");
        let mut str_type = REG_VALUE_TYPE::default();
        let mut byte_len: u32 = 0;
        let q2 = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(server_name.as_ptr()),
                None,
                Some(&mut str_type),
                None,
                Some(&mut byte_len),
            )
        };
        if q2.is_err() || byte_len == 0 || (str_type != REG_SZ && str_type != REG_EXPAND_SZ) {
            return None;
        }
        let mut bytes = vec![0u8; byte_len as usize];
        let q3 = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(server_name.as_ptr()),
                None,
                Some(&mut str_type),
                Some(bytes.as_mut_ptr()),
                Some(&mut byte_len),
            )
        };
        if q3.is_err() {
            return None;
        }
        let u16_slice: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&w| w != 0)
            .collect();
        let raw = String::from_utf16_lossy(&u16_slice);
        parse_windows_proxy_server(&raw)
    })();

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

#[cfg(not(windows))]
fn read_windows_registry_proxy() -> Option<String> {
    None
}

fn read_env_proxy() -> Option<String> {
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(v) = std::env::var(key) {
            if let Some(norm) = normalize_proxy_url(&v) {
                return Some(norm);
            }
        }
    }
    None
}

/// 实时探测系统代理（Windows 注册表系统代理优先，其次环境变量代理）
pub fn detect_system_proxy() -> (Option<String>, &'static str) {
    if let Some(reg) = read_windows_registry_proxy() {
        return (Some(reg), "Windows 系统代理");
    }
    if let Some(env_p) = read_env_proxy() {
        return (Some(env_p), "环境变量代理");
    }
    (None, "未检测到代理（直连）")
}

pub fn resolve_proxy_status(mode: &ProxyMode, custom_url: &str) -> ProxyStatus {
    let (sys_proxy, sys_source) = detect_system_proxy();
    match mode {
        ProxyMode::Direct => ProxyStatus {
            mode: ProxyMode::Direct,
            effective_proxy: None,
            system_proxy: sys_proxy,
            source: "强制直连".to_string(),
        },
        ProxyMode::Custom => {
            let effective = normalize_proxy_url(custom_url);
            let source = if effective.is_some() {
                "自定义代理".to_string()
            } else {
                "自定义代理（地址为空，暂走直连）".to_string()
            };
            ProxyStatus {
                mode: ProxyMode::Custom,
                effective_proxy: effective,
                system_proxy: sys_proxy,
                source,
            }
        }
        ProxyMode::System => ProxyStatus {
            mode: ProxyMode::System,
            effective_proxy: sys_proxy.clone(),
            system_proxy: sys_proxy,
            source: sys_source.to_string(),
        },
    }
}

pub fn build_http_client(proxy_url: Option<&str>) -> Client {
    let mut builder = Client::builder()
        .timeout(Duration::from_secs(240))
        .user_agent(USER_AGENT);

    if let Some(url) = proxy_url {
        match Proxy::all(url) {
            Ok(p) => {
                builder = builder.proxy(p.no_proxy(NoProxy::from_string(LOCAL_BYPASS)));
            }
            Err(_) => {
                builder = builder.no_proxy();
            }
        }
    } else {
        builder = builder.no_proxy();
    }

    builder.build().unwrap_or_else(|_| Client::new())
}

pub fn build_direct_http_client(timeout: Duration) -> Client {
    Client::builder()
        .no_proxy()
        .timeout(timeout)
        .pool_idle_timeout(Duration::from_secs(90))
        .user_agent(USER_AGENT)
        .build()
        .unwrap_or_else(|_| Client::new())
}

/// 进程级常驻直连 Client，避免每次直连回退都冷建 TLS 根证书库与连接池
pub fn shared_direct_client() -> &'static Client {
    static DIRECT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    DIRECT.get_or_init(|| build_direct_http_client(Duration::from_secs(240)))
}

/// 按当前生效代理动态缓存的 reqwest::Client 池：
/// - 每次请求实时读取 Windows 系统代理开关（1.5s 微缓存防并发风暴），Clash/v2rayN 开关后秒级生效
/// - 代理地址未变化时复用已有 Client 与 HTTP/2 连接池，零额外开销
pub struct DynamicHttpPool {
    cached: Mutex<(Option<String>, Client, std::time::Instant, ProxyStatus)>,
}

impl DynamicHttpPool {
    pub fn new(settings: &AppSettings) -> Self {
        let status = resolve_proxy_status(&settings.proxy_mode, &settings.proxy_url);
        let client = build_http_client(status.effective_proxy.as_deref());
        Self {
            cached: Mutex::new((
                status.effective_proxy.clone(),
                client,
                std::time::Instant::now(),
                status,
            )),
        }
    }

    pub async fn client_for(&self, settings: &AppSettings) -> (Client, ProxyStatus) {
        let mut guard = self.cached.lock().await;
        // 仅当模式变化、自定义代理变化或距上次检测超过 1.5s 时重新读注册表
        let need_refresh = guard.3.mode != settings.proxy_mode
            || (settings.proxy_mode == ProxyMode::Custom
                && guard.0 != normalize_proxy_url(&settings.proxy_url))
            || guard.2.elapsed() >= Duration::from_millis(1500);
        if need_refresh {
            let status = resolve_proxy_status(&settings.proxy_mode, &settings.proxy_url);
            if guard.0 != status.effective_proxy {
                let next = build_http_client(status.effective_proxy.as_deref());
                guard.0 = status.effective_proxy.clone();
                guard.1 = next;
            }
            guard.2 = std::time::Instant::now();
            guard.3 = status;
        }
        (guard.1.clone(), guard.3.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_windows_proxy_server_variants() {
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            parse_windows_proxy_server("http://127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            parse_windows_proxy_server(
                "http=127.0.0.1:7890;https=127.0.0.1:7891;socks=127.0.0.1:7892"
            )
            .as_deref(),
            Some("http://127.0.0.1:7891")
        );
        assert_eq!(
            parse_windows_proxy_server("socks=127.0.0.1:10808").as_deref(),
            Some("socks5h://127.0.0.1:10808")
        );
        assert_eq!(parse_windows_proxy_server("   "), None);
    }

    #[test]
    fn test_normalize_proxy_url() {
        assert_eq!(
            normalize_proxy_url("127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            normalize_proxy_url("socks5://127.0.0.1:1080").as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
        assert_eq!(normalize_proxy_url(""), None);
    }
}
