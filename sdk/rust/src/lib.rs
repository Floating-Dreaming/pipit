//! Official Rust Plugin SDK for Pipit.
//!
//! Zero host or runtime dependencies — compile your plugin crate to
//! `wasm32-unknown-unknown`, bundle `plugin.wasm` with `manifest.pipit`, and
//! pack with `pipit plugin pack <dir>`.

pub mod context;
pub mod detail;

pub use detail::*;

/// Maximum RPC frame size in bytes accepted by the host and the native worker.
/// The SDK has no host crate dependencies, so this value is duplicated from
/// `pipit_protocol::rpc::MAX_RPC_FRAME_BYTES`; the `plugin-host` tests assert
/// that both constants stay equal.
pub const MAX_RPC_FRAME_BYTES: usize = 512 * 1024;

/// Maximum number of items in one query result, matching the host RPC limit.
/// The host rejects larger guest results with a decode error instead of
/// truncating them.
pub const MAX_QUERY_ITEMS: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryRequest {
    pub scope_id: String,
    pub query: String,
    pub limit: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon_kind: String,
    pub action_kind: String,
    pub action_value: String,
    pub action_argument: String,
    pub secondary_actions: Vec<DynamicActionSpec>,
    pub detail: Option<DynamicDetail>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionRequest {
    pub command_id: String,
    pub argument: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ActionResponse {
    pub status: String,
    pub copy_text: Option<String>,
    pub open_url: Option<String>,
    pub notify_title: Option<String>,
    pub notify_body: Option<String>,
}

pub trait PipitPlugin {
    fn query(&mut self, _req: QueryRequest) -> Vec<QueryItem> {
        Vec::new()
    }

    fn execute(&mut self, _req: ActionRequest) -> ActionResponse {
        ActionResponse::default()
    }
}

pub mod wire {
    use super::{
        ActionRequest, ActionResponse, DetailBlock, DynamicActionSpec, DynamicDetail, NoticeTone,
        QueryItem, QueryRequest,
    };

    pub fn push_str(buf: &mut Vec<u8>, s: &str) {
        buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
    }

    pub fn push_bytes(buf: &mut Vec<u8>, b: &[u8]) {
        buf.extend_from_slice(&(b.len() as u32).to_le_bytes());
        buf.extend_from_slice(b);
    }

    pub fn push_opt_str(buf: &mut Vec<u8>, s: &Option<String>) {
        match s {
            Some(v) => {
                buf.push(1);
                push_str(buf, v);
            }
            None => buf.push(0),
        }
    }

    fn push_action_spec(buf: &mut Vec<u8>, spec: &DynamicActionSpec) {
        push_str(buf, &spec.label);
        push_str(buf, &spec.action_kind);
        push_str(buf, &spec.action_value);
        push_str(buf, &spec.action_argument);
    }

    fn notice_tone_tag(tone: NoticeTone) -> u8 {
        match tone {
            NoticeTone::Info => 1,
            NoticeTone::Warning => 2,
            NoticeTone::Error => 3,
        }
    }

    fn push_detail(buf: &mut Vec<u8>, detail: &DynamicDetail) {
        push_str(buf, &detail.title);
        push_str(buf, &detail.subtitle);
        buf.extend_from_slice(&(detail.blocks.len() as u16).to_le_bytes());
        for block in &detail.blocks {
            match block {
                DetailBlock::Heading { text } => {
                    buf.push(1);
                    push_str(buf, text);
                }
                DetailBlock::Paragraph { text } => {
                    buf.push(2);
                    push_str(buf, text);
                }
                DetailBlock::KeyValue {
                    key,
                    value,
                    copyable,
                } => {
                    buf.push(3);
                    push_str(buf, key);
                    push_str(buf, value);
                    buf.push(u8::from(*copyable));
                }
                DetailBlock::List { title, items } => {
                    buf.push(4);
                    push_opt_str(buf, title);
                    buf.extend_from_slice(&(items.len() as u16).to_le_bytes());
                    for item in items {
                        push_str(buf, item);
                    }
                }
                DetailBlock::Copyable { label, text } => {
                    buf.push(5);
                    push_str(buf, label);
                    push_str(buf, text);
                }
                DetailBlock::Notice { tone, text } => {
                    buf.push(6);
                    buf.push(notice_tone_tag(*tone));
                    push_str(buf, text);
                }
            }
        }
        buf.extend_from_slice(&(detail.actions.len() as u16).to_le_bytes());
        for action in &detail.actions {
            push_action_spec(buf, &action.spec);
            buf.push(u8::from(action.primary));
        }
    }

    pub(crate) fn push_query_item_v4(buf: &mut Vec<u8>, item: &QueryItem) {
        push_str(buf, &item.id);
        push_str(buf, &item.title);
        push_str(buf, &item.subtitle);
        push_str(buf, &item.icon_kind);
        push_str(buf, &item.action_kind);
        push_str(buf, &item.action_value);
        push_str(buf, &item.action_argument);
        buf.extend_from_slice(&(item.secondary_actions.len() as u16).to_le_bytes());
        for action in &item.secondary_actions {
            push_action_spec(buf, action);
        }
        match &item.detail {
            Some(detail) => {
                buf.push(1);
                push_detail(buf, detail);
            }
            None => buf.push(0),
        }
    }

    pub struct Reader<'a> {
        data: &'a [u8],
        pos: usize,
    }

    impl<'a> Reader<'a> {
        pub fn new(data: &'a [u8]) -> Self {
            Self { data, pos: 0 }
        }

        pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let end = self.pos.checked_add(n)?;
            let slice = self.data.get(self.pos..end)?;
            self.pos = end;
            Some(slice)
        }

        pub fn u8(&mut self) -> Option<u8> {
            Some(self.take(1)?[0])
        }

        pub fn u16(&mut self) -> Option<u16> {
            let b = self.take(2)?;
            Some(u16::from_le_bytes([b[0], b[1]]))
        }

        pub fn u32(&mut self) -> Option<u32> {
            let b = self.take(4)?;
            Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }

        pub fn u64(&mut self) -> Option<u64> {
            let b = self.take(8)?;
            Some(u64::from_le_bytes([
                b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
            ]))
        }

        pub fn bytes(&mut self) -> Option<Vec<u8>> {
            let n = self.u32()? as usize;
            Some(self.take(n)?.to_vec())
        }

        pub fn str(&mut self) -> Option<String> {
            String::from_utf8(self.bytes()?).ok()
        }

        pub fn opt_str(&mut self) -> Option<Option<String>> {
            match self.u8()? {
                0 => Some(None),
                1 => Some(Some(self.str()?)),
                _ => None,
            }
        }

        pub fn position(&self) -> usize {
            self.pos
        }
    }

    pub fn decode_query_request(bytes: &[u8]) -> Option<QueryRequest> {
        let mut r = Reader::new(bytes);
        Some(QueryRequest {
            scope_id: r.str()?,
            query: r.str()?,
            limit: r.u16()?,
        })
    }

    /// Encodes a query result in the ABI v4 guest layout: `u16 count` followed
    /// by each item's seven base strings, `u16 secondary_actions` count with
    /// four strings per action, a `u8` detail presence tag, and the detail
    /// body. Each item's layout matches an RPC v4 `QueryResult` item byte for
    /// byte; the host validates all fields and bounds.
    pub fn encode_query_items(items: &[QueryItem]) -> Vec<u8> {
        let mut b = Vec::new();
        let count = items.len().min(u16::MAX as usize);
        b.extend_from_slice(&(count as u16).to_le_bytes());
        for item in &items[..count] {
            push_query_item_v4(&mut b, item);
        }
        b
    }

    pub fn decode_action_request(bytes: &[u8]) -> Option<ActionRequest> {
        let mut r = Reader::new(bytes);
        Some(ActionRequest {
            command_id: r.str()?,
            argument: r.str()?,
        })
    }

    pub fn encode_action_response(resp: &ActionResponse) -> Vec<u8> {
        let mut b = Vec::new();
        push_str(&mut b, &resp.status);
        push_opt_str(&mut b, &resp.copy_text);
        push_opt_str(&mut b, &resp.open_url);
        push_opt_str(&mut b, &resp.notify_title);
        push_opt_str(&mut b, &resp.notify_body);
        b
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub mod native;

pub mod host {
    use super::wire::{Reader, push_bytes, push_str};

    /// Reserved setting key used to probe whether the host exposes the
    /// canonical read-path service. Old hosts return `Ok(None)` harmlessly.
    pub const HOST_PATH_SERVICE_SETTING: &str = "pipit.host.path_service";

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct FileEntry {
        pub path: String,
        pub is_directory: bool,
        pub size: u64,
        pub modified_unix_ms: u64,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct WindowInfo {
        pub hwnd: i64,
        pub title: String,
        pub process_name: String,
        pub pid: u32,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ProcessInfo {
        pub pid: u32,
        pub name: String,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum WindowAction {
        Focus,
        Minimize,
        Maximize,
        Restore,
        SnapLeft,
        SnapRight,
        SnapTopLeft,
        SnapTopRight,
        Center,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum SystemAction {
        Lock,
        RecycleBin,
        EmptyRecycleBin,
        Sleep,
        Restart,
        Shutdown,
        LogOff,
        Settings,
    }

    #[cfg(target_arch = "wasm32")]
    #[link(wasm_import_module = "pipit")]
    unsafe extern "C" {
        fn host_call(req_ptr: i32, req_len: i32) -> i64;
    }

    #[cfg(target_arch = "wasm32")]
    fn call_raw(req: &[u8]) -> Option<Vec<u8>> {
        crate::__begin_host_call();
        let packed = unsafe { host_call(req.as_ptr() as i32, req.len() as i32) };
        crate::__end_host_call();
        if packed == 0 {
            return None;
        }
        let u = packed as u64;
        let ptr = (u >> 32) as usize;
        let len = (u & 0xFFFF_FFFF) as usize;
        let slice = unsafe { core::slice::from_raw_parts(ptr as *const u8, len) };
        Some(slice.to_vec())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn call_raw(req: &[u8]) -> Option<Vec<u8>> {
        crate::native::call_host(req)
    }

    fn parse_opt_value(resp: Option<Vec<u8>>) -> Result<Option<String>, String> {
        let data = resp.ok_or_else(|| "host call unavailable".to_owned())?;
        let mut r = Reader::new(&data);
        match r.u8().ok_or_else(|| "truncated response".to_owned())? {
            1 => r.opt_str().ok_or_else(|| "invalid value".to_owned()),
            4 | 5 => Err(r.str().unwrap_or_else(|| "capability error".to_owned())),
            _ => Err("unexpected host response".to_owned()),
        }
    }

    fn parse_unit(resp: Option<Vec<u8>>) -> Result<(), String> {
        let data = resp.ok_or_else(|| "host call unavailable".to_owned())?;
        let mut r = Reader::new(&data);
        match r.u8().ok_or_else(|| "truncated response".to_owned())? {
            3 => Ok(()),
            4 | 5 => Err(r.str().unwrap_or_else(|| "capability error".to_owned())),
            _ => Err("unexpected host response".to_owned()),
        }
    }

    pub fn get_setting(key: &str) -> Result<Option<String>, String> {
        let mut req = vec![1];
        push_str(&mut req, key);
        parse_opt_value(call_raw(&req))
    }

    pub fn storage_get(key: &str) -> Result<Option<String>, String> {
        let mut req = vec![2];
        push_str(&mut req, key);
        parse_opt_value(call_raw(&req))
    }

    pub fn storage_set(key: &str, value: &str) -> Result<(), String> {
        let mut req = vec![3];
        push_str(&mut req, key);
        push_str(&mut req, value);
        parse_unit(call_raw(&req))
    }

    pub fn storage_delete(key: &str) -> Result<(), String> {
        let mut req = vec![4];
        push_str(&mut req, key);
        parse_unit(call_raw(&req))
    }

    /// Maximum accepted `Content-Type` header value length in bytes.
    pub const MAX_HTTP_CONTENT_TYPE_BYTES: usize = 64;
    /// The only two controlled `Content-Type` values the host accepts.
    pub const HTTP_CONTENT_TYPE_FORM: &str = "application/x-www-form-urlencoded";
    pub const HTTP_CONTENT_TYPE_JSON: &str = "application/json";

    fn parse_http_response(
        resp: Option<Vec<u8>>,
        error_fallback: &str,
    ) -> Result<(u16, Vec<u8>), String> {
        let data = resp.ok_or_else(|| "host call unavailable".to_owned())?;
        let mut r = Reader::new(&data);
        match r.u8().ok_or_else(|| "truncated response".to_owned())? {
            2 => {
                let status = r.u16().ok_or_else(|| "missing status".to_owned())?;
                let resp_body = r.bytes().ok_or_else(|| "missing body".to_owned())?;
                Ok((status, resp_body))
            }
            4 | 5 => Err(r.str().unwrap_or_else(|| error_fallback.to_owned())),
            _ => Err("unexpected host response".to_owned()),
        }
    }

    pub fn http_request(method: &str, url: &str, body: &[u8]) -> Result<(u16, Vec<u8>), String> {
        let mut req = vec![5];
        push_str(&mut req, method);
        push_str(&mut req, url);
        push_bytes(&mut req, body);
        parse_http_response(call_raw(&req), "http error")
    }

    fn validate_http_method(method: &str) -> Result<(), String> {
        if method.is_empty() || method.len() > 16 || method.chars().any(char::is_control) {
            return Err("invalid HTTP method".to_owned());
        }
        Ok(())
    }

    fn validate_content_type(content_type: &str) -> Result<(), String> {
        if content_type.is_empty() {
            return Err("Content-Type must not be empty".to_owned());
        }
        if content_type.len() > MAX_HTTP_CONTENT_TYPE_BYTES {
            return Err(format!(
                "Content-Type exceeds {MAX_HTTP_CONTENT_TYPE_BYTES} bytes"
            ));
        }
        if content_type.chars().any(char::is_control) {
            return Err("Content-Type must not contain control characters or CR/LF".to_owned());
        }
        if content_type != HTTP_CONTENT_TYPE_FORM && content_type != HTTP_CONTENT_TYPE_JSON {
            return Err(format!(
                "unsupported Content-Type: only {HTTP_CONTENT_TYPE_FORM} and {HTTP_CONTENT_TYPE_JSON} are allowed"
            ));
        }
        Ok(())
    }

    pub(crate) fn encode_http_request_with_content_type(
        method: &str,
        url: &str,
        body: &[u8],
        content_type: &str,
    ) -> Vec<u8> {
        let mut req = vec![18];
        push_str(&mut req, method);
        push_str(&mut req, url);
        push_bytes(&mut req, body);
        push_str(&mut req, content_type);
        req
    }

    /// Sends an HTTP request with a controlled `Content-Type` header. The
    /// content type must be exactly [`HTTP_CONTENT_TYPE_FORM`] or
    /// [`HTTP_CONTENT_TYPE_JSON`]; invalid values fail before any host call.
    pub fn http_request_with_content_type(
        method: &str,
        url: &str,
        body: &[u8],
        content_type: &str,
    ) -> Result<(u16, Vec<u8>), String> {
        validate_http_method(method)?;
        validate_content_type(content_type)?;
        let req = encode_http_request_with_content_type(method, url, body, content_type);
        parse_http_response(call_raw(&req), "http error")
    }

    pub fn http_get(url: &str) -> Result<(u16, Vec<u8>), String> {
        http_request("GET", url, &[])
    }

    pub fn http_post(url: &str, body: &[u8]) -> Result<(u16, Vec<u8>), String> {
        http_request("POST", url, body)
    }

    /// Sends a POST with `Content-Type: application/x-www-form-urlencoded`.
    pub fn http_post_form(url: &str, body: &str) -> Result<(u16, Vec<u8>), String> {
        http_request_with_content_type("POST", url, body.as_bytes(), HTTP_CONTENT_TYPE_FORM)
    }

    pub fn notify(title: &str, body: &str) -> Result<(), String> {
        let mut req = vec![6];
        push_str(&mut req, title);
        push_str(&mut req, body);
        parse_unit(call_raw(&req))
    }

    pub fn copy_text(text: &str) -> Result<(), String> {
        let mut req = vec![7];
        push_str(&mut req, text);
        parse_unit(call_raw(&req))
    }

    pub fn list_files(
        path: &str,
        max_depth: u8,
        max_entries: u16,
    ) -> Result<Vec<FileEntry>, String> {
        let mut req = vec![8];
        push_str(&mut req, path);
        req.push(max_depth);
        req.extend_from_slice(&max_entries.to_le_bytes());
        let data = call_raw(&req).ok_or_else(|| "host call unavailable".to_owned())?;
        let mut reader = Reader::new(&data);
        match reader.u8().ok_or_else(|| "truncated response".to_owned())? {
            6 => {
                let count = usize::from(
                    reader
                        .u16()
                        .ok_or_else(|| "missing file count".to_owned())?,
                );
                if count > 1000 {
                    return Err("host returned too many file entries".to_owned());
                }
                let mut entries = Vec::with_capacity(count);
                for _ in 0..count {
                    let path = reader
                        .str()
                        .ok_or_else(|| "invalid file entry path".to_owned())?;
                    let is_directory = match reader.u8() {
                        Some(0) => false,
                        Some(1) => true,
                        _ => return Err("invalid file entry kind".to_owned()),
                    };
                    let size = reader
                        .u64()
                        .ok_or_else(|| "missing file entry size".to_owned())?;
                    let modified_unix_ms = reader
                        .u64()
                        .ok_or_else(|| "missing file entry timestamp".to_owned())?;
                    entries.push(FileEntry {
                        path,
                        is_directory,
                        size,
                        modified_unix_ms,
                    });
                }
                Ok(entries)
            }
            4 | 5 => Err(reader
                .str()
                .unwrap_or_else(|| "file listing failed".to_owned())),
            _ => Err("unexpected host response".to_owned()),
        }
    }

    pub fn read_file(path: &str, offset: u64, max_bytes: u32) -> Result<Vec<u8>, String> {
        let mut req = vec![9];
        push_str(&mut req, path);
        req.extend_from_slice(&offset.to_le_bytes());
        req.extend_from_slice(&max_bytes.to_le_bytes());
        let data = call_raw(&req).ok_or_else(|| "host call unavailable".to_owned())?;
        let mut reader = Reader::new(&data);
        match reader.u8().ok_or_else(|| "truncated response".to_owned())? {
            7 => reader
                .bytes()
                .ok_or_else(|| "invalid file bytes response".to_owned()),
            4 | 5 => Err(reader
                .str()
                .unwrap_or_else(|| "file read failed".to_owned())),
            _ => Err("unexpected host response".to_owned()),
        }
    }

    /// Returns true only when the host advertises the canonical read-path
    /// service. Older hosts answer the reserved probe key with `Ok(None)`.
    pub fn path_service_available() -> bool {
        matches!(
            get_setting(HOST_PATH_SERVICE_SETTING),
            Ok(Some(version)) if version == "1"
        )
    }

    /// Resolves a path already covered by this plugin's `filesystem_read`
    /// permission into a canonical host path.
    pub fn resolve_read_path(path: &str) -> Result<String, String> {
        if path.is_empty() || path.len() > 1024 {
            return Err("invalid read path".to_owned());
        }
        if !path_service_available() {
            return Err("host path service unavailable".to_owned());
        }
        let mut req = vec![16];
        push_str(&mut req, path);
        parse_resolved_path(call_raw(&req).ok_or_else(|| "host call unavailable".to_owned())?)
    }

    /// Returns the host's canonical home directory for `$USER_HOME$` and `~/`
    /// project paths. Older hosts return an error before the unknown call is
    /// sent, so callers can fall back to their previous local behavior.
    pub fn resolve_home_path() -> Result<String, String> {
        if !path_service_available() {
            return Err("host path service unavailable".to_owned());
        }
        parse_resolved_path(call_raw(&[17]).ok_or_else(|| "host call unavailable".to_owned())?)
    }

    fn parse_resolved_path(data: Vec<u8>) -> Result<String, String> {
        let mut reader = Reader::new(&data);
        match reader.u8().ok_or_else(|| "truncated response".to_owned())? {
            10 => reader
                .str()
                .ok_or_else(|| "invalid resolved path response".to_owned()),
            4 | 5 => Err(reader
                .str()
                .unwrap_or_else(|| "path resolution failed".to_owned())),
            _ => Err("unexpected host response".to_owned()),
        }
    }

    pub fn spawn_process(
        program: &str,
        args: &[String],
        working_directory: Option<&str>,
        terminal: bool,
    ) -> Result<(), String> {
        if args.len() > 32 {
            return Err("too many process arguments".to_owned());
        }
        let mut req = vec![10];
        push_str(&mut req, program);
        req.push(args.len() as u8);
        for arg in args {
            push_str(&mut req, arg);
        }
        match working_directory {
            Some(path) => {
                req.push(1);
                push_str(&mut req, path);
            }
            None => req.push(0),
        }
        req.push(u8::from(terminal));
        parse_unit(call_raw(&req))
    }

    pub fn list_windows(limit: u16) -> Result<Vec<WindowInfo>, String> {
        let mut req = vec![11];
        req.extend_from_slice(&limit.to_le_bytes());
        let data = call_raw(&req).ok_or_else(|| "host call unavailable".to_owned())?;
        let mut reader = Reader::new(&data);
        match reader.u8().ok_or_else(|| "truncated response".to_owned())? {
            8 => {
                let count = usize::from(
                    reader
                        .u16()
                        .ok_or_else(|| "missing window count".to_owned())?,
                );
                if count > 500 {
                    return Err("host returned too many windows".to_owned());
                }
                let mut windows = Vec::with_capacity(count);
                for _ in 0..count {
                    windows.push(WindowInfo {
                        hwnd: reader
                            .u64()
                            .ok_or_else(|| "invalid window handle".to_owned())?
                            as i64,
                        title: reader
                            .str()
                            .ok_or_else(|| "invalid window title".to_owned())?,
                        process_name: reader
                            .str()
                            .ok_or_else(|| "invalid window process".to_owned())?,
                        pid: reader
                            .u32()
                            .ok_or_else(|| "invalid window pid".to_owned())?,
                    });
                }
                Ok(windows)
            }
            4 | 5 => Err(reader
                .str()
                .unwrap_or_else(|| "window listing failed".to_owned())),
            _ => Err("unexpected host response".to_owned()),
        }
    }

    pub fn control_window(
        hwnd: i64,
        expected_title: &str,
        action: WindowAction,
    ) -> Result<(), String> {
        let mut req = vec![12];
        req.extend_from_slice(&(hwnd as u64).to_le_bytes());
        push_str(&mut req, expected_title);
        req.push(match action {
            WindowAction::Focus => 1,
            WindowAction::Minimize => 2,
            WindowAction::Maximize => 3,
            WindowAction::Restore => 4,
            WindowAction::SnapLeft => 5,
            WindowAction::SnapRight => 6,
            WindowAction::SnapTopLeft => 7,
            WindowAction::SnapTopRight => 8,
            WindowAction::Center => 9,
        });
        parse_unit(call_raw(&req))
    }

    pub fn list_processes(limit: u16) -> Result<Vec<ProcessInfo>, String> {
        let mut req = vec![13];
        req.extend_from_slice(&limit.to_le_bytes());
        let data = call_raw(&req).ok_or_else(|| "host call unavailable".to_owned())?;
        let mut reader = Reader::new(&data);
        match reader.u8().ok_or_else(|| "truncated response".to_owned())? {
            9 => {
                let count = usize::from(
                    reader
                        .u16()
                        .ok_or_else(|| "missing process count".to_owned())?,
                );
                if count > 2000 {
                    return Err("host returned too many processes".to_owned());
                }
                let mut processes = Vec::with_capacity(count);
                for _ in 0..count {
                    processes.push(ProcessInfo {
                        pid: reader
                            .u32()
                            .ok_or_else(|| "invalid process pid".to_owned())?,
                        name: reader
                            .str()
                            .ok_or_else(|| "invalid process name".to_owned())?,
                    });
                }
                Ok(processes)
            }
            4 | 5 => Err(reader
                .str()
                .unwrap_or_else(|| "process listing failed".to_owned())),
            _ => Err("unexpected host response".to_owned()),
        }
    }

    pub fn terminate_process(pid: u32, expected_name: &str) -> Result<(), String> {
        let mut req = vec![14];
        req.extend_from_slice(&pid.to_le_bytes());
        push_str(&mut req, expected_name);
        parse_unit(call_raw(&req))
    }

    pub fn system_action(action: SystemAction, parameter: Option<&str>) -> Result<(), String> {
        let mut req = vec![15];
        req.push(match action {
            SystemAction::Lock => 1,
            SystemAction::RecycleBin => 2,
            SystemAction::EmptyRecycleBin => 3,
            SystemAction::Sleep => 4,
            SystemAction::Restart => 5,
            SystemAction::Shutdown => 6,
            SystemAction::LogOff => 7,
            SystemAction::Settings => 8,
        });
        match parameter {
            Some(value) => {
                req.push(1);
                push_str(&mut req, value);
            }
            None => req.push(0),
        }
        parse_unit(call_raw(&req))
    }
}

/// Upper bound for one guest-side call buffer (the main input/output buffer
/// or the per-host-call scratch buffer). Exceeding it fails the allocation
/// with `-1` instead of growing without bound.
const MAX_CALL_BUFFER_BYTES: usize = 2 * 1024 * 1024;

::std::thread_local! {
    /// Reused guest buffer for host-to-guest inputs and guest-to-host outputs.
    /// Reset at the start of every `pipit_query`/`pipit_execute` call so memory
    /// is reused across calls instead of leaking.
    static CALL_BUFFER: ::std::cell::RefCell<::std::vec::Vec<u8>> =
        const { ::std::cell::RefCell::new(::std::vec::Vec::new()) };
}

#[cfg(target_arch = "wasm32")]
::std::thread_local! {
    /// True while a plugin is waiting inside `pipit.host_call`, during which
    /// the host allocates the capability result through `pipit_alloc`.
    static HOST_CALL_ACTIVE: ::core::cell::Cell<bool> =
        const { ::core::cell::Cell::new(false) };
    /// Reused scratch buffer for host-call results; cleared before each call so
    /// large results do not accumulate within one invocation.
    static HOST_CALL_BUFFER: ::std::cell::RefCell<::std::vec::Vec<u8>> =
        const { ::std::cell::RefCell::new(::std::vec::Vec::new()) };
}

fn buffer_append(
    buffer: &'static ::std::thread::LocalKey<::std::cell::RefCell<::std::vec::Vec<u8>>>,
    len: usize,
) -> Option<usize> {
    if len == 0 || len > MAX_CALL_BUFFER_BYTES {
        return None;
    }
    buffer.with(|cell| {
        let mut buf = cell.try_borrow_mut().ok()?;
        let start = buf.len();
        let end = start.checked_add(len)?;
        if end > MAX_CALL_BUFFER_BYTES {
            return None;
        }
        buf.try_reserve(len).ok()?;
        buf.resize(end, 0);
        Some(start)
    })
}

fn buffer_pointer(
    buffer: &'static ::std::thread::LocalKey<::std::cell::RefCell<::std::vec::Vec<u8>>>,
    start: usize,
) -> i32 {
    #[cfg(target_arch = "wasm32")]
    {
        buffer.with(|cell| match cell.try_borrow() {
            Ok(buf) if start <= buf.len() => buf.as_ptr().wrapping_add(start) as i32,
            _ => -1,
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Native unit tests address the thread-local buffer by offset because
        // the host ABI pointer is 32-bit only on the WASM target.
        let _ = buffer;
        start as i32
    }
}

fn pack_ptr_len(ptr: i32, len: usize) -> i64 {
    ((((ptr as u32) as u64) << 32) | (len as u32) as u64) as i64
}

#[doc(hidden)]
pub fn __reset_call_buffer() {
    CALL_BUFFER.with(|cell| {
        if let Ok(mut buf) = cell.try_borrow_mut() {
            buf.clear();
        }
    });
}

#[doc(hidden)]
pub fn __alloc_bytes(len: usize) -> i32 {
    #[cfg(target_arch = "wasm32")]
    if HOST_CALL_ACTIVE.with(|active| active.get()) {
        return match buffer_append(&HOST_CALL_BUFFER, len) {
            Some(start) => buffer_pointer(&HOST_CALL_BUFFER, start),
            None => -1,
        };
    }
    match buffer_append(&CALL_BUFFER, len) {
        Some(start) => buffer_pointer(&CALL_BUFFER, start),
        None => -1,
    }
}

#[doc(hidden)]
pub fn __store_output_bytes(bytes: &[u8]) -> i64 {
    if bytes.is_empty() {
        return 0;
    }
    #[cfg(target_arch = "wasm32")]
    {
        let ptr = __alloc_bytes(bytes.len());
        if ptr < 0 {
            return -1;
        }
        // SAFETY: `ptr` is a fresh linear-memory allocation of `bytes.len()`
        // bytes that is not aliased until the host reads the result.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        }
        pack_ptr_len(ptr, bytes.len())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(start) = buffer_append(&CALL_BUFFER, bytes.len()) else {
            return -1;
        };
        CALL_BUFFER.with(|cell| {
            let Ok(mut buf) = cell.try_borrow_mut() else {
                return -1;
            };
            buf[start..start + bytes.len()].copy_from_slice(bytes);
            pack_ptr_len(start as i32, bytes.len())
        })
    }
}

fn with_input_bytes<R>(ptr: i32, len: i32, f: impl FnOnce(&[u8]) -> R) -> R {
    #[cfg(target_arch = "wasm32")]
    let valid = ptr > 0 && len > 0;
    #[cfg(not(target_arch = "wasm32"))]
    let valid = ptr >= 0 && len > 0;
    if !valid {
        return f(&[]);
    }
    let len = len as usize;
    #[cfg(target_arch = "wasm32")]
    {
        // SAFETY: the host wrote `len` bytes at the linear-memory address
        // returned by `pipit_alloc` before invoking the export.
        let slice = unsafe { core::slice::from_raw_parts(ptr as *const u8, len) };
        f(slice)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let start = ptr as usize;
        CALL_BUFFER.with(|cell| match cell.try_borrow() {
            Ok(buf) => match buf.get(start..start.saturating_add(len)) {
                Some(slice) => f(slice),
                None => f(&[]),
            },
            Err(_) => f(&[]),
        })
    }
}

#[doc(hidden)]
pub fn __decode_query_input(ptr: i32, len: i32) -> Option<QueryRequest> {
    with_input_bytes(ptr, len, wire::decode_query_request)
}

#[doc(hidden)]
pub fn __decode_execute_input(ptr: i32, len: i32) -> Option<ActionRequest> {
    with_input_bytes(ptr, len, wire::decode_action_request)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn __begin_host_call() {
    HOST_CALL_BUFFER.with(|cell| {
        if let Ok(mut buf) = cell.try_borrow_mut() {
            buf.clear();
        }
    });
    HOST_CALL_ACTIVE.with(|active| active.set(true));
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn __end_host_call() {
    HOST_CALL_ACTIVE.with(|active| active.set(false));
}

#[cfg(test)]
pub(crate) fn test_call_buffer_capacity() -> usize {
    CALL_BUFFER.with(|cell| cell.try_borrow().map(|buf| buf.capacity()).unwrap_or(0))
}

#[macro_export]
macro_rules! export_plugin {
    ($plugin_ty:ty) => {
        #[doc(hidden)]
        mod __pipit_plugin_state {
            #[allow(unused_imports)]
            use super::*;

            ::std::thread_local! {
                pub(super) static PLUGIN_INSTANCE:
                    ::core::cell::RefCell<::core::option::Option<$plugin_ty>> =
                    const { ::core::cell::RefCell::new(::core::option::Option::None) };
            }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn pipit_abi_version() -> i32 {
            4
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn pipit_alloc(len: i32) -> i32 {
            if len <= 0 {
                return 0;
            }
            $crate::__alloc_bytes(len as usize)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn pipit_query(ptr: i32, len: i32) -> i64 {
            let req = $crate::__decode_query_input(ptr, len);
            $crate::__reset_call_buffer();
            let Some(req) = req else {
                return 0;
            };
            let out = __pipit_plugin_state::PLUGIN_INSTANCE.with(|slot| {
                let mut slot = slot.borrow_mut();
                let plugin =
                    slot.get_or_insert_with(|| <$plugin_ty as ::core::default::Default>::default());
                let items = $crate::PipitPlugin::query(plugin, req);
                $crate::wire::encode_query_items(&items)
            });
            $crate::__store_output_bytes(&out)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn pipit_execute(ptr: i32, len: i32) -> i64 {
            let req = $crate::__decode_execute_input(ptr, len);
            $crate::__reset_call_buffer();
            let Some(req) = req else {
                return 0;
            };
            let out = __pipit_plugin_state::PLUGIN_INSTANCE.with(|slot| {
                let mut slot = slot.borrow_mut();
                let plugin =
                    slot.get_or_insert_with(|| <$plugin_ty as ::core::default::Default>::default());
                let resp = $crate::PipitPlugin::execute(plugin, req);
                $crate::wire::encode_action_response(&resp)
            });
            $crate::__store_output_bytes(&out)
        }
    };
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Shared fixed fixture: the raw ABI v4 / RPC v4 `QueryResult` item section
    /// (starting at the `u16` item count) for [`sample_v4_item`]. The single
    /// source of truth lives in the protocol crate and is asserted in the
    /// protocol, SDK, and plugin-host tests.
    pub(crate) const V4_SAMPLE_PAYLOAD: &[u8] =
        include_bytes!("../../../crates/protocol/test-data/v4_query_items.bin");

    pub(crate) fn sample_v4_item() -> QueryItem {
        QueryItem {
            id: "i1".into(),
            title: "T".into(),
            subtitle: "S".into(),
            icon_kind: "code".into(),
            action_kind: "copy_text".into(),
            action_value: "v".into(),
            action_argument: String::new(),
            secondary_actions: vec![DynamicActionSpec {
                label: "A".into(),
                action_kind: "notify".into(),
                action_value: "n".into(),
                action_argument: String::new(),
            }],
            detail: Some(DynamicDetail {
                title: "D".into(),
                subtitle: String::new(),
                blocks: vec![
                    DetailBlock::Heading { text: "H".into() },
                    DetailBlock::Paragraph { text: "P".into() },
                    DetailBlock::KeyValue {
                        key: "k".into(),
                        value: "v".into(),
                        copyable: true,
                    },
                    DetailBlock::List {
                        title: Some("L".into()),
                        items: vec!["a".into(), "b".into()],
                    },
                    DetailBlock::Copyable {
                        label: "C".into(),
                        text: "T".into(),
                    },
                    DetailBlock::Notice {
                        tone: NoticeTone::Warning,
                        text: "W".into(),
                    },
                ],
                actions: vec![DynamicDetailAction {
                    spec: DynamicActionSpec {
                        label: "Go".into(),
                        action_kind: "copy_text".into(),
                        action_value: "x".into(),
                        action_argument: String::new(),
                    },
                    primary: true,
                }],
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{V4_SAMPLE_PAYLOAD, sample_v4_item};
    use super::*;

    #[test]
    fn wire_codec_round_trips_requests_and_responses() {
        let mut qbuf = Vec::new();
        wire::push_str(&mut qbuf, "scope");
        wire::push_str(&mut qbuf, "hello");
        qbuf.extend_from_slice(&5u16.to_le_bytes());
        let q = wire::decode_query_request(&qbuf).expect("decode query");
        assert_eq!(q.scope_id, "scope");
        assert_eq!(q.query, "hello");
        assert_eq!(q.limit, 5);

        let encoded_items = wire::encode_query_items(&[QueryItem {
            id: "1".into(),
            title: "Title".into(),
            subtitle: "Sub".into(),
            icon_kind: "code".into(),
            action_kind: "copy_text".into(),
            action_value: "val".into(),
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
        }]);
        assert!(encoded_items.len() > 2);

        let mut ebuf = Vec::new();
        wire::push_str(&mut ebuf, "ping");
        wire::push_str(&mut ebuf, "arg");
        let e = wire::decode_action_request(&ebuf).expect("decode execute");
        assert_eq!(e.command_id, "ping");
        assert_eq!(e.argument, "arg");
    }

    #[test]
    fn v4_wire_encoding_matches_shared_fixture_byte_for_byte() {
        let encoded = wire::encode_query_items(&[sample_v4_item()]);
        assert_eq!(encoded, V4_SAMPLE_PAYLOAD);
    }

    #[test]
    fn v4_wire_encoding_encodes_empty_dynamic_fields() {
        let item = QueryItem {
            id: "x".into(),
            title: "y".into(),
            subtitle: String::new(),
            icon_kind: "code".into(),
            action_kind: "copy_text".into(),
            action_value: "z".into(),
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
        };
        let mut expected = Vec::new();
        wire::push_str(&mut expected, "x");
        wire::push_str(&mut expected, "y");
        wire::push_str(&mut expected, "");
        wire::push_str(&mut expected, "code");
        wire::push_str(&mut expected, "copy_text");
        wire::push_str(&mut expected, "z");
        wire::push_str(&mut expected, "");
        let mut payload = 1u16.to_le_bytes().to_vec();
        payload.extend_from_slice(&expected);
        payload.extend_from_slice(&0u16.to_le_bytes());
        payload.push(0);
        assert_eq!(wire::encode_query_items(&[item]), payload);
    }

    /// Shared fixed tag 18 guest request fixture. The same byte sequence is
    /// asserted in the `plugin-host` decoder tests; both include the protocol
    /// test-data file.
    const HTTP_FORM_REQUEST_FIXTURE: &[u8] =
        include_bytes!("../../../crates/protocol/test-data/http_form_request.bin");

    #[test]
    fn http_request_with_content_type_encodes_tag_18_layout() {
        let encoded = host::encode_http_request_with_content_type(
            "POST",
            "https://openapi.youdao.com/api",
            b"q=hi",
            host::HTTP_CONTENT_TYPE_FORM,
        );
        assert_eq!(encoded, HTTP_FORM_REQUEST_FIXTURE);
    }

    #[test]
    fn http_request_with_content_type_rejects_invalid_input_before_host_call() {
        let bad_content_types = vec![
            String::new(),
            "text/plain".into(),
            "APPLICATION/JSON".into(),
            "application/json\r\nX-Injected: 1".into(),
            "application/json\r\n".into(),
            "application/json\n".into(),
            "application/json\r".into(),
            "application/json\0".into(),
            "application/json ".into(),
            "application/x-www-form-urlencoded; charset=utf-8".into(),
            "a".repeat(host::MAX_HTTP_CONTENT_TYPE_BYTES + 1),
        ];
        for content_type in &bad_content_types {
            let error = host::http_request_with_content_type(
                "POST",
                "https://openapi.youdao.com/api",
                b"q=1",
                content_type,
            )
            .expect_err("invalid content type must be rejected");
            assert!(
                error.contains("Content-Type"),
                "content type {content_type:?} must fail SDK prevalidation: {error}"
            );
        }
        for method in [String::new(), "POST\n".into(), "P".repeat(17)] {
            let error = host::http_request_with_content_type(
                &method,
                "https://openapi.youdao.com/api",
                b"q=1",
                host::HTTP_CONTENT_TYPE_FORM,
            )
            .expect_err("invalid method must be rejected");
            assert!(
                error.contains("HTTP method"),
                "method {method:?} must fail SDK prevalidation: {error}"
            );
        }
    }

    #[test]
    fn path_service_input_guards_do_not_need_a_host() {
        assert_eq!(host::HOST_PATH_SERVICE_SETTING, "pipit.host.path_service");
        assert!(host::resolve_read_path("").is_err());
        assert!(host::resolve_read_path(&"a".repeat(1025)).is_err());
    }

    mod test_probe {
        #[derive(Default)]
        pub struct TestPlugin {
            calls: u32,
        }

        impl crate::PipitPlugin for TestPlugin {
            fn query(&mut self, req: crate::QueryRequest) -> Vec<crate::QueryItem> {
                self.calls += 1;
                if req.query == "memory" {
                    return vec![crate::QueryItem {
                        id: "big".into(),
                        title: "T".into(),
                        subtitle: String::new(),
                        icon_kind: "code".into(),
                        action_kind: "copy_text".into(),
                        action_value: "x".repeat(16 * 1024),
                        action_argument: String::new(),
                        secondary_actions: Vec::new(),
                        detail: None,
                    }];
                }
                vec![crate::QueryItem {
                    id: format!("call-{}", self.calls),
                    title: format!("{}|{}", req.scope_id, req.query),
                    subtitle: String::new(),
                    icon_kind: "code".into(),
                    action_kind: "copy_text".into(),
                    action_value: req.query.clone(),
                    action_argument: self.calls.to_string(),
                    secondary_actions: Vec::new(),
                    detail: None,
                }]
            }

            fn execute(&mut self, req: crate::ActionRequest) -> crate::ActionResponse {
                self.calls += 1;
                crate::ActionResponse {
                    status: format!("{}:{}", req.command_id, self.calls),
                    copy_text: Some(req.argument),
                    ..crate::ActionResponse::default()
                }
            }
        }

        crate::export_plugin!(TestPlugin);
    }

    #[test]
    fn export_plugin_macro_exports_abi_version_4() {
        assert_eq!(test_probe::pipit_abi_version(), 4);
    }

    fn query_request_bytes(scope: &str, query: &str, limit: u16) -> Vec<u8> {
        let mut bytes = Vec::new();
        wire::push_str(&mut bytes, scope);
        wire::push_str(&mut bytes, query);
        bytes.extend_from_slice(&limit.to_le_bytes());
        bytes
    }

    fn execute_request_bytes(command_id: &str, argument: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        wire::push_str(&mut bytes, command_id);
        wire::push_str(&mut bytes, argument);
        bytes
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn call_export(
        alloc: extern "C" fn(i32) -> i32,
        export: extern "C" fn(i32, i32) -> i64,
        input: &[u8],
    ) -> Vec<u8> {
        let ptr = alloc(input.len() as i32);
        assert!(ptr >= 0, "pipit_alloc failed");
        super::CALL_BUFFER.with(|cell| {
            let mut buf = cell.borrow_mut();
            let offset = ptr as usize;
            buf[offset..offset + input.len()].copy_from_slice(input);
        });
        let packed = export(ptr, input.len() as i32);
        assert_ne!(packed, 0, "export must return a non-empty packed result");
        let bits = packed as u64;
        let offset = (bits >> 32) as u32 as usize;
        let len = bits as u32 as usize;
        super::CALL_BUFFER.with(|cell| {
            let buf = cell.borrow();
            buf[offset..offset + len].to_vec()
        })
    }

    fn parse_first_query_item(bytes: &[u8]) -> [String; 7] {
        let mut reader = wire::Reader::new(bytes);
        assert_eq!(reader.u16(), Some(1));
        [
            reader.str().expect("id"),
            reader.str().expect("title"),
            reader.str().expect("subtitle"),
            reader.str().expect("icon_kind"),
            reader.str().expect("action_kind"),
            reader.str().expect("action_value"),
            reader.str().expect("action_argument"),
        ]
    }

    fn parse_action_response(bytes: &[u8]) -> ActionResponse {
        let mut reader = wire::Reader::new(bytes);
        ActionResponse {
            status: reader.str().expect("status"),
            copy_text: reader.opt_str().expect("copy_text"),
            open_url: reader.opt_str().expect("open_url"),
            notify_title: reader.opt_str().expect("notify_title"),
            notify_body: reader.opt_str().expect("notify_body"),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn export_plugin_keeps_plugin_state_across_query_and_execute() {
        let first = call_export(
            test_probe::pipit_alloc,
            test_probe::pipit_query,
            &query_request_bytes("scope", "alpha", 5),
        );
        let item = parse_first_query_item(&first);
        assert_eq!(item[0], "call-1");
        assert_eq!(item[1], "scope|alpha");
        assert_eq!(item[5], "alpha");
        assert_eq!(item[6], "1");

        let second = call_export(
            test_probe::pipit_alloc,
            test_probe::pipit_query,
            &query_request_bytes("scope", "beta", 5),
        );
        let item = parse_first_query_item(&second);
        assert_eq!(item[0], "call-2");
        assert_eq!(item[1], "scope|beta");
        assert_eq!(item[6], "2");

        let executed = call_export(
            test_probe::pipit_alloc,
            test_probe::pipit_execute,
            &execute_request_bytes("cmd", "arg"),
        );
        let response = parse_action_response(&executed);
        assert_eq!(response.status, "cmd:3");
        assert_eq!(response.copy_text.as_deref(), Some("arg"));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn export_plugin_reuses_call_buffer_memory_across_many_calls() {
        let input = query_request_bytes("scope", "memory", 5);
        let mut expected = Vec::new();
        for _ in 0..8 {
            expected = call_export(test_probe::pipit_alloc, test_probe::pipit_query, &input);
        }
        let item = parse_first_query_item(&expected);
        assert_eq!(item[0], "big");
        assert_eq!(item[5].len(), 16 * 1024);

        let baseline = crate::test_call_buffer_capacity();
        assert!(
            baseline >= expected.len(),
            "buffer capacity {baseline} must cover the {}-byte output",
            expected.len()
        );
        assert!(
            baseline <= 128 * 1024,
            "buffer capacity {baseline} must stay bounded"
        );

        for _ in 0..500 {
            let out = call_export(test_probe::pipit_alloc, test_probe::pipit_query, &input);
            assert_eq!(out.len(), expected.len());
        }
        let after = crate::test_call_buffer_capacity();
        assert_eq!(
            after, baseline,
            "call buffer capacity must not grow across repeated calls"
        );
    }
}
