//! Isolated out-of-process WASM plugin worker.
//!
//! Runs strictly one plugin instance per worker process, reading length-prefixed
//! `WorkerRequest` frames from stdin and writing `WorkerResponse` frames to
//! stdout. Enforces fuel limits (CPU), memory limits (16 MiB), and forwards
//! every capability request to the host Capability Broker over stdio.

use std::io::{self, BufReader, BufWriter};

use pipit_protocol::rpc::{
    DynamicActionOutcome, DynamicPluginItem, HostCapabilityCall, HostCapabilityResult,
    MAX_INIT_FRAME_BYTES, MAX_RPC_FRAME_BYTES, RPC_PROTOCOL_VERSION_V3, RPC_PROTOCOL_VERSION_V4,
    SystemActionKind, WindowControlAction, WorkerRequest, WorkerResponse, read_frame, write_frame,
};
use wasmi::{
    Caller, Config, Engine, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
};

const MAX_GUEST_MEMORY_BYTES: usize = 16 * 1024 * 1024;
const CALL_FUEL_BUDGET: u64 = 50_000_000;
const MAX_HOST_CALLS_PER_INVOCATION: u32 = 32;
const GUEST_ABI_VERSION_V4: i32 = 4;

struct WorkerState {
    limits: StoreLimits,
    next_call_id: u64,
    calls_this_invocation: u32,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("pipit-plugin-host: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = BufWriter::new(stdout.lock());

    let Some(init_bytes) =
        read_frame(&mut reader, MAX_INIT_FRAME_BYTES).map_err(|e| format!("read init: {e}"))?
    else {
        return Ok(());
    };
    let WorkerRequest::Init { wasm_bytes, .. } = WorkerRequest::decode(&init_bytes)? else {
        return Err("expected Init as first message".to_owned());
    };

    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    let module =
        Module::new(&engine, &wasm_bytes).map_err(|e| format!("invalid WASM module: {e}"))?;

    let limits = StoreLimitsBuilder::new()
        .memory_size(MAX_GUEST_MEMORY_BYTES)
        .tables(4)
        .instances(1)
        .build();
    let mut store = Store::new(
        &engine,
        WorkerState {
            limits,
            next_call_id: 1,
            calls_this_invocation: 0,
        },
    );
    store.limiter(|state| &mut state.limits);
    store
        .set_fuel(CALL_FUEL_BUDGET)
        .map_err(|e| format!("set fuel: {e}"))?;

    // Share stdio via raw handles guarded by single-threaded execution inside the host import.
    let mut linker: Linker<WorkerState> = Linker::new(&engine);
    linker
        .func_wrap(
            "pipit",
            "host_call",
            |mut caller: Caller<'_, WorkerState>, req_ptr: i32, req_len: i32| -> i64 {
                if caller.data().calls_this_invocation >= MAX_HOST_CALLS_PER_INVOCATION {
                    return write_host_result_to_guest(
                        &mut caller,
                        &HostCapabilityResult::Denied("单次调用宿主能力次数超过上限".to_owned()),
                    );
                }
                caller.data_mut().calls_this_invocation += 1;

                let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return 0;
                };
                let req_bytes = match read_guest_bytes(&memory, &caller, req_ptr, req_len) {
                    Ok(b) => b,
                    Err(_) => return 0,
                };
                let call = match decode_guest_host_call(&req_bytes) {
                    Ok(c) => c,
                    Err(msg) => {
                        return write_host_result_to_guest(
                            &mut caller,
                            &HostCapabilityResult::Failed(msg),
                        );
                    }
                };
                let call_id = caller.data().next_call_id;
                caller.data_mut().next_call_id += 1;

                let Ok(frame) = (WorkerResponse::HostCall { call_id, call })
                    .encode_for(RPC_PROTOCOL_VERSION_V4)
                else {
                    return 0;
                };
                let mut out = io::stdout().lock();
                if write_frame(&mut out, &frame).is_err() {
                    return 0;
                }
                drop(out);

                let mut inp = io::stdin().lock();
                let resp = match read_frame(&mut inp, MAX_RPC_FRAME_BYTES) {
                    Ok(Some(frame)) => match WorkerRequest::decode(&frame) {
                        Ok(WorkerRequest::HostResult { result, .. }) => result,
                        _ => HostCapabilityResult::Failed("宿主返回了非预期响应".to_owned()),
                    },
                    _ => HostCapabilityResult::Failed("宿主能力通道断开".to_owned()),
                };
                drop(inp);

                write_host_result_to_guest(&mut caller, &resp)
            },
        )
        .map_err(|e| format!("link host_call: {e}"))?;

    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|e| {
            if let Ok(frame) = (WorkerResponse::Error {
                generation: 0,
                code: "instantiate".to_owned(),
                message: e.to_string(),
            })
            .encode_for(RPC_PROTOCOL_VERSION_V4)
            {
                let _ = write_frame(&mut writer, &frame);
            }
            format!("instantiate: {e}")
        })?;

    let memory = instance
        .get_memory(&store, "memory")
        .ok_or_else(|| "WASM module must export `memory`".to_owned())?;
    let alloc_fn = instance
        .get_typed_func::<i32, i32>(&store, "pipit_alloc")
        .ok();
    let query_fn = instance
        .get_typed_func::<(i32, i32), i64>(&store, "pipit_query")
        .ok();
    let execute_fn = instance
        .get_typed_func::<(i32, i32), i64>(&store, "pipit_execute")
        .ok();
    let probed_abi_version = instance
        .get_typed_func::<(), i32>(&store, "pipit_abi_version")
        .ok()
        .and_then(|abi_fn| {
            let _ = store.set_fuel(CALL_FUEL_BUDGET);
            abi_fn.call(&mut store, ()).ok()
        });
    let guest_protocol_version = guest_query_protocol_version(probed_abi_version);
    let _ = store.set_fuel(CALL_FUEL_BUDGET);

    let ready = WorkerResponse::Ready
        .encode_for(RPC_PROTOCOL_VERSION_V4)
        .map_err(|e| format!("encode ready: {e}"))?;
    write_frame(&mut writer, &ready).map_err(|e| format!("write ready: {e}"))?;
    drop(reader);
    drop(writer);

    loop {
        let frame_opt = {
            let mut inp = io::stdin().lock();
            read_frame(&mut inp, MAX_RPC_FRAME_BYTES)
        };
        let Some(frame) = frame_opt.map_err(|e| format!("read request: {e}"))? else {
            break;
        };
        let req = match WorkerRequest::decode(&frame) {
            Ok(r) => r,
            Err(err) => {
                send_response(WorkerResponse::Error {
                    generation: 0,
                    code: "decode".to_owned(),
                    message: err,
                })?;
                continue;
            }
        };

        match req {
            WorkerRequest::Shutdown => break,
            WorkerRequest::Query {
                generation,
                scope_id,
                query,
                limit,
            } => {
                let (Some(alloc), Some(qfn)) = (&alloc_fn, &query_fn) else {
                    send_response(WorkerResponse::QueryResult {
                        generation,
                        items: Vec::new(),
                    })?;
                    continue;
                };
                store.data_mut().calls_this_invocation = 0;
                let _ = store.set_fuel(CALL_FUEL_BUDGET);
                let payload = encode_query_payload(&scope_id, &query, limit);
                let resp = match write_guest_bytes(&mut store, &memory, alloc, &payload) {
                    Ok(ptr) => match qfn.call(&mut store, (ptr, payload.len() as i32)) {
                        Ok(packed) => decode_packed_query_result(
                            &memory,
                            &store,
                            packed,
                            generation,
                            guest_protocol_version,
                        ),
                        Err(err) => WorkerResponse::Error {
                            generation,
                            code: "trap".to_owned(),
                            message: err.to_string(),
                        },
                    },
                    Err(msg) => WorkerResponse::Error {
                        generation,
                        code: "alloc".to_owned(),
                        message: msg,
                    },
                };
                send_response(resp)?;
            }
            WorkerRequest::Execute {
                generation,
                command_id,
                argument,
            } => {
                let (Some(alloc), Some(efn)) = (&alloc_fn, &execute_fn) else {
                    send_response(WorkerResponse::Error {
                        generation,
                        code: "missing_export".to_owned(),
                        message: "插件未导出 pipit_execute".to_owned(),
                    })?;
                    continue;
                };
                store.data_mut().calls_this_invocation = 0;
                let _ = store.set_fuel(CALL_FUEL_BUDGET);
                let payload = encode_execute_payload(&command_id, &argument);
                let resp = match write_guest_bytes(&mut store, &memory, alloc, &payload) {
                    Ok(ptr) => match efn.call(&mut store, (ptr, payload.len() as i32)) {
                        Ok(packed) => {
                            decode_packed_execute_result(&memory, &store, packed, generation)
                        }
                        Err(err) => WorkerResponse::Error {
                            generation,
                            code: "trap".to_owned(),
                            message: err.to_string(),
                        },
                    },
                    Err(msg) => WorkerResponse::Error {
                        generation,
                        code: "alloc".to_owned(),
                        message: msg,
                    },
                };
                send_response(resp)?;
            }
            WorkerRequest::Init { .. }
            | WorkerRequest::InitNative { .. }
            | WorkerRequest::HostResult { .. } => {
                send_response(WorkerResponse::Error {
                    generation: 0,
                    code: "protocol".to_owned(),
                    message: "unexpected message in worker loop".to_owned(),
                })?;
            }
        }
    }

    Ok(())
}

fn guest_query_protocol_version(probed_abi_version: Option<i32>) -> u16 {
    if probed_abi_version == Some(GUEST_ABI_VERSION_V4) {
        RPC_PROTOCOL_VERSION_V4
    } else {
        RPC_PROTOCOL_VERSION_V3
    }
}

fn encode_response_frame(resp: &WorkerResponse) -> Result<Vec<u8>, String> {
    resp.encode_for(RPC_PROTOCOL_VERSION_V4)
        .map_err(|e| format!("encode response: {e}"))
}

fn send_response(resp: WorkerResponse) -> Result<(), String> {
    let frame = encode_response_frame(&resp)?;
    let mut out = io::stdout().lock();
    write_frame(&mut out, &frame).map_err(|e| format!("write response: {e}"))
}

fn read_guest_bytes(
    memory: &Memory,
    store: impl wasmi::AsContext,
    ptr: i32,
    len: i32,
) -> Result<Vec<u8>, String> {
    if ptr < 0 || len < 0 {
        return Err("negative guest pointer or length".to_owned());
    }
    let len = len as usize;
    if len > MAX_RPC_FRAME_BYTES {
        return Err("guest payload too large".to_owned());
    }
    let mut buf = vec![0u8; len];
    memory
        .read(store, ptr as usize, &mut buf)
        .map_err(|e| format!("memory read failed: {e}"))?;
    Ok(buf)
}

fn write_guest_bytes(
    store: &mut Store<WorkerState>,
    memory: &Memory,
    alloc: &wasmi::TypedFunc<i32, i32>,
    bytes: &[u8],
) -> Result<i32, String> {
    let ptr = alloc
        .call(&mut *store, bytes.len() as i32)
        .map_err(|e| format!("pipit_alloc failed: {e}"))?;
    if ptr < 0 {
        return Err("pipit_alloc returned negative pointer".to_owned());
    }
    memory
        .write(&mut *store, ptr as usize, bytes)
        .map_err(|e| format!("memory write failed: {e}"))?;
    Ok(ptr)
}

fn write_host_result_to_guest(
    caller: &mut Caller<'_, WorkerState>,
    result: &HostCapabilityResult,
) -> i64 {
    let encoded = encode_host_result(result);
    let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
        return 0;
    };
    let Some(alloc_ext) = caller.get_export("pipit_alloc").and_then(|e| e.into_func()) else {
        return 0;
    };
    let Ok(alloc) = alloc_ext.typed::<i32, i32>(&mut *caller) else {
        return 0;
    };
    let Ok(ptr) = alloc.call(&mut *caller, encoded.len() as i32) else {
        return 0;
    };
    if ptr < 0 || memory.write(&mut *caller, ptr as usize, &encoded).is_err() {
        return 0;
    }
    pack_ptr_len(ptr, encoded.len() as i32)
}

fn pack_ptr_len(ptr: i32, len: i32) -> i64 {
    (((ptr as u32) as u64) << 32 | ((len as u32) as u64)) as i64
}

fn unpack_ptr_len(packed: i64) -> (i32, i32) {
    let u = packed as u64;
    ((u >> 32) as i32, (u & 0xFFFF_FFFF) as i32)
}

fn push_str(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
}

fn push_opt_str(buf: &mut Vec<u8>, s: &Option<String>) {
    match s {
        Some(v) => {
            buf.push(1);
            push_str(buf, v);
        }
        None => buf.push(0),
    }
}

fn encode_query_payload(scope_id: &str, query: &str, limit: u16) -> Vec<u8> {
    let mut b = Vec::new();
    push_str(&mut b, scope_id);
    push_str(&mut b, query);
    b.extend_from_slice(&limit.to_le_bytes());
    b
}

fn encode_execute_payload(command_id: &str, argument: &str) -> Vec<u8> {
    let mut b = Vec::new();
    push_str(&mut b, command_id);
    push_str(&mut b, argument);
    b
}

fn encode_host_result(res: &HostCapabilityResult) -> Vec<u8> {
    let mut b = Vec::new();
    match res {
        HostCapabilityResult::OkValue(v) => {
            b.push(1);
            push_opt_str(&mut b, v);
        }
        HostCapabilityResult::HttpResponse { status, body } => {
            b.push(2);
            b.extend_from_slice(&status.to_le_bytes());
            b.extend_from_slice(&(body.len() as u32).to_le_bytes());
            b.extend_from_slice(body);
        }
        HostCapabilityResult::FileList(entries) => {
            b.push(6);
            b.extend_from_slice(&(entries.len().min(1000) as u16).to_le_bytes());
            for entry in entries.iter().take(1000) {
                push_str(&mut b, &entry.path);
                b.push(u8::from(entry.is_directory));
                b.extend_from_slice(&entry.size.to_le_bytes());
                b.extend_from_slice(&entry.modified_unix_ms.to_le_bytes());
            }
        }
        HostCapabilityResult::FileBytes(bytes) => {
            b.push(7);
            b.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            b.extend_from_slice(bytes);
        }
        HostCapabilityResult::ResolvedPath(path) => {
            b.push(10);
            push_str(&mut b, path);
        }
        HostCapabilityResult::WindowList(windows) => {
            b.push(8);
            b.extend_from_slice(&(windows.len().min(500) as u16).to_le_bytes());
            for window in windows.iter().take(500) {
                b.extend_from_slice(&(window.hwnd as u64).to_le_bytes());
                push_str(&mut b, &window.title);
                push_str(&mut b, &window.process_name);
                b.extend_from_slice(&window.pid.to_le_bytes());
            }
        }
        HostCapabilityResult::ProcessList(processes) => {
            b.push(9);
            b.extend_from_slice(&(processes.len().min(2000) as u16).to_le_bytes());
            for process in processes.iter().take(2000) {
                b.extend_from_slice(&process.pid.to_le_bytes());
                push_str(&mut b, &process.name);
            }
        }
        HostCapabilityResult::OkUnit => b.push(3),
        HostCapabilityResult::Denied(msg) => {
            b.push(4);
            push_str(&mut b, msg);
        }
        HostCapabilityResult::Failed(msg) => {
            b.push(5);
            push_str(&mut b, msg);
        }
    }
    b
}

struct WireReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| "truncated guest payload".to_owned())?;
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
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

    fn bytes(&mut self, max: usize) -> Result<Vec<u8>, String> {
        let n = self.u32()? as usize;
        if n > max {
            return Err("guest field exceeds limit".to_owned());
        }
        Ok(self.take(n)?.to_vec())
    }

    fn str(&mut self, max: usize) -> Result<String, String> {
        let b = self.bytes(max)?;
        String::from_utf8(b).map_err(|_| "guest string not UTF-8".to_owned())
    }

    fn opt_str(&mut self, max: usize) -> Result<Option<String>, String> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.str(max)?)),
            _ => Err("invalid guest option tag".to_owned()),
        }
    }
}

fn decode_guest_host_call(bytes: &[u8]) -> Result<HostCapabilityCall, String> {
    let mut r = WireReader::new(bytes);
    match r.u8()? {
        1 => Ok(HostCapabilityCall::GetSetting { key: r.str(64)? }),
        2 => Ok(HostCapabilityCall::StorageGet { key: r.str(128)? }),
        3 => Ok(HostCapabilityCall::StorageSet {
            key: r.str(128)?,
            value: r.str(8192)?,
        }),
        4 => Ok(HostCapabilityCall::StorageDelete { key: r.str(128)? }),
        5 => Ok(HostCapabilityCall::HttpRequest {
            method: r.str(16)?,
            url: r.str(2048)?,
            body: r.bytes(64 * 1024)?,
        }),
        6 => Ok(HostCapabilityCall::Notify {
            title: r.str(256)?,
            body: r.str(1024)?,
        }),
        7 => Ok(HostCapabilityCall::CopyText {
            text: r.str(64 * 1024)?,
        }),
        8 => Ok(HostCapabilityCall::ListFiles {
            path: r.str(1024)?,
            max_depth: r.u8()?,
            max_entries: r.u16()?,
        }),
        9 => Ok(HostCapabilityCall::ReadFile {
            path: r.str(1024)?,
            offset: r.u64()?,
            max_bytes: r.u32()?,
        }),
        10 => {
            let program = r.str(128)?;
            let count = usize::from(r.u8()?);
            if count > 32 {
                return Err(format!("process args {count} exceeds 32"));
            }
            let mut args = Vec::with_capacity(count);
            for _ in 0..count {
                args.push(r.str(2048)?);
            }
            let working_directory = match r.u8()? {
                0 => None,
                1 => Some(r.str(1024)?),
                _ => return Err("invalid working directory option".to_owned()),
            };
            let terminal = match r.u8()? {
                0 => false,
                1 => true,
                _ => return Err("invalid terminal flag".to_owned()),
            };
            Ok(HostCapabilityCall::SpawnProcess {
                request: pipit_protocol::rpc::ProcessLaunchRequest {
                    program,
                    args,
                    working_directory,
                    terminal,
                },
            })
        }
        11 => Ok(HostCapabilityCall::ListWindows { limit: r.u16()? }),
        12 => {
            let hwnd = r.u64()? as i64;
            let expected_title = r.str(2048)?;
            let action = match r.u8()? {
                1 => WindowControlAction::Focus,
                2 => WindowControlAction::Minimize,
                3 => WindowControlAction::Maximize,
                4 => WindowControlAction::Restore,
                5 => WindowControlAction::SnapLeft,
                6 => WindowControlAction::SnapRight,
                7 => WindowControlAction::SnapTopLeft,
                8 => WindowControlAction::SnapTopRight,
                9 => WindowControlAction::Center,
                other => return Err(format!("unknown window action tag {other}")),
            };
            Ok(HostCapabilityCall::ControlWindow {
                hwnd,
                expected_title,
                action,
            })
        }
        13 => Ok(HostCapabilityCall::ListProcesses { limit: r.u16()? }),
        14 => Ok(HostCapabilityCall::TerminateProcess {
            pid: r.u32()?,
            expected_name: r.str(256)?,
        }),
        15 => {
            let action = match r.u8()? {
                1 => SystemActionKind::Lock,
                2 => SystemActionKind::RecycleBin,
                3 => SystemActionKind::EmptyRecycleBin,
                4 => SystemActionKind::Sleep,
                5 => SystemActionKind::Restart,
                6 => SystemActionKind::Shutdown,
                7 => SystemActionKind::LogOff,
                8 => SystemActionKind::Settings,
                other => return Err(format!("unknown system action tag {other}")),
            };
            Ok(HostCapabilityCall::SystemAction {
                action,
                parameter: r.opt_str(1024)?,
            })
        }
        16 => Ok(HostCapabilityCall::ResolveReadPath { path: r.str(1024)? }),
        17 => Ok(HostCapabilityCall::ResolveHome),
        18 => Ok(HostCapabilityCall::HttpRequestWithContentType {
            method: r.str(16)?,
            url: r.str(2048)?,
            body: r.bytes(64 * 1024)?,
            content_type: r.str(64)?,
        }),
        other => Err(format!("unknown host_call tag: {other}")),
    }
}

fn decode_packed_query_result(
    memory: &Memory,
    store: &Store<WorkerState>,
    packed: i64,
    generation: u64,
    guest_protocol_version: u16,
) -> WorkerResponse {
    if packed == 0 {
        return WorkerResponse::QueryResult {
            generation,
            items: Vec::new(),
        };
    }
    let (ptr, len) = unpack_ptr_len(packed);
    let raw = match read_guest_bytes(memory, store, ptr, len) {
        Ok(b) => b,
        Err(msg) => {
            return WorkerResponse::Error {
                generation,
                code: "read".to_owned(),
                message: msg,
            };
        }
    };
    decode_query_result_payload(&raw, generation, guest_protocol_version)
}

fn decode_query_result_payload(
    raw: &[u8],
    generation: u64,
    guest_protocol_version: u16,
) -> WorkerResponse {
    let result = if guest_protocol_version == RPC_PROTOCOL_VERSION_V4 {
        decode_v4_guest_query_items(raw, generation)
    } else {
        decode_v3_guest_query_items(raw)
    };
    match result {
        Ok(items) => {
            // Responses are always sent as RPC v4. Confirm the actual frame
            // fits before returning so `send_response` cannot fail and end the
            // worker loop; oversized results become a decode error instead.
            let response = WorkerResponse::QueryResult { generation, items };
            match encode_response_frame(&response) {
                Ok(_) => response,
                Err(message) => WorkerResponse::Error {
                    generation,
                    code: "decode".to_owned(),
                    message,
                },
            }
        }
        Err(message) => WorkerResponse::Error {
            generation,
            code: "decode".to_owned(),
            message,
        },
    }
}

fn ensure_v4_guest_frame_fits(raw_len: usize) -> Result<(), String> {
    // RPC v4 envelope around the guest item section: 2-byte version, 1-byte
    // message tag, 8-byte generation, then the raw guest payload.
    let frame_len = raw_len.saturating_add(11);
    if frame_len > MAX_RPC_FRAME_BYTES {
        return Err(format!(
            "guest QueryResult payload is {frame_len} bytes, exceeding maximum {MAX_RPC_FRAME_BYTES} bytes (512 KiB)"
        ));
    }
    Ok(())
}

fn decode_v4_guest_query_items(
    raw: &[u8],
    generation: u64,
) -> Result<Vec<DynamicPluginItem>, String> {
    // The ABI v4 guest payload is the item section of an RPC v4 QueryResult:
    // `u16 count` followed by the v4 item bytes. Wrapping it in an RPC v4
    // envelope lets the protocol decoder enforce every field bound, count
    // limit, tag, semantic rule, and the trailing-byte check. Reject payloads
    // whose re-encoded response frame would exceed the RPC limit before the
    // loop tries to send it, so an oversized guest result becomes a decode
    // error instead of terminating the worker.
    ensure_v4_guest_frame_fits(raw.len())?;
    let mut frame = Vec::with_capacity(raw.len() + 11);
    frame.extend_from_slice(&RPC_PROTOCOL_VERSION_V4.to_le_bytes());
    frame.push(2);
    frame.extend_from_slice(&generation.to_le_bytes());
    frame.extend_from_slice(raw);
    match WorkerResponse::decode(&frame)? {
        WorkerResponse::QueryResult { items, .. } => Ok(items),
        _ => Err("guest QueryResult payload did not decode as QueryResult".to_owned()),
    }
}

fn decode_v3_guest_query_items(raw: &[u8]) -> Result<Vec<DynamicPluginItem>, String> {
    let mut r = WireReader::new(raw);
    let count = usize::from(r.u16()?).min(128);
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(DynamicPluginItem {
            id: r.str(128)?,
            title: r.str(256)?,
            subtitle: r.str(512)?,
            icon_kind: r.str(64)?,
            action_kind: r.str(32)?,
            action_value: r.str(64 * 1024)?,
            action_argument: r.str(8192)?,
            secondary_actions: Vec::new(),
            detail: None,
        });
    }
    Ok(items)
}

fn decode_packed_execute_result(
    memory: &Memory,
    store: &Store<WorkerState>,
    packed: i64,
    generation: u64,
) -> WorkerResponse {
    if packed == 0 {
        return WorkerResponse::ExecuteResult {
            generation,
            outcome: DynamicActionOutcome::default(),
        };
    }
    let (ptr, len) = unpack_ptr_len(packed);
    let raw = match read_guest_bytes(memory, store, ptr, len) {
        Ok(b) => b,
        Err(msg) => {
            return WorkerResponse::Error {
                generation,
                code: "read".to_owned(),
                message: msg,
            };
        }
    };
    let mut r = WireReader::new(&raw);
    let outcome = (|| -> Result<DynamicActionOutcome, String> {
        Ok(DynamicActionOutcome {
            status: r.str(512)?,
            copy_text: r.opt_str(64 * 1024)?,
            open_url: r.opt_str(4096)?,
            notify_title: r.opt_str(256)?,
            notify_body: r.opt_str(1024)?,
        })
    })();
    match outcome {
        Ok(o) => WorkerResponse::ExecuteResult {
            generation,
            outcome: o,
        },
        Err(msg) => WorkerResponse::Error {
            generation,
            code: "decode".to_owned(),
            message: msg,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipit_protocol::detail::{
        DetailBlock, DynamicActionSpec, DynamicDetail, DynamicDetailAction, NoticeTone,
    };

    /// Shared fixed ABI v4 / RPC v4 `QueryResult` item-section fixture. The
    /// same byte sequence is asserted in the SDK unit tests.
    const V4_GUEST_FIXTURE: &[u8] = &[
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

    fn fixture_item() -> DynamicPluginItem {
        DynamicPluginItem {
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

    fn raw_v4_with(build: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(&1u16.to_le_bytes());
        for value in ["i1", "T", "S", "code", "copy_text", "v", ""] {
            push_str(&mut raw, value);
        }
        build(&mut raw);
        raw
    }

    fn assert_decode_error(raw: &[u8], needle: &str) {
        match decode_query_result_payload(raw, 7, RPC_PROTOCOL_VERSION_V4) {
            WorkerResponse::Error {
                generation,
                code,
                message,
            } => {
                assert_eq!(generation, 7);
                assert_eq!(code, "decode");
                assert!(
                    message.contains(needle),
                    "expected {needle:?} in error message {message:?}"
                );
            }
            other => panic!("expected decode error, got {other:?}"),
        }
    }

    /// Shared fixed tag 18 guest request fixture. The same byte sequence is
    /// asserted in the SDK unit tests.
    const HTTP_FORM_REQUEST_FIXTURE: &[u8] = &[
        0x12, 0x04, 0x00, 0x00, 0x00, 0x50, 0x4f, 0x53, 0x54, 0x1e, 0x00, 0x00, 0x00, 0x68, 0x74,
        0x74, 0x70, 0x73, 0x3a, 0x2f, 0x2f, 0x6f, 0x70, 0x65, 0x6e, 0x61, 0x70, 0x69, 0x2e, 0x79,
        0x6f, 0x75, 0x64, 0x61, 0x6f, 0x2e, 0x63, 0x6f, 0x6d, 0x2f, 0x61, 0x70, 0x69, 0x04, 0x00,
        0x00, 0x00, 0x71, 0x3d, 0x68, 0x69, 0x21, 0x00, 0x00, 0x00, 0x61, 0x70, 0x70, 0x6c, 0x69,
        0x63, 0x61, 0x74, 0x69, 0x6f, 0x6e, 0x2f, 0x78, 0x2d, 0x77, 0x77, 0x77, 0x2d, 0x66, 0x6f,
        0x72, 0x6d, 0x2d, 0x75, 0x72, 0x6c, 0x65, 0x6e, 0x63, 0x6f, 0x64, 0x65, 0x64,
    ];

    fn push_bytes(raw: &mut Vec<u8>, bytes: &[u8]) {
        raw.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        raw.extend_from_slice(bytes);
    }

    #[test]
    fn guest_http_request_with_content_type_decodes_tag_18_fixture() {
        assert_eq!(
            decode_guest_host_call(HTTP_FORM_REQUEST_FIXTURE).expect("decode tag 18"),
            HostCapabilityCall::HttpRequestWithContentType {
                method: "POST".into(),
                url: "https://openapi.youdao.com/api".into(),
                body: b"q=hi".to_vec(),
                content_type: "application/x-www-form-urlencoded".into(),
            }
        );

        let mut truncated = HTTP_FORM_REQUEST_FIXTURE.to_vec();
        truncated.pop();
        assert!(decode_guest_host_call(&truncated).is_err());

        let mut oversized_method = vec![18];
        push_str(&mut oversized_method, &"P".repeat(17));
        push_str(&mut oversized_method, "https://openapi.youdao.com/api");
        push_bytes(&mut oversized_method, b"q=hi");
        push_str(&mut oversized_method, "application/json");
        assert!(decode_guest_host_call(&oversized_method).is_err());

        let mut oversized_body = vec![18];
        push_str(&mut oversized_body, "POST");
        push_str(&mut oversized_body, "https://openapi.youdao.com/api");
        push_bytes(&mut oversized_body, &vec![b'x'; 64 * 1024 + 1]);
        push_str(&mut oversized_body, "application/json");
        assert!(decode_guest_host_call(&oversized_body).is_err());

        let mut oversized_content_type = vec![18];
        push_str(&mut oversized_content_type, "POST");
        push_str(
            &mut oversized_content_type,
            "https://openapi.youdao.com/api",
        );
        push_bytes(&mut oversized_content_type, b"q=hi");
        push_str(&mut oversized_content_type, &"a".repeat(65));
        assert!(decode_guest_host_call(&oversized_content_type).is_err());
    }

    fn oversized_valid_v4_guest_payload() -> Vec<u8> {
        let count = 8u16;
        let mut raw = Vec::new();
        raw.extend_from_slice(&count.to_le_bytes());
        for index in 0..count {
            for value in [
                format!("item-{index}"),
                "T".to_owned(),
                "S".to_owned(),
                "code".to_owned(),
                "copy_text".to_owned(),
                "a".repeat(64 * 1024),
                String::new(),
            ] {
                push_str(&mut raw, &value);
            }
            raw.extend_from_slice(&0u16.to_le_bytes());
            raw.push(0);
        }
        raw
    }

    #[test]
    fn v4_guest_payload_over_frame_limit_returns_decode_error() {
        assert!(ensure_v4_guest_frame_fits(MAX_RPC_FRAME_BYTES - 11).is_ok());
        let error = ensure_v4_guest_frame_fits(MAX_RPC_FRAME_BYTES - 10)
            .expect_err("raw + 11 above frame limit");
        assert!(error.contains("512 KiB"), "{error}");

        let raw = oversized_valid_v4_guest_payload();
        assert!(raw.len() + 11 > MAX_RPC_FRAME_BYTES);

        // The payload is otherwise a valid v4 QueryResult whose response frame
        // cannot be encoded under the 512 KiB limit.
        let mut frame = Vec::new();
        frame.extend_from_slice(&RPC_PROTOCOL_VERSION_V4.to_le_bytes());
        frame.push(2);
        frame.extend_from_slice(&7u64.to_le_bytes());
        frame.extend_from_slice(&raw);
        let decoded = WorkerResponse::decode(&frame).expect("payload decodes as valid QueryResult");
        assert!(
            matches!(decoded, WorkerResponse::QueryResult { generation: 7, ref items } if items.len() == 8)
        );
        assert!(decoded.encode_for(RPC_PROTOCOL_VERSION_V4).is_err());

        match decode_query_result_payload(&raw, 7, RPC_PROTOCOL_VERSION_V4) {
            WorkerResponse::Error {
                generation,
                code,
                message,
            } => {
                assert_eq!(generation, 7);
                assert_eq!(code, "decode");
                assert!(message.contains("512 KiB"), "{message}");
            }
            other => panic!("expected decode error, got {other:?}"),
        }
    }

    #[test]
    fn guest_path_service_call_and_result_round_trip() {
        let mut request = vec![16];
        push_str(&mut request, "~/.local/share/opencode/opencode.db");
        assert_eq!(
            decode_guest_host_call(&request).expect("decode resolve read path"),
            HostCapabilityCall::ResolveReadPath {
                path: "~/.local/share/opencode/opencode.db".into(),
            }
        );
        assert_eq!(
            decode_guest_host_call(&[17]).expect("decode resolve home"),
            HostCapabilityCall::ResolveHome
        );
        let encoded = encode_host_result(&HostCapabilityResult::ResolvedPath(
            "/canonical/opencode.db".into(),
        ));
        let mut expected = vec![10];
        push_str(&mut expected, "/canonical/opencode.db");
        assert_eq!(encoded, expected);
    }

    #[test]
    fn guest_abi_probe_only_maps_version_4_to_the_v4_layout() {
        assert_eq!(
            guest_query_protocol_version(Some(4)),
            RPC_PROTOCOL_VERSION_V4
        );
        for probed in [None, Some(0), Some(3), Some(5), Some(-1)] {
            assert_eq!(
                guest_query_protocol_version(probed),
                RPC_PROTOCOL_VERSION_V3,
                "{probed:?}"
            );
        }
    }

    #[test]
    fn responses_are_encoded_as_rpc_v4() {
        assert_eq!(
            encode_response_frame(&WorkerResponse::Ready).expect("ready"),
            vec![4, 0, 1]
        );
        let frame = encode_response_frame(&WorkerResponse::QueryResult {
            generation: 7,
            items: vec![fixture_item()],
        })
        .expect("query result");
        assert_eq!(&frame[..2], &RPC_PROTOCOL_VERSION_V4.to_le_bytes());
        assert_eq!(frame[2], 2);
        assert_eq!(&frame[11..], V4_GUEST_FIXTURE);
    }

    #[test]
    fn v4_guest_payload_matches_the_shared_fixture_and_round_trips() {
        let expected = WorkerResponse::QueryResult {
            generation: 7,
            items: vec![fixture_item()],
        };
        let protocol_frame = expected
            .encode_for(RPC_PROTOCOL_VERSION_V4)
            .expect("protocol v4 encode");
        assert_eq!(&protocol_frame[11..], V4_GUEST_FIXTURE);

        let decoded = decode_query_result_payload(V4_GUEST_FIXTURE, 7, RPC_PROTOCOL_VERSION_V4);
        assert_eq!(decoded, expected);

        let reencoded = encode_response_frame(&decoded).expect("re-encode v4");
        assert_eq!(reencoded, protocol_frame);
        assert_eq!(
            WorkerResponse::decode(&reencoded).expect("protocol v4 decode"),
            expected
        );
    }

    #[test]
    fn v4_guest_payload_rejects_invalid_and_oversized_shapes() {
        assert_decode_error(&[0x01, 0x01], "exceeds 256");

        let mut trailing = V4_GUEST_FIXTURE.to_vec();
        trailing.push(0);
        assert_decode_error(&trailing, "trailing bytes");

        assert_decode_error(&V4_GUEST_FIXTURE[..V4_GUEST_FIXTURE.len() - 1], "truncated");

        let unknown_block_tag = raw_v4_with(|raw| {
            raw.extend_from_slice(&0u16.to_le_bytes());
            raw.push(1);
            push_str(raw, "D");
            push_str(raw, "");
            raw.extend_from_slice(&1u16.to_le_bytes());
            raw.push(99);
        });
        assert_decode_error(&unknown_block_tag, "unknown detail block tag");

        let unknown_tone = raw_v4_with(|raw| {
            raw.extend_from_slice(&0u16.to_le_bytes());
            raw.push(1);
            push_str(raw, "D");
            push_str(raw, "");
            raw.extend_from_slice(&1u16.to_le_bytes());
            raw.push(6);
            raw.push(9);
        });
        assert_decode_error(&unknown_tone, "unknown detail notice tone tag");

        let unknown_action_kind = raw_v4_with(|raw| {
            raw.extend_from_slice(&1u16.to_le_bytes());
            for value in ["A", "fill_query", "", ""] {
                push_str(raw, value);
            }
            raw.push(0);
        });
        assert_decode_error(&unknown_action_kind, "unsupported dynamic action kind");

        let too_many_secondary = raw_v4_with(|raw| {
            raw.extend_from_slice(&7u16.to_le_bytes());
        });
        assert_decode_error(&too_many_secondary, "secondary_actions");

        let empty_paragraph = raw_v4_with(|raw| {
            raw.extend_from_slice(&0u16.to_le_bytes());
            raw.push(1);
            push_str(raw, "D");
            push_str(raw, "");
            raw.extend_from_slice(&1u16.to_le_bytes());
            raw.push(2);
            push_str(raw, "");
            raw.extend_from_slice(&0u16.to_le_bytes());
        });
        assert_decode_error(&empty_paragraph, "paragraph.text must not be empty");
    }

    fn oversized_valid_v3_guest_payload() -> Vec<u8> {
        // Fits the 512 KiB guest payload limit exactly, but re-encoding the 8
        // decoded items as an RPC v4 QueryResult adds 11 envelope bytes and 3
        // per-item bytes (secondary count + detail tag), pushing it over.
        let count = 8u16;
        let mut raw = Vec::new();
        raw.extend_from_slice(&count.to_le_bytes());
        for index in 0..count {
            let action_value_len = if index == 0 {
                64 * 1024 - 346
            } else {
                64 * 1024
            };
            let action_value = "a".repeat(action_value_len);
            for value in ["x", "t", "", "code", "copy_text", action_value.as_str(), ""] {
                push_str(&mut raw, value);
            }
        }
        raw
    }

    #[test]
    fn v3_guest_payload_that_encodes_over_frame_limit_returns_decode_error() {
        let raw = oversized_valid_v3_guest_payload();
        assert_eq!(raw.len(), MAX_RPC_FRAME_BYTES);
        let items = decode_v3_guest_query_items(&raw).expect("v3 payload decodes");
        assert_eq!(items.len(), 8);
        assert!(
            WorkerResponse::QueryResult {
                generation: 9,
                items
            }
            .encode_for(RPC_PROTOCOL_VERSION_V4)
            .is_err()
        );

        match decode_query_result_payload(&raw, 9, RPC_PROTOCOL_VERSION_V3) {
            WorkerResponse::Error {
                generation,
                code,
                message,
            } => {
                assert_eq!(generation, 9);
                assert_eq!(code, "decode");
                assert!(message.contains("512 KiB"), "{message}");
            }
            other => panic!("expected decode error, got {other:?}"),
        }
    }

    #[test]
    fn v3_guest_payload_keeps_legacy_layout_and_compatibility() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&1u16.to_le_bytes());
        for value in ["legacy", "Old", "Sub", "code", "copy_text", "v", ""] {
            push_str(&mut raw, value);
        }
        match decode_query_result_payload(&raw, 9, RPC_PROTOCOL_VERSION_V3) {
            WorkerResponse::QueryResult { generation, items } => {
                assert_eq!(generation, 9);
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].id, "legacy");
                assert!(items[0].secondary_actions.is_empty());
                assert!(items[0].detail.is_none());
            }
            other => panic!("expected QueryResult, got {other:?}"),
        }

        // Legacy v3 decoding ignored trailing bytes and capped the count at 128.
        raw.push(0xFF);
        assert!(matches!(
            decode_query_result_payload(&raw, 9, RPC_PROTOCOL_VERSION_V3),
            WorkerResponse::QueryResult { .. }
        ));

        let mut many = Vec::new();
        many.extend_from_slice(&129u16.to_le_bytes());
        for _ in 0..129 {
            for _ in 0..7 {
                push_str(&mut many, "");
            }
        }
        match decode_query_result_payload(&many, 10, RPC_PROTOCOL_VERSION_V3) {
            WorkerResponse::QueryResult { items, .. } => assert_eq!(items.len(), 128),
            other => panic!("expected QueryResult, got {other:?}"),
        }
    }
}
