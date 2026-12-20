#![forbid(unsafe_code)]

//! Host-side permission checks, SSRF protection, storage quotas, and rate limits
//! mediating every capability call from an isolated plugin worker.

use std::{
    collections::{HashMap, VecDeque},
    fs,
    net::IpAddr,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pipit_protocol::{
    plugin::{PluginPermissions, is_valid_plugin_id},
    rpc::{HostCapabilityCall, HostCapabilityResult},
};

pub const MAX_KV_KEYS: usize = 64;
pub const MAX_KV_KEY_BYTES: usize = 64;
pub const MAX_KV_VALUE_BYTES: usize = 4 * 1024;
pub const MAX_KV_STORE_BYTES: usize = 256 * 1024;
pub const MAX_HTTP_REQ_BYTES: usize = 64 * 1024;
pub const MAX_HTTP_RESP_BYTES: usize = 256 * 1024;
pub const HTTP_TIMEOUT_MS: u32 = 5_000;
pub const MAX_NOTIFY_TITLE_CHARS: usize = 64;
pub const MAX_NOTIFY_BODY_CHARS: usize = 256;
pub const MAX_NOTIFICATIONS_PER_WINDOW: usize = 5;
pub const NOTIFY_WINDOW: Duration = Duration::from_secs(10);
pub const MAX_COPY_TEXT_BYTES: usize = 64 * 1024;

pub trait HttpTransport {
    fn send(
        &mut self,
        method: &str,
        url: &str,
        body: &[u8],
        timeout_ms: u32,
        max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String>;
}

pub trait HostActionSink {
    fn notify(&mut self, title: &str, body: &str) -> Result<(), String>;
    fn copy_text(&mut self, text: &str) -> Result<(), String>;
}

pub struct NullHttpTransport;

impl HttpTransport for NullHttpTransport {
    fn send(
        &mut self,
        _method: &str,
        _url: &str,
        _body: &[u8],
        _timeout_ms: u32,
        _max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        Err("宿主未配置 HTTP 传输器".to_owned())
    }
}

pub struct NullActionSink;

impl HostActionSink for NullActionSink {
    fn notify(&mut self, _title: &str, _body: &str) -> Result<(), String> {
        Ok(())
    }

    fn copy_text(&mut self, _text: &str) -> Result<(), String> {
        Ok(())
    }
}

pub struct CapabilityBroker<H = NullHttpTransport, A = NullActionSink> {
    plugin_id: String,
    permissions: PluginPermissions,
    settings: HashMap<String, String>,
    storage_dir: PathBuf,
    notify_timestamps: VecDeque<Instant>,
    http: H,
    actions: A,
}

impl<H: HttpTransport, A: HostActionSink> CapabilityBroker<H, A> {
    pub fn new(
        plugin_id: String,
        permissions: PluginPermissions,
        settings: HashMap<String, String>,
        storage_dir: PathBuf,
        http: H,
        actions: A,
    ) -> Self {
        Self {
            plugin_id,
            permissions,
            settings,
            storage_dir,
            notify_timestamps: VecDeque::new(),
            http,
            actions,
        }
    }

    pub fn handle_call(&mut self, call: HostCapabilityCall) -> HostCapabilityResult {
        match call {
            HostCapabilityCall::GetSetting { key } => {
                HostCapabilityResult::OkValue(self.settings.get(&key).cloned())
            }
            HostCapabilityCall::StorageGet { key } => {
                if !self.permissions.storage {
                    return HostCapabilityResult::Denied("插件未声明 `storage` 权限".to_owned());
                }
                if !is_valid_kv_key(&key) {
                    return HostCapabilityResult::Failed("存储键名非法".to_owned());
                }
                let map = load_kv_store(&self.storage_path());
                HostCapabilityResult::OkValue(map.get(&key).cloned())
            }
            HostCapabilityCall::StorageSet { key, value } => {
                if !self.permissions.storage {
                    return HostCapabilityResult::Denied("插件未声明 `storage` 权限".to_owned());
                }
                if !is_valid_kv_key(&key) {
                    return HostCapabilityResult::Failed("存储键名非法".to_owned());
                }
                if value.len() > MAX_KV_VALUE_BYTES {
                    return HostCapabilityResult::Failed(format!(
                        "存储值超过上限 ({MAX_KV_VALUE_BYTES} 字节)"
                    ));
                }
                let path = self.storage_path();
                let mut map = load_kv_store(&path);
                if !map.contains_key(&key) && map.len() >= MAX_KV_KEYS {
                    return HostCapabilityResult::Failed(format!(
                        "插件存储键数超过上限 ({MAX_KV_KEYS})"
                    ));
                }
                map.insert(key, value);
                match save_kv_store(&path, &map) {
                    Ok(()) => HostCapabilityResult::OkUnit,
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::StorageDelete { key } => {
                if !self.permissions.storage {
                    return HostCapabilityResult::Denied("插件未声明 `storage` 权限".to_owned());
                }
                if !is_valid_kv_key(&key) {
                    return HostCapabilityResult::Failed("存储键名非法".to_owned());
                }
                let path = self.storage_path();
                let mut map = load_kv_store(&path);
                if map.remove(&key).is_some()
                    && let Err(err) = save_kv_store(&path, &map)
                {
                    return HostCapabilityResult::Failed(err);
                }
                HostCapabilityResult::OkUnit
            }
            HostCapabilityCall::HttpRequest { method, url, body } => {
                if self.permissions.network.is_empty() {
                    return HostCapabilityResult::Denied("插件未声明 `network` 权限".to_owned());
                }
                if body.len() > MAX_HTTP_REQ_BYTES {
                    return HostCapabilityResult::Failed(format!(
                        "请求体超过上限 ({MAX_HTTP_REQ_BYTES} 字节)"
                    ));
                }
                let host = match validate_http_target(&url, &self.permissions.network) {
                    Ok(h) => h,
                    Err(reason) => return HostCapabilityResult::Denied(reason),
                };
                let _ = host;
                match self
                    .http
                    .send(&method, &url, &body, HTTP_TIMEOUT_MS, MAX_HTTP_RESP_BYTES)
                {
                    Ok((status, resp_body)) => HostCapabilityResult::HttpResponse {
                        status,
                        body: resp_body,
                    },
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::Notify { title, body } => {
                if !self.permissions.notify {
                    return HostCapabilityResult::Denied("插件未声明 `notify` 权限".to_owned());
                }
                let now = Instant::now();
                while let Some(&front) = self.notify_timestamps.front() {
                    if now.duration_since(front) > NOTIFY_WINDOW {
                        self.notify_timestamps.pop_front();
                    } else {
                        break;
                    }
                }
                if self.notify_timestamps.len() >= MAX_NOTIFICATIONS_PER_WINDOW {
                    return HostCapabilityResult::Denied("通知频率超出限制，请稍后重试".to_owned());
                }
                self.notify_timestamps.push_back(now);
                let title_trunc: String = title.chars().take(MAX_NOTIFY_TITLE_CHARS).collect();
                let body_trunc: String = body.chars().take(MAX_NOTIFY_BODY_CHARS).collect();
                match self.actions.notify(&title_trunc, &body_trunc) {
                    Ok(()) => HostCapabilityResult::OkUnit,
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::CopyText { text } => {
                if !self.permissions.clipboard_write {
                    return HostCapabilityResult::Denied(
                        "插件未声明 `clipboard_write` 权限".to_owned(),
                    );
                }
                if text.len() > MAX_COPY_TEXT_BYTES {
                    return HostCapabilityResult::Failed(format!(
                        "剪贴板文本超过上限 ({MAX_COPY_TEXT_BYTES} 字节)"
                    ));
                }
                match self.actions.copy_text(&text) {
                    Ok(()) => HostCapabilityResult::OkUnit,
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
        }
    }

    fn storage_path(&self) -> PathBuf {
        kv_store_path(&self.storage_dir, &self.plugin_id)
    }
}

pub fn kv_store_path(storage_dir: &Path, plugin_id: &str) -> PathBuf {
    storage_dir.join(format!("{plugin_id}.kv.dat"))
}

pub fn purge_plugin_storage(storage_dir: &Path, plugin_id: &str) {
    if !is_valid_plugin_id(plugin_id) {
        return;
    }
    let path = kv_store_path(storage_dir, plugin_id);
    let _ = fs::remove_file(path);
}

fn is_valid_kv_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KV_KEY_BYTES
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'))
}

fn load_kv_store(path: &Path) -> HashMap<String, String> {
    let Ok(meta) = fs::metadata(path) else {
        return HashMap::new();
    };
    if meta.len() > MAX_KV_STORE_BYTES as u64 {
        return HashMap::new();
    }
    let Ok(bytes) = fs::read(path) else {
        return HashMap::new();
    };
    decode_kv_store(&bytes).unwrap_or_default()
}

fn save_kv_store(path: &Path, map: &HashMap<String, String>) -> Result<(), String> {
    if map.is_empty() {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("删除插件存储失败: {e}")),
        }
    }
    let payload = encode_kv_store(map);
    if payload.len() > MAX_KV_STORE_BYTES {
        return Err(format!(
            "插件存储总大小超过上限 ({MAX_KV_STORE_BYTES} 字节)"
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建插件存储目录失败: {e}"))?;
    }
    let tmp = path.with_extension("kv.tmp");
    fs::write(&tmp, payload).map_err(|e| format!("写入插件存储失败: {e}"))?;
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|e| format!("提交插件存储失败: {e}"))?;
    }
    Ok(())
}

fn encode_kv_store(map: &HashMap<String, String>) -> Vec<u8> {
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let mut out = Vec::new();
    out.extend_from_slice(b"PIPKV01\0");
    out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
    for k in keys {
        let v = &map[k];
        out.extend_from_slice(&(k.len() as u32).to_le_bytes());
        out.extend_from_slice(&(v.len() as u32).to_le_bytes());
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(v.as_bytes());
    }
    out
}

fn decode_kv_store(bytes: &[u8]) -> Option<HashMap<String, String>> {
    if bytes.len() < 12 || &bytes[..8] != b"PIPKV01\0" {
        return None;
    }
    let count = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
    if count > MAX_KV_KEYS {
        return None;
    }
    let mut pos = 12usize;
    let mut map = HashMap::with_capacity(count);
    for _ in 0..count {
        let klen =
            u32::from_le_bytes(bytes.get(pos..pos.checked_add(4)?)?.try_into().ok()?) as usize;
        pos += 4;
        let vlen =
            u32::from_le_bytes(bytes.get(pos..pos.checked_add(4)?)?.try_into().ok()?) as usize;
        pos += 4;
        if klen > MAX_KV_KEY_BYTES || vlen > MAX_KV_VALUE_BYTES {
            return None;
        }
        let k = std::str::from_utf8(bytes.get(pos..pos.checked_add(klen)?)?).ok()?;
        pos += klen;
        let v = std::str::from_utf8(bytes.get(pos..pos.checked_add(vlen)?)?).ok()?;
        pos += vlen;
        if is_valid_kv_key(k) {
            map.insert(k.to_owned(), v.to_owned());
        }
    }
    Some(map)
}

pub fn validate_http_target(url: &str, allowlist: &[String]) -> Result<String, String> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| "仅允许 http:// 或 https:// 请求".to_owned())?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("URL 主机头非法".to_owned());
    }
    let host = if let Some(after_bracket) = authority.strip_prefix('[') {
        after_bracket
            .split(']')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    } else {
        authority
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    if host.is_empty() {
        return Err("URL 缺少主机名".to_owned());
    }
    if is_blocked_ssrf_host(&host) {
        return Err(format!("禁止访问本地或内网地址: {host}"));
    }
    let allowed = allowlist.iter().any(|pattern| {
        let p = pattern.trim().to_ascii_lowercase();
        if let Some(suffix) = p.strip_prefix("*.") {
            host == suffix || host.ends_with(&format!(".{suffix}"))
        } else {
            host == p
        }
    });
    if !allowed {
        return Err(format!(
            "域名 `{host}` 不在插件 `[permissions] network` 白名单内"
        ));
    }
    Ok(host)
}

fn is_blocked_ssrf_host(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".localhost") || host == "0.0.0.0" {
        return true;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                let o = v4.octets();
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_multicast()
                    || (o[0] == 100 && (64..=127).contains(&o[1]))
            }
            IpAddr::V6(v6) => {
                let seg = v6.segments();
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (seg[0] & 0xfe00) == 0xfc00
                    || (seg[0] & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockHttp;
    impl HttpTransport for MockHttp {
        fn send(
            &mut self,
            _method: &str,
            url: &str,
            _body: &[u8],
            _timeout_ms: u32,
            _max_bytes: usize,
        ) -> Result<(u16, Vec<u8>), String> {
            Ok((200, url.as_bytes().to_vec()))
        }
    }

    struct MockActions {
        notified: usize,
        copied: Vec<String>,
    }
    impl HostActionSink for MockActions {
        fn notify(&mut self, _title: &str, _body: &str) -> Result<(), String> {
            self.notified += 1;
            Ok(())
        }
        fn copy_text(&mut self, text: &str) -> Result<(), String> {
            self.copied.push(text.to_owned());
            Ok(())
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pipit-broker-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn enforces_permissions_and_ssrf_blocks() {
        let dir = temp_dir("perms");
        let mut broker = CapabilityBroker::new(
            "com.test.broker".into(),
            PluginPermissions {
                network: vec!["api.github.com".into()],
                storage: false,
                secrets: false,
                clipboard_write: false,
                open: false,
                notify: false,
            },
            HashMap::from([("env".into(), "prod".into())]),
            dir.clone(),
            MockHttp,
            MockActions {
                notified: 0,
                copied: Vec::new(),
            },
        );

        assert_eq!(
            broker.handle_call(HostCapabilityCall::GetSetting { key: "env".into() }),
            HostCapabilityResult::OkValue(Some("prod".into()))
        );
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::StorageSet {
                key: "k".into(),
                value: "v".into()
            }),
            HostCapabilityResult::Denied(_)
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::CopyText { text: "x".into() }),
            HostCapabilityResult::Denied(_)
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::HttpRequest {
                method: "GET".into(),
                url: "https://evil.example.com/data".into(),
                body: Vec::new(),
            }),
            HostCapabilityResult::Denied(_)
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::HttpRequest {
                method: "GET".into(),
                url: "http://127.0.0.1:8080/secret".into(),
                body: Vec::new(),
            }),
            HostCapabilityResult::Denied(_)
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::HttpRequest {
                method: "GET".into(),
                url: "https://api.github.com/zen".into(),
                body: Vec::new(),
            }),
            HostCapabilityResult::HttpResponse { status: 200, .. }
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_kv_persistence_and_notify_rate_limit() {
        let dir = temp_dir("kv");
        let mut broker = CapabilityBroker::new(
            "com.test.kv".into(),
            PluginPermissions {
                storage: true,
                notify: true,
                ..Default::default()
            },
            HashMap::new(),
            dir.clone(),
            MockHttp,
            MockActions {
                notified: 0,
                copied: Vec::new(),
            },
        );
        assert_eq!(
            broker.handle_call(HostCapabilityCall::StorageSet {
                key: "token_count".into(),
                value: "42".into(),
            }),
            HostCapabilityResult::OkUnit
        );
        assert_eq!(
            broker.handle_call(HostCapabilityCall::StorageGet {
                key: "token_count".into(),
            }),
            HostCapabilityResult::OkValue(Some("42".into()))
        );
        for _ in 0..MAX_NOTIFICATIONS_PER_WINDOW {
            assert_eq!(
                broker.handle_call(HostCapabilityCall::Notify {
                    title: "t".into(),
                    body: "b".into()
                }),
                HostCapabilityResult::OkUnit
            );
        }
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::Notify {
                title: "t".into(),
                body: "b".into()
            }),
            HostCapabilityResult::Denied(_)
        ));
        purge_plugin_storage(&dir, "com.test.kv");
        assert_eq!(
            broker.handle_call(HostCapabilityCall::StorageGet {
                key: "token_count".into(),
            }),
            HostCapabilityResult::OkValue(None)
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
