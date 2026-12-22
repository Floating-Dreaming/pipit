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
    io::{BufReader, BufWriter},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use pipit_capability_broker::{CapabilityBroker, HostActionSink, HttpTransport};
use pipit_protocol::{
    plugin::PluginPermissions,
    rpc::{
        DynamicActionOutcome, DynamicPluginItem, MAX_RPC_FRAME_BYTES, WorkerRequest,
        WorkerResponse, read_frame, write_frame,
    },
};

#[derive(Clone, Copy)]
pub enum WorkerSource<'a> {
    Wasm(&'a [u8]),
    Native(&'a std::path::Path),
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
    stdout: BufReader<ChildStdout>,
    last_used: Instant,
}

impl ActiveWorker {
    fn shutdown(mut self) {
        let _ = write_frame(&mut self.stdin, &WorkerRequest::Shutdown.encode());
        let _ = self.child.kill();
        let _ = self.child.wait();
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
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        generation: u64,
        scope_id: &str,
        query: &str,
        limit: u16,
        broker: &mut CapabilityBroker<H, A>,
    ) -> Result<Vec<DynamicPluginItem>, String> {
        let resp = self.invoke(
            plugin_id,
            source,
            permissions,
            settings,
            WorkerRequest::Query {
                generation,
                scope_id: scope_id.to_owned(),
                query: query.to_owned(),
                limit,
            },
            self.config.query_timeout,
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
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        generation: u64,
        scope_id: &str,
        query: &str,
        limit: u16,
        broker: &mut CapabilityBroker<H, A>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<DynamicPluginItem>, String> {
        let resp = self.invoke_with_cancel(
            plugin_id,
            source,
            permissions,
            settings,
            WorkerRequest::Query {
                generation,
                scope_id: scope_id.to_owned(),
                query: query.to_owned(),
                limit,
            },
            self.config.query_timeout,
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

    fn ensure_worker(
        &mut self,
        plugin_id: &str,
        source: WorkerSource<'_>,
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        if self.workers.contains_key(plugin_id) {
            return Ok(());
        }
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
        if let Err(err) = write_frame(&mut stdin, &init.encode()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("初始化插件工作进程失败: {err}"));
        }
        let ready = read_frame_until(stdout, Instant::now() + self.config.query_timeout, cancel);
        match ready {
            Ok((returned_stdout, Some(frame))) => match WorkerResponse::decode(&frame) {
                Ok(WorkerResponse::Ready) => {
                    self.workers.insert(
                        plugin_id.to_owned(),
                        ActiveWorker {
                            child,
                            stdin,
                            stdout: returned_stdout,
                            last_used: Instant::now(),
                        },
                    );
                    Ok(())
                }
                Ok(WorkerResponse::Error { message, .. }) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    Err(message)
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    Err("插件工作进程初始化响应无效".to_owned())
                }
            },
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                Err("插件工作进程初始化超时或意外退出".to_owned())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn invoke<H: HttpTransport, A: HostActionSink>(
        &mut self,
        plugin_id: &str,
        source: WorkerSource<'_>,
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        request: WorkerRequest,
        timeout: Duration,
        broker: &mut CapabilityBroker<H, A>,
    ) -> Result<WorkerResponse, String> {
        self.invoke_with_cancel(
            plugin_id,
            source,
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
        permissions: &PluginPermissions,
        settings: &[(String, String)],
        request: WorkerRequest,
        timeout: Duration,
        broker: &mut CapabilityBroker<H, A>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<WorkerResponse, String> {
        if self.is_breaker_open(plugin_id) {
            return Err("该插件因连续失败已暂时熔断，请稍后重试".to_owned());
        }
        if cancel() {
            return Err("plugin call cancelled".to_owned());
        }
        if let Err(err) = self.ensure_worker(plugin_id, source, permissions, settings, cancel) {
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

        if let Err(err) = write_frame(&mut worker.stdin, &request.encode()) {
            worker.shutdown();
            self.record_failure(plugin_id);
            return Err(format!("发送插件请求失败: {err}"));
        }

        let deadline = Instant::now() + timeout;
        let mut stdout = worker.stdout;
        loop {
            if cancel() {
                let _ = worker.child.kill();
                let _ = worker.child.wait();
                return Err("plugin call cancelled".to_owned());
            }
            if Instant::now() >= deadline {
                // Hard kill hung worker without waiting for reader thread.
                let _ = worker.child.kill();
                let _ = worker.child.wait();
                self.record_failure(plugin_id);
                return Err("插件执行超时，已强制终止工作进程".to_owned());
            }
            match read_frame_until(stdout, deadline, cancel) {
                Ok((next_stdout, Some(frame))) => {
                    stdout = next_stdout;
                    let resp = match WorkerResponse::decode(&frame) {
                        Ok(r) => r,
                        Err(err) => {
                            let _ = worker.child.kill();
                            let _ = worker.child.wait();
                            self.record_failure(plugin_id);
                            return Err(format!("插件返回协议错误: {err}"));
                        }
                    };
                    match resp {
                        WorkerResponse::HostCall { call_id, call } => {
                            let result = broker.handle_call(call);
                            let reply = WorkerRequest::HostResult { call_id, result };
                            if let Err(err) = write_frame(&mut worker.stdin, &reply.encode()) {
                                let _ = worker.child.kill();
                                let _ = worker.child.wait();
                                self.record_failure(plugin_id);
                                return Err(format!("回写宿主能力结果失败: {err}"));
                            }
                        }
                        WorkerResponse::Error { .. } => {
                            worker.stdout = stdout;
                            worker.last_used = Instant::now();
                            self.workers.insert(plugin_id.to_owned(), worker);
                            self.record_failure(plugin_id);
                            return Ok(resp);
                        }
                        other => {
                            worker.stdout = stdout;
                            worker.last_used = Instant::now();
                            self.workers.insert(plugin_id.to_owned(), worker);
                            self.record_success(plugin_id);
                            return Ok(other);
                        }
                    }
                }
                Ok((_, None)) => {
                    let _ = worker.child.kill();
                    let _ = worker.child.wait();
                    self.record_failure(plugin_id);
                    return Err("插件工作进程意外退出".to_owned());
                }
                Err(_) => {
                    let _ = worker.child.kill();
                    let _ = worker.child.wait();
                    if cancel() {
                        return Err("plugin call cancelled".to_owned());
                    }
                    self.record_failure(plugin_id);
                    return Err("插件执行超时或读取失败，已强制终止工作进程".to_owned());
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

fn read_frame_until(
    mut reader: BufReader<ChildStdout>,
    deadline: Instant,
    cancel: &dyn Fn() -> bool,
) -> Result<(BufReader<ChildStdout>, Option<Vec<u8>>), ()> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = read_frame(&mut reader, MAX_RPC_FRAME_BYTES).ok();
        let _ = tx.send((reader, res));
    });
    loop {
        if cancel() {
            return Err(());
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(());
        }
        let wait = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(10));
        match rx.recv_timeout(wait) {
            Ok((reader, Some(frame))) => return Ok((reader, frame)),
            Ok((reader, None)) => return Ok((reader, None)),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(()),
        }
    }
}
