//! Official Rust Plugin SDK for Pipit.
//!
//! Zero host or runtime dependencies — compile your plugin crate to
//! `wasm32-unknown-unknown`, bundle `plugin.wasm` with `manifest.pipit`, and
//! pack with `pipit plugin pack <dir>`.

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

pub mod host {
    use super::wire::{Reader, push_bytes, push_str};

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
    fn call_raw(_req: &[u8]) -> Option<Vec<u8>> {
        None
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
        }]);
        assert!(encoded_items.len() > 2);

        let mut ebuf = Vec::new();
        wire::push_str(&mut ebuf, "ping");
        wire::push_str(&mut ebuf, "arg");
        let e = wire::decode_action_request(&ebuf).expect("decode execute");
        assert_eq!(e.command_id, "ping");
        assert_eq!(e.argument, "arg");
    }
}
