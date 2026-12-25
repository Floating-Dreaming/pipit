//! Versioned binary RPC protocol between the Pipit host (`plugin-supervisor`)
//! and the isolated out-of-process WASM worker (`workers/plugin-host`).
//!
//! Zero external dependencies; every frame is length-prefixed (u32 LE) and
//! bounded by `MAX_RPC_FRAME_BYTES` (or `MAX_INIT_FRAME_BYTES` for `Init`
//! carrying a validated WASM binary up to 1 MiB).

use std::io::{self, Read, Write};

use crate::plugin::{MAX_FILESYSTEM_READ_ROOTS, PluginPermissions};

pub const RPC_PROTOCOL_VERSION: u16 = 3;
pub const MAX_RPC_FRAME_BYTES: usize = 512 * 1024;
pub const MAX_INIT_FRAME_BYTES: usize = 2 * 1024 * 1024;
const MAX_LIST_ITEMS: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicPluginItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon_kind: String,
    pub action_kind: String,
    pub action_value: String,
    pub action_argument: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntryInfo {
    pub path: String,
    pub is_directory: bool,
    pub size: u64,
    pub modified_unix_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessLaunchRequest {
    pub program: String,
    pub args: Vec<String>,
    pub working_directory: Option<String>,
    pub terminal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowControlInfo {
    pub hwnd: i64,
    pub title: String,
    pub process_name: String,
    pub pid: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessControlInfo {
    pub pid: u32,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowControlAction {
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
pub enum SystemActionKind {
    Lock,
    RecycleBin,
    EmptyRecycleBin,
    Sleep,
    Restart,
    Shutdown,
    LogOff,
    Settings,
}

fn window_action_tag(action: WindowControlAction) -> u8 {
    match action {
        WindowControlAction::Focus => 1,
        WindowControlAction::Minimize => 2,
        WindowControlAction::Maximize => 3,
        WindowControlAction::Restore => 4,
        WindowControlAction::SnapLeft => 5,
        WindowControlAction::SnapRight => 6,
        WindowControlAction::SnapTopLeft => 7,
        WindowControlAction::SnapTopRight => 8,
        WindowControlAction::Center => 9,
    }
}

fn window_action_from_tag(tag: u8) -> Option<WindowControlAction> {
    Some(match tag {
        1 => WindowControlAction::Focus,
        2 => WindowControlAction::Minimize,
        3 => WindowControlAction::Maximize,
        4 => WindowControlAction::Restore,
        5 => WindowControlAction::SnapLeft,
        6 => WindowControlAction::SnapRight,
        7 => WindowControlAction::SnapTopLeft,
        8 => WindowControlAction::SnapTopRight,
        9 => WindowControlAction::Center,
        _ => return None,
    })
}

fn system_action_tag(action: SystemActionKind) -> u8 {
    match action {
        SystemActionKind::Lock => 1,
        SystemActionKind::RecycleBin => 2,
        SystemActionKind::EmptyRecycleBin => 3,
        SystemActionKind::Sleep => 4,
        SystemActionKind::Restart => 5,
        SystemActionKind::Shutdown => 6,
        SystemActionKind::LogOff => 7,
        SystemActionKind::Settings => 8,
    }
}

fn system_action_from_tag(tag: u8) -> Option<SystemActionKind> {
    Some(match tag {
        1 => SystemActionKind::Lock,
        2 => SystemActionKind::RecycleBin,
        3 => SystemActionKind::EmptyRecycleBin,
        4 => SystemActionKind::Sleep,
        5 => SystemActionKind::Restart,
        6 => SystemActionKind::Shutdown,
        7 => SystemActionKind::LogOff,
        8 => SystemActionKind::Settings,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct DynamicActionOutcome {
    pub status: String,
    pub copy_text: Option<String>,
    pub open_url: Option<String>,
    pub notify_title: Option<String>,
    pub notify_body: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostCapabilityCall {
    GetSetting {
        key: String,
    },
    StorageGet {
        key: String,
    },
    StorageSet {
        key: String,
        value: String,
    },
    StorageDelete {
        key: String,
    },
    HttpRequest {
        method: String,
        url: String,
        body: Vec<u8>,
    },
    Notify {
        title: String,
        body: String,
    },
    CopyText {
        text: String,
    },
    ListFiles {
        path: String,
        max_depth: u8,
        max_entries: u16,
    },
    ReadFile {
        path: String,
        offset: u64,
        max_bytes: u32,
    },
    SpawnProcess {
        request: ProcessLaunchRequest,
    },
    ListWindows {
        limit: u16,
    },
    ControlWindow {
        hwnd: i64,
        expected_title: String,
        action: WindowControlAction,
    },
    ListProcesses {
        limit: u16,
    },
    TerminateProcess {
        pid: u32,
        expected_name: String,
    },
    SystemAction {
        action: SystemActionKind,
        parameter: Option<String>,
    },
    ResolveReadPath {
        path: String,
    },
    ResolveHome,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostCapabilityResult {
    OkValue(Option<String>),
    HttpResponse { status: u16, body: Vec<u8> },
    FileList(Vec<FileEntryInfo>),
    FileBytes(Vec<u8>),
    ResolvedPath(String),
    WindowList(Vec<WindowControlInfo>),
    ProcessList(Vec<ProcessControlInfo>),
    OkUnit,
    Denied(String),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerRequest {
    Init {
        plugin_id: String,
        wasm_bytes: Vec<u8>,
        permissions: PluginPermissions,
        settings: Vec<(String, String)>,
    },
    InitNative {
        plugin_id: String,
        permissions: PluginPermissions,
        settings: Vec<(String, String)>,
    },
    Query {
        generation: u64,
        scope_id: String,
        query: String,
        limit: u16,
    },
    Execute {
        generation: u64,
        command_id: String,
        argument: String,
    },
    HostResult {
        call_id: u64,
        result: HostCapabilityResult,
    },
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerResponse {
    Ready,
    QueryResult {
        generation: u64,
        items: Vec<DynamicPluginItem>,
    },
    ExecuteResult {
        generation: u64,
        outcome: DynamicActionOutcome,
    },
    HostCall {
        call_id: u64,
        call: HostCapabilityCall,
    },
    Error {
        generation: u64,
        code: String,
        message: String,
    },
}

pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> io::Result<()> {
    if payload.len() > MAX_INIT_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "RPC frame exceeds maximum allowed size",
        ));
    }
    let len = payload.len() as u32;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(payload)?;
    writer.flush()
}

pub fn read_frame<R: Read>(reader: &mut R, max_bytes: usize) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(err),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("RPC frame length {len} outside 1..={max_bytes}"),
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(Some(buf))
}

struct Encoder {
    buf: Vec<u8>,
}

impl Encoder {
    fn new() -> Self {
        let mut buf = Vec::with_capacity(64);
        buf.extend_from_slice(&RPC_PROTOCOL_VERSION.to_le_bytes());
        Self { buf }
    }

    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    fn bool(&mut self, v: bool) {
        self.buf.push(u8::from(v));
    }

    fn permissions(&mut self, permissions: &PluginPermissions) {
        self.u16(permissions.network.len() as u16);
        for domain in &permissions.network {
            self.str(domain);
        }
        self.bool(permissions.storage);
        self.bool(permissions.secrets);
        self.bool(permissions.clipboard_write);
        self.bool(permissions.open);
        self.bool(permissions.notify);
        self.u16(permissions.filesystem_read.len() as u16);
        for path in &permissions.filesystem_read {
            self.str(path);
        }
        self.u16(permissions.process_spawn.len() as u16);
        for program in &permissions.process_spawn {
            self.str(program);
        }
        for values in [
            &permissions.window_control,
            &permissions.process_control,
            &permissions.system_actions,
        ] {
            self.u16(values.len() as u16);
            for value in values {
                self.str(value);
            }
        }
    }

    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn bytes(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(&(b.len() as u32).to_le_bytes());
        self.buf.extend_from_slice(b);
    }

    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }

    fn opt_str(&mut self, s: &Option<String>) {
        match s {
            Some(v) => {
                self.u8(1);
                self.str(v);
            }
            None => self.u8(0),
        }
    }
}

struct Decoder<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    fn new(data: &'a [u8]) -> Result<Self, String> {
        let mut dec = Self { data, pos: 0 };
        let version = dec.u16()?;
        if version != RPC_PROTOCOL_VERSION {
            return Err(format!(
                "RPC protocol version mismatch: expected {RPC_PROTOCOL_VERSION}, got {version}"
            ));
        }
        Ok(dec)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| "truncated RPC frame".to_owned())?;
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, String> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(format!("invalid RPC bool tag: {other}")),
        }
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn bytes(&mut self, max_len: usize) -> Result<Vec<u8>, String> {
        let len = self.u32()? as usize;
        if len > max_len {
            return Err(format!("RPC byte field {len} exceeds {max_len}"));
        }
        Ok(self.take(len)?.to_vec())
    }

    fn str(&mut self, max_len: usize) -> Result<String, String> {
        let b = self.bytes(max_len)?;
        String::from_utf8(b).map_err(|_| "RPC string is not valid UTF-8".to_owned())
    }

    fn opt_str(&mut self, max_len: usize) -> Result<Option<String>, String> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.str(max_len)?)),
            other => Err(format!("invalid RPC option tag: {other}")),
        }
    }

    fn permissions(&mut self) -> Result<PluginPermissions, String> {
        let net_len = usize::from(self.u16()?);
        if net_len > 64 {
            return Err("too many network domains in permissions".to_owned());
        }
        let mut network = Vec::with_capacity(net_len);
        for _ in 0..net_len {
            network.push(self.str(256)?);
        }
        let storage = self.bool()?;
        let secrets = self.bool()?;
        let clipboard_write = self.bool()?;
        let open = self.bool()?;
        let notify = self.bool()?;
        let filesystem_count = usize::from(self.u16()?);
        if filesystem_count > MAX_FILESYSTEM_READ_ROOTS {
            return Err("too many filesystem roots in permissions".to_owned());
        }
        let mut filesystem_read = Vec::with_capacity(filesystem_count);
        for _ in 0..filesystem_count {
            filesystem_read.push(self.str(1024)?);
        }
        let process_count = usize::from(self.u16()?);
        if process_count > 32 {
            return Err("too many process programs in permissions".to_owned());
        }
        let mut process_spawn = Vec::with_capacity(process_count);
        for _ in 0..process_count {
            process_spawn.push(self.str(128)?);
        }
        let window_control = self.string_list(8, 32)?;
        let process_control = self.string_list(8, 32)?;
        let system_actions = self.string_list(16, 32)?;
        Ok(PluginPermissions {
            network,
            storage,
            secrets,
            clipboard_write,
            open,
            notify,
            filesystem_read,
            process_spawn,
            window_control,
            process_control,
            system_actions,
        })
    }

    fn string_list(&mut self, max_count: usize, max_bytes: usize) -> Result<Vec<String>, String> {
        let count = usize::from(self.u16()?);
        if count > max_count {
            return Err(format!(
                "permission list has {count} values, maximum is {max_count}"
            ));
        }
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(self.str(max_bytes)?);
        }
        Ok(values)
    }

    fn finish(self) -> Result<(), String> {
        if self.pos != self.data.len() {
            return Err(format!(
                "trailing bytes in RPC frame ({} remaining)",
                self.data.len() - self.pos
            ));
        }
        Ok(())
    }
}

impl WorkerRequest {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Encoder::new();
        match self {
            Self::Init {
                plugin_id,
                wasm_bytes,
                permissions,
                settings,
            } => {
                e.u8(1);
                e.str(plugin_id);
                e.bytes(wasm_bytes);
                e.permissions(permissions);
                e.u16(settings.len() as u16);
                for (k, v) in settings {
                    e.str(k);
                    e.str(v);
                }
            }
            Self::InitNative {
                plugin_id,
                permissions,
                settings,
            } => {
                e.u8(6);
                e.str(plugin_id);
                e.permissions(permissions);
                e.u16(settings.len() as u16);
                for (k, v) in settings {
                    e.str(k);
                    e.str(v);
                }
            }
            Self::Query {
                generation,
                scope_id,
                query,
                limit,
            } => {
                e.u8(2);
                e.u64(*generation);
                e.str(scope_id);
                e.str(query);
                e.u16(*limit);
            }
            Self::Execute {
                generation,
                command_id,
                argument,
            } => {
                e.u8(3);
                e.u64(*generation);
                e.str(command_id);
                e.str(argument);
            }
            Self::HostResult { call_id, result } => {
                e.u8(4);
                e.u64(*call_id);
                match result {
                    HostCapabilityResult::OkValue(val) => {
                        e.u8(1);
                        e.opt_str(val);
                    }
                    HostCapabilityResult::HttpResponse { status, body } => {
                        e.u8(2);
                        e.u16(*status);
                        e.bytes(body);
                    }
                    HostCapabilityResult::FileList(entries) => {
                        e.u8(6);
                        e.u16(entries.len().min(1000) as u16);
                        for entry in entries.iter().take(1000) {
                            e.str(&entry.path);
                            e.bool(entry.is_directory);
                            e.u64(entry.size);
                            e.u64(entry.modified_unix_ms);
                        }
                    }
                    HostCapabilityResult::FileBytes(bytes) => {
                        e.u8(7);
                        e.bytes(bytes);
                    }
                    HostCapabilityResult::ResolvedPath(path) => {
                        e.u8(10);
                        e.str(path);
                    }
                    HostCapabilityResult::WindowList(windows) => {
                        e.u8(8);
                        e.u16(windows.len().min(500) as u16);
                        for window in windows.iter().take(500) {
                            e.u64(window.hwnd as u64);
                            e.str(&window.title);
                            e.str(&window.process_name);
                            e.u32(window.pid);
                        }
                    }
                    HostCapabilityResult::ProcessList(processes) => {
                        e.u8(9);
                        e.u16(processes.len().min(2000) as u16);
                        for process in processes.iter().take(2000) {
                            e.u32(process.pid);
                            e.str(&process.name);
                        }
                    }
                    HostCapabilityResult::OkUnit => {
                        e.u8(3);
                    }
                    HostCapabilityResult::Denied(msg) => {
                        e.u8(4);
                        e.str(msg);
                    }
                    HostCapabilityResult::Failed(msg) => {
                        e.u8(5);
                        e.str(msg);
                    }
                }
            }
            Self::Shutdown => {
                e.u8(5);
            }
        }
        e.buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut d = Decoder::new(bytes)?;
        let msg = match d.u8()? {
            1 => {
                let plugin_id = d.str(128)?;
                let wasm_bytes = d.bytes(crate::archive::MAX_WASM_BYTES)?;
                let permissions = d.permissions()?;
                let settings_len = usize::from(d.u16()?);
                if settings_len > 64 {
                    return Err("too many settings in Init".to_owned());
                }
                let mut settings = Vec::with_capacity(settings_len);
                for _ in 0..settings_len {
                    settings.push((d.str(64)?, d.str(4096)?));
                }
                Self::Init {
                    plugin_id,
                    wasm_bytes,
                    permissions,
                    settings,
                }
            }
            6 => {
                let plugin_id = d.str(128)?;
                let permissions = d.permissions()?;
                let settings_len = usize::from(d.u16()?);
                if settings_len > 64 {
                    return Err("too many settings in InitNative".to_owned());
                }
                let mut settings = Vec::with_capacity(settings_len);
                for _ in 0..settings_len {
                    settings.push((d.str(64)?, d.str(4096)?));
                }
                Self::InitNative {
                    plugin_id,
                    permissions,
                    settings,
                }
            }
            2 => Self::Query {
                generation: d.u64()?,
                scope_id: d.str(64)?,
                query: d.str(1024)?,
                limit: d.u16()?,
            },
            3 => Self::Execute {
                generation: d.u64()?,
                command_id: d.str(128)?,
                argument: d.str(8192)?,
            },
            4 => {
                let call_id = d.u64()?;
                let result = match d.u8()? {
                    1 => HostCapabilityResult::OkValue(d.opt_str(16 * 1024)?),
                    2 => HostCapabilityResult::HttpResponse {
                        status: d.u16()?,
                        body: d.bytes(256 * 1024)?,
                    },
                    6 => {
                        let count = usize::from(d.u16()?);
                        if count > 1000 {
                            return Err(format!("FileList entries {count} exceeds 1000"));
                        }
                        let mut entries = Vec::with_capacity(count);
                        for _ in 0..count {
                            entries.push(FileEntryInfo {
                                path: d.str(1024)?,
                                is_directory: d.bool()?,
                                size: d.u64()?,
                                modified_unix_ms: d.u64()?,
                            });
                        }
                        HostCapabilityResult::FileList(entries)
                    }
                    7 => HostCapabilityResult::FileBytes(d.bytes(256 * 1024)?),
                    10 => HostCapabilityResult::ResolvedPath(d.str(1024)?),
                    8 => {
                        let count = usize::from(d.u16()?);
                        if count > 500 {
                            return Err(format!("window list {count} exceeds 500"));
                        }
                        let mut windows = Vec::with_capacity(count);
                        for _ in 0..count {
                            windows.push(WindowControlInfo {
                                hwnd: d.u64()? as i64,
                                title: d.str(2048)?,
                                process_name: d.str(256)?,
                                pid: d.u32()?,
                            });
                        }
                        HostCapabilityResult::WindowList(windows)
                    }
                    9 => {
                        let count = usize::from(d.u16()?);
                        if count > 2000 {
                            return Err(format!("process list {count} exceeds 2000"));
                        }
                        let mut processes = Vec::with_capacity(count);
                        for _ in 0..count {
                            processes.push(ProcessControlInfo {
                                pid: d.u32()?,
                                name: d.str(256)?,
                            });
                        }
                        HostCapabilityResult::ProcessList(processes)
                    }
                    3 => HostCapabilityResult::OkUnit,
                    4 => HostCapabilityResult::Denied(d.str(1024)?),
                    5 => HostCapabilityResult::Failed(d.str(1024)?),
                    other => return Err(format!("unknown HostCapabilityResult tag: {other}")),
                };
                Self::HostResult { call_id, result }
            }
            5 => Self::Shutdown,
            other => return Err(format!("unknown WorkerRequest tag: {other}")),
        };
        d.finish()?;
        Ok(msg)
    }
}

impl WorkerResponse {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Encoder::new();
        match self {
            Self::Ready => e.u8(1),
            Self::QueryResult { generation, items } => {
                e.u8(2);
                e.u64(*generation);
                let count = items.len().min(MAX_LIST_ITEMS);
                e.u16(count as u16);
                for item in &items[..count] {
                    e.str(&item.id);
                    e.str(&item.title);
                    e.str(&item.subtitle);
                    e.str(&item.icon_kind);
                    e.str(&item.action_kind);
                    e.str(&item.action_value);
                    e.str(&item.action_argument);
                }
            }
            Self::ExecuteResult {
                generation,
                outcome,
            } => {
                e.u8(3);
                e.u64(*generation);
                e.str(&outcome.status);
                e.opt_str(&outcome.copy_text);
                e.opt_str(&outcome.open_url);
                e.opt_str(&outcome.notify_title);
                e.opt_str(&outcome.notify_body);
            }
            Self::HostCall { call_id, call } => {
                e.u8(4);
                e.u64(*call_id);
                match call {
                    HostCapabilityCall::GetSetting { key } => {
                        e.u8(1);
                        e.str(key);
                    }
                    HostCapabilityCall::StorageGet { key } => {
                        e.u8(2);
                        e.str(key);
                    }
                    HostCapabilityCall::StorageSet { key, value } => {
                        e.u8(3);
                        e.str(key);
                        e.str(value);
                    }
                    HostCapabilityCall::StorageDelete { key } => {
                        e.u8(4);
                        e.str(key);
                    }
                    HostCapabilityCall::HttpRequest { method, url, body } => {
                        e.u8(5);
                        e.str(method);
                        e.str(url);
                        e.bytes(body);
                    }
                    HostCapabilityCall::Notify { title, body } => {
                        e.u8(6);
                        e.str(title);
                        e.str(body);
                    }
                    HostCapabilityCall::CopyText { text } => {
                        e.u8(7);
                        e.str(text);
                    }
                    HostCapabilityCall::ListFiles {
                        path,
                        max_depth,
                        max_entries,
                    } => {
                        e.u8(8);
                        e.str(path);
                        e.u8(*max_depth);
                        e.u16(*max_entries);
                    }
                    HostCapabilityCall::ReadFile {
                        path,
                        offset,
                        max_bytes,
                    } => {
                        e.u8(9);
                        e.str(path);
                        e.u64(*offset);
                        e.u32(*max_bytes);
                    }
                    HostCapabilityCall::SpawnProcess { request } => {
                        e.u8(10);
                        e.str(&request.program);
                        let count = request.args.len().min(32);
                        e.u8(count as u8);
                        for arg in request.args.iter().take(count) {
                            e.str(arg);
                        }
                        e.opt_str(&request.working_directory);
                        e.bool(request.terminal);
                    }
                    HostCapabilityCall::ListWindows { limit } => {
                        e.u8(11);
                        e.u16(*limit);
                    }
                    HostCapabilityCall::ControlWindow {
                        hwnd,
                        expected_title,
                        action,
                    } => {
                        e.u8(12);
                        e.u64(*hwnd as u64);
                        e.str(expected_title);
                        e.u8(window_action_tag(*action));
                    }
                    HostCapabilityCall::ListProcesses { limit } => {
                        e.u8(13);
                        e.u16(*limit);
                    }
                    HostCapabilityCall::TerminateProcess { pid, expected_name } => {
                        e.u8(14);
                        e.u32(*pid);
                        e.str(expected_name);
                    }
                    HostCapabilityCall::SystemAction { action, parameter } => {
                        e.u8(15);
                        e.u8(system_action_tag(*action));
                        e.opt_str(parameter);
                    }
                    HostCapabilityCall::ResolveReadPath { path } => {
                        e.u8(16);
                        e.str(path);
                    }
                    HostCapabilityCall::ResolveHome => {
                        e.u8(17);
                    }
                }
            }
            Self::Error {
                generation,
                code,
                message,
            } => {
                e.u8(5);
                e.u64(*generation);
                e.str(code);
                e.str(message);
            }
        }
        e.buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut d = Decoder::new(bytes)?;
        let msg = match d.u8()? {
            1 => Self::Ready,
            2 => {
                let generation = d.u64()?;
                let count = usize::from(d.u16()?);
                if count > MAX_LIST_ITEMS {
                    return Err(format!(
                        "QueryResult items {count} exceeds {MAX_LIST_ITEMS}"
                    ));
                }
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(DynamicPluginItem {
                        id: d.str(128)?,
                        title: d.str(256)?,
                        subtitle: d.str(512)?,
                        icon_kind: d.str(64)?,
                        action_kind: d.str(32)?,
                        action_value: d.str(64 * 1024)?,
                        action_argument: d.str(8192)?,
                    });
                }
                Self::QueryResult { generation, items }
            }
            3 => Self::ExecuteResult {
                generation: d.u64()?,
                outcome: DynamicActionOutcome {
                    status: d.str(512)?,
                    copy_text: d.opt_str(64 * 1024)?,
                    open_url: d.opt_str(4096)?,
                    notify_title: d.opt_str(256)?,
                    notify_body: d.opt_str(1024)?,
                },
            },
            4 => {
                let call_id = d.u64()?;
                let call = match d.u8()? {
                    1 => HostCapabilityCall::GetSetting { key: d.str(64)? },
                    2 => HostCapabilityCall::StorageGet { key: d.str(128)? },
                    3 => HostCapabilityCall::StorageSet {
                        key: d.str(128)?,
                        value: d.str(8192)?,
                    },
                    4 => HostCapabilityCall::StorageDelete { key: d.str(128)? },
                    5 => HostCapabilityCall::HttpRequest {
                        method: d.str(16)?,
                        url: d.str(2048)?,
                        body: d.bytes(64 * 1024)?,
                    },
                    6 => HostCapabilityCall::Notify {
                        title: d.str(256)?,
                        body: d.str(1024)?,
                    },
                    7 => HostCapabilityCall::CopyText {
                        text: d.str(64 * 1024)?,
                    },
                    8 => HostCapabilityCall::ListFiles {
                        path: d.str(1024)?,
                        max_depth: d.u8()?,
                        max_entries: d.u16()?,
                    },
                    9 => HostCapabilityCall::ReadFile {
                        path: d.str(1024)?,
                        offset: d.u64()?,
                        max_bytes: d.u32()?,
                    },
                    10 => {
                        let program = d.str(128)?;
                        let count = usize::from(d.u8()?);
                        if count > 32 {
                            return Err(format!("process args {count} exceeds 32"));
                        }
                        let mut args = Vec::with_capacity(count);
                        for _ in 0..count {
                            args.push(d.str(2048)?);
                        }
                        HostCapabilityCall::SpawnProcess {
                            request: ProcessLaunchRequest {
                                program,
                                args,
                                working_directory: d.opt_str(1024)?,
                                terminal: d.bool()?,
                            },
                        }
                    }
                    11 => HostCapabilityCall::ListWindows { limit: d.u16()? },
                    12 => {
                        let hwnd = d.u64()? as i64;
                        let expected_title = d.str(2048)?;
                        let tag = d.u8()?;
                        let action = window_action_from_tag(tag)
                            .ok_or_else(|| format!("unknown window action tag {tag}"))?;
                        HostCapabilityCall::ControlWindow {
                            hwnd,
                            expected_title,
                            action,
                        }
                    }
                    13 => HostCapabilityCall::ListProcesses { limit: d.u16()? },
                    14 => HostCapabilityCall::TerminateProcess {
                        pid: d.u32()?,
                        expected_name: d.str(256)?,
                    },
                    15 => {
                        let tag = d.u8()?;
                        let action = system_action_from_tag(tag)
                            .ok_or_else(|| format!("unknown system action tag {tag}"))?;
                        HostCapabilityCall::SystemAction {
                            action,
                            parameter: d.opt_str(1024)?,
                        }
                    }
                    16 => HostCapabilityCall::ResolveReadPath { path: d.str(1024)? },
                    17 => HostCapabilityCall::ResolveHome,
                    other => return Err(format!("unknown HostCapabilityCall tag: {other}")),
                };
                Self::HostCall { call_id, call }
            }
            5 => Self::Error {
                generation: d.u64()?,
                code: d.str(64)?,
                message: d.str(1024)?,
            },
            other => return Err(format!("unknown WorkerResponse tag: {other}")),
        };
        d.finish()?;
        Ok(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_worker_requests_and_responses() {
        let reqs = vec![
            WorkerRequest::Init {
                plugin_id: "com.example.wasm".into(),
                wasm_bytes: b"\0asm\x01\0\0\0".to_vec(),
                permissions: PluginPermissions {
                    network: vec!["api.github.com".into()],
                    storage: true,
                    secrets: false,
                    clipboard_write: true,
                    open: true,
                    notify: true,
                    filesystem_read: vec!["~/.codex/sessions".into()],
                    process_spawn: vec!["codex".into()],
                    window_control: vec![],
                    process_control: vec![],
                    system_actions: vec![],
                },
                settings: vec![("env".into(), "prod".into())],
            },
            WorkerRequest::Query {
                generation: 42,
                scope_id: "gh".into(),
                query: "rust".into(),
                limit: 10,
            },
            WorkerRequest::Execute {
                generation: 43,
                command_id: "hello".into(),
                argument: "world".into(),
            },
            WorkerRequest::HostResult {
                call_id: 7,
                result: HostCapabilityResult::HttpResponse {
                    status: 200,
                    body: b"ok".to_vec(),
                },
            },
            WorkerRequest::Shutdown,
            WorkerRequest::InitNative {
                plugin_id: "com.pipit.native".into(),
                permissions: PluginPermissions {
                    network: vec![],
                    storage: false,
                    secrets: false,
                    clipboard_write: false,
                    open: false,
                    notify: false,
                    filesystem_read: vec!["~/.codex/sessions".into()],
                    process_spawn: vec!["codex".into()],
                    window_control: vec![],
                    process_control: vec![],
                    system_actions: vec![],
                },
                settings: vec![("open_mode".into(), "terminal".into())],
            },
            WorkerRequest::HostResult {
                call_id: 8,
                result: HostCapabilityResult::FileList(vec![FileEntryInfo {
                    path: "C:\\sessions\\one.jsonl".into(),
                    is_directory: false,
                    size: 42,
                    modified_unix_ms: 1_700_000_000_000,
                }]),
            },
            WorkerRequest::HostResult {
                call_id: 9,
                result: HostCapabilityResult::FileBytes(b"hello".to_vec()),
            },
            WorkerRequest::HostResult {
                call_id: 12,
                result: HostCapabilityResult::ResolvedPath(
                    "C:\\Users\\fixture\\.local\\share\\opencode\\opencode.db".into(),
                ),
            },
            WorkerRequest::HostResult {
                call_id: 10,
                result: HostCapabilityResult::WindowList(vec![WindowControlInfo {
                    hwnd: 123,
                    title: "Editor".into(),
                    process_name: "code.exe".into(),
                    pid: 42,
                }]),
            },
            WorkerRequest::HostResult {
                call_id: 11,
                result: HostCapabilityResult::ProcessList(vec![ProcessControlInfo {
                    pid: 42,
                    name: "code.exe".into(),
                }]),
            },
        ];
        for req in reqs {
            let encoded = req.encode();
            let decoded = WorkerRequest::decode(&encoded).expect("decode request");
            assert_eq!(decoded, req);
        }

        let resps = vec![
            WorkerResponse::Ready,
            WorkerResponse::QueryResult {
                generation: 42,
                items: vec![DynamicPluginItem {
                    id: "item-1".into(),
                    title: "Result".into(),
                    subtitle: "Sub".into(),
                    icon_kind: "code".into(),
                    action_kind: "copy_text".into(),
                    action_value: "hello".into(),
                    action_argument: String::new(),
                }],
            },
            WorkerResponse::ExecuteResult {
                generation: 43,
                outcome: DynamicActionOutcome {
                    status: "done".into(),
                    copy_text: Some("copied".into()),
                    open_url: None,
                    notify_title: Some("Title".into()),
                    notify_body: Some("Body".into()),
                },
            },
            WorkerResponse::HostCall {
                call_id: 7,
                call: HostCapabilityCall::HttpRequest {
                    method: "GET".into(),
                    url: "https://api.github.com/zen".into(),
                    body: Vec::new(),
                },
            },
            WorkerResponse::HostCall {
                call_id: 8,
                call: HostCapabilityCall::ListFiles {
                    path: "~/.codex/sessions".into(),
                    max_depth: 4,
                    max_entries: 500,
                },
            },
            WorkerResponse::HostCall {
                call_id: 9,
                call: HostCapabilityCall::ReadFile {
                    path: "C:\\sessions\\one.jsonl".into(),
                    offset: 12,
                    max_bytes: 4096,
                },
            },
            WorkerResponse::HostCall {
                call_id: 10,
                call: HostCapabilityCall::SpawnProcess {
                    request: ProcessLaunchRequest {
                        program: "codex".into(),
                        args: vec!["resume".into(), "session-1".into()],
                        working_directory: Some("D:\\work".into()),
                        terminal: true,
                    },
                },
            },
            WorkerResponse::HostCall {
                call_id: 11,
                call: HostCapabilityCall::ListWindows { limit: 50 },
            },
            WorkerResponse::HostCall {
                call_id: 12,
                call: HostCapabilityCall::ControlWindow {
                    hwnd: 123,
                    expected_title: "Editor".into(),
                    action: WindowControlAction::SnapLeft,
                },
            },
            WorkerResponse::HostCall {
                call_id: 13,
                call: HostCapabilityCall::ListProcesses { limit: 100 },
            },
            WorkerResponse::HostCall {
                call_id: 14,
                call: HostCapabilityCall::TerminateProcess {
                    pid: 42,
                    expected_name: "code.exe".into(),
                },
            },
            WorkerResponse::HostCall {
                call_id: 15,
                call: HostCapabilityCall::SystemAction {
                    action: SystemActionKind::Settings,
                    parameter: Some("ms-settings:display".into()),
                },
            },
            WorkerResponse::HostCall {
                call_id: 16,
                call: HostCapabilityCall::ResolveReadPath {
                    path: "~/.local/share/opencode/opencode.db".into(),
                },
            },
            WorkerResponse::HostCall {
                call_id: 17,
                call: HostCapabilityCall::ResolveHome,
            },
            WorkerResponse::Error {
                generation: 99,
                code: "trap".into(),
                message: "fuel exhausted".into(),
            },
        ];
        for resp in resps {
            let encoded = resp.encode();
            let decoded = WorkerResponse::decode(&encoded).expect("decode response");
            assert_eq!(decoded, resp);
        }
    }

    #[test]
    fn rejects_oversized_and_truncated_frames() {
        let mut big = Vec::new();
        big.extend_from_slice(&((MAX_RPC_FRAME_BYTES + 1) as u32).to_le_bytes());
        assert!(read_frame(&mut big.as_slice(), MAX_RPC_FRAME_BYTES).is_err());

        let bad_ver = [0x09u8, 0x00, 0x05];
        assert!(WorkerRequest::decode(&bad_ver).is_err());

        let mut buf = Vec::new();
        write_frame(&mut buf, &WorkerResponse::Ready.encode()).expect("write");
        let frame = read_frame(&mut buf.as_slice(), MAX_RPC_FRAME_BYTES)
            .expect("read")
            .expect("some frame");
        assert_eq!(
            WorkerResponse::decode(&frame).unwrap(),
            WorkerResponse::Ready
        );
    }

    #[test]
    fn permission_layout_is_stable_and_bounded() {
        let permissions = PluginPermissions {
            network: vec!["api.example.com".into(), "*.github.com".into()],
            storage: true,
            secrets: false,
            clipboard_write: true,
            open: false,
            notify: true,
            filesystem_read: vec!["~/.codex/sessions".into()],
            process_spawn: vec!["codex".into(), "wt".into()],
            window_control: vec!["list".into(), "focus".into()],
            process_control: vec!["list".into()],
            system_actions: vec!["lock".into(), "settings".into()],
        };
        let encoded = WorkerRequest::InitNative {
            plugin_id: "com.example.permissions".into(),
            permissions: permissions.clone(),
            settings: Vec::new(),
        }
        .encode();
        let decoded = WorkerRequest::decode(&encoded).expect("decode permissions");
        assert_eq!(
            decoded,
            WorkerRequest::InitNative {
                plugin_id: "com.example.permissions".into(),
                permissions: permissions.clone(),
                settings: Vec::new(),
            }
        );

        let permissions_with_roots = |count: usize| PluginPermissions {
            filesystem_read: (0..count)
                .map(|index| format!("~/root-{index}.json"))
                .collect(),
            ..permissions.clone()
        };
        for count in [16, 17, 24] {
            let expected = permissions_with_roots(count);
            let encoded = WorkerRequest::InitNative {
                plugin_id: "com.example.permissions".into(),
                permissions: expected.clone(),
                settings: Vec::new(),
            }
            .encode();
            let decoded = WorkerRequest::decode(&encoded).expect("decode bounded permissions");
            assert_eq!(
                decoded,
                WorkerRequest::InitNative {
                    plugin_id: "com.example.permissions".into(),
                    permissions: expected,
                    settings: Vec::new(),
                }
            );
        }
        let encoded = WorkerRequest::InitNative {
            plugin_id: "com.example.permissions".into(),
            permissions: permissions_with_roots(25),
            settings: Vec::new(),
        }
        .encode();
        assert!(
            WorkerRequest::decode(&encoded)
                .unwrap_err()
                .contains("too many filesystem roots")
        );
    }
}
