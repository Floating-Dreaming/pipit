//! Official Rust Plugin SDK for Pipit.
//!
//! Zero host or runtime dependencies — compile your plugin crate to
//! `wasm32-unknown-unknown`, bundle `plugin.wasm` with `manifest.pipit`, and
//! pack with `pipit plugin pack <dir>`.

pub mod context;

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
    use super::{ActionRequest, ActionResponse, QueryItem, QueryRequest};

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

    pub fn encode_query_items(items: &[QueryItem]) -> Vec<u8> {
        let mut b = Vec::new();
        let count = items.len().min(u16::MAX as usize);
        b.extend_from_slice(&(count as u16).to_le_bytes());
        for item in &items[..count] {
            push_str(&mut b, &item.id);
            push_str(&mut b, &item.title);
            push_str(&mut b, &item.subtitle);
            push_str(&mut b, &item.icon_kind);
            push_str(&mut b, &item.action_kind);
            push_str(&mut b, &item.action_value);
            push_str(&mut b, &item.action_argument);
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

    pub fn http_request(method: &str, url: &str, body: &[u8]) -> Result<(u16, Vec<u8>), String> {
        let mut req = vec![5];
        push_str(&mut req, method);
        push_str(&mut req, url);
        push_bytes(&mut req, body);
        let data = call_raw(&req).ok_or_else(|| "host call unavailable".to_owned())?;
        let mut r = Reader::new(&data);
        match r.u8().ok_or_else(|| "truncated response".to_owned())? {
            2 => {
                let status = r.u16().ok_or_else(|| "missing status".to_owned())?;
                let resp_body = r.bytes().ok_or_else(|| "missing body".to_owned())?;
                Ok((status, resp_body))
            }
            4 | 5 => Err(r.str().unwrap_or_else(|| "http error".to_owned())),
            _ => Err("unexpected host response".to_owned()),
        }
    }

    pub fn http_get(url: &str) -> Result<(u16, Vec<u8>), String> {
        http_request("GET", url, &[])
    }

    pub fn http_post(url: &str, body: &[u8]) -> Result<(u16, Vec<u8>), String> {
        http_request("POST", url, body)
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
mod tests {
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
    fn path_service_input_guards_do_not_need_a_host() {
        assert_eq!(host::HOST_PATH_SERVICE_SETTING, "pipit.host.path_service");
        assert!(host::resolve_read_path("").is_err());
        assert!(host::resolve_read_path(&"a".repeat(1025)).is_err());
    }
}
