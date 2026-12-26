//! Official Rust Plugin SDK for Pipit.
//!
//! Zero host or runtime dependencies — compile your plugin crate to
//! `wasm32-unknown-unknown`, bundle `plugin.wasm` with `manifest.pipit`, and
//! pack with `pipit plugin pack <dir>`.

pub mod context;
pub mod detail;

pub use detail::*;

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
        let packed = unsafe { host_call(req.as_ptr() as i32, req.len() as i32) };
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

#[doc(hidden)]
pub fn __leak_bytes(mut bytes: Vec<u8>) -> i64 {
    if bytes.is_empty() {
        return 0;
    }
    let ptr = bytes.as_mut_ptr() as u32;
    let len = bytes.len() as u32;
    core::mem::forget(bytes);
    (((ptr as u64) << 32) | (len as u64)) as i64
}

#[macro_export]
macro_rules! export_plugin {
    ($plugin_ty:ty) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn pipit_abi_version() -> i32 {
            4
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn pipit_alloc(len: i32) -> i32 {
            if len <= 0 {
                return 0;
            }
            let mut buf = Vec::<u8>::with_capacity(len as usize);
            let ptr = buf.as_mut_ptr();
            core::mem::forget(buf);
            ptr as i32
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn pipit_query(ptr: i32, len: i32) -> i64 {
            let bytes = if ptr > 0 && len > 0 {
                unsafe { core::slice::from_raw_parts(ptr as *const u8, len as usize) }
            } else {
                &[]
            };
            let Some(req) = $crate::wire::decode_query_request(bytes) else {
                return 0;
            };
            let mut plugin: $plugin_ty = Default::default();
            let items = $crate::PipitPlugin::query(&mut plugin, req);
            let out = $crate::wire::encode_query_items(&items);
            $crate::__leak_bytes(out)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn pipit_execute(ptr: i32, len: i32) -> i64 {
            let bytes = if ptr > 0 && len > 0 {
                unsafe { core::slice::from_raw_parts(ptr as *const u8, len as usize) }
            } else {
                &[]
            };
            let Some(req) = $crate::wire::decode_action_request(bytes) else {
                return 0;
            };
            let mut plugin: $plugin_ty = Default::default();
            let resp = $crate::PipitPlugin::execute(&mut plugin, req);
            let out = $crate::wire::encode_action_response(&resp);
            $crate::__leak_bytes(out)
        }
    };
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Shared fixed fixture: the raw ABI v4 / RPC v4 `QueryResult` item section
    /// (starting at the `u16` item count) for [`sample_v4_item`]. The same
    /// byte sequence is asserted in the protocol/plugin-host tests.
    pub(crate) const V4_SAMPLE_PAYLOAD: &[u8] = &[
        0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x69, 0x31, 0x01, 0x00, 0x00, 0x00, 0x54, 0x01, 0x00,
        0x00, 0x00, 0x53, 0x04, 0x00, 0x00, 0x00, 0x63, 0x6f, 0x64, 0x65, 0x09, 0x00, 0x00, 0x00,
        0x63, 0x6f, 0x70, 0x79, 0x5f, 0x74, 0x65, 0x78, 0x74, 0x01, 0x00, 0x00, 0x00, 0x76, 0x00,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x41, 0x06, 0x00, 0x00, 0x00, 0x6e,
        0x6f, 0x74, 0x69, 0x66, 0x79, 0x01, 0x00, 0x00, 0x00, 0x6e, 0x00, 0x00, 0x00, 0x00, 0x01,
        0x01, 0x00, 0x00, 0x00, 0x44, 0x00, 0x00, 0x00, 0x00, 0x06, 0x00, 0x01, 0x01, 0x00, 0x00,
        0x00, 0x48, 0x02, 0x01, 0x00, 0x00, 0x00, 0x50, 0x03, 0x01, 0x00, 0x00, 0x00, 0x6b, 0x01,
        0x00, 0x00, 0x00, 0x76, 0x01, 0x04, 0x01, 0x01, 0x00, 0x00, 0x00, 0x4c, 0x02, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x61, 0x01, 0x00, 0x00, 0x00, 0x62, 0x05, 0x01, 0x00, 0x00, 0x00, 0x43,
        0x01, 0x00, 0x00, 0x00, 0x54, 0x06, 0x02, 0x01, 0x00, 0x00, 0x00, 0x57, 0x01, 0x00, 0x02,
        0x00, 0x00, 0x00, 0x47, 0x6f, 0x09, 0x00, 0x00, 0x00, 0x63, 0x6f, 0x70, 0x79, 0x5f, 0x74,
        0x65, 0x78, 0x74, 0x01, 0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0x00, 0x01,
    ];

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
    /// asserted in the `plugin-host` decoder tests.
    const HTTP_FORM_REQUEST_FIXTURE: &[u8] = &[
        0x12, 0x04, 0x00, 0x00, 0x00, 0x50, 0x4f, 0x53, 0x54, 0x1e, 0x00, 0x00, 0x00, 0x68, 0x74,
        0x74, 0x70, 0x73, 0x3a, 0x2f, 0x2f, 0x6f, 0x70, 0x65, 0x6e, 0x61, 0x70, 0x69, 0x2e, 0x79,
        0x6f, 0x75, 0x64, 0x61, 0x6f, 0x2e, 0x63, 0x6f, 0x6d, 0x2f, 0x61, 0x70, 0x69, 0x04, 0x00,
        0x00, 0x00, 0x71, 0x3d, 0x68, 0x69, 0x21, 0x00, 0x00, 0x00, 0x61, 0x70, 0x70, 0x6c, 0x69,
        0x63, 0x61, 0x74, 0x69, 0x6f, 0x6e, 0x2f, 0x78, 0x2d, 0x77, 0x77, 0x77, 0x2d, 0x66, 0x6f,
        0x72, 0x6d, 0x2d, 0x75, 0x72, 0x6c, 0x65, 0x6e, 0x63, 0x6f, 0x64, 0x65, 0x64,
    ];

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

    #[test]
    fn export_plugin_macro_exports_abi_version_4() {
        mod export_probe {
            #[derive(Default)]
            pub struct AbiProbe;

            impl crate::PipitPlugin for AbiProbe {}

            crate::export_plugin!(AbiProbe);
        }
        assert_eq!(export_probe::pipit_abi_version(), 4);
    }
}
