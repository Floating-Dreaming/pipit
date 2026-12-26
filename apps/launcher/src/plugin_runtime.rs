//! Centralized plugin runtime lifecycle manager.
//!
//! Owns:
//! - Lazy out-of-process WASM worker supervisor (`PluginSupervisor`)
//! - Enabled-only decoded ZIP `assets/icon.png` raster cache (`48×48` RGBA)
//! - Enabled-only secret-key existence cache (avoiding repeated DPAPI reads)
//! - Host capability broker adapters (WinHTTP + non-blocking notifications + clipboard)

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
};

use pipit_capability_broker::{CapabilityBroker, HostActionSink, HttpTransport};
use pipit_platform_windows::{icons, send_http_request, show_notification};
use pipit_plugin_supervisor::{PluginSupervisor, SupervisorConfig, WorkerSource};
use pipit_protocol::{
    rpc::{
        DynamicActionOutcome, DynamicPluginItem, ProcessControlInfo, ProcessLaunchRequest,
        SystemActionKind, WindowControlAction, WindowControlInfo,
    },
    view::IconImage,
};

use crate::plugin_packages::{self, InstalledPlugin, PluginSettingsCache};

struct WinHttpTransport;

impl HttpTransport for WinHttpTransport {
    fn send(
        &mut self,
        method: &str,
        url: &str,
        body: &[u8],
        content_type: Option<&str>,
        timeout_ms: u32,
        max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        send_http_request(method, url, body, content_type, timeout_ms, max_bytes)
    }
}

struct HostSink;

impl HostActionSink for HostSink {
    fn spawn_process(&mut self, request: &ProcessLaunchRequest) -> Result<(), String> {
        launch_plugin_process(request)
    }

    fn notify(&mut self, title: &str, body: &str) -> Result<(), String> {
        show_notification(title, body)
    }

    fn copy_text(&mut self, text: &str) -> Result<(), String> {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| format!("无法访问系统剪贴板: {e}"))?;
        clipboard
            .set_text(text.to_owned())
            .map_err(|e| format!("写入剪贴板失败: {e}"))
    }

    fn list_windows(&mut self, limit: usize) -> Result<Vec<WindowControlInfo>, String> {
        Ok(pipit_platform_windows::list_windows(limit)
            .into_iter()
            .map(|window| WindowControlInfo {
                hwnd: window.hwnd as i64,
                title: window.title,
                process_name: window.process_name,
                pid: window.pid,
            })
            .collect())
    }

    fn control_window(
        &mut self,
        hwnd: i64,
        expected_title: &str,
        action: WindowControlAction,
    ) -> Result<(), String> {
        let target = if hwnd == 0 {
            pipit_platform_windows::last_foreground_window()
        } else {
            hwnd as isize
        };
        if target == 0 {
            return Err("找不到可用于窗口操作的目标窗口".to_owned());
        }
        if !expected_title.trim().is_empty()
            && !pipit_platform_windows::list_windows(500)
                .iter()
                .any(|window| window.hwnd == target && window.title == expected_title)
        {
            return Err("目标窗口已关闭或标题已变化，操作已取消".to_owned());
        }
        match action {
            WindowControlAction::Focus => pipit_platform_windows::focus_window(target),
            WindowControlAction::Minimize => pipit_platform_windows::minimize_window(target),
            WindowControlAction::Maximize => pipit_platform_windows::maximize_window(target),
            WindowControlAction::Restore => pipit_platform_windows::restore_window(target),
            WindowControlAction::SnapLeft => pipit_platform_windows::snap_window_left(target),
            WindowControlAction::SnapRight => pipit_platform_windows::snap_window_right(target),
            WindowControlAction::SnapTopLeft => {
                pipit_platform_windows::snap_window_top_left(target)
            }
            WindowControlAction::SnapTopRight => {
                pipit_platform_windows::snap_window_top_right(target)
            }
            WindowControlAction::Center => pipit_platform_windows::center_window_on_monitor(target),
        }
    }

    fn list_processes(&mut self, limit: usize) -> Result<Vec<ProcessControlInfo>, String> {
        Ok(pipit_platform_windows::list_processes(limit)
            .into_iter()
            .map(|process| ProcessControlInfo {
                pid: process.pid,
                name: process.name,
            })
            .collect())
    }

    fn terminate_process(&mut self, pid: u32, expected_name: &str) -> Result<(), String> {
        let matches = pipit_platform_windows::list_processes(2000)
            .into_iter()
            .any(|process| process.pid == pid && process.name.eq_ignore_ascii_case(expected_name));
        if !matches {
            return Err("进程已退出或 PID 已被其他程序复用，操作已取消".to_owned());
        }
        if !pipit_platform_windows::confirm(
            "结束进程",
            &format!("确定结束进程 {expected_name} (PID {pid}) 吗？"),
        ) {
            return Err("用户已取消结束进程".to_owned());
        }
        pipit_platform_windows::terminate_process(pid)
    }

    fn system_action(
        &mut self,
        action: SystemActionKind,
        parameter: Option<&str>,
    ) -> Result<(), String> {
        match action {
            SystemActionKind::Lock => pipit_platform_windows::lock_workstation(),
            SystemActionKind::RecycleBin => pipit_platform_windows::open_recycle_bin(),
            SystemActionKind::EmptyRecycleBin => {
                self.confirm("清空回收站", "确定清空当前用户的回收站吗？")?;
                pipit_platform_windows::empty_recycle_bin()
            }
            SystemActionKind::Sleep => {
                self.confirm("睡眠", "确定让这台电脑进入睡眠状态吗？")?;
                pipit_platform_windows::sleep_system()
            }
            SystemActionKind::Restart => {
                self.confirm("重新启动", "确定立即重新启动 Windows 吗？")?;
                pipit_platform_windows::restart_system()
            }
            SystemActionKind::Shutdown => {
                self.confirm("关机", "确定立即关闭 Windows 吗？")?;
                pipit_platform_windows::power_off_system()
            }
            SystemActionKind::LogOff => {
                self.confirm("注销", "确定注销当前 Windows 用户吗？")?;
                pipit_platform_windows::log_off_user()
            }
            SystemActionKind::Settings => {
                let uri = parameter.ok_or_else(|| "打开系统设置缺少目标 URI".to_owned())?;
                if !pipit_system_settings::is_settings_uri(uri) {
                    return Err("拒绝打开无效的系统设置 URI".to_owned());
                }
                pipit_platform_windows::open_settings_uri(uri)
            }
        }
    }
}

impl HostSink {
    fn confirm(&self, title: &str, message: &str) -> Result<(), String> {
        if pipit_platform_windows::confirm(title, message) {
            Ok(())
        } else {
            Err(format!("用户已取消：{title}"))
        }
    }
}

fn prefer_app_bundle(terminal: bool, args: &[String]) -> bool {
    !terminal && args.is_empty()
}

fn launch_plugin_process(request: &ProcessLaunchRequest) -> Result<(), String> {
    let prefer_desktop_app = prefer_app_bundle(request.terminal, &request.args);
    let executable = resolve_plugin_program(&request.program, prefer_desktop_app)?;
    if request.terminal {
        return launch_plugin_terminal(&executable, request);
    }
    let mut invocation = build_process_invocation(&executable, &request.args)?;
    let mut command = std::process::Command::new(&invocation.program);
    command.args(&invocation.args);
    if let Some(raw) = invocation.raw_command_line.take() {
        append_raw_arg(&mut command, raw)?;
    }
    if let Some(cwd) = request.working_directory.as_deref() {
        command.current_dir(cwd);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("launch process failed: {e}"))
}

#[cfg(target_os = "macos")]
fn launch_plugin_terminal(executable: &Path, request: &ProcessLaunchRequest) -> Result<(), String> {
    let invocation = pipit_platform_windows::build_terminal_invocation(
        executable,
        &request.args,
        request.working_directory.as_deref(),
    )?;
    std::process::Command::new(&invocation.program)
        .args(&invocation.args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("launch terminal process failed: {e}"))
}

#[cfg(not(target_os = "macos"))]
fn launch_plugin_terminal(executable: &Path, request: &ProcessLaunchRequest) -> Result<(), String> {
    let mut invocation = build_process_invocation(executable, &request.args)?;
    let terminal = resolve_plugin_program("wt", false)
        .or_else(|_| resolve_plugin_program("wt.exe", false))
        .map_err(|_| "Windows Terminal (wt.exe) is unavailable".to_owned())?;
    let mut command = std::process::Command::new(terminal);
    if let Some(cwd) = request.working_directory.as_deref() {
        command.arg("-d").arg(cwd);
    }
    command.arg("--").arg(&invocation.program);
    command.args(&invocation.args);
    if let Some(raw) = invocation.raw_command_line.take() {
        append_raw_arg(&mut command, raw)?;
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("launch terminal process failed: {e}"))
}

fn append_raw_arg(command: &mut std::process::Command, raw: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.raw_arg(raw);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (command, raw);
        Err("raw script command lines are only supported on Windows".to_owned())
    }
}

struct ProcessInvocation {
    program: PathBuf,
    args: Vec<String>,
    raw_command_line: Option<String>,
}

#[cfg(target_os = "macos")]
fn build_process_invocation(
    executable: &Path,
    args: &[String],
) -> Result<ProcessInvocation, String> {
    let invocation = pipit_platform_windows::build_plugin_invocation(executable, args)?;
    Ok(ProcessInvocation {
        program: invocation.program,
        args: invocation.args,
        raw_command_line: None,
    })
}

#[cfg(not(target_os = "macos"))]
fn build_process_invocation(
    executable: &Path,
    args: &[String],
) -> Result<ProcessInvocation, String> {
    let extension = executable
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(extension.as_str(), "exe" | "com") {
        return Ok(ProcessInvocation {
            program: executable.to_path_buf(),
            args: args.to_vec(),
            raw_command_line: None,
        });
    }
    if extension == "ps1" {
        let mut full_args = vec![
            "-NoProfile".to_owned(),
            "-NonInteractive".to_owned(),
            "-ExecutionPolicy".to_owned(),
            "Bypass".to_owned(),
            "-File".to_owned(),
            executable.to_string_lossy().into_owned(),
        ];
        full_args.extend_from_slice(args);
        return Ok(ProcessInvocation {
            program: PathBuf::from("powershell.exe"),
            args: full_args,
            raw_command_line: None,
        });
    }
    if matches!(extension.as_str(), "cmd" | "bat") {
        if args.iter().any(|arg| has_cmd_metacharacter(arg)) {
            return Err("script launch arguments contain unsafe shell characters".to_owned());
        }
        let mut line = quote_cmd_token(&executable.to_string_lossy());
        for arg in args {
            line.push(' ');
            line.push_str(&quote_cmd_token(arg));
        }
        return Ok(ProcessInvocation {
            program: PathBuf::from("cmd.exe"),
            args: vec!["/D".to_owned(), "/S".to_owned(), "/C".to_owned()],
            raw_command_line: Some(line),
        });
    }
    Err(format!(
        "unsupported executable type for `{}`",
        executable.display()
    ))
}

#[cfg(not(target_os = "macos"))]
fn has_cmd_metacharacter(value: &str) -> bool {
    value.chars().any(|ch| {
        matches!(
            ch,
            '&' | '|' | '<' | '>' | '^' | '%' | '!' | '"' | '\r' | '\n' | '\0'
        )
    })
}

#[cfg(not(target_os = "macos"))]
fn quote_cmd_token(value: &str) -> String {
    format!("\"{}\"", value)
}

fn validate_program_name(program: &str) -> Result<&str, String> {
    if program.chars().any(char::is_control) {
        return Err("invalid executable name".to_owned());
    }
    let trimmed = program.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || trimmed.contains(['/', '\\', '*', '?', ':', '"', '\0'])
        || trimmed.contains("..")
    {
        return Err("invalid executable name".to_owned());
    }
    Ok(trimmed)
}

#[cfg(target_os = "macos")]
fn resolve_plugin_program(program: &str, prefer_app_bundle: bool) -> Result<PathBuf, String> {
    let trimmed = validate_program_name(program)?;
    pipit_platform_windows::resolve_plugin_program(trimmed, prefer_app_bundle).ok_or_else(|| {
        format!("program `{program}` was not found on PATH or in macOS Applications")
    })
}

#[cfg(not(target_os = "macos"))]
fn resolve_plugin_program(program: &str, _prefer_app_bundle: bool) -> Result<PathBuf, String> {
    let trimmed = validate_program_name(program)?;
    let mut names = vec![trimmed.to_owned()];
    if Path::new(trimmed).extension().is_none() {
        let path_extensions =
            std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD;.PS1".to_owned());
        for extension in path_extensions
            .split(';')
            .filter(|ext| !ext.trim().is_empty())
        {
            names.push(format!(
                "{trimmed}{}",
                extension.trim().to_ascii_lowercase()
            ));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path) {
            for name in &names {
                let candidate = directory.join(name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }
    for candidate in known_windows_program_candidates(trimmed) {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    if let Some(candidate) = pipit_platform_windows::resolve_app_path(trimmed) {
        return Ok(candidate);
    }
    Err(format!(
        "program `{program}` was not found on PATH or Windows App Paths"
    ))
}

#[cfg(not(target_os = "macos"))]
fn known_windows_program_candidates(program: &str) -> Vec<PathBuf> {
    let lower = program.to_ascii_lowercase();
    let suffix = if lower.ends_with(".exe") { "" } else { ".exe" };
    let name = format!("{program}{suffix}");
    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        if lower.trim_end_matches(".exe") == "code" {
            candidates.push(
                local
                    .join("Programs")
                    .join("Microsoft VS Code")
                    .join("Code.exe"),
            );
            candidates.push(
                local
                    .join("Programs")
                    .join("Microsoft VS Code")
                    .join("bin")
                    .join("code.exe"),
            );
        }
        candidates.push(local.join("Programs").join(&name));
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        let base = PathBuf::from(program_files);
        if lower.trim_end_matches(".exe") == "code" {
            candidates.push(base.join("Microsoft VS Code").join("Code.exe"));
        }
    }
    candidates
}

pub struct PluginRuntimeManager {
    pub decoded_icons: HashMap<String, IconImage>,
    pub secret_keys: HashMap<String, HashSet<String>>,
}

impl PluginRuntimeManager {
    pub fn new() -> Self {
        Self {
            decoded_icons: HashMap::new(),
            secret_keys: HashMap::new(),
        }
    }

    /// Synchronizes live caches and immediately unloads workers/icons for
    /// disabled or uninstalled plugins.
    pub fn reload(&mut self, installed: &[InstalledPlugin]) {
        let enabled_ids: HashSet<&str> = installed
            .iter()
            .filter(|p| p.enabled)
            .map(|p| p.package.id.as_str())
            .collect();

        // Drop icons and secret keys for disabled or removed plugins.
        self.decoded_icons
            .retain(|id, _| enabled_ids.contains(id.as_str()));
        self.secret_keys
            .retain(|id, _| enabled_ids.contains(id.as_str()));

        // Decode ZIP `assets/icon.png` only for enabled plugins.
        for plugin in installed {
            if !plugin.enabled {
                continue;
            }
            let id = &plugin.package.id;
            if let Some(png_bytes) = &plugin.package.icon_png
                && !self.decoded_icons.contains_key(id)
                && let Ok(raster) = icons::decode_and_normalize_png(png_bytes)
            {
                self.decoded_icons.insert(
                    id.clone(),
                    IconImage {
                        width: raster.width,
                        height: raster.height,
                        rgba: Arc::from(raster.rgba),
                    },
                );
            }
            self.secret_keys
                .insert(id.clone(), plugin_packages::load_plugin_secret_keys(id));
        }
    }

    pub fn refresh_secret_keys(&mut self, plugin_id: &str) {
        self.secret_keys.insert(
            plugin_id.to_owned(),
            plugin_packages::load_plugin_secret_keys(plugin_id),
        );
    }

    pub fn icon_for(&self, plugin_id: &str) -> Option<IconImage> {
        self.decoded_icons.get(plugin_id).cloned()
    }
}

pub enum PluginServiceCommand {
    Query {
        request_id: u64,
        plugin: Arc<InstalledPlugin>,
        settings_cache: PluginSettingsCache,
        scope_id: String,
        query: String,
        limit: u16,
    },
    Execute {
        request_id: u64,
        plugin: Arc<InstalledPlugin>,
        settings_cache: PluginSettingsCache,
        command_id: String,
        argument: String,
    },
    UnloadPlugin {
        plugin_id: String,
        purge_storage: bool,
    },
    UnloadAll,
    ReapIdle,
    Shutdown,
}

pub enum PluginServiceEvent {
    QueryFinished {
        request_id: u64,
        plugin_id: String,
        scope_id: String,
        query: String,
        result: Result<Vec<DynamicPluginItem>, String>,
    },
    ActionFinished {
        request_id: u64,
        plugin_id: String,
        result: Result<DynamicActionOutcome, String>,
    },
}

const MAX_PENDING_UNLOADS: usize = 256;

struct PendingQueryData {
    request_id: u64,
    plugin: Arc<InstalledPlugin>,
    settings_cache: PluginSettingsCache,
    scope_id: String,
    query: String,
    limit: u16,
}

struct PendingActionData {
    request_id: u64,
    plugin: Arc<InstalledPlugin>,
    settings_cache: PluginSettingsCache,
    command_id: String,
    argument: String,
}

struct ServiceMailboxState {
    accepting: bool,
    pending_query: Option<PendingQueryData>,
    pending_action: Option<PendingActionData>,
    pending_unloads: VecDeque<(String, bool)>,
    unload_all: bool,
    reap_idle: bool,
    shutdown: bool,
}

struct ServiceMailbox {
    state: Mutex<ServiceMailboxState>,
    wake: Condvar,
}

impl ServiceMailbox {
    fn new() -> Self {
        Self {
            state: Mutex::new(ServiceMailboxState {
                accepting: true,
                pending_query: None,
                pending_action: None,
                pending_unloads: VecDeque::new(),
                unload_all: false,
                reap_idle: false,
                shutdown: false,
            }),
            wake: Condvar::new(),
        }
    }

    fn enqueue_query(&self, query: PendingQueryData) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        if state.accepting {
            state.pending_query = Some(query);
            self.wake.notify_one();
        }
    }

    fn enqueue_action(&self, action: PendingActionData) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        if state.accepting {
            state.pending_action = Some(action);
            self.wake.notify_one();
        }
    }

    fn enqueue_unload(&self, plugin_id: String, purge_storage: bool) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        if !state.accepting {
            return;
        }
        state.pending_query = None;
        state.pending_action = None;
        if let Some(existing) = state
            .pending_unloads
            .iter_mut()
            .find(|(pending_id, _)| pending_id == &plugin_id)
        {
            existing.1 |= purge_storage;
        } else if state.pending_unloads.len() < MAX_PENDING_UNLOADS {
            state.pending_unloads.push_back((plugin_id, purge_storage));
        }
        self.wake.notify_one();
    }

    fn enqueue_unload_all(&self) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        if state.accepting {
            state.pending_query = None;
            state.pending_action = None;
            state.unload_all = true;
            self.wake.notify_one();
        }
    }

    fn enqueue_reap_idle(&self) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        if state.accepting {
            state.reap_idle = true;
            self.wake.notify_one();
        }
    }

    fn request_shutdown(&self) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.accepting = false;
        state.pending_query = None;
        state.pending_action = None;
        state.pending_unloads.clear();
        state.unload_all = false;
        state.reap_idle = false;
        state.shutdown = true;
        self.wake.notify_one();
    }

    fn next_command(&self) -> Option<PluginServiceCommand> {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        loop {
            if state.shutdown {
                state.shutdown = false;
                return Some(PluginServiceCommand::Shutdown);
            }
            if let Some((plugin_id, purge_storage)) = state.pending_unloads.pop_front() {
                return Some(PluginServiceCommand::UnloadPlugin {
                    plugin_id,
                    purge_storage,
                });
            }
            if state.unload_all {
                state.unload_all = false;
                return Some(PluginServiceCommand::UnloadAll);
            }
            if let Some(action) = state.pending_action.take() {
                return Some(PluginServiceCommand::Execute {
                    request_id: action.request_id,
                    plugin: action.plugin,
                    settings_cache: action.settings_cache,
                    command_id: action.command_id,
                    argument: action.argument,
                });
            }
            if let Some(query) = state.pending_query.take() {
                return Some(PluginServiceCommand::Query {
                    request_id: query.request_id,
                    plugin: query.plugin,
                    settings_cache: query.settings_cache,
                    scope_id: query.scope_id,
                    query: query.query,
                    limit: query.limit,
                });
            }
            if state.reap_idle {
                state.reap_idle = false;
                return Some(PluginServiceCommand::ReapIdle);
            }
            if !state.accepting {
                return None;
            }
            state = self.wake.wait(state).unwrap_or_else(|err| err.into_inner());
        }
    }
}

#[derive(Clone)]
pub struct PluginServiceHandle {
    mailbox: Arc<ServiceMailbox>,
    latest_query: Arc<AtomicU64>,
    latest_action: Arc<AtomicU64>,
    join: Arc<Mutex<Option<JoinHandle<()>>>>,
}

pub fn smoke_query(
    plugin: &InstalledPlugin,
    scope_id: &str,
    query: &str,
    limit: u16,
) -> Result<Vec<DynamicPluginItem>, String> {
    let storage_dir = pipit_platform_windows::paths::current()
        .map(|paths| paths.plugin_data_dir())
        .unwrap_or_else(|| std::env::temp_dir().join("pipit-plugin-data"));
    let settings_cache = HashMap::from([(
        plugin.package.id.clone(),
        plugin_packages::load_plugin_settings_for_package(&plugin.package),
    )]);
    let mut supervisor = PluginSupervisor::new(SupervisorConfig::default());
    let result = execute_plugin_query(
        &mut supervisor,
        &storage_dir,
        plugin,
        &settings_cache,
        scope_id,
        query,
        limit,
        &|| false,
    );
    supervisor.unload_all();
    result
}

impl PluginServiceHandle {
    pub fn start<F>(callback: F) -> Self
    where
        F: Fn(PluginServiceEvent) + Send + Sync + 'static,
    {
        let mailbox = Arc::new(ServiceMailbox::new());
        let service_mailbox = Arc::clone(&mailbox);
        let latest_query = Arc::new(AtomicU64::new(0));
        let latest_action = Arc::new(AtomicU64::new(0));
        let query_token = Arc::clone(&latest_query);
        let action_token = Arc::clone(&latest_action);
        let join = thread::Builder::new()
            .name("pipit-plugin-service".to_owned())
            .spawn(move || {
                run_plugin_service(service_mailbox, callback, query_token, action_token);
            })
            .ok();
        Self {
            mailbox,
            latest_query,
            latest_action,
            join: Arc::new(Mutex::new(join)),
        }
    }

    pub fn query(
        &self,
        plugin: Arc<InstalledPlugin>,
        settings_cache: PluginSettingsCache,
        scope_id: String,
        query: String,
        limit: u16,
    ) -> u64 {
        let request_id = self.latest_query.fetch_add(1, Ordering::SeqCst) + 1;
        self.mailbox.enqueue_query(PendingQueryData {
            request_id,
            plugin,
            settings_cache,
            scope_id,
            query,
            limit,
        });
        request_id
    }

    pub fn execute(
        &self,
        plugin: Arc<InstalledPlugin>,
        settings_cache: PluginSettingsCache,
        command_id: String,
        argument: String,
    ) -> u64 {
        let request_id = self.latest_action.fetch_add(1, Ordering::SeqCst) + 1;
        self.mailbox.enqueue_action(PendingActionData {
            request_id,
            plugin,
            settings_cache,
            command_id,
            argument,
        });
        request_id
    }

    pub fn unload_plugin(&self, plugin_id: String, purge_storage: bool) {
        self.latest_query.fetch_add(1, Ordering::SeqCst);
        self.latest_action.fetch_add(1, Ordering::SeqCst);
        self.mailbox.enqueue_unload(plugin_id, purge_storage);
    }

    pub fn unload_all(&self) {
        self.latest_query.fetch_add(1, Ordering::SeqCst);
        self.latest_action.fetch_add(1, Ordering::SeqCst);
        self.mailbox.enqueue_unload_all();
    }

    pub fn reap_idle(&self) {
        self.mailbox.enqueue_reap_idle();
    }

    pub fn shutdown(&self) {
        self.latest_query.fetch_add(1, Ordering::SeqCst);
        self.latest_action.fetch_add(1, Ordering::SeqCst);
        self.mailbox.request_shutdown();
        if let Ok(mut join) = self.join.lock()
            && let Some(handle) = join.take()
        {
            let _ = handle.join();
        }
    }
}

fn run_plugin_service<F>(
    mailbox: Arc<ServiceMailbox>,
    callback: F,
    latest_query: Arc<AtomicU64>,
    latest_action: Arc<AtomicU64>,
) where
    F: Fn(PluginServiceEvent),
{
    let storage_dir = pipit_platform_windows::paths::current()
        .map(|paths| paths.plugin_data_dir())
        .unwrap_or_else(|| std::env::temp_dir().join("pipit-plugin-data"));
    let mut supervisor = PluginSupervisor::new(SupervisorConfig::default());

    while let Some(command) = mailbox.next_command() {
        match command {
            PluginServiceCommand::Query {
                request_id,
                plugin,
                settings_cache,
                scope_id,
                query,
                limit,
            } => {
                if latest_query.load(Ordering::SeqCst) != request_id {
                    continue;
                }
                let plugin_id = plugin.package.id.clone();
                let result = execute_plugin_query(
                    &mut supervisor,
                    &storage_dir,
                    &plugin,
                    &settings_cache,
                    &scope_id,
                    &query,
                    limit,
                    &|| latest_query.load(Ordering::SeqCst) != request_id,
                );
                if latest_query.load(Ordering::SeqCst) == request_id {
                    callback(PluginServiceEvent::QueryFinished {
                        request_id,
                        plugin_id,
                        scope_id,
                        query,
                        result,
                    });
                }
            }
            PluginServiceCommand::Execute {
                request_id,
                plugin,
                settings_cache,
                command_id,
                argument,
            } => {
                let plugin_id = plugin.package.id.clone();
                let result = execute_plugin_action(
                    &mut supervisor,
                    &storage_dir,
                    &plugin,
                    &settings_cache,
                    &command_id,
                    &argument,
                    &|| latest_action.load(Ordering::SeqCst) != request_id,
                );
                if latest_action.load(Ordering::SeqCst) == request_id {
                    callback(PluginServiceEvent::ActionFinished {
                        request_id,
                        plugin_id,
                        result,
                    });
                }
            }
            PluginServiceCommand::UnloadPlugin {
                plugin_id,
                purge_storage,
            } => {
                supervisor.unload_plugin(&plugin_id);
                if purge_storage {
                    pipit_capability_broker::purge_plugin_storage(&storage_dir, &plugin_id);
                }
            }
            PluginServiceCommand::UnloadAll => supervisor.unload_all(),
            PluginServiceCommand::ReapIdle => {
                let _ = supervisor.reap_idle();
            }
            PluginServiceCommand::Shutdown => {
                supervisor.unload_all();
                break;
            }
        }
    }
}

enum PluginWorkerSource {
    Wasm(Vec<u8>),
    Native(PathBuf),
}

impl PluginWorkerSource {
    fn as_supervisor_source(&self) -> WorkerSource<'_> {
        match self {
            Self::Wasm(bytes) => WorkerSource::Wasm(bytes),
            Self::Native(path) => WorkerSource::Native(path),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn execute_plugin_query(
    supervisor: &mut PluginSupervisor,
    storage_dir: &Path,
    plugin: &InstalledPlugin,
    settings_cache: &PluginSettingsCache,
    scope_id: &str,
    query: &str,
    limit: u16,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<DynamicPluginItem>, String> {
    let source = materialized_worker_source(plugin)?;
    let settings_map = plugin
        .package
        .settings
        .iter()
        .map(|setting| {
            (
                setting.key.clone(),
                settings_cache
                    .get(&plugin.package.id)
                    .and_then(|values| values.get(&setting.key))
                    .cloned()
                    .unwrap_or_else(|| setting.default_value.clone()),
            )
        })
        .collect::<HashMap<_, _>>();
    let settings_vec: Vec<(String, String)> = settings_map
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let mut broker = CapabilityBroker::new(
        plugin.package.id.clone(),
        plugin.package.permissions.clone(),
        settings_map,
        storage_dir.to_path_buf(),
        WinHttpTransport,
        HostSink,
    );
    let generation = supervisor.next_generation(&plugin.package.id);
    supervisor.query_cancellable(
        &plugin.package.id,
        source.as_supervisor_source(),
        &plugin.package.permissions,
        &settings_vec,
        generation,
        scope_id,
        query,
        limit,
        &mut broker,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
fn execute_plugin_action(
    supervisor: &mut PluginSupervisor,
    storage_dir: &Path,
    plugin: &InstalledPlugin,
    settings_cache: &PluginSettingsCache,
    command_id: &str,
    argument: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<DynamicActionOutcome, String> {
    let source = materialized_worker_source(plugin)?;
    let settings_map = settings_cache
        .get(&plugin.package.id)
        .cloned()
        .unwrap_or_default();
    let settings_vec: Vec<(String, String)> = settings_map
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let mut broker = CapabilityBroker::new(
        plugin.package.id.clone(),
        plugin.package.permissions.clone(),
        settings_map,
        storage_dir.to_path_buf(),
        WinHttpTransport,
        HostSink,
    );
    let generation = supervisor.next_generation(&plugin.package.id);
    supervisor.execute_cancellable(
        &plugin.package.id,
        source.as_supervisor_source(),
        &plugin.package.permissions,
        &settings_vec,
        generation,
        command_id,
        argument,
        &mut broker,
        cancel,
    )
}

fn materialized_worker_source(plugin: &InstalledPlugin) -> Result<PluginWorkerSource, String> {
    match plugin.package.runtime {
        plugin_packages::PluginRuntime::Wasm => Ok(PluginWorkerSource::Wasm(
            plugin
                .package
                .wasm_bytes
                .clone()
                .ok_or_else(|| "plugin is missing plugin.wasm".to_owned())?,
        )),
        plugin_packages::PluginRuntime::Native => Ok(PluginWorkerSource::Native(
            plugin_packages::materialize_native_worker(&plugin.package)?,
        )),
        plugin_packages::PluginRuntime::Declarative => {
            Err("declarative plugins have no executable worker".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queued_plugin() -> InstalledPlugin {
        let package = plugin_packages::parse_package(
            "PIPIT-PLUGIN-V3\n[plugin]\nid = com.example.queued\nname = Queued\nversion = 1.0.0\n\
             [scope.test]\nlabel = Test\n",
        )
        .expect("test package");
        InstalledPlugin {
            package,
            enabled: true,
            bundled: false,
        }
    }

    fn pending_query(request_id: u64) -> PendingQueryData {
        PendingQueryData {
            request_id,
            plugin: Arc::new(queued_plugin()),
            settings_cache: HashMap::new(),
            scope_id: "test".to_owned(),
            query: "latest".to_owned(),
            limit: 10,
        }
    }

    #[test]
    fn service_mailbox_keeps_only_the_latest_pending_query() {
        let mailbox = ServiceMailbox::new();
        mailbox.enqueue_query(pending_query(1));
        mailbox.enqueue_query(pending_query(2));
        mailbox.enqueue_reap_idle();
        mailbox.enqueue_reap_idle();

        let Some(PluginServiceCommand::Query { request_id, .. }) = mailbox.next_command() else {
            panic!("expected the latest pending query");
        };
        assert_eq!(request_id, 2);
        assert!(matches!(
            mailbox.next_command(),
            Some(PluginServiceCommand::ReapIdle)
        ));

        mailbox.request_shutdown();
        assert!(matches!(
            mailbox.next_command(),
            Some(PluginServiceCommand::Shutdown)
        ));
        assert!(mailbox.next_command().is_none());
    }

    #[test]
    fn service_mailbox_prioritizes_unloads_and_drops_obsolete_work() {
        let mailbox = ServiceMailbox::new();
        mailbox.enqueue_query(pending_query(1));
        mailbox.enqueue_unload("com.example.one".to_owned(), false);
        mailbox.enqueue_unload("com.example.one".to_owned(), true);
        mailbox.enqueue_unload_all();
        mailbox.enqueue_action(PendingActionData {
            request_id: 7,
            plugin: Arc::new(queued_plugin()),
            settings_cache: HashMap::new(),
            command_id: "open".to_owned(),
            argument: "{}".to_owned(),
        });

        assert!(matches!(
            mailbox.next_command(),
            Some(PluginServiceCommand::UnloadPlugin {
                ref plugin_id,
                purge_storage: true
            }) if plugin_id == "com.example.one"
        ));
        assert!(matches!(
            mailbox.next_command(),
            Some(PluginServiceCommand::UnloadAll)
        ));
        let Some(PluginServiceCommand::Execute { request_id, .. }) = mailbox.next_command() else {
            panic!("expected the pending action after unloads");
        };
        assert_eq!(request_id, 7);
    }

    #[test]
    fn executable_arguments_remain_structured() {
        let invocation = build_process_invocation(
            Path::new(r"C:\Tools\agent.exe"),
            &["resume".to_owned(), "session & id".to_owned()],
        )
        .unwrap();

        assert_eq!(invocation.program, PathBuf::from(r"C:\Tools\agent.exe"));
        assert_eq!(invocation.args, ["resume", "session & id"]);
        assert!(invocation.raw_command_line.is_none());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn script_launch_rejects_shell_metacharacters() {
        let result = build_process_invocation(
            Path::new(r"C:\Tools\agent.cmd"),
            &["safe".to_owned(), "& calc".to_owned()],
        );
        assert!(result.is_err());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn powershell_script_arguments_are_passed_as_argv() {
        let invocation = build_process_invocation(
            Path::new(r"C:\Tools\agent.ps1"),
            &["resume".to_owned(), "session-1".to_owned()],
        )
        .unwrap();

        assert_eq!(invocation.program, PathBuf::from("powershell.exe"));
        assert_eq!(invocation.args[0], "-NoProfile");
        assert_eq!(invocation.args[4], "-File");
        assert_eq!(invocation.args[5], r"C:\Tools\agent.ps1");
        assert_eq!(invocation.args[6], "resume");
        assert!(invocation.raw_command_line.is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_app_bundles_launch_through_open() {
        let invocation = build_process_invocation(
            Path::new("/Applications/Visual Studio Code.app"),
            &[
                "--reuse-window".to_owned(),
                "/Users/fixture/project".to_owned(),
            ],
        )
        .unwrap();

        assert_eq!(invocation.program, PathBuf::from("/usr/bin/open"));
        assert_eq!(
            invocation.args,
            [
                "-a",
                "/Applications/Visual Studio Code.app",
                "/Users/fixture/project",
                "--args",
                "--reuse-window"
            ]
        );
        assert!(invocation.raw_command_line.is_none());
    }

    #[test]
    fn desktop_launch_without_arguments_prefers_app_bundles() {
        assert!(prefer_app_bundle(false, &[]));
        assert!(!prefer_app_bundle(
            false,
            &["/Users/fixture/project".to_owned()]
        ));
        assert!(!prefer_app_bundle(
            false,
            &[
                "--reuse-window".to_owned(),
                "/Users/fixture/project".to_owned()
            ]
        ));
        assert!(!prefer_app_bundle(true, &[]));
    }

    #[test]
    fn program_resolution_rejects_paths_and_parent_traversal() {
        assert!(resolve_plugin_program(r"C:\Windows\System32\cmd.exe", false).is_err());
        assert!(resolve_plugin_program("..\\cmd", false).is_err());
        assert!(resolve_plugin_program("", false).is_err());
        assert!(resolve_plugin_program("cmd\n", false).is_err());
        assert!(resolve_plugin_program("cmd\0", false).is_err());
        assert!(resolve_plugin_program("code*", false).is_err());
        assert!(resolve_plugin_program(&"a".repeat(129), false).is_err());
    }
}
