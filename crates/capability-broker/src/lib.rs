#![forbid(unsafe_code)]

//! Host-side permission checks, SSRF protection, storage quotas, and rate limits
//! mediating every capability call from an isolated plugin worker.

use std::{
    collections::{HashMap, VecDeque},
    fs,
    fs::File,
    io::{Read, Seek, SeekFrom},
    net::IpAddr,
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};

use pipit_protocol::{
    plugin::{PluginPermissions, is_valid_plugin_id},
    rpc::{
        FileEntryInfo, HostCapabilityCall, HostCapabilityResult, ProcessControlInfo,
        ProcessLaunchRequest, SystemActionKind, WindowControlAction, WindowControlInfo,
    },
};

pub const MAX_KV_KEYS: usize = 64;
pub const MAX_KV_KEY_BYTES: usize = 64;
pub const MAX_KV_VALUE_BYTES: usize = 4 * 1024;
pub const MAX_KV_STORE_BYTES: usize = 256 * 1024;
pub const MAX_HTTP_REQ_BYTES: usize = 64 * 1024;
pub const MAX_HTTP_RESP_BYTES: usize = 256 * 1024;
pub const HTTP_TIMEOUT_MS: u32 = 5_000;
/// Result message used when a host capability call exceeds the query deadline.
pub const HOST_CALL_TIMEOUT_MESSAGE: &str = "宿主能力调用超时";
pub const MAX_HTTP_CONTENT_TYPE_BYTES: usize = 64;
pub const HTTP_CONTENT_TYPE_FORM: &str = "application/x-www-form-urlencoded";
pub const HTTP_CONTENT_TYPE_JSON: &str = "application/json";
pub const MAX_NOTIFY_TITLE_CHARS: usize = 64;
pub const MAX_NOTIFY_BODY_CHARS: usize = 256;
pub const MAX_NOTIFICATIONS_PER_WINDOW: usize = 5;
pub const NOTIFY_WINDOW: Duration = Duration::from_secs(10);
pub const MAX_COPY_TEXT_BYTES: usize = 64 * 1024;
pub const MAX_FILE_READ_BYTES: usize = 256 * 1024;
pub const MAX_FILE_LIST_ENTRIES: usize = 1000;
pub const MAX_FILE_LIST_DEPTH: u8 = 8;
pub const MAX_FILE_LIST_SCANS: usize = 2000;
pub const MAX_PROCESS_ARGS: usize = 32;
pub const MAX_PROCESS_ARG_BYTES: usize = 2048;
pub const HOST_PATH_SERVICE_SETTING: &str = "pipit.host.path_service";

pub trait HttpTransport {
    fn send(
        &mut self,
        method: &str,
        url: &str,
        body: &[u8],
        content_type: Option<&str>,
        timeout_ms: u32,
        max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String>;
}

pub trait HostActionSink {
    fn notify(&mut self, title: &str, body: &str) -> Result<(), String>;
    fn copy_text(&mut self, text: &str) -> Result<(), String>;

    fn spawn_process(&mut self, _request: &ProcessLaunchRequest) -> Result<(), String> {
        Err("structured process launch is unavailable".to_owned())
    }

    fn list_windows(&mut self, _limit: usize) -> Result<Vec<WindowControlInfo>, String> {
        Err("window enumeration is unavailable".to_owned())
    }

    fn control_window(
        &mut self,
        _hwnd: i64,
        _expected_title: &str,
        _action: WindowControlAction,
    ) -> Result<(), String> {
        Err("window control is unavailable".to_owned())
    }

    fn list_processes(&mut self, _limit: usize) -> Result<Vec<ProcessControlInfo>, String> {
        Err("process enumeration is unavailable".to_owned())
    }

    fn terminate_process(&mut self, _pid: u32, _expected_name: &str) -> Result<(), String> {
        Err("process termination is unavailable".to_owned())
    }

    fn system_action(
        &mut self,
        _action: SystemActionKind,
        _parameter: Option<&str>,
    ) -> Result<(), String> {
        Err("system actions are unavailable".to_owned())
    }
}

pub struct NullHttpTransport;

impl HttpTransport for NullHttpTransport {
    fn send(
        &mut self,
        _method: &str,
        _url: &str,
        _body: &[u8],
        _content_type: Option<&str>,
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
        self.handle_call_inner(call, None)
    }

    /// Handles a host capability call bounded by the caller's query deadline.
    ///
    /// An expired deadline fails immediately without reaching the HTTP
    /// transport, and HTTP calls receive `min(HTTP_TIMEOUT_MS, remaining)` so a
    /// slow host call cannot outlive the in-flight query budget. A transport
    /// that still returns after the deadline is treated as a timeout.
    pub fn handle_call_with_deadline(
        &mut self,
        call: HostCapabilityCall,
        deadline: Instant,
    ) -> HostCapabilityResult {
        self.handle_call_inner(call, Some(deadline))
    }

    fn handle_call_inner(
        &mut self,
        call: HostCapabilityCall,
        deadline: Option<Instant>,
    ) -> HostCapabilityResult {
        let http_timeout_ms = match deadline {
            Some(deadline) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return HostCapabilityResult::Failed(HOST_CALL_TIMEOUT_MESSAGE.to_owned());
                }
                let remaining_ms = u32::try_from(remaining.as_millis().max(1)).unwrap_or(u32::MAX);
                HTTP_TIMEOUT_MS.min(remaining_ms)
            }
            None => HTTP_TIMEOUT_MS,
        };
        match call {
            HostCapabilityCall::GetSetting { key } => {
                if key == HOST_PATH_SERVICE_SETTING {
                    return HostCapabilityResult::OkValue(Some("1".to_owned()));
                }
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
                self.perform_http(&method, &url, &body, None, http_timeout_ms, deadline)
            }
            HostCapabilityCall::HttpRequestWithContentType {
                method,
                url,
                body,
                content_type,
            } => {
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
                if let Err(reason) = validate_content_type(&content_type) {
                    return HostCapabilityResult::Failed(reason);
                }
                self.perform_http(
                    &method,
                    &url,
                    &body,
                    Some(&content_type),
                    http_timeout_ms,
                    deadline,
                )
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
            HostCapabilityCall::ListFiles {
                path,
                max_depth,
                max_entries,
            } => {
                if self.permissions.filesystem_read.is_empty() {
                    return HostCapabilityResult::Denied(
                        "plugin has no `filesystem_read` roots".to_owned(),
                    );
                }
                if max_depth > MAX_FILE_LIST_DEPTH {
                    return HostCapabilityResult::Failed(format!(
                        "directory depth exceeds {MAX_FILE_LIST_DEPTH}"
                    ));
                }
                let entry_limit = usize::from(max_entries).min(MAX_FILE_LIST_ENTRIES);
                let root = match self.authorized_read_path(&path) {
                    Ok(path) if path.is_dir() => path,
                    Ok(_) => {
                        return HostCapabilityResult::Failed("path is not a directory".to_owned());
                    }
                    Err(reason) => return HostCapabilityResult::Denied(reason),
                };
                match list_files_bounded(&root, max_depth, entry_limit) {
                    Ok(entries) => HostCapabilityResult::FileList(entries),
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::ReadFile {
                path,
                offset,
                max_bytes,
            } => {
                if self.permissions.filesystem_read.is_empty() {
                    return HostCapabilityResult::Denied(
                        "plugin has no `filesystem_read` roots".to_owned(),
                    );
                }
                let limit = usize::try_from(max_bytes)
                    .unwrap_or(usize::MAX)
                    .min(MAX_FILE_READ_BYTES);
                let path = match self.authorized_read_path(&path) {
                    Ok(path) if path.is_file() => path,
                    Ok(_) => return HostCapabilityResult::Failed("path is not a file".to_owned()),
                    Err(reason) => return HostCapabilityResult::Denied(reason),
                };
                match read_file_bounded(&path, offset, limit) {
                    Ok(bytes) => HostCapabilityResult::FileBytes(bytes),
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::SpawnProcess { request } => {
                if !program_is_allowed(&request.program, &self.permissions.process_spawn) {
                    return HostCapabilityResult::Denied(format!(
                        "program `{}` is not allowed by `process_spawn`",
                        request.program
                    ));
                }
                if request.args.len() > MAX_PROCESS_ARGS
                    || request
                        .args
                        .iter()
                        .any(|arg| arg.len() > MAX_PROCESS_ARG_BYTES || arg.contains('\0'))
                {
                    return HostCapabilityResult::Failed(
                        "process arguments exceed protocol limits".to_owned(),
                    );
                }
                if let Some(cwd) = request.working_directory.as_deref() {
                    let path = match expand_home(cwd) {
                        Ok(path) => path,
                        Err(err) => return HostCapabilityResult::Failed(err),
                    };
                    if !path.is_dir() {
                        return HostCapabilityResult::Failed(
                            "working directory does not exist".to_owned(),
                        );
                    }
                }
                match self.actions.spawn_process(&request) {
                    Ok(()) => HostCapabilityResult::OkUnit,
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::ListWindows { limit } => {
                if !self.permissions.allows_window_control("list") {
                    return HostCapabilityResult::Denied(
                        "plugin has no `window_control = list` permission".to_owned(),
                    );
                }
                let limit = usize::from(limit).clamp(1, 500);
                match self.actions.list_windows(limit) {
                    Ok(mut windows) => {
                        windows.truncate(limit);
                        HostCapabilityResult::WindowList(windows)
                    }
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::ControlWindow {
                hwnd,
                expected_title,
                action,
            } => {
                let permission = if action == WindowControlAction::Focus {
                    "focus"
                } else {
                    "layout"
                };
                if !self.permissions.allows_window_control(permission) {
                    return HostCapabilityResult::Denied(format!(
                        "plugin has no `window_control = {permission}` permission"
                    ));
                }
                if expected_title.len() > 2048
                    || (action == WindowControlAction::Focus
                        && (hwnd == 0 || expected_title.trim().is_empty()))
                {
                    return HostCapabilityResult::Failed(
                        "window target is invalid or missing a title guard".to_owned(),
                    );
                }
                match self.actions.control_window(hwnd, &expected_title, action) {
                    Ok(()) => HostCapabilityResult::OkUnit,
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::ListProcesses { limit } => {
                if !self.permissions.allows_process_control("list") {
                    return HostCapabilityResult::Denied(
                        "plugin has no `process_control = list` permission".to_owned(),
                    );
                }
                let limit = usize::from(limit).clamp(1, 2000);
                match self.actions.list_processes(limit) {
                    Ok(mut processes) => {
                        processes.truncate(limit);
                        HostCapabilityResult::ProcessList(processes)
                    }
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::TerminateProcess { pid, expected_name } => {
                if !self.permissions.allows_process_control("terminate") {
                    return HostCapabilityResult::Denied(
                        "plugin has no `process_control = terminate` permission".to_owned(),
                    );
                }
                if pid <= 4 || expected_name.trim().is_empty() || expected_name.len() > 256 {
                    return HostCapabilityResult::Failed(
                        "process target is invalid or missing a name guard".to_owned(),
                    );
                }
                match self.actions.terminate_process(pid, &expected_name) {
                    Ok(()) => HostCapabilityResult::OkUnit,
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::SystemAction { action, parameter } => {
                let permission = system_action_permission(action);
                if !self.permissions.allows_system_action(permission) {
                    return HostCapabilityResult::Denied(format!(
                        "plugin has no `system_actions = {permission}` permission"
                    ));
                }
                if action == SystemActionKind::Settings {
                    let Some(uri) = parameter.as_deref() else {
                        return HostCapabilityResult::Failed(
                            "settings action requires a settings URI".to_owned(),
                        );
                    };
                    if !is_safe_settings_uri(uri) {
                        return HostCapabilityResult::Denied(
                            "settings URI scheme is not allowed".to_owned(),
                        );
                    }
                } else if parameter.is_some() {
                    return HostCapabilityResult::Failed(
                        "this system action does not accept a parameter".to_owned(),
                    );
                }
                match self.actions.system_action(action, parameter.as_deref()) {
                    Ok(()) => HostCapabilityResult::OkUnit,
                    Err(err) => HostCapabilityResult::Failed(err),
                }
            }
            HostCapabilityCall::ResolveReadPath { path } => {
                if self.permissions.filesystem_read.is_empty() {
                    return HostCapabilityResult::Denied(
                        "plugin has no `filesystem_read` roots".to_owned(),
                    );
                }
                match self.authorized_read_path(&path) {
                    Ok(path) => {
                        HostCapabilityResult::ResolvedPath(path.to_string_lossy().into_owned())
                    }
                    Err(reason) => HostCapabilityResult::Denied(reason),
                }
            }
            HostCapabilityCall::ResolveHome => {
                if self.permissions.filesystem_read.is_empty() {
                    return HostCapabilityResult::Denied(
                        "plugin has no `filesystem_read` roots".to_owned(),
                    );
                }
                let Some(home) = host_home_directory() else {
                    return HostCapabilityResult::Failed(
                        "home directory is unavailable".to_owned(),
                    );
                };
                let path = home.to_string_lossy().into_owned();
                if path.len() > 1024 {
                    return HostCapabilityResult::Failed(
                        "home directory path exceeds 1024 bytes".to_owned(),
                    );
                }
                HostCapabilityResult::ResolvedPath(path)
            }
        }
    }

    fn perform_http(
        &mut self,
        method: &str,
        url: &str,
        body: &[u8],
        content_type: Option<&str>,
        timeout_ms: u32,
        deadline: Option<Instant>,
    ) -> HostCapabilityResult {
        let response = self.http.send(
            method,
            url,
            body,
            content_type,
            timeout_ms,
            MAX_HTTP_RESP_BYTES,
        );
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return HostCapabilityResult::Failed(HOST_CALL_TIMEOUT_MESSAGE.to_owned());
        }
        match response {
            Ok((status, resp_body)) => HostCapabilityResult::HttpResponse {
                status,
                body: resp_body,
            },
            Err(err) => HostCapabilityResult::Failed(err),
        }
    }

    fn authorized_read_path(&self, raw: &str) -> Result<PathBuf, String> {
        self.authorized_read_path_with_home(raw, host_home_directory().as_deref())
    }

    fn authorized_read_path_with_home(
        &self,
        raw: &str,
        home: Option<&Path>,
    ) -> Result<PathBuf, String> {
        let target = expand_home_with(raw, home)?;
        let target = fs::canonicalize(&target)
            .map_err(|_| format!("path does not exist or is inaccessible: `{raw}`"))?;
        for root in &self.permissions.filesystem_read {
            let Ok(root) = expand_home_with(root, home) else {
                continue;
            };
            let Ok(root) = fs::canonicalize(root) else {
                continue;
            };
            if target == root || target.starts_with(&root) {
                return Ok(target);
            }
        }
        Err(format!(
            "path `{raw}` is outside the plugin's `filesystem_read` roots"
        ))
    }

    fn storage_path(&self) -> PathBuf {
        kv_store_path(&self.storage_dir, &self.plugin_id)
    }
}

fn expand_home(raw: &str) -> Result<PathBuf, String> {
    let home = host_home_directory();
    expand_home_with(raw, home.as_deref())
}

fn expand_home_with(raw: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 1024 || raw.contains('\0') {
        return Err("invalid path".to_owned());
    }
    let expanded = if raw == "~" {
        home.ok_or_else(|| "home directory is unavailable".to_owned())?
            .to_path_buf()
    } else if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        home.ok_or_else(|| "home directory is unavailable".to_owned())?
            .join(rest)
    } else {
        PathBuf::from(raw)
    };
    if !expanded.is_absolute() {
        return Err("path must be absolute or start with ~/".to_owned());
    }
    Ok(expanded)
}

fn home_directory() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// Canonical host home directory shared by `filesystem_read` expansion and
/// the path-only `ResolveHome` host call. Windows verbatim prefixes are
/// stripped so project paths remain normal drive/UNC paths for the IDE.
fn host_home_directory() -> Option<PathBuf> {
    let home = home_directory()?;
    let resolved = fs::canonicalize(&home).unwrap_or(home);
    Some(strip_windows_verbatim(resolved))
}

fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let rendered = path.to_string_lossy();
        if let Some(rest) = rendered.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = rendered.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

fn list_files_bounded(
    root: &Path,
    max_depth: u8,
    max_entries: usize,
) -> Result<Vec<FileEntryInfo>, String> {
    let mut entries = Vec::new();
    let mut scans_remaining = MAX_FILE_LIST_SCANS;
    walk_files_bounded(
        root,
        root,
        0,
        max_depth,
        max_entries,
        &mut scans_remaining,
        &mut entries,
    )?;
    Ok(entries)
}

#[allow(clippy::too_many_arguments)]
fn walk_files_bounded(
    root: &Path,
    directory: &Path,
    depth: u8,
    max_depth: u8,
    max_entries: usize,
    scans_remaining: &mut usize,
    output: &mut Vec<FileEntryInfo>,
) -> Result<(), String> {
    if output.len() >= max_entries || depth > max_depth || *scans_remaining == 0 {
        return Ok(());
    }
    let mut children = Vec::new();
    for child in fs::read_dir(directory)
        .map_err(|e| format!("read directory failed: {e}"))?
        .flatten()
    {
        if *scans_remaining == 0 {
            break;
        }
        *scans_remaining -= 1;
        children.push(child);
    }
    children.sort_by_key(|child| std::cmp::Reverse(child.file_name()));
    for child in children {
        if output.len() >= max_entries {
            break;
        }
        let path = child.path();
        let Ok(file_type) = child.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let Ok(canonical) = fs::canonicalize(&path) else {
            continue;
        };
        if canonical != root && !canonical.starts_with(root) {
            continue;
        }
        let Ok(metadata) = fs::symlink_metadata(&canonical) else {
            continue;
        };
        let modified_unix_ms = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0);
        output.push(FileEntryInfo {
            path: canonical.to_string_lossy().into_owned(),
            is_directory: metadata.is_dir(),
            size: if metadata.is_file() {
                metadata.len()
            } else {
                0
            },
            modified_unix_ms,
        });
        if metadata.is_dir() && depth < max_depth {
            let _ = walk_files_bounded(
                root,
                &canonical,
                depth + 1,
                max_depth,
                max_entries,
                scans_remaining,
                output,
            );
        }
    }
    Ok(())
}

fn read_file_bounded(path: &Path, offset: u64, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut file = File::open(path).map_err(|e| format!("open file failed: {e}"))?;
    let length = file
        .metadata()
        .map_err(|e| format!("read file metadata failed: {e}"))?
        .len();
    if offset >= length || max_bytes == 0 {
        return Ok(Vec::new());
    }
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("seek file failed: {e}"))?;
    let remaining = usize::try_from(length - offset).unwrap_or(usize::MAX);
    let mut bytes = Vec::with_capacity(max_bytes.min(remaining));
    file.take(max_bytes as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read file failed: {e}"))?;
    Ok(bytes)
}

fn program_is_allowed(requested: &str, allowlist: &[String]) -> bool {
    let requested = program_key(requested);
    !requested.is_empty()
        && allowlist
            .iter()
            .any(|allowed| program_key(allowed).eq_ignore_ascii_case(requested))
}

fn program_key(program: &str) -> &str {
    let lower = program.trim();
    let without_known_extension =
        [".exe", ".com", ".cmd", ".bat", ".ps1"]
            .iter()
            .find_map(|extension| {
                let prefix = lower.len().checked_sub(extension.len())?;
                lower
                    .get(prefix..)
                    .filter(|suffix| suffix.eq_ignore_ascii_case(extension))
                    .map(|_| &lower[..prefix])
            });
    without_known_extension.unwrap_or(lower)
}

fn system_action_permission(action: SystemActionKind) -> &'static str {
    match action {
        SystemActionKind::Lock => "lock",
        SystemActionKind::RecycleBin => "recycle_bin",
        SystemActionKind::EmptyRecycleBin => "empty_recycle_bin",
        SystemActionKind::Sleep => "sleep",
        SystemActionKind::Restart => "restart",
        SystemActionKind::Shutdown => "shutdown",
        SystemActionKind::LogOff => "logoff",
        SystemActionKind::Settings => "settings",
    }
}

fn is_safe_settings_uri(uri: &str) -> bool {
    !uri.is_empty()
        && uri.len() <= 512
        && !uri.chars().any(char::is_control)
        && (uri.starts_with("ms-settings:") || uri.starts_with("x-apple.systempreferences:"))
}

pub fn kv_store_path(storage_dir: &Path, plugin_id: &str) -> PathBuf {
    storage_dir.join(format!("{plugin_id}.kv.dat"))
}

pub fn purge_plugin_storage(storage_dir: &Path, plugin_id: &str) {
    let _ = try_purge_plugin_storage(storage_dir, plugin_id);
}

/// Removes the plugin's key-value store, reporting removal failures instead of
/// swallowing them. A missing store is treated as already purged.
pub fn try_purge_plugin_storage(storage_dir: &Path, plugin_id: &str) -> Result<(), String> {
    if !is_valid_plugin_id(plugin_id) {
        return Ok(());
    }
    let path = kv_store_path(storage_dir, plugin_id);
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("删除插件存储失败: {error}")),
    }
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

/// Validates the `Content-Type` header value for a capability HTTP request.
/// Only the two controlled values are accepted; header injection via CR/LF or
/// other control characters, empty values, and overlong values are rejected.
pub fn validate_content_type(content_type: &str) -> Result<(), String> {
    if content_type.is_empty() {
        return Err("Content-Type 不能为空".to_owned());
    }
    if content_type.len() > MAX_HTTP_CONTENT_TYPE_BYTES {
        return Err(format!(
            "Content-Type 超过上限 ({MAX_HTTP_CONTENT_TYPE_BYTES} 字节)"
        ));
    }
    if content_type.chars().any(char::is_control) {
        return Err("Content-Type 禁止包含控制字符或 CR/LF".to_owned());
    }
    if content_type != HTTP_CONTENT_TYPE_FORM && content_type != HTTP_CONTENT_TYPE_JSON {
        return Err(format!(
            "不支持的 Content-Type `{content_type}`（仅允许 {HTTP_CONTENT_TYPE_FORM} 或 {HTTP_CONTENT_TYPE_JSON}）"
        ));
    }
    Ok(())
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

    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct HttpCall {
        method: String,
        url: String,
        body: Vec<u8>,
        content_type: Option<String>,
        timeout_ms: u32,
        max_bytes: usize,
    }

    #[derive(Default)]
    struct MockHttp {
        calls: Rc<RefCell<Vec<HttpCall>>>,
        fail: Option<String>,
    }

    impl MockHttp {
        fn new() -> (Self, Rc<RefCell<Vec<HttpCall>>>) {
            let calls = Rc::new(RefCell::new(Vec::new()));
            (
                Self {
                    calls: Rc::clone(&calls),
                    fail: None,
                },
                calls,
            )
        }

        fn failing(message: &str) -> Self {
            Self {
                calls: Rc::new(RefCell::new(Vec::new())),
                fail: Some(message.to_owned()),
            }
        }
    }

    impl HttpTransport for MockHttp {
        fn send(
            &mut self,
            method: &str,
            url: &str,
            body: &[u8],
            content_type: Option<&str>,
            timeout_ms: u32,
            max_bytes: usize,
        ) -> Result<(u16, Vec<u8>), String> {
            self.calls.borrow_mut().push(HttpCall {
                method: method.to_owned(),
                url: url.to_owned(),
                body: body.to_vec(),
                content_type: content_type.map(str::to_owned),
                timeout_ms,
                max_bytes,
            });
            if let Some(message) = &self.fail {
                return Err(message.clone());
            }
            Ok((200, url.as_bytes().to_vec()))
        }
    }

    struct SleepingHttp {
        timeouts_ms: Rc<RefCell<Vec<u32>>>,
        delay: Duration,
    }

    impl SleepingHttp {
        fn new(delay: Duration) -> (Self, Rc<RefCell<Vec<u32>>>) {
            let timeouts_ms = Rc::new(RefCell::new(Vec::new()));
            (
                Self {
                    timeouts_ms: Rc::clone(&timeouts_ms),
                    delay,
                },
                timeouts_ms,
            )
        }
    }

    impl HttpTransport for SleepingHttp {
        fn send(
            &mut self,
            _method: &str,
            _url: &str,
            _body: &[u8],
            _content_type: Option<&str>,
            timeout_ms: u32,
            _max_bytes: usize,
        ) -> Result<(u16, Vec<u8>), String> {
            self.timeouts_ms.borrow_mut().push(timeout_ms);
            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }
            Ok((200, b"ok".to_vec()))
        }
    }

    struct MockActions {
        notified: usize,
        copied: Vec<String>,
        spawned: Vec<ProcessLaunchRequest>,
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
        fn spawn_process(&mut self, request: &ProcessLaunchRequest) -> Result<(), String> {
            self.spawned.push(request.clone());
            Ok(())
        }
        fn list_windows(&mut self, limit: usize) -> Result<Vec<WindowControlInfo>, String> {
            Ok(vec![WindowControlInfo {
                hwnd: 123,
                title: "Demo".into(),
                process_name: "demo.exe".into(),
                pid: 42,
            }]
            .into_iter()
            .take(limit)
            .collect())
        }
        fn control_window(
            &mut self,
            _hwnd: i64,
            _expected_title: &str,
            _action: WindowControlAction,
        ) -> Result<(), String> {
            Ok(())
        }
        fn list_processes(&mut self, limit: usize) -> Result<Vec<ProcessControlInfo>, String> {
            Ok(vec![ProcessControlInfo {
                pid: 42,
                name: "demo.exe".into(),
            }]
            .into_iter()
            .take(limit)
            .collect())
        }
        fn terminate_process(&mut self, _pid: u32, _expected_name: &str) -> Result<(), String> {
            Ok(())
        }
        fn system_action(
            &mut self,
            _action: SystemActionKind,
            _parameter: Option<&str>,
        ) -> Result<(), String> {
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
                filesystem_read: Vec::new(),
                process_spawn: Vec::new(),
                ..PluginPermissions::default()
            },
            HashMap::from([("env".into(), "prod".into())]),
            dir.clone(),
            MockHttp::default(),
            MockActions {
                notified: 0,
                copied: Vec::new(),
                spawned: Vec::new(),
            },
        );

        assert_eq!(
            broker.handle_call(HostCapabilityCall::GetSetting { key: "env".into() }),
            HostCapabilityResult::OkValue(Some("prod".into()))
        );
        assert_eq!(
            broker.handle_call(HostCapabilityCall::GetSetting {
                key: HOST_PATH_SERVICE_SETTING.into(),
            }),
            HostCapabilityResult::OkValue(Some("1".into()))
        );
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::ResolveReadPath {
                path: "~/.local/share/opencode/opencode.db".into(),
            }),
            HostCapabilityResult::Denied(_)
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::ResolveHome),
            HostCapabilityResult::Denied(_)
        ));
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
            MockHttp::default(),
            MockActions {
                notified: 0,
                copied: Vec::new(),
                spawned: Vec::new(),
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

    #[test]
    fn filesystem_reads_are_rooted_and_bounded() {
        let dir = temp_dir("files");
        let allowed = dir.join("allowed");
        let outside = dir.join("outside");
        fs::create_dir_all(&allowed).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(allowed.join("one.txt"), b"hello").unwrap();
        fs::write(
            allowed.join("large.txt"),
            vec![b'x'; MAX_FILE_READ_BYTES + 1024],
        )
        .unwrap();
        fs::write(outside.join("secret.txt"), b"secret").unwrap();
        let mut broker = CapabilityBroker::new(
            "com.test.files".into(),
            PluginPermissions {
                filesystem_read: vec![allowed.to_string_lossy().into_owned()],
                ..Default::default()
            },
            HashMap::new(),
            dir.clone(),
            MockHttp::default(),
            MockActions {
                notified: 0,
                copied: Vec::new(),
                spawned: Vec::new(),
            },
        );

        let listed = broker.handle_call(HostCapabilityCall::ListFiles {
            path: allowed.to_string_lossy().into_owned(),
            max_depth: 2,
            max_entries: 20,
        });
        assert!(matches!(listed, HostCapabilityResult::FileList(entries) if entries.len() == 2));

        let read = broker.handle_call(HostCapabilityCall::ReadFile {
            path: allowed.join("one.txt").to_string_lossy().into_owned(),
            offset: 0,
            max_bytes: 99,
        });
        assert_eq!(read, HostCapabilityResult::FileBytes(b"hello".to_vec()));

        let capped = broker.handle_call(HostCapabilityCall::ReadFile {
            path: allowed.join("large.txt").to_string_lossy().into_owned(),
            offset: 0,
            max_bytes: u32::MAX,
        });
        assert!(
            matches!(capped, HostCapabilityResult::FileBytes(bytes) if bytes.len() == MAX_FILE_READ_BYTES)
        );

        let escaped = broker.handle_call(HostCapabilityCall::ReadFile {
            path: format!("{}\\..\\outside\\secret.txt", allowed.to_string_lossy()),
            offset: 0,
            max_bytes: 99,
        });
        assert!(matches!(escaped, HostCapabilityResult::Denied(_)));

        let outside_read = broker.handle_call(HostCapabilityCall::ReadFile {
            path: outside.join("secret.txt").to_string_lossy().into_owned(),
            offset: 0,
            max_bytes: 99,
        });
        assert!(matches!(outside_read, HostCapabilityResult::Denied(_)));

        let too_deep = broker.handle_call(HostCapabilityCall::ListFiles {
            path: allowed.to_string_lossy().into_owned(),
            max_depth: MAX_FILE_LIST_DEPTH + 1,
            max_entries: 20,
        });
        assert!(matches!(too_deep, HostCapabilityResult::Failed(_)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_read_path_authorizes_exact_files_and_canonical_containment() {
        assert_eq!(HOST_PATH_SERVICE_SETTING, "pipit.host.path_service");
        let dir = temp_dir("resolve-path");
        let allowed = dir.join("allowed");
        let outside = dir.join("outside");
        fs::create_dir_all(&allowed).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let db = allowed.join("opencode.db");
        let sibling = allowed.join("opencode.db2");
        let auth = allowed.join("auth.json");
        let outside_db = outside.join("opencode.db");
        fs::write(&db, b"sqlite-fixture").unwrap();
        fs::write(&sibling, b"sibling").unwrap();
        fs::write(&auth, b"secret-auth").unwrap();
        fs::write(&outside_db, b"outside").unwrap();
        let canonical_db = fs::canonicalize(&db).unwrap();

        let mut broker = CapabilityBroker::new(
            "com.test.resolve".into(),
            PluginPermissions {
                filesystem_read: vec![db.to_string_lossy().into_owned()],
                ..Default::default()
            },
            HashMap::new(),
            dir.clone(),
            MockHttp::default(),
            MockActions {
                notified: 0,
                copied: Vec::new(),
                spawned: Vec::new(),
            },
        );
        assert_eq!(
            broker.handle_call(HostCapabilityCall::ResolveReadPath {
                path: db.to_string_lossy().into_owned(),
            }),
            HostCapabilityResult::ResolvedPath(canonical_db.to_string_lossy().into_owned())
        );
        assert_eq!(
            broker.handle_call(HostCapabilityCall::GetSetting {
                key: HOST_PATH_SERVICE_SETTING.into(),
            }),
            HostCapabilityResult::OkValue(Some("1".into()))
        );
        assert_eq!(
            broker.handle_call(HostCapabilityCall::ResolveHome),
            HostCapabilityResult::ResolvedPath(
                host_home_directory()
                    .expect("host home directory")
                    .to_string_lossy()
                    .into_owned()
            )
        );
        let escape_path = allowed
            .join("..")
            .join("outside")
            .join("opencode.db")
            .to_string_lossy()
            .into_owned();
        for denied in [
            auth.to_string_lossy().into_owned(),
            sibling.to_string_lossy().into_owned(),
            outside_db.to_string_lossy().into_owned(),
            escape_path,
            allowed.join("missing.db").to_string_lossy().into_owned(),
            "relative/opencode.db".into(),
        ] {
            assert!(
                matches!(
                    broker.handle_call(HostCapabilityCall::ResolveReadPath {
                        path: denied.clone()
                    }),
                    HostCapabilityResult::Denied(_)
                ),
                "path must be denied: {denied}"
            );
        }

        let mut dir_broker = CapabilityBroker::new(
            "com.test.resolve-dir".into(),
            PluginPermissions {
                filesystem_read: vec![allowed.to_string_lossy().into_owned()],
                ..Default::default()
            },
            HashMap::new(),
            dir.clone(),
            MockHttp::default(),
            MockActions {
                notified: 0,
                copied: Vec::new(),
                spawned: Vec::new(),
            },
        );
        assert_eq!(
            dir_broker.handle_call(HostCapabilityCall::ResolveReadPath {
                path: db.to_string_lossy().into_owned(),
            }),
            HostCapabilityResult::ResolvedPath(canonical_db.to_string_lossy().into_owned())
        );
        assert!(matches!(
            dir_broker.handle_call(HostCapabilityCall::ResolveReadPath {
                path: allowed
                    .join("..")
                    .join("outside")
                    .join("opencode.db")
                    .to_string_lossy()
                    .into_owned(),
            }),
            HostCapabilityResult::Denied(_)
        ));

        let home = host_home_directory().expect("host home directory");
        assert_eq!(expand_home("~"), Ok(home.clone()));
        assert_eq!(
            expand_home("~/.local/share/opencode/opencode.db"),
            Ok(home.join(".local/share/opencode/opencode.db"))
        );
        #[cfg(windows)]
        assert_eq!(
            expand_home("~\\.local\\share\\opencode\\opencode.db"),
            Ok(home.join(".local/share/opencode/opencode.db"))
        );
        assert!(expand_home("relative/path").is_err());
        assert!(expand_home("~/../escape").is_ok());

        let fixture_home = allowed.join("home");
        let fixture_db = fixture_home
            .join(".local")
            .join("share")
            .join("opencode")
            .join("opencode.db");
        let fixture_auth = fixture_db.with_file_name("auth.json");
        fs::create_dir_all(fixture_db.parent().unwrap()).unwrap();
        fs::write(&fixture_db, b"db").unwrap();
        fs::write(&fixture_auth, b"auth").unwrap();
        let tilde_broker = CapabilityBroker::new(
            "com.test.resolve-tilde".into(),
            PluginPermissions {
                filesystem_read: vec!["~/.local/share/opencode/opencode.db".into()],
                ..Default::default()
            },
            HashMap::new(),
            dir.clone(),
            MockHttp::default(),
            MockActions {
                notified: 0,
                copied: Vec::new(),
                spawned: Vec::new(),
            },
        );
        let canonical_fixture_db = fs::canonicalize(&fixture_db).unwrap();
        assert_eq!(
            tilde_broker
                .authorized_read_path_with_home(
                    "~/.local/share/opencode/opencode.db",
                    Some(&fixture_home),
                )
                .unwrap(),
            canonical_fixture_db
        );
        assert!(
            tilde_broker
                .authorized_read_path_with_home(
                    "~/.local/share/opencode/auth.json",
                    Some(&fixture_home),
                )
                .is_err()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn process_spawn_requires_allowlist_and_structured_arguments() {
        let dir = temp_dir("process");
        let mut broker = CapabilityBroker::new(
            "com.test.process".into(),
            PluginPermissions {
                process_spawn: vec!["codex".into()],
                ..Default::default()
            },
            HashMap::new(),
            dir.clone(),
            MockHttp::default(),
            MockActions {
                notified: 0,
                copied: Vec::new(),
                spawned: Vec::new(),
            },
        );
        let allowed = HostCapabilityCall::SpawnProcess {
            request: ProcessLaunchRequest {
                program: "Codex.exe".into(),
                args: vec!["resume".into(), "session-1".into()],
                working_directory: None,
                terminal: true,
            },
        };
        assert_eq!(broker.handle_call(allowed), HostCapabilityResult::OkUnit);

        let denied = HostCapabilityCall::SpawnProcess {
            request: ProcessLaunchRequest {
                program: "powershell".into(),
                args: vec!["-Command".into(), "whoami".into()],
                working_directory: None,
                terminal: false,
            },
        };
        assert!(matches!(
            broker.handle_call(denied),
            HostCapabilityResult::Denied(_)
        ));

        let too_many = HostCapabilityCall::SpawnProcess {
            request: ProcessLaunchRequest {
                program: "codex".into(),
                args: vec![String::new(); MAX_PROCESS_ARGS + 1],
                working_directory: None,
                terminal: false,
            },
        };
        assert!(matches!(
            broker.handle_call(too_many),
            HostCapabilityResult::Failed(_)
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_process_and_system_actions_require_fine_grained_permissions() {
        let dir = temp_dir("system-capabilities");
        let mut broker = CapabilityBroker::new(
            "com.test.system".into(),
            PluginPermissions {
                window_control: vec!["list".into(), "layout".into()],
                process_control: vec!["list".into()],
                system_actions: vec!["settings".into()],
                ..Default::default()
            },
            HashMap::new(),
            dir.clone(),
            MockHttp::default(),
            MockActions {
                notified: 0,
                copied: Vec::new(),
                spawned: Vec::new(),
            },
        );
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::ListWindows { limit: 10 }),
            HostCapabilityResult::WindowList(windows) if windows.len() == 1
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::ControlWindow {
                hwnd: 0,
                expected_title: String::new(),
                action: WindowControlAction::SnapLeft,
            }),
            HostCapabilityResult::OkUnit
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::ControlWindow {
                hwnd: 123,
                expected_title: "Demo".into(),
                action: WindowControlAction::Focus,
            }),
            HostCapabilityResult::Denied(_)
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::ListProcesses { limit: 10 }),
            HostCapabilityResult::ProcessList(processes) if processes.len() == 1
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::TerminateProcess {
                pid: 42,
                expected_name: "demo.exe".into(),
            }),
            HostCapabilityResult::Denied(_)
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::SystemAction {
                action: SystemActionKind::Settings,
                parameter: Some("ms-settings:display".into()),
            }),
            HostCapabilityResult::OkUnit
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::SystemAction {
                action: SystemActionKind::Settings,
                parameter: Some("file:///C:/secret".into()),
            }),
            HostCapabilityResult::Denied(_)
        ));
        assert!(matches!(
            broker.handle_call(HostCapabilityCall::SystemAction {
                action: SystemActionKind::Shutdown,
                parameter: None,
            }),
            HostCapabilityResult::Denied(_)
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    fn http_broker(
        name: &str,
        network: Vec<String>,
        http: MockHttp,
    ) -> CapabilityBroker<MockHttp, MockActions> {
        CapabilityBroker::new(
            "com.test.http".into(),
            PluginPermissions {
                network,
                ..Default::default()
            },
            HashMap::new(),
            temp_dir(name),
            http,
            MockActions {
                notified: 0,
                copied: Vec::new(),
                spawned: Vec::new(),
            },
        )
    }

    #[test]
    fn http_requests_forward_optional_content_type_to_transport() {
        let (http, calls) = MockHttp::new();
        let mut broker = http_broker("http-form-forward", vec!["api.example.com".into()], http);

        assert_eq!(
            broker.handle_call(HostCapabilityCall::HttpRequest {
                method: "GET".into(),
                url: "https://api.example.com/legacy".into(),
                body: b"abc".to_vec(),
            }),
            HostCapabilityResult::HttpResponse {
                status: 200,
                body: b"https://api.example.com/legacy".to_vec(),
            }
        );
        for content_type in [HTTP_CONTENT_TYPE_FORM, HTTP_CONTENT_TYPE_JSON] {
            assert_eq!(
                broker.handle_call(HostCapabilityCall::HttpRequestWithContentType {
                    method: "POST".into(),
                    url: "https://api.example.com/form".into(),
                    body: b"q=1".to_vec(),
                    content_type: content_type.into(),
                }),
                HostCapabilityResult::HttpResponse {
                    status: 200,
                    body: b"https://api.example.com/form".to_vec(),
                }
            );
        }

        let calls = calls.borrow();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0].method, "GET");
        assert_eq!(calls[0].url, "https://api.example.com/legacy");
        assert_eq!(calls[0].body, b"abc");
        assert_eq!(calls[0].content_type, None);
        assert_eq!(calls[0].timeout_ms, HTTP_TIMEOUT_MS);
        assert_eq!(calls[0].max_bytes, MAX_HTTP_RESP_BYTES);
        assert_eq!(calls[1].method, "POST");
        assert_eq!(calls[1].url, "https://api.example.com/form");
        assert_eq!(calls[1].body, b"q=1");
        assert_eq!(
            calls[1].content_type.as_deref(),
            Some(HTTP_CONTENT_TYPE_FORM)
        );
        assert_eq!(
            calls[2].content_type.as_deref(),
            Some(HTTP_CONTENT_TYPE_JSON)
        );
    }

    #[test]
    fn http_request_with_content_type_enforces_permissions_limits_and_whitelist() {
        assert_eq!(validate_content_type(HTTP_CONTENT_TYPE_FORM), Ok(()));
        assert_eq!(validate_content_type(HTTP_CONTENT_TYPE_JSON), Ok(()));
        assert!(validate_content_type("").unwrap_err().contains("不能为空"));
        assert!(
            validate_content_type(&"a".repeat(65))
                .unwrap_err()
                .contains("64")
        );
        for rejected in [
            "application/json\r\nX-Injected: 1",
            "application/json\r\n",
            "application/json\n",
            "application/json\0",
            "text/plain",
            "text/html; charset=utf-8",
            "APPLICATION/JSON",
            "application/json ",
            "application/x-www-form-urlencoded; charset=utf-8",
        ] {
            assert!(validate_content_type(rejected).is_err(), "{rejected:?}");
        }

        let (no_network_http, no_network_calls) = MockHttp::new();
        let mut no_network = http_broker("http-form-no-network", Vec::new(), no_network_http);
        assert_eq!(
            no_network.handle_call(HostCapabilityCall::HttpRequestWithContentType {
                method: "POST".into(),
                url: "https://api.example.com/api".into(),
                body: Vec::new(),
                content_type: HTTP_CONTENT_TYPE_FORM.into(),
            }),
            HostCapabilityResult::Denied("插件未声明 `network` 权限".into())
        );
        assert!(no_network_calls.borrow().is_empty());

        let (http, calls) = MockHttp::new();
        let mut broker = http_broker("http-form-limits", vec!["api.example.com".into()], http);

        let oversized = broker.handle_call(HostCapabilityCall::HttpRequestWithContentType {
            method: "POST".into(),
            url: "https://api.example.com/api".into(),
            body: vec![b'x'; MAX_HTTP_REQ_BYTES + 1],
            content_type: HTTP_CONTENT_TYPE_FORM.into(),
        });
        assert_eq!(
            oversized,
            HostCapabilityResult::Failed("请求体超过上限 (65536 字节)".into())
        );

        for denied_url in [
            "http://127.0.0.1:8080/secret",
            "https://evil.example.com/api",
        ] {
            assert!(matches!(
                broker.handle_call(HostCapabilityCall::HttpRequestWithContentType {
                    method: "POST".into(),
                    url: denied_url.into(),
                    body: Vec::new(),
                    content_type: HTTP_CONTENT_TYPE_FORM.into(),
                }),
                HostCapabilityResult::Denied(_)
            ));
        }

        for rejected in [
            String::new(),
            "a".repeat(65),
            "application/json\r\nX-Injected: 1".into(),
            "application/json\r\n".into(),
            "application/json\n".into(),
            "application/json\0".into(),
            "text/plain".into(),
            "APPLICATION/JSON".into(),
        ] {
            let result = broker.handle_call(HostCapabilityCall::HttpRequestWithContentType {
                method: "POST".into(),
                url: "https://api.example.com/api".into(),
                body: b"q=1".to_vec(),
                content_type: rejected.clone(),
            });
            assert!(
                matches!(result, HostCapabilityResult::Failed(_)),
                "content type {rejected:?} must be rejected before transport: {result:?}"
            );
        }
        assert!(
            calls.borrow().is_empty(),
            "rejected calls must not reach the HTTP transport"
        );
    }

    #[test]
    fn http_request_with_content_type_maps_transport_failures() {
        let mut broker = http_broker(
            "http-form-failure",
            vec!["api.example.com".into()],
            MockHttp::failing("连接失败"),
        );
        assert_eq!(
            broker.handle_call(HostCapabilityCall::HttpRequestWithContentType {
                method: "POST".into(),
                url: "https://api.example.com/api".into(),
                body: b"q=1".to_vec(),
                content_type: HTTP_CONTENT_TYPE_FORM.into(),
            }),
            HostCapabilityResult::Failed("连接失败".into())
        );
        assert_eq!(
            broker.handle_call(HostCapabilityCall::HttpRequest {
                method: "GET".into(),
                url: "https://api.example.com/legacy".into(),
                body: Vec::new(),
            }),
            HostCapabilityResult::Failed("连接失败".into())
        );
    }

    fn deadline_broker(
        name: &str,
        http: SleepingHttp,
    ) -> CapabilityBroker<SleepingHttp, MockActions> {
        CapabilityBroker::new(
            "com.test.deadline".into(),
            PluginPermissions {
                network: vec!["api.example.com".into()],
                ..Default::default()
            },
            HashMap::new(),
            temp_dir(name),
            http,
            MockActions {
                notified: 0,
                copied: Vec::new(),
                spawned: Vec::new(),
            },
        )
    }

    fn http_call(call_id: &str) -> HostCapabilityCall {
        HostCapabilityCall::HttpRequest {
            method: "GET".into(),
            url: format!("https://api.example.com/{call_id}"),
            body: Vec::new(),
        }
    }

    #[test]
    fn host_call_deadline_propagates_remaining_budget_and_caps_at_http_timeout() {
        let (http, timeouts_ms) = SleepingHttp::new(Duration::ZERO);
        let mut broker = deadline_broker("deadline-budget", http);

        let short_deadline = Instant::now() + Duration::from_millis(300);
        assert_eq!(
            broker.handle_call_with_deadline(http_call("short"), short_deadline),
            HostCapabilityResult::HttpResponse {
                status: 200,
                body: b"ok".to_vec(),
            }
        );
        let long_deadline = Instant::now() + Duration::from_secs(30);
        assert_eq!(
            broker.handle_call_with_deadline(http_call("long"), long_deadline),
            HostCapabilityResult::HttpResponse {
                status: 200,
                body: b"ok".to_vec(),
            }
        );
        let recorded = timeouts_ms.borrow();
        assert_eq!(recorded.len(), 2);
        assert!(
            (1..=300).contains(&recorded[0]),
            "remaining budget must bound the HTTP timeout: {}",
            recorded[0]
        );
        assert_eq!(
            recorded[1], HTTP_TIMEOUT_MS,
            "a large remaining budget must still be capped by HTTP_TIMEOUT_MS"
        );
    }

    #[test]
    fn expired_deadline_fails_host_call_without_reaching_transport() {
        let (http, timeouts_ms) = SleepingHttp::new(Duration::ZERO);
        let mut broker = deadline_broker("deadline-expired", http);
        let expired = Instant::now()
            .checked_sub(Duration::from_millis(1))
            .expect("instant supports subtracting 1ms");

        let result = broker.handle_call_with_deadline(http_call("expired"), expired);
        assert!(
            matches!(result, HostCapabilityResult::Failed(ref message) if message == HOST_CALL_TIMEOUT_MESSAGE),
            "expired deadline must yield a timeout failure: {result:?}"
        );
        assert!(
            timeouts_ms.borrow().is_empty(),
            "expired host calls must not reach the HTTP transport"
        );
        assert!(
            matches!(
                broker.handle_call_with_deadline(
                    HostCapabilityCall::HttpRequestWithContentType {
                        method: "POST".into(),
                        url: "https://api.example.com/expired".into(),
                        body: b"q=1".to_vec(),
                        content_type: HTTP_CONTENT_TYPE_JSON.into(),
                    },
                    expired,
                ),
                HostCapabilityResult::Failed(ref message) if message == HOST_CALL_TIMEOUT_MESSAGE
            ),
            "content-type HTTP calls must honor expired deadlines too"
        );
        assert!(timeouts_ms.borrow().is_empty());
    }

    #[test]
    fn host_call_that_overruns_deadline_returns_timeout_instead_of_late_response() {
        let (http, timeouts_ms) = SleepingHttp::new(Duration::from_millis(120));
        let mut broker = deadline_broker("deadline-overrun", http);
        let deadline = Instant::now() + Duration::from_millis(30);
        let started = Instant::now();

        let result = broker.handle_call_with_deadline(http_call("slow"), deadline);
        let elapsed = started.elapsed();
        assert!(
            matches!(result, HostCapabilityResult::Failed(ref message) if message == HOST_CALL_TIMEOUT_MESSAGE),
            "a transport that ignores its timeout must not return a late success: {result:?}"
        );
        assert!(
            elapsed >= Duration::from_millis(100),
            "transport delay was not exercised: {elapsed:?}"
        );
        let recorded = timeouts_ms.borrow();
        assert_eq!(recorded.len(), 1);
        assert!(
            (1..=30).contains(&recorded[0]),
            "HTTP timeout must be bounded by the remaining deadline: {}",
            recorded[0]
        );
    }
}
