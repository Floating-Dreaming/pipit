#![forbid(unsafe_code)]

//! Supervisor managing isolated `pipit-plugin-host` worker processes.
//!
//! Guarantees:
//! - Lazy activation only on explicit user query/execute (never at startup).
//! - Bounded active worker count (LRU eviction).
//! - Automatic idle reaping (default 30s).
//! - Strict timeouts with hard process kill so a hostile plugin never blocks Pipit.
//! - Circuit breaker tripping after consecutive failures.

use std::{
    collections::HashMap,
    io::{BufReader, BufWriter, Read},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use pipit_capability_broker::{
    CapabilityBroker, HOST_CALL_TIMEOUT_MESSAGE, HostActionSink, HttpTransport,
};
use pipit_protocol::{
    plugin::PluginPermissions,
    rpc::{
        DynamicActionOutcome, DynamicPluginItem, HostCapabilityResult, MAX_RPC_FRAME_BYTES,
        RPC_PROTOCOL_VERSION_V3, RPC_PROTOCOL_VERSION_V4, WorkerRequest, WorkerResponse,
        read_frame, write_frame,
    },
};

/// First manifest version that negotiates RPC v4 with a native worker.
const V5_MANIFEST_VERSION: u16 = 5;

/// Supervisor error text returned when a plugin call exceeds its deadline.
pub const PLUGIN_TIMEOUT_MESSAGE: &str = "插件执行超时，已强制终止工作进程";
/// Supervisor error text returned when the worker stream times out or fails.
pub const PLUGIN_TIMEOUT_OR_IO_MESSAGE: &str = "插件执行超时或读取失败，已强制终止工作进程";
/// Supervisor error text returned when the worker cannot be (re)started.
pub const PLUGIN_INIT_FAILURE_MESSAGE: &str = "插件工作进程初始化超时或意外退出";
/// Supervisor error text returned while the circuit breaker is open.
pub const PLUGIN_BREAKER_OPEN_MESSAGE: &str = "该插件因连续失败已暂时熔断，请稍后重试";

#[derive(Clone, Copy)]
pub enum WorkerSource<'a> {
    Wasm(&'a [u8]),
    Native(&'a std::path::Path),
}

/// RPC protocol version negotiated with a worker (ADR-0047).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RpcVersion {
    V3,
    V4,
}

impl RpcVersion {
    /// Native workers follow the plugin manifest: `manifest_version < 5`
    /// speaks RPC v3 (legacy SDK workers) and `>= 5` speaks RPC v4. The bundled
    /// `pipit-plugin-host` WASM worker always speaks RPC v4 and probes the
    /// guest ABI version itself.
    pub fn select(source: WorkerSource<'_>, manifest_version: u16) -> Self {
        match source {
            WorkerSource::Wasm(_) => Self::V4,
            WorkerSource::Native(_) => {
                if manifest_version >= V5_MANIFEST_VERSION {
                    Self::V4
                } else {
                    Self::V3
                }
            }
        }
    }

    pub fn wire(self) -> u16 {
        match self {
            Self::V3 => RPC_PROTOCOL_VERSION_V3,
            Self::V4 => RPC_PROTOCOL_VERSION_V4,
        }
    }

    /// Encodes a host-to-worker request with the negotiated version header.
    pub fn encode_request(self, request: &WorkerRequest) -> Result<Vec<u8>, String> {
        request.encode_for(self.wire())
    }
}

#[derive(Clone, Debug)]
pub struct SupervisorConfig {
    pub worker_binary: PathBuf,
    pub idle_timeout: Duration,
    pub query_timeout: Duration,
    pub execute_timeout: Duration,
    pub max_active_workers: usize,
    pub breaker_threshold: u32,
    pub breaker_cooldown: Duration,
}

impl Default for SupervisorConfig {
    fn default() -> Self {
        Self {
            worker_binary: default_worker_binary(),
            idle_timeout: Duration::from_secs(30),
            query_timeout: Duration::from_secs(2),
            execute_timeout: Duration::from_secs(5),
            max_active_workers: 4,
            breaker_threshold: 3,
            breaker_cooldown: Duration::from_secs(30),
        }
    }
}

pub fn default_worker_binary() -> PathBuf {
    let exe_name = if cfg!(windows) {
        "pipit-plugin-host.exe"
    } else {
        "pipit-plugin-host"
    };
    if let Ok(current) = std::env::current_exe()
        && let Some(dir) = current.parent()
    {
        let sibling = dir.join(exe_name);
        if sibling.exists() {
            return sibling;
        }
    }
    PathBuf::from(exe_name)
}

#[derive(Default)]
struct BreakerState {
    consecutive_failures: u32,
    open_until: Option<Instant>,
}

struct ActiveWorker {
    child: Child,
    stdin: BufWriter<ChildStdin>,
    reader: FrameReader,
    last_used: Instant,
    rpc_version: RpcVersion,
}

impl ActiveWorker {
    /// Hard-kills the worker and reaps the reader thread. Reader thread owns
    /// the pipe, so it unblocks as soon as the killed child's stdout closes.
    fn terminate(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.reader.close();
    }

    fn shutdown(mut self) {
        if let Ok(frame) = self.rpc_version.encode_request(&WorkerRequest::Shutdown) {
            let _ = write_frame(&mut self.stdin, &frame);
        }
        self.terminate();
    }
}

pub struct PluginSupervisor {
    config: SupervisorConfig,
    workers: HashMap<String, ActiveWorker>,
    breakers: HashMap<String, BreakerState>,
    generations: HashMap<String, u64>,
}

impl Drop for PluginSupervisor {
    fn drop(&mut self) {
        self.unload_all();
    }
}

impl PluginSupervisor {
    pub fn new(config: SupervisorConfig) -> Self {
        Self {
            config,
            workers: HashMap::new(),
            breakers: HashMap::new(),
            generations: HashMap::new(),
        }
    }

    pub fn active_worker_count(&self) -> usize {
        self.workers.len()
    }

    pub fn next_generation(&mut self, plugin_id: &str) -> u64 {
        let entry = self.generations.entry(plugin_id.to_owned()).or_insert(0);
        *entry += 1;
        *entry
    }

    pub fn is_breaker_open(&self, plugin_id: &str) -> bool {
        self.breakers
            .get(plugin_id)
            .and_then(|b| b.open_until)
            .is_some_and(|until| Instant::now() < until)
    }

    /// Consecutive failures recorded for `plugin_id`'s circuit breaker.
    pub fn breaker_failures(&self, plugin_id: &str) -> u32 {
        self.breakers
            .get(plugin_id)
            .map_or(0, |b| b.consecutive_failures)
    }

    pub fn reset_breaker(&mut self, plugin_id: &str) {
        self.breakers.remove(plugin_id);
    }

    pub fn unload_plugin(&mut self, plugin_id: &str) {
        if let Some(worker) = self.workers.remove(plugin_id) {
            worker.shutdown();
        }
        self.breakers.remove(plugin_id);
    }

    pub fn unload_all(&mut self) {
        let drained: Vec<_> = self.workers.drain().collect();
        for (_, worker) in drained {
            worker.shutdown();
        }
    }

    pub fn reap_idle(&mut self) -> usize {
        let now = Instant::now();
        let expired: Vec<String> = self
            .workers
            .iter()
            .filter(|(_, w)| now.duration_since(w.last_used) >= self.config.idle_timeout)
            .map(|(id, _)| id.clone())
            .collect();
        let count = expired.len();
        for id in expired {
            if let Some(worker) = self.workers.remove(&id) {
                worker.shutdown();
            }
        }
        count
    }

    #[allow(clippy::too_many_arguments)]
    pub fn query<H: HttpTransport, A: HostActionSink>(
        &mut self,
        plugin_id: &str,
        source: WorkerSource<'_>,
        manifest_version: u16,
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        generation: u64,
        scope_id: &str,
        query: &str,
        limit: u16,
        timeout: Option<Duration>,
        broker: &mut CapabilityBroker<H, A>,
    ) -> Result<Vec<DynamicPluginItem>, String> {
        let resp = self.invoke(
            plugin_id,
            source,
            manifest_version,
            permissions,
            settings,
            WorkerRequest::Query {
                generation,
                scope_id: scope_id.to_owned(),
                query: query.to_owned(),
                limit,
            },
            timeout.unwrap_or(self.config.query_timeout),
            broker,
        )?;
        match resp {
            WorkerResponse::QueryResult { items, .. } => Ok(items),
            WorkerResponse::Error { message, .. } => Err(message),
            _ => Err("插件工作进程返回了非预期的响应类型".to_owned()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute<H: HttpTransport, A: HostActionSink>(
        &mut self,
        plugin_id: &str,
        source: WorkerSource<'_>,
        manifest_version: u16,
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        generation: u64,
        command_id: &str,
        argument: &str,
        broker: &mut CapabilityBroker<H, A>,
    ) -> Result<DynamicActionOutcome, String> {
        let resp = self.invoke(
            plugin_id,
            source,
            manifest_version,
            permissions,
            settings,
            WorkerRequest::Execute {
                generation,
                command_id: command_id.to_owned(),
                argument: argument.to_owned(),
            },
            self.config.execute_timeout,
            broker,
        )?;
        match resp {
            WorkerResponse::ExecuteResult { outcome, .. } => Ok(outcome),
            WorkerResponse::Error { message, .. } => Err(message),
            _ => Err("插件工作进程返回了非预期的响应类型".to_owned()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn query_cancellable<H: HttpTransport, A: HostActionSink>(
        &mut self,
        plugin_id: &str,
        source: WorkerSource<'_>,
        manifest_version: u16,
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        generation: u64,
        scope_id: &str,
        query: &str,
        limit: u16,
        timeout: Option<Duration>,
        broker: &mut CapabilityBroker<H, A>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<DynamicPluginItem>, String> {
        let resp = self.invoke_with_cancel(
            plugin_id,
            source,
            manifest_version,
            permissions,
            settings,
            WorkerRequest::Query {
                generation,
                scope_id: scope_id.to_owned(),
                query: query.to_owned(),
                limit,
            },
            timeout.unwrap_or(self.config.query_timeout),
            broker,
            cancel,
        )?;
        match resp {
            WorkerResponse::QueryResult { items, .. } => Ok(items),
            WorkerResponse::Error { message, .. } => Err(message),
            _ => Err("plugin returned an unexpected query response".to_owned()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_cancellable<H: HttpTransport, A: HostActionSink>(
        &mut self,
        plugin_id: &str,
        source: WorkerSource<'_>,
        manifest_version: u16,
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        generation: u64,
        command_id: &str,
        argument: &str,
        broker: &mut CapabilityBroker<H, A>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<DynamicActionOutcome, String> {
        let resp = self.invoke_with_cancel(
            plugin_id,
            source,
            manifest_version,
            permissions,
            settings,
            WorkerRequest::Execute {
                generation,
                command_id: command_id.to_owned(),
                argument: argument.to_owned(),
            },
            self.config.execute_timeout,
            broker,
            cancel,
        )?;
        match resp {
            WorkerResponse::ExecuteResult { outcome, .. } => Ok(outcome),
            WorkerResponse::Error { message, .. } => Err(message),
            _ => Err("plugin returned an unexpected execute response".to_owned()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ensure_worker(
        &mut self,
        plugin_id: &str,
        source: WorkerSource<'_>,
        manifest_version: u16,
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        timeout: Duration,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        if self.workers.contains_key(plugin_id) {
            return Ok(());
        }
        let rpc_version = RpcVersion::select(source, manifest_version);
        let program = match source {
            WorkerSource::Wasm(_) => self.config.worker_binary.clone(),
            WorkerSource::Native(path) => path.to_path_buf(),
        };
        if !program.exists() {
            return Err(format!("未找到插件工作进程 `{}`", program.display()));
        }
        while self.workers.len() >= self.config.max_active_workers.max(1) {
            let lru_id = self
                .workers
                .iter()
                .min_by_key(|(_, w)| w.last_used)
                .map(|(id, _)| id.clone());
            if let Some(id) = lru_id {
                if let Some(worker) = self.workers.remove(&id) {
                    worker.shutdown();
                }
            } else {
                break;
            }
        }

        let mut cmd = Command::new(&program);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动插件工作进程失败: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "无法接管插件工作进程 stdin".to_owned())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "无法接管插件工作进程 stdout".to_owned())?;
        let mut stdin = BufWriter::new(stdin);
        let stdout = BufReader::new(stdout);

        let init = match source {
            WorkerSource::Wasm(wasm_bytes) => WorkerRequest::Init {
                plugin_id: plugin_id.to_owned(),
                wasm_bytes: wasm_bytes.to_vec(),
                permissions: permissions.clone(),
                settings: settings.to_vec(),
            },
            WorkerSource::Native(_) => WorkerRequest::InitNative {
                plugin_id: plugin_id.to_owned(),
                permissions: permissions.clone(),
                settings: settings.to_vec(),
            },
        };
        let init_frame = match rpc_version.encode_request(&init) {
            Ok(frame) => frame,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("初始化插件工作进程失败: {err}"));
            }
        };
        if let Err(err) = write_frame(&mut stdin, &init_frame) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("初始化插件工作进程失败: {err}"));
        }
        let mut reader = FrameReader::spawn(stdout);
        let ready = reader.recv_until(Instant::now() + timeout, cancel);
        match ready {
            Ok(Some(frame)) => match WorkerResponse::decode(&frame) {
                Ok(WorkerResponse::Ready) => {
                    self.workers.insert(
                        plugin_id.to_owned(),
                        ActiveWorker {
                            child,
                            stdin,
                            reader,
                            last_used: Instant::now(),
                            rpc_version,
                        },
                    );
                    Ok(())
                }
                Ok(WorkerResponse::Error { message, .. }) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    reader.close();
                    Err(message)
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    reader.close();
                    Err("插件工作进程初始化响应无效".to_owned())
                }
            },
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                reader.close();
                Err(PLUGIN_INIT_FAILURE_MESSAGE.to_owned())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn invoke<H: HttpTransport, A: HostActionSink>(
        &mut self,
        plugin_id: &str,
        source: WorkerSource<'_>,
        manifest_version: u16,
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        request: WorkerRequest,
        timeout: Duration,
        broker: &mut CapabilityBroker<H, A>,
    ) -> Result<WorkerResponse, String> {
        self.invoke_with_cancel(
            plugin_id,
            source,
            manifest_version,
            permissions,
            settings,
            request,
            timeout,
            broker,
            &|| false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn invoke_with_cancel<H: HttpTransport, A: HostActionSink>(
        &mut self,
        plugin_id: &str,
        source: WorkerSource<'_>,
        manifest_version: u16,
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        request: WorkerRequest,
        timeout: Duration,
        broker: &mut CapabilityBroker<H, A>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<WorkerResponse, String> {
        if self.is_breaker_open(plugin_id) {
            return Err(PLUGIN_BREAKER_OPEN_MESSAGE.to_owned());
        }
        if cancel() {
            return Err("plugin call cancelled".to_owned());
        }
        if let Err(err) = self.ensure_worker(
            plugin_id,
            source,
            manifest_version,
            permissions,
            settings,
            timeout,
            cancel,
        ) {
            if cancel() {
                return Err("plugin call cancelled".to_owned());
            }
            self.record_failure(plugin_id);
            return Err(err);
        }
        let mut worker = match self.workers.remove(plugin_id) {
            Some(w) => w,
            None => return Err("插件工作进程不可用".to_owned()),
        };

        let expected_generation = request_generation(&request);
        let request_frame = match worker.rpc_version.encode_request(&request) {
            Ok(frame) => frame,
            Err(err) => {
                worker.shutdown();
                self.record_failure(plugin_id);
                return Err(format!("发送插件请求失败: {err}"));
            }
        };
        if let Err(err) = write_frame(&mut worker.stdin, &request_frame) {
            worker.shutdown();
            self.record_failure(plugin_id);
            return Err(format!("发送插件请求失败: {err}"));
        }

        let deadline = Instant::now() + timeout;
        loop {
            if cancel() {
                worker.terminate();
                return Err("plugin call cancelled".to_owned());
            }
            if Instant::now() >= deadline {
                worker.terminate();
                self.record_failure(plugin_id);
                return Err(PLUGIN_TIMEOUT_MESSAGE.to_owned());
            }
            match worker.reader.recv_until(deadline, cancel) {
                Ok(Some(frame)) => {
                    let resp = match WorkerResponse::decode(&frame) {
                        Ok(r) => r,
                        Err(err) => {
                            worker.terminate();
                            self.record_failure(plugin_id);
                            return Err(format!("插件返回协议错误: {err}"));
                        }
                    };
                    if let Some(got) = mismatched_generation(expected_generation, &resp) {
                        let expected = expected_generation.unwrap_or_default();
                        worker.last_used = Instant::now();
                        self.workers.insert(plugin_id.to_owned(), worker);
                        self.record_failure(plugin_id);
                        return Err(format!(
                            "插件返回协议错误: 响应 generation {got} 与在途请求 generation {expected} 不匹配"
                        ));
                    }
                    match resp {
                        WorkerResponse::HostCall { call_id, call } => {
                            let result = if Instant::now() >= deadline {
                                HostCapabilityResult::Failed(HOST_CALL_TIMEOUT_MESSAGE.to_owned())
                            } else {
                                broker.handle_call_with_deadline(call, deadline)
                            };
                            let reply = WorkerRequest::HostResult { call_id, result };
                            let reply_frame = match worker.rpc_version.encode_request(&reply) {
                                Ok(frame) => frame,
                                Err(err) => {
                                    worker.terminate();
                                    self.record_failure(plugin_id);
                                    return Err(format!("回写宿主能力结果失败: {err}"));
                                }
                            };
                            if let Err(err) = write_frame(&mut worker.stdin, &reply_frame) {
                                worker.terminate();
                                self.record_failure(plugin_id);
                                return Err(format!("回写宿主能力结果失败: {err}"));
                            }
                        }
                        WorkerResponse::Error { .. } => {
                            worker.last_used = Instant::now();
                            self.workers.insert(plugin_id.to_owned(), worker);
                            self.record_failure(plugin_id);
                            return Ok(resp);
                        }
                        other => {
                            worker.last_used = Instant::now();
                            self.workers.insert(plugin_id.to_owned(), worker);
                            self.record_success(plugin_id);
                            return Ok(other);
                        }
                    }
                }
                Ok(None) => {
                    worker.terminate();
                    self.record_failure(plugin_id);
                    return Err("插件工作进程意外退出".to_owned());
                }
                Err(FrameReadError::Cancelled) => {
                    worker.terminate();
                    return Err("plugin call cancelled".to_owned());
                }
                Err(FrameReadError::Timeout) => {
                    worker.terminate();
                    self.record_failure(plugin_id);
                    return Err(PLUGIN_TIMEOUT_MESSAGE.to_owned());
                }
                Err(FrameReadError::Io) => {
                    worker.terminate();
                    if cancel() {
                        return Err("plugin call cancelled".to_owned());
                    }
                    self.record_failure(plugin_id);
                    return Err(PLUGIN_TIMEOUT_OR_IO_MESSAGE.to_owned());
                }
            }
        }
    }

    fn record_failure(&mut self, plugin_id: &str) {
        let entry = self.breakers.entry(plugin_id.to_owned()).or_default();
        entry.consecutive_failures += 1;
        if entry.consecutive_failures >= self.config.breaker_threshold {
            entry.open_until = Some(Instant::now() + self.config.breaker_cooldown);
        }
    }

    fn record_success(&mut self, plugin_id: &str) {
        if let Some(entry) = self.breakers.get_mut(plugin_id) {
            entry.consecutive_failures = 0;
            entry.open_until = None;
        }
    }
}

fn request_generation(request: &WorkerRequest) -> Option<u64> {
    match request {
        WorkerRequest::Query { generation, .. } | WorkerRequest::Execute { generation, .. } => {
            Some(*generation)
        }
        _ => None,
    }
}

/// Returns the response generation when it does not match the in-flight
/// request generation. Only `QueryResult`, `ExecuteResult`, and `Error`
/// responses carry a generation; `HostCall` frames are untagged callbacks.
fn mismatched_generation(expected: Option<u64>, response: &WorkerResponse) -> Option<u64> {
    let expected = expected?;
    match response {
        WorkerResponse::QueryResult { generation, .. }
        | WorkerResponse::ExecuteResult { generation, .. }
        | WorkerResponse::Error { generation, .. }
            if *generation != expected =>
        {
            Some(*generation)
        }
        _ => None,
    }
}

enum ReadEvent {
    Frame(Vec<u8>),
    Eof,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameReadError {
    Cancelled,
    Timeout,
    Io,
}

/// One long-lived reader thread per worker feeding a bounded channel. Frames
/// are read sequentially off the worker's stdout while the supervisor waits
/// with `recv_timeout`, so timeouts and cancellation never abandon a thread.
struct FrameReader {
    rx: Option<mpsc::Receiver<ReadEvent>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl FrameReader {
    fn spawn<R: Read + Send + 'static>(mut reader: BufReader<R>) -> Self {
        let (tx, rx) = mpsc::sync_channel(2);
        let handle = thread::spawn(move || {
            loop {
                let (event, terminal) = match read_frame(&mut reader, MAX_RPC_FRAME_BYTES) {
                    Ok(Some(frame)) => (ReadEvent::Frame(frame), false),
                    Ok(None) => (ReadEvent::Eof, true),
                    Err(_) => (ReadEvent::Error, true),
                };
                if tx.send(event).is_err() || terminal {
                    break;
                }
            }
        });
        Self {
            rx: Some(rx),
            handle: Some(handle),
        }
    }

    fn recv_until(
        &self,
        deadline: Instant,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<u8>>, FrameReadError> {
        let Some(rx) = self.rx.as_ref() else {
            return Err(FrameReadError::Io);
        };
        loop {
            if cancel() {
                return Err(FrameReadError::Cancelled);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(FrameReadError::Timeout);
            }
            let wait = deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(10));
            match rx.recv_timeout(wait) {
                Ok(ReadEvent::Frame(frame)) => return Ok(Some(frame)),
                Ok(ReadEvent::Eof) => return Ok(None),
                Ok(ReadEvent::Error) => return Err(FrameReadError::Io),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(FrameReadError::Io),
            }
        }
    }

    /// Drops the receiver (so a reader blocked on channel capacity unblocks)
    /// and joins the reader thread. Call only after the child has been killed
    /// or after all frames have been drained.
    fn close(&mut self) {
        let _ = self.rx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_requests() -> Vec<WorkerRequest> {
        vec![
            WorkerRequest::InitNative {
                plugin_id: "com.example.native".to_owned(),
                permissions: PluginPermissions::default(),
                settings: vec![("key".to_owned(), "value".to_owned())],
            },
            WorkerRequest::Init {
                plugin_id: "com.example.wasm".to_owned(),
                wasm_bytes: vec![0, 97, 115, 109],
                permissions: PluginPermissions::default(),
                settings: Vec::new(),
            },
            WorkerRequest::Query {
                generation: 9,
                scope_id: "find".to_owned(),
                query: "hello".to_owned(),
                limit: 12,
            },
            WorkerRequest::Execute {
                generation: 10,
                command_id: "open".to_owned(),
                argument: "arg".to_owned(),
            },
            WorkerRequest::HostResult {
                call_id: 3,
                result: HostCapabilityResult::OkUnit,
            },
            WorkerRequest::Shutdown,
        ]
    }

    #[test]
    fn rpc_version_follows_worker_kind_and_manifest_version() {
        let native = std::path::Path::new("worker.exe");
        for manifest_version in [1u16, 2, 3, 4] {
            assert_eq!(
                RpcVersion::select(WorkerSource::Native(native), manifest_version),
                RpcVersion::V3,
                "native manifest v{manifest_version}"
            );
        }
        for manifest_version in [5u16, 6] {
            assert_eq!(
                RpcVersion::select(WorkerSource::Native(native), manifest_version),
                RpcVersion::V4,
                "native manifest v{manifest_version}"
            );
        }
        let wasm = [0u8; 4];
        for manifest_version in [1u16, 4, 5] {
            assert_eq!(
                RpcVersion::select(WorkerSource::Wasm(&wasm), manifest_version),
                RpcVersion::V4,
                "wasm manifest v{manifest_version}"
            );
        }
    }

    #[test]
    fn every_request_frame_carries_the_negotiated_version() {
        let native = std::path::Path::new("worker.exe");
        let wasm = [0u8; 4];
        let v3_native = RpcVersion::select(WorkerSource::Native(native), 4);
        let v4_native = RpcVersion::select(WorkerSource::Native(native), 5);
        let v4_wasm = RpcVersion::select(WorkerSource::Wasm(&wasm), 4);
        for (version, expected_wire) in [
            (v3_native, RPC_PROTOCOL_VERSION_V3),
            (v4_native, RPC_PROTOCOL_VERSION_V4),
            (v4_wasm, RPC_PROTOCOL_VERSION_V4),
        ] {
            for request in sample_requests() {
                let frame = version
                    .encode_request(&request)
                    .expect("negotiated request encodes");
                assert_eq!(u16::from_le_bytes([frame[0], frame[1]]), expected_wire);
                assert_eq!(
                    WorkerRequest::decode(&frame).expect("frame decodes"),
                    request
                );
                assert_eq!(&frame[..2], &version.wire().to_le_bytes());
            }
        }
    }

    #[test]
    fn response_generation_must_match_the_in_flight_request() {
        assert_eq!(
            request_generation(&WorkerRequest::Query {
                generation: 7,
                scope_id: "s".into(),
                query: "q".into(),
                limit: 5,
            }),
            Some(7)
        );
        assert_eq!(
            request_generation(&WorkerRequest::Execute {
                generation: 8,
                command_id: "c".into(),
                argument: "a".into(),
            }),
            Some(8)
        );
        assert_eq!(request_generation(&WorkerRequest::Shutdown), None);

        let query = WorkerResponse::QueryResult {
            generation: 7,
            items: Vec::new(),
        };
        assert_eq!(mismatched_generation(Some(7), &query), None);
        assert_eq!(
            mismatched_generation(
                Some(7),
                &WorkerResponse::QueryResult {
                    generation: 6,
                    items: Vec::new(),
                }
            ),
            Some(6)
        );
        assert_eq!(
            mismatched_generation(
                Some(8),
                &WorkerResponse::ExecuteResult {
                    generation: 9,
                    outcome: DynamicActionOutcome {
                        status: String::new(),
                        copy_text: None,
                        open_url: None,
                        notify_title: None,
                        notify_body: None,
                    },
                }
            ),
            Some(9)
        );
        assert_eq!(
            mismatched_generation(
                Some(7),
                &WorkerResponse::Error {
                    generation: 6,
                    code: "E".into(),
                    message: "stale".into(),
                }
            ),
            Some(6)
        );
        assert_eq!(
            mismatched_generation(
                Some(7),
                &WorkerResponse::Error {
                    generation: 7,
                    code: "E".into(),
                    message: "current".into(),
                }
            ),
            None
        );
        assert_eq!(mismatched_generation(Some(7), &WorkerResponse::Ready), None);
        assert_eq!(
            mismatched_generation(
                Some(7),
                &WorkerResponse::HostCall {
                    call_id: 1,
                    call: pipit_protocol::rpc::HostCapabilityCall::GetSetting { key: "k".into() },
                }
            ),
            None
        );
        assert_eq!(mismatched_generation(None, &query), None);
    }

    #[test]
    fn frame_reader_streams_frames_from_one_long_lived_thread() {
        use std::{
            io::{Cursor, Read},
            sync::{Arc, Mutex},
        };

        struct RecordingReader {
            inner: Cursor<Vec<u8>>,
            thread_ids: Arc<Mutex<Vec<thread::ThreadId>>>,
        }

        impl Read for RecordingReader {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.thread_ids.lock().unwrap().push(thread::current().id());
                self.inner.read(buf)
            }
        }

        let mut bytes = Vec::new();
        for value in 0..8u8 {
            write_frame(&mut bytes, &[value; 4]).expect("encode frame");
        }
        let thread_ids = Arc::new(Mutex::new(Vec::new()));
        let mut reader = FrameReader::spawn(BufReader::new(RecordingReader {
            inner: Cursor::new(bytes),
            thread_ids: Arc::clone(&thread_ids),
        }));
        let deadline = Instant::now() + Duration::from_secs(2);
        for value in 0..8u8 {
            assert_eq!(
                reader.recv_until(deadline, &|| false),
                Ok(Some(vec![value; 4]))
            );
        }
        assert_eq!(reader.recv_until(deadline, &|| false), Ok(None));
        reader.close();

        let ids = thread_ids.lock().unwrap();
        assert!(!ids.is_empty());
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(
            unique.len(),
            1,
            "all frames must be read by the worker's single reader thread"
        );
    }

    struct GatedReader {
        gate: std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
        dropped: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Read for GatedReader {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            let (lock, condvar) = &*self.gate;
            let mut open = lock.lock().unwrap();
            while !*open {
                open = condvar.wait(open).unwrap();
            }
            Ok(0)
        }
    }

    impl Drop for GatedReader {
        fn drop(&mut self) {
            self.dropped
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn frame_reader_timeout_and_cancel_leave_no_reader_thread_alive() {
        use std::sync::{
            Arc, Condvar, Mutex,
            atomic::{AtomicUsize, Ordering},
        };

        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let dropped = Arc::new(AtomicUsize::new(0));
        let mut reader = FrameReader::spawn(BufReader::new(GatedReader {
            gate: Arc::clone(&gate),
            dropped: Arc::clone(&dropped),
        }));

        let started = Instant::now();
        assert_eq!(
            reader.recv_until(started + Duration::from_millis(30), &|| false),
            Err(FrameReadError::Timeout)
        );
        assert!(started.elapsed() >= Duration::from_millis(25));
        assert_eq!(
            reader.recv_until(Instant::now() + Duration::from_secs(1), &|| true),
            Err(FrameReadError::Cancelled)
        );

        // Killing the worker closes its stdout pipe, which unblocks the reader;
        // here releasing the gate simulates that EOF so close can join it.
        let (lock, condvar) = &*gate;
        *lock.lock().unwrap() = true;
        condvar.notify_all();
        reader.close();
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the reader thread must exit and drop its stream on close"
        );
    }

    #[test]
    fn closing_frame_reader_unblocks_a_full_channel_without_deadlock() {
        let mut bytes = Vec::new();
        for value in 0..16u8 {
            write_frame(&mut bytes, &[value; 8]).expect("encode frame");
        }
        let mut reader = FrameReader::spawn(BufReader::new(std::io::Cursor::new(bytes)));
        let started = Instant::now();
        // Never receive: the reader is blocked either on the bounded channel or
        // in read; dropping the receiver and joining must still finish.
        reader.close();
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "close must not deadlock on a worker that floods frames: {:?}",
            started.elapsed()
        );
    }

    #[cfg(windows)]
    mod native_worker_tests {
        use super::*;
        use pipit_capability_broker::{HttpTransport, NullActionSink, NullHttpTransport};
        use std::{
            path::Path,
            sync::{Arc, Mutex},
        };

        const FAKE_WORKER_SCRIPT: &str = r##"param([string]$Mode)
$ErrorActionPreference = 'Stop'
$script:stdin = [Console]::OpenStandardInput()
$script:stdout = [Console]::OpenStandardOutput()

function Read-Exact([int]$count) {
  $buf = New-Object byte[] $count
  $offset = 0
  while ($offset -lt $count) {
    $n = $script:stdin.Read($buf, $offset, $count - $offset)
    if ($n -le 0) { return $null }
    $offset += $n
  }
  return ,$buf
}

function Read-Frame {
  $lenBytes = Read-Exact 4
  if ($null -eq $lenBytes) { return $null }
  $len = [BitConverter]::ToUInt32($lenBytes, 0)
  return ,(Read-Exact ([int]$len))
}

function Add-U16($list, [uint16]$value) {
  $list.AddRange([BitConverter]::GetBytes($value))
}

function Add-U64($list, [uint64]$value) {
  $list.AddRange([BitConverter]::GetBytes($value))
}

function Add-Str($list, [string]$value) {
  $bytes = [System.Text.Encoding]::UTF8.GetBytes($value)
  $list.AddRange([BitConverter]::GetBytes([uint32]$bytes.Length))
  $list.AddRange($bytes)
}

function Write-Frame([byte[]]$payload) {
  $header = [BitConverter]::GetBytes([uint32]$payload.Length)
  $script:stdout.Write($header, 0, 4)
  $script:stdout.Write($payload, 0, $payload.Length)
  $script:stdout.Flush()
}

function Write-Query-Result([uint16]$version, [uint64]$generation, [string]$title) {
  $reply = New-Object System.Collections.Generic.List[byte]
  Add-U16 $reply $version
  $reply.Add([byte]2)
  Add-U64 $reply $generation
  Add-U16 $reply ([uint16]1)
  Add-Str $reply 'item'
  Add-Str $reply $title
  Add-Str $reply ''
  Add-Str $reply 'code'
  Add-Str $reply 'copy_text'
  Add-Str $reply 'ok'
  Add-Str $reply ''
  Write-Frame $reply.ToArray()
}

$init = Read-Frame
if ($null -eq $init) { exit 0 }
$version = [BitConverter]::ToUInt16($init, 0)
$ready = New-Object System.Collections.Generic.List[byte]
Add-U16 $ready $version
$ready.Add([byte]1)
Write-Frame $ready.ToArray()

$queryCount = 0
while ($true) {
  $frame = Read-Frame
  if ($null -eq $frame) { break }
  $frameVersion = [BitConverter]::ToUInt16($frame, 0)
  $tag = $frame[2]
  if ($tag -eq 5) { break }
  if ($tag -eq 2) {
    $generation = [BitConverter]::ToUInt64($frame, 3)
    $queryCount++
    if ($Mode -eq 'mismatch') {
      if ($queryCount -eq 1) {
        Write-Query-Result $frameVersion ($generation + 1) 'wrong-generation'
      } else {
        Write-Query-Result $frameVersion $generation 'kept-alive'
      }
    } elseif ($Mode -eq 'hostcall') {
      Start-Sleep -Milliseconds 200
      $call = New-Object System.Collections.Generic.List[byte]
      Add-U16 $call $frameVersion
      $call.Add([byte]4)
      Add-U64 $call ([uint64]7)
      $call.Add([byte]5)
      Add-Str $call 'GET'
      Add-Str $call 'https://example.com/'
      for ($i = 0; $i -lt 4; $i++) { $call.Add([byte]0) }
      Write-Frame $call.ToArray()
      $hostResult = Read-Frame
      if ($null -eq $hostResult) { break }
      Write-Query-Result $frameVersion $generation 'after-hostcall'
    } else {
      Write-Query-Result $frameVersion $generation 'unexpected-mode'
    }
  }
}
"##;

        fn fake_worker(dir: &Path, mode: &str) -> PathBuf {
            let script_path = dir.join("fake_worker.ps1");
            std::fs::write(&script_path, FAKE_WORKER_SCRIPT).expect("write fake worker script");
            let cmd_path = dir.join("fake_worker.cmd");
            let cmd = format!(
                "@echo off\r\n\"%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\" -Mode {}\r\n",
                script_path.display(),
                mode
            );
            std::fs::write(&cmd_path, cmd).expect("write fake worker wrapper");
            cmd_path
        }

        fn test_dir(name: &str) -> PathBuf {
            let dir =
                std::env::temp_dir().join(format!("pipit-sup-unit-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create test dir");
            dir
        }

        fn supervisor_with_worker(worker: PathBuf, query_timeout: Duration) -> PluginSupervisor {
            PluginSupervisor::new(SupervisorConfig {
                worker_binary: worker,
                idle_timeout: Duration::from_secs(30),
                query_timeout,
                execute_timeout: Duration::from_secs(5),
                max_active_workers: 1,
                breaker_threshold: 5,
                breaker_cooldown: Duration::from_secs(30),
            })
        }

        #[test]
        fn generation_mismatch_is_protocol_error_and_keeps_worker_alive() {
            let dir = test_dir("mismatch");
            let worker = fake_worker(&dir, "mismatch");
            let mut sup = supervisor_with_worker(worker.clone(), Duration::from_secs(10));
            let mut broker = CapabilityBroker::new(
                "com.test.mismatch".into(),
                PluginPermissions::default(),
                HashMap::new(),
                dir.clone(),
                NullHttpTransport,
                NullActionSink,
            );
            let permissions = PluginPermissions::default();

            let error = sup
                .query(
                    "com.test.mismatch",
                    WorkerSource::Native(&worker),
                    4,
                    &permissions,
                    &[],
                    1,
                    "s",
                    "q",
                    5,
                    None,
                    &mut broker,
                )
                .expect_err("mismatched response generation must be rejected");
            assert!(
                error.contains("generation") && error.contains("协议错误"),
                "unexpected error: {error}"
            );
            assert_eq!(
                sup.active_worker_count(),
                1,
                "a generation mismatch is a protocol error, not a worker crash"
            );

            // The script only returns a matching generation on its second query
            // in the same process, proving the worker was kept alive.
            let items = sup
                .query(
                    "com.test.mismatch",
                    WorkerSource::Native(&worker),
                    4,
                    &permissions,
                    &[],
                    2,
                    "s",
                    "q",
                    5,
                    None,
                    &mut broker,
                )
                .expect("same worker serves the next query");
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].title, "kept-alive");
            sup.unload_all();
            let _ = std::fs::remove_dir_all(&dir);
        }

        struct RecordingSleepHttp {
            timeouts_ms: Arc<Mutex<Vec<u32>>>,
            delay: Duration,
        }

        impl HttpTransport for RecordingSleepHttp {
            fn send(
                &mut self,
                _method: &str,
                _url: &str,
                _body: &[u8],
                _content_type: Option<&str>,
                timeout_ms: u32,
                _max_bytes: usize,
            ) -> Result<(u16, Vec<u8>), String> {
                self.timeouts_ms.lock().unwrap().push(timeout_ms);
                std::thread::sleep(self.delay);
                Ok((200, b"ok".to_vec()))
            }
        }

        #[test]
        fn host_call_receives_remaining_query_budget() {
            let dir = test_dir("host-budget");
            let worker = fake_worker(&dir, "hostcall");
            let timeouts_ms = Arc::new(Mutex::new(Vec::new()));
            let query_timeout = Duration::from_millis(3_000);
            let mut sup = supervisor_with_worker(worker.clone(), query_timeout);
            let permissions = PluginPermissions {
                network: vec!["example.com".into()],
                ..Default::default()
            };
            let mut broker = CapabilityBroker::new(
                "com.test.hostcall".into(),
                permissions.clone(),
                HashMap::new(),
                dir.clone(),
                RecordingSleepHttp {
                    timeouts_ms: Arc::clone(&timeouts_ms),
                    delay: Duration::from_millis(10),
                },
                NullActionSink,
            );

            let items = sup
                .query(
                    "com.test.hostcall",
                    WorkerSource::Native(&worker),
                    4,
                    &permissions,
                    &[],
                    1,
                    "s",
                    "q",
                    5,
                    Some(query_timeout),
                    &mut broker,
                )
                .expect("fast enough host call succeeds");
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].title, "after-hostcall");
            assert_eq!(sup.active_worker_count(), 1);

            let recorded = timeouts_ms.lock().unwrap();
            assert_eq!(recorded.len(), 1);
            assert!(
                (1..=2_900).contains(&recorded[0]),
                "HTTP timeout must use the remaining query budget, got {}ms",
                recorded[0]
            );
            sup.unload_all();
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn breaker_failures_counts_consecutive_failures() {
        let mut supervisor = PluginSupervisor::new(SupervisorConfig {
            breaker_threshold: 2,
            ..SupervisorConfig::default()
        });
        assert_eq!(supervisor.breaker_failures("com.example.a"), 0);
        supervisor.record_failure("com.example.a");
        assert_eq!(supervisor.breaker_failures("com.example.a"), 1);
        assert!(!supervisor.is_breaker_open("com.example.a"));
        supervisor.record_failure("com.example.a");
        assert_eq!(supervisor.breaker_failures("com.example.a"), 2);
        assert!(supervisor.is_breaker_open("com.example.a"));
    }
}
