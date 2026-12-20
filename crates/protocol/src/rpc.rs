//! Versioned binary RPC protocol between the Pipit host (`plugin-supervisor`)
//! and the isolated out-of-process WASM worker (`workers/plugin-host`).
//!
//! Zero external dependencies; every frame is length-prefixed (u32 LE) and
//! bounded by `MAX_RPC_FRAME_BYTES` (or `MAX_INIT_FRAME_BYTES` for `Init`
//! carrying a validated WASM binary up to 1 MiB).

use std::io::{self, Read, Write};

use crate::plugin::PluginPermissions;

pub const RPC_PROTOCOL_VERSION: u16 = 1;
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostCapabilityResult {
    OkValue(Option<String>),
    HttpResponse { status: u16, body: Vec<u8> },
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

    fn u16(&mut self, v: u16) {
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
                e.u16(permissions.network.len() as u16);
                for domain in &permissions.network {
                    e.str(domain);
                }
                e.bool(permissions.storage);
                e.bool(permissions.secrets);
                e.bool(permissions.clipboard_write);
                e.bool(permissions.open);
                e.bool(permissions.notify);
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
                let net_len = usize::from(d.u16()?);
                if net_len > 64 {
                    return Err("too many network domains in Init".to_owned());
                }
                let mut network = Vec::with_capacity(net_len);
                for _ in 0..net_len {
                    network.push(d.str(256)?);
                }
                let permissions = PluginPermissions {
                    network,
                    storage: d.bool()?,
                    secrets: d.bool()?,
                    clipboard_write: d.bool()?,
                    open: d.bool()?,
                    notify: d.bool()?,
                };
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
                        action_value: d.str(4096)?,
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
}
