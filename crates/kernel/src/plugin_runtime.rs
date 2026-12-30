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
    time::{Duration, Instant},
};

use crate::host::{self, ClipboardError, ProcessInvocation};
use pipit_capability_broker::{CapabilityBroker, HostActionSink, HttpTransport};
use pipit_plugin_supervisor::{
    PLUGIN_BREAKER_OPEN_MESSAGE, PLUGIN_INIT_FAILURE_MESSAGE, PLUGIN_TIMEOUT_MESSAGE,
    PLUGIN_TIMEOUT_OR_IO_MESSAGE, PluginSupervisor, SupervisorConfig, WorkerSource,
};
use pipit_protocol::{
    plugin::PluginPackage,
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
        host::host().send_http_request(method, url, body, content_type, timeout_ms, max_bytes)
    }
}

struct HostSink;

impl HostActionSink for HostSink {
    fn spawn_process(&mut self, request: &ProcessLaunchRequest) -> Result<(), String> {
        launch_plugin_process(request)
    }

    fn notify(&mut self, title: &str, body: &str) -> Result<(), String> {
        host::host().show_notification(title, body)
    }

    fn copy_text(&mut self, text: &str) -> Result<(), String> {
        host::host()
            .copy_text_to_clipboard(text)
            .map_err(|error| match error {
                ClipboardError::Unavailable(message) => format!("无法访问系统剪贴板: {message}"),
                ClipboardError::WriteFailed(message) => format!("写入剪贴板失败: {message}"),
            })
    }

    fn list_windows(&mut self, limit: usize) -> Result<Vec<WindowControlInfo>, String> {
        Ok(host::host()
            .list_windows(limit)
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
        let host = host::host();
        let target = if hwnd == 0 {
            host.last_foreground_window()
        } else {
            hwnd as isize
        };
        if target == 0 {
            return Err("找不到可用于窗口操作的目标窗口".to_owned());
        }
        if !expected_title.trim().is_empty()
            && !host
                .list_windows(500)
                .iter()
                .any(|window| window.hwnd == target && window.title == expected_title)
        {
            return Err("目标窗口已关闭或标题已变化，操作已取消".to_owned());
        }
        host.window_control(target, action)
    }

    fn list_processes(&mut self, limit: usize) -> Result<Vec<ProcessControlInfo>, String> {
        Ok(host::host()
            .list_processes(limit)
            .into_iter()
            .map(|process| ProcessControlInfo {
                pid: process.pid,
                name: process.name,
            })
            .collect())
    }

    fn terminate_process(&mut self, pid: u32, expected_name: &str) -> Result<(), String> {
        let host = host::host();
        let matches = host
            .list_processes(2000)
            .into_iter()
            .any(|process| process.pid == pid && process.name.eq_ignore_ascii_case(expected_name));
        if !matches {
            return Err("进程已退出或 PID 已被其他程序复用，操作已取消".to_owned());
        }
        if !host.confirm(
            "结束进程",
            &format!("确定结束进程 {expected_name} (PID {pid}) 吗？"),
        ) {
            return Err("用户已取消结束进程".to_owned());
        }
        host.terminate_process(pid)
    }

    fn system_action(
        &mut self,
        action: SystemActionKind,
        parameter: Option<&str>,
    ) -> Result<(), String> {
        let host = host::host();
        match action {
            SystemActionKind::Lock => host.lock_workstation(),
            SystemActionKind::RecycleBin => host.open_recycle_bin(),
            SystemActionKind::EmptyRecycleBin => {
                self.confirm("清空回收站", "确定清空当前用户的回收站吗？")?;
                host.empty_recycle_bin()
            }
            SystemActionKind::Sleep => {
                self.confirm("睡眠", "确定让这台电脑进入睡眠状态吗？")?;
                host.sleep_system()
            }
            SystemActionKind::Restart => {
                self.confirm("重新启动", "确定立即重新启动 Windows 吗？")?;
                host.restart_system()
            }
            SystemActionKind::Shutdown => {
                self.confirm("关机", "确定立即关闭 Windows 吗？")?;
                host.power_off_system()
            }
            SystemActionKind::LogOff => {
                self.confirm("注销", "确定注销当前 Windows 用户吗？")?;
                host.log_off_user()
            }
            SystemActionKind::Settings => {
                let uri = parameter.ok_or_else(|| "打开系统设置缺少目标 URI".to_owned())?;
                if !crate::kernel::effects::is_settings_uri(uri) {
                    return Err("拒绝打开无效的系统设置 URI".to_owned());
                }
                host.open_settings_uri(uri)
            }
        }
    }
}

impl HostSink {
    fn confirm(&self, title: &str, message: &str) -> Result<(), String> {
        if host::host().confirm(title, message) {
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
    let invocation = build_process_invocation(&executable, &request.args)?;
    host::host()
        .spawn_process_invocation(
            &invocation,
            request.working_directory.as_deref().map(Path::new),
            true,
        )
        .map_err(|e| format!("launch process failed: {e}"))
}

#[cfg(target_os = "macos")]
fn launch_plugin_terminal(executable: &Path, request: &ProcessLaunchRequest) -> Result<(), String> {
    let is_app_bundle = executable
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"));
    if is_app_bundle {
        return Err(format!(
            "`{}` 仅找到应用包，终端模式需要 PATH 中的命令行程序",
            request.program
        ));
    }
    let invocation = host::host().build_terminal_invocation(
        executable,
        &request.args,
        request.working_directory.as_deref().map(Path::new),
    )?;
    host::host()
        .spawn_process_invocation(&invocation, None, false)
        .map_err(|e| format!("launch terminal process failed: {e}"))
}

#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowsTerminalKind {
    WindowsTerminal,
    PowerShell,
    Cmd,
}

#[cfg(not(target_os = "macos"))]
const WINDOWS_TERMINAL_CANDIDATES: &[(&str, WindowsTerminalKind)] = &[
    ("wt", WindowsTerminalKind::WindowsTerminal),
    ("wt.exe", WindowsTerminalKind::WindowsTerminal),
    ("pwsh", WindowsTerminalKind::PowerShell),
    ("pwsh.exe", WindowsTerminalKind::PowerShell),
    ("powershell", WindowsTerminalKind::PowerShell),
    ("powershell.exe", WindowsTerminalKind::PowerShell),
    ("cmd", WindowsTerminalKind::Cmd),
    ("cmd.exe", WindowsTerminalKind::Cmd),
];

/// Selects the first installed terminal in preference order: Windows Terminal,
/// PowerShell 7, Windows PowerShell, then the command prompt.
#[cfg(not(target_os = "macos"))]
fn select_windows_terminal(
    resolve: impl Fn(&str) -> Option<PathBuf>,
) -> Option<(WindowsTerminalKind, PathBuf)> {
    WINDOWS_TERMINAL_CANDIDATES
        .iter()
        .find_map(|(name, kind)| resolve(name).map(|path| (*kind, path)))
}

#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowsTargetKind {
    Executable,
    CmdScript,
    PowerShellScript,
}

#[cfg(not(target_os = "macos"))]
fn windows_target_kind(executable: &Path) -> Result<WindowsTargetKind, String> {
    let extension = executable
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "exe" | "com" => Ok(WindowsTargetKind::Executable),
        "cmd" | "bat" => Ok(WindowsTargetKind::CmdScript),
        "ps1" => Ok(WindowsTargetKind::PowerShellScript),
        _ => Err(format!(
            "unsupported executable type for `{}`",
            executable.display()
        )),
    }
}

#[cfg(not(target_os = "macos"))]
fn ps_quote_token(value: &str) -> Result<String, String> {
    if value.chars().any(|ch| {
        ch.is_control()
            || matches!(
                ch,
                '\u{2018}'
                    | '\u{2019}'
                    | '\u{201A}'
                    | '\u{201B}'
                    | '\u{201C}'
                    | '\u{201D}'
                    | '\u{201E}'
            )
    }) {
        return Err("terminal command contains unsupported characters".to_owned());
    }
    Ok(format!("'{}'", value.replace('\'', "''")))
}

#[cfg(not(target_os = "macos"))]
fn build_cmd_script_line(executable: &Path, args: &[String]) -> Result<String, String> {
    let executable = executable.to_string_lossy();
    if executable.chars().any(char::is_control) {
        return Err("script launch path contains control characters".to_owned());
    }
    if args.iter().any(|arg| has_cmd_metacharacter(arg)) {
        return Err("script launch arguments contain unsafe shell characters".to_owned());
    }
    let mut line = quote_cmd_token(&executable);
    for arg in args {
        line.push(' ');
        line.push_str(&quote_cmd_token(arg));
    }
    Ok(line)
}

/// Builds a terminal invocation for the selected Windows terminal.
///
/// Returns the invocation and the working directory to spawn it in; Windows
/// Terminal receives `-d <cwd>` itself, while PowerShell and cmd inherit the
/// spawn directory.
#[cfg(not(target_os = "macos"))]
fn build_windows_terminal_invocation(
    kind: WindowsTerminalKind,
    terminal: &Path,
    executable: &Path,
    args: &[String],
    working_directory: Option<&str>,
) -> Result<(ProcessInvocation, Option<String>), String> {
    let target_kind = windows_target_kind(executable)?;
    match kind {
        WindowsTerminalKind::WindowsTerminal => {
            let mut terminal_args = Vec::new();
            if let Some(cwd) = working_directory {
                terminal_args.push("-d".to_owned());
                terminal_args.push(cwd.to_owned());
            }
            terminal_args.push("--".to_owned());
            let raw_command_line = match target_kind {
                WindowsTargetKind::Executable => {
                    terminal_args.push(executable.to_string_lossy().into_owned());
                    terminal_args.extend(args.iter().cloned());
                    None
                }
                WindowsTargetKind::CmdScript => {
                    let line = build_cmd_script_line(executable, args)?;
                    terminal_args
                        .extend(["cmd.exe", "/D", "/S", "/K"].into_iter().map(str::to_owned));
                    Some(format!("\"{line}\""))
                }
                WindowsTargetKind::PowerShellScript => {
                    terminal_args.extend(
                        [
                            "powershell.exe",
                            "-NoLogo",
                            "-NoExit",
                            "-NoProfile",
                            "-ExecutionPolicy",
                            "Bypass",
                            "-File",
                        ]
                        .into_iter()
                        .map(str::to_owned),
                    );
                    terminal_args.push(executable.to_string_lossy().into_owned());
                    terminal_args.extend(args.iter().cloned());
                    None
                }
            };
            Ok((
                ProcessInvocation {
                    program: terminal.to_path_buf(),
                    args: terminal_args,
                    raw_command_line,
                },
                None,
            ))
        }
        WindowsTerminalKind::PowerShell => {
            let terminal_args = match target_kind {
                WindowsTargetKind::PowerShellScript => {
                    let mut terminal_args = [
                        "-NoLogo",
                        "-NoExit",
                        "-NoProfile",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-File",
                    ]
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                    terminal_args.push(executable.to_string_lossy().into_owned());
                    terminal_args.extend(args.iter().cloned());
                    terminal_args
                }
                _ => {
                    let mut script = String::from("& ");
                    script.push_str(&ps_quote_token(&executable.to_string_lossy())?);
                    for arg in args {
                        script.push(' ');
                        script.push_str(&ps_quote_token(arg)?);
                    }
                    vec![
                        "-NoLogo".to_owned(),
                        "-NoExit".to_owned(),
                        "-NoProfile".to_owned(),
                        "-Command".to_owned(),
                        script,
                    ]
                }
            };
            Ok((
                ProcessInvocation {
                    program: terminal.to_path_buf(),
                    args: terminal_args,
                    raw_command_line: None,
                },
                working_directory.map(str::to_owned),
            ))
        }
        WindowsTerminalKind::Cmd => {
            let line = match target_kind {
                WindowsTargetKind::PowerShellScript => {
                    let mut line = String::from(
                        "powershell.exe -NoLogo -NoExit -NoProfile -ExecutionPolicy Bypass -File ",
                    );
                    line.push_str(&quote_cmd_token(&executable.to_string_lossy()));
                    for arg in args {
                        if has_cmd_metacharacter(arg) {
                            return Err("script launch arguments contain unsafe shell characters"
                                .to_owned());
                        }
                        line.push(' ');
                        line.push_str(&quote_cmd_token(arg));
                    }
                    line
                }
                _ => build_cmd_script_line(executable, args)?,
            };
            Ok((
                ProcessInvocation {
                    program: terminal.to_path_buf(),
                    args: vec!["/D".to_owned(), "/S".to_owned(), "/K".to_owned()],
                    raw_command_line: Some(format!("\"{line}\"")),
                },
                working_directory.map(str::to_owned),
            ))
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn launch_plugin_terminal(executable: &Path, request: &ProcessLaunchRequest) -> Result<(), String> {
    let (kind, terminal) = select_windows_terminal(|name| resolve_plugin_program(name, false).ok())
        .ok_or_else(|| {
            "未找到可用的终端程序（需要 Windows Terminal、PowerShell 或 cmd）".to_owned()
        })?;
    let (invocation, cwd) = build_windows_terminal_invocation(
        kind,
        &terminal,
        executable,
        &request.args,
        request.working_directory.as_deref(),
    )?;
    host::host()
        .spawn_process_invocation(&invocation, cwd.as_deref().map(Path::new), false)
        .map_err(|e| format!("launch terminal process failed: {e}"))
}

#[cfg(target_os = "macos")]
fn build_process_invocation(
    executable: &Path,
    args: &[String],
) -> Result<ProcessInvocation, String> {
    host::host().build_plugin_invocation(executable, args)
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
        let line = build_cmd_script_line(executable, args)?;
        return Ok(ProcessInvocation {
            program: PathBuf::from("cmd.exe"),
            args: vec!["/D".to_owned(), "/S".to_owned(), "/C".to_owned()],
            // `cmd /S /C` strips the outer quotes, so the whole line must be
            // wrapped once more to keep a quoted path with arguments intact.
            raw_command_line: Some(format!("\"{line}\"")),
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
    host::host()
        .resolve_plugin_program_macos(trimmed, prefer_app_bundle)
        .ok_or_else(|| {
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
    if let Some(candidate) = host::host().resolve_app_path(trimmed) {
        return Ok(candidate);
    }
    Err(format!(
        "program `{program}` was not found on PATH or Windows App Paths"
    ))
}

#[cfg(not(target_os = "macos"))]
const MAX_WINDOWS_PROGRAM_CANDIDATES: usize = 64;

#[cfg(not(target_os = "macos"))]
fn known_windows_program_candidates(program: &str) -> Vec<PathBuf> {
    known_windows_program_candidates_with(program, |key| std::env::var_os(key))
}

/// Known Windows installation paths for terminals, IDEs and agent CLIs.
/// Mirrors `known_windows_program_candidates` in the `agent-sessions` plugin
/// so detection and actual launch resolution agree.
#[cfg(not(target_os = "macos"))]
fn known_windows_program_candidates_with(
    program: &str,
    env: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Vec<PathBuf> {
    let lower = program.to_ascii_lowercase();
    let base = ["exe", "cmd", "bat", "com", "ps1"]
        .iter()
        .find_map(|extension| lower.strip_suffix(&format!(".{extension}")))
        .unwrap_or(lower.as_str());
    let exe_name = format!("{base}.exe");
    let cmd_name = format!("{base}.cmd");
    let mut candidates = Vec::new();
    let mut push = |path: PathBuf| {
        if candidates.len() < MAX_WINDOWS_PROGRAM_CANDIDATES && !candidates.contains(&path) {
            candidates.push(path);
        }
    };
    if let Some(local) = env("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        push(local.join("Programs").join(&exe_name));
        push(local.join("Programs").join(base).join(&exe_name));
        push(local.join("Microsoft").join("WindowsApps").join(&exe_name));
        match base {
            "code" => {
                push(
                    local
                        .join("Programs")
                        .join("Microsoft VS Code")
                        .join("Code.exe"),
                );
                push(
                    local
                        .join("Programs")
                        .join("Microsoft VS Code")
                        .join("bin")
                        .join("code.cmd"),
                );
                push(
                    local
                        .join("Programs")
                        .join("Microsoft VS Code")
                        .join("bin")
                        .join("code.exe"),
                );
            }
            "code-insiders" => {
                push(
                    local
                        .join("Programs")
                        .join("Microsoft VS Code Insiders")
                        .join("Code - Insiders.exe"),
                );
            }
            "codium" => {
                push(local.join("Programs").join("VSCodium").join("VSCodium.exe"));
            }
            "cursor" => {
                push(local.join("Programs").join("cursor").join("Cursor.exe"));
                push(
                    local
                        .join("Programs")
                        .join("cursor")
                        .join("resources")
                        .join("app")
                        .join("bin")
                        .join("cursor.cmd"),
                );
            }
            _ => {}
        }
    }
    if let Some(program_files) = env("PROGRAMFILES") {
        let root = PathBuf::from(program_files);
        match base {
            "code" => push(root.join("Microsoft VS Code").join("Code.exe")),
            "code-insiders" => push(
                root.join("Microsoft VS Code Insiders")
                    .join("Code - Insiders.exe"),
            ),
            "codium" => push(root.join("VSCodium").join("VSCodium.exe")),
            "cursor" => push(root.join("Cursor").join("Cursor.exe")),
            "pwsh" => {
                push(root.join("PowerShell").join("7").join("pwsh.exe"));
                push(root.join("PowerShell").join("7-preview").join("pwsh.exe"));
            }
            _ => {}
        }
    }
    if let Some(system_root) = env("SYSTEMROOT") {
        let root = PathBuf::from(system_root);
        match base {
            "cmd" => push(root.join("System32").join("cmd.exe")),
            "powershell" => push(
                root.join("System32")
                    .join("WindowsPowerShell")
                    .join("v1.0")
                    .join("powershell.exe"),
            ),
            _ => {}
        }
    }
    if let Some(app_data) = env("APPDATA") {
        let npm = PathBuf::from(app_data).join("npm");
        push(npm.join(&cmd_name));
        push(npm.join(&exe_name));
        push(npm.join(base));
    }
    if let Some(profile) = env("USERPROFILE") {
        let profile = PathBuf::from(profile);
        push(profile.join(".local").join("bin").join(&exe_name));
        push(profile.join(".local").join("bin").join(base));
        push(profile.join(".opencode").join("bin").join(&exe_name));
        push(profile.join(".bun").join("bin").join(&exe_name));
        push(profile.join(".cargo").join("bin").join(&exe_name));
        push(profile.join(".claude").join("local").join(&exe_name));
    }
    candidates
}

pub struct PluginRuntimeManager {
    pub decoded_icons: HashMap<String, IconImage>,
    pub secret_keys: HashMap<String, HashSet<String>>,
}

impl Default for PluginRuntimeManager {
    fn default() -> Self {
        Self::new()
    }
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
                && let Ok(raster) = host::host().decode_and_normalize_png(png_bytes)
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

/// Maximum number of concurrently active per-plugin lanes (each lane owns one
/// plugin's worker/supervisor), matching the previous active-worker cap.
const MAX_PLUGIN_LANES: usize = 4;
/// Idle time after which an idle lane's thread exits and shuts down its worker,
/// releasing its slot for queued plugins.
const PLUGIN_LANE_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// Shorter idle time for lanes whose latest work was an inline global-query
/// batch. Inline queries are triggered by ordinary typing and can start several
/// native worker processes; releasing them a few seconds after typing stops
/// keeps idle memory bounded without penalising scoped plugin use.
const INLINE_PLUGIN_LANE_IDLE_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum number of distinct plugins waiting for a lane slot in the global
/// dispatch queue. When a command for a new plugin arrives while the queue is
/// full, the oldest queued plugin entry is evicted and its pending work is
/// dropped (never enumerated error events), so the newest user intent wins and
/// the queue stays bounded.
const MAX_QUEUED_PLUGINS: usize = 64;
/// Maximum number of lane-less storage purges queued for the scheduler thread.
const MAX_PENDING_PURGES: usize = 256;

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

/// Bounded batch of inline dynamic queries for one plugin. A batch shares
/// one cancellation token so it runs its scopes sequentially inside the
/// plugin's single lane while a newer normal query or batch cancels it.
struct PendingQueryBatch {
    token: u64,
    requests: Vec<PendingQueryData>,
}

/// Per-plugin cancellation/suppression tokens. Bumping `latest_query` or
/// `latest_action` cancels an in-flight call for that plugin and suppresses
/// its stale completion event without affecting any other plugin. A non-zero
/// `latest_batch` marks an active inline batch; normal queries store zero
/// here and inline batches store zero in `latest_query`, so the two kinds are
/// mutually exclusive per plugin lane.
struct PluginTokens {
    latest_query: AtomicU64,
    latest_action: AtomicU64,
    latest_batch: AtomicU64,
}

impl PluginTokens {
    fn new() -> Self {
        Self {
            latest_query: AtomicU64::new(0),
            latest_action: AtomicU64::new(0),
            latest_batch: AtomicU64::new(0),
        }
    }
}

struct LaneMailboxState {
    pending_query: Option<PendingQueryData>,
    pending_batch: Option<PendingQueryBatch>,
    pending_action: Option<PendingActionData>,
    pending_unload: Option<bool>,
    unload_all: bool,
    shutdown: bool,
    reap_check: bool,
    /// Set when the scheduler or shell wants idle lanes to release their
    /// worker as soon as they run out of work (frees a lane slot for queued
    /// plugins or releases workers after the launcher hides).
    yield_if_idle: bool,
}

struct LaneMailbox {
    state: Mutex<LaneMailboxState>,
    wake: Condvar,
}

impl LaneMailbox {
    fn new(
        pending_query: Option<PendingQueryData>,
        pending_batch: Option<PendingQueryBatch>,
        pending_action: Option<PendingActionData>,
    ) -> Self {
        Self {
            state: Mutex::new(LaneMailboxState {
                pending_query,
                pending_batch,
                pending_action,
                pending_unload: None,
                unload_all: false,
                shutdown: false,
                reap_check: false,
                yield_if_idle: false,
            }),
            wake: Condvar::new(),
        }
    }

    fn set_query(&self, query: PendingQueryData) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.pending_query = Some(query);
        state.pending_batch = None;
        self.wake.notify_all();
    }

    fn set_batch(&self, batch: PendingQueryBatch) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.pending_query = None;
        state.pending_batch = Some(batch);
        self.wake.notify_all();
    }

    fn set_action(&self, action: PendingActionData) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.pending_action = Some(action);
        self.wake.notify_all();
    }

    fn request_unload(&self, purge_storage: bool) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.pending_query = None;
        state.pending_batch = None;
        state.pending_action = None;
        state.pending_unload = Some(state.pending_unload.unwrap_or(false) || purge_storage);
        self.wake.notify_all();
    }

    fn request_unload_all(&self) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.pending_query = None;
        state.pending_batch = None;
        state.pending_action = None;
        state.unload_all = true;
        self.wake.notify_all();
    }

    fn request_shutdown(&self) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.pending_query = None;
        state.pending_batch = None;
        state.pending_action = None;
        state.pending_unload = None;
        state.unload_all = false;
        state.reap_check = false;
        state.yield_if_idle = false;
        state.shutdown = true;
        self.wake.notify_all();
    }

    fn request_reap_check(&self) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.reap_check = true;
        self.wake.notify_all();
    }

    fn request_yield_if_idle(&self) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.yield_if_idle = true;
        self.wake.notify_all();
    }
}

enum LaneWork {
    Query(PendingQueryData),
    QueryBatch(PendingQueryBatch),
    Execute(PendingActionData),
    Unload { purge_storage: bool },
    UnloadAll,
    Shutdown,
    ReapCheck,
}

enum LaneLoopStep {
    Run(LaneWork),
    Exit,
}

/// Backend owned by one lane. Production lanes own a `PluginSupervisor`;
/// tests inject a deterministic fake through `PluginServiceConfig`.
trait PluginLaneBackend: Send {
    fn query(
        &mut self,
        plugin: &InstalledPlugin,
        settings_cache: &PluginSettingsCache,
        scope_id: &str,
        query: &str,
        limit: u16,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<DynamicPluginItem>, String>;

    fn execute(
        &mut self,
        plugin: &InstalledPlugin,
        settings_cache: &PluginSettingsCache,
        command_id: &str,
        argument: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<DynamicActionOutcome, String>;

    fn unload_plugin(&mut self, plugin_id: &str);
    fn unload_all(&mut self);
    fn reap_idle(&mut self);
}

struct SupervisorLaneBackend {
    supervisor: PluginSupervisor,
    storage_dir: PathBuf,
}

impl PluginLaneBackend for SupervisorLaneBackend {
    fn query(
        &mut self,
        plugin: &InstalledPlugin,
        settings_cache: &PluginSettingsCache,
        scope_id: &str,
        query: &str,
        limit: u16,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<DynamicPluginItem>, String> {
        let result = execute_plugin_query(
            &mut self.supervisor,
            &self.storage_dir,
            plugin,
            settings_cache,
            scope_id,
            query,
            limit,
            cancel,
        );
        log_plugin_outcome(&self.supervisor, &plugin.package.id, "query", &result);
        result
    }

    fn execute(
        &mut self,
        plugin: &InstalledPlugin,
        settings_cache: &PluginSettingsCache,
        command_id: &str,
        argument: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<DynamicActionOutcome, String> {
        let result = execute_plugin_action(
            &mut self.supervisor,
            &self.storage_dir,
            plugin,
            settings_cache,
            command_id,
            argument,
            cancel,
        );
        log_plugin_outcome(&self.supervisor, &plugin.package.id, "execute", &result);
        result
    }

    fn unload_plugin(&mut self, plugin_id: &str) {
        self.supervisor.unload_plugin(plugin_id);
    }

    fn unload_all(&mut self) {
        self.supervisor.unload_all();
    }

    fn reap_idle(&mut self) {
        let _ = self.supervisor.reap_idle();
    }
}

/// Reports a supervisor failure to the host event log when it is part of the
/// whitelisted event vocabulary: plugin timeouts and circuit-breaker opens.
/// Nothing else about the failure (query text, plugin output) is recorded.
fn log_plugin_outcome<T>(
    supervisor: &PluginSupervisor,
    plugin_id: &str,
    operation: &str,
    result: &Result<T, String>,
) {
    let Err(error) = result else {
        return;
    };
    if let Some((kind, detail)) = plugin_failure_event(supervisor, plugin_id, operation, error) {
        host::host().log_event(kind, &detail);
    }
}

fn plugin_failure_event(
    supervisor: &PluginSupervisor,
    plugin_id: &str,
    operation: &str,
    error: &str,
) -> Option<(&'static str, String)> {
    if error == PLUGIN_TIMEOUT_MESSAGE || error == PLUGIN_TIMEOUT_OR_IO_MESSAGE {
        Some((
            "plugin.timeout",
            format!("plugin={plugin_id} op={operation}"),
        ))
    } else if error == PLUGIN_INIT_FAILURE_MESSAGE {
        Some(("plugin.timeout", format!("plugin={plugin_id} op=init")))
    } else if error == PLUGIN_BREAKER_OPEN_MESSAGE {
        Some((
            "plugin.breaker_open",
            format!(
                "plugin={plugin_id} failures={}",
                supervisor.breaker_failures(plugin_id)
            ),
        ))
    } else {
        None
    }
}

struct LaneControl {
    mailbox: Arc<LaneMailbox>,
    tokens: Arc<PluginTokens>,
    join: JoinHandle<()>,
}

struct QueuedEntry {
    plugin_id: String,
    tokens: Arc<PluginTokens>,
    pending_query: Option<PendingQueryData>,
    pending_batch: Option<PendingQueryBatch>,
    pending_action: Option<PendingActionData>,
}

struct SchedulerState {
    accepting: bool,
    shutdown: bool,
    lanes: HashMap<String, LaneControl>,
    queue: VecDeque<QueuedEntry>,
    retired: Vec<LaneControl>,
    pending_purges: Vec<String>,
}

impl SchedulerState {
    fn new() -> Self {
        Self {
            accepting: true,
            shutdown: false,
            lanes: HashMap::new(),
            queue: VecDeque::new(),
            retired: Vec::new(),
            pending_purges: Vec::new(),
        }
    }
}

type LaneBackendFactory = Arc<dyn Fn(&str) -> Box<dyn PluginLaneBackend> + Send + Sync>;

#[derive(Clone)]
struct PluginServiceConfig {
    max_lanes: usize,
    idle_timeout: Duration,
    inline_idle_timeout: Duration,
    max_queued_plugins: usize,
    supervisor: SupervisorConfig,
    storage_dir: PathBuf,
    backend_factory: Option<LaneBackendFactory>,
}

impl PluginServiceConfig {
    fn production(storage_dir: PathBuf) -> Self {
        Self {
            max_lanes: MAX_PLUGIN_LANES,
            idle_timeout: PLUGIN_LANE_IDLE_TIMEOUT,
            inline_idle_timeout: INLINE_PLUGIN_LANE_IDLE_TIMEOUT,
            max_queued_plugins: MAX_QUEUED_PLUGINS,
            supervisor: SupervisorConfig {
                idle_timeout: PLUGIN_LANE_IDLE_TIMEOUT,
                max_active_workers: 1,
                ..SupervisorConfig::default()
            },
            storage_dir,
            backend_factory: None,
        }
    }
}

struct SchedulerShared {
    config: PluginServiceConfig,
    state: Mutex<SchedulerState>,
    wake: Condvar,
    callback: Arc<dyn Fn(PluginServiceEvent) + Send + Sync>,
    next_query_id: AtomicU64,
    next_action_id: AtomicU64,
}

fn lock_scheduler(state: &Mutex<SchedulerState>) -> std::sync::MutexGuard<'_, SchedulerState> {
    state.lock().unwrap_or_else(|err| err.into_inner())
}

#[derive(Clone)]
pub struct PluginServiceHandle {
    shared: Arc<SchedulerShared>,
    join: Arc<Mutex<Option<JoinHandle<()>>>>,
}

pub fn smoke_query(
    plugin: &InstalledPlugin,
    scope_id: &str,
    query: &str,
    limit: u16,
) -> Result<Vec<DynamicPluginItem>, String> {
    let storage_dir = host::host()
        .plugin_data_dir()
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
        let storage_dir = host::host()
            .plugin_data_dir()
            .unwrap_or_else(|| std::env::temp_dir().join("pipit-plugin-data"));
        Self::start_with_config(callback, PluginServiceConfig::production(storage_dir))
    }

    /// Inert handle without a scheduler thread, for kernel unit-test fixtures.
    #[cfg(test)]
    pub fn stopped_for_test() -> Self {
        Self {
            shared: Arc::new(SchedulerShared {
                config: PluginServiceConfig::production(std::env::temp_dir()),
                state: Mutex::new(SchedulerState::new()),
                wake: Condvar::new(),
                callback: Arc::new(|_| {}),
                next_query_id: AtomicU64::new(0),
                next_action_id: AtomicU64::new(0),
            }),
            join: Arc::new(Mutex::new(None)),
        }
    }

    fn start_with_config<F>(callback: F, config: PluginServiceConfig) -> Self
    where
        F: Fn(PluginServiceEvent) + Send + Sync + 'static,
    {
        let shared = Arc::new(SchedulerShared {
            config,
            state: Mutex::new(SchedulerState::new()),
            wake: Condvar::new(),
            callback: Arc::new(callback),
            next_query_id: AtomicU64::new(0),
            next_action_id: AtomicU64::new(0),
        });
        let scheduler_shared = Arc::clone(&shared);
        let join = thread::Builder::new()
            .name("pipit-plugin-scheduler".to_owned())
            .spawn(move || run_plugin_scheduler(scheduler_shared))
            .ok();
        Self {
            shared,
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
        let request_id = self.shared.next_query_id.fetch_add(1, Ordering::SeqCst) + 1;
        let data = PendingQueryData {
            request_id,
            plugin,
            settings_cache,
            scope_id,
            query,
            limit,
        };
        let plugin_id = data.plugin.package.id.clone();
        let mut state = lock_scheduler(&self.shared.state);
        if !state.accepting {
            return request_id;
        }
        if let Some(lane) = state.lanes.get(&plugin_id) {
            lane.tokens.latest_query.store(request_id, Ordering::SeqCst);
            lane.tokens.latest_batch.store(0, Ordering::SeqCst);
            lane.mailbox.set_query(data);
            return request_id;
        }
        let mut needs_scheduler = false;
        if let Some(index) = state
            .queue
            .iter()
            .position(|entry| entry.plugin_id == plugin_id)
        {
            let entry = &mut state.queue[index];
            entry
                .tokens
                .latest_query
                .store(request_id, Ordering::SeqCst);
            entry.tokens.latest_batch.store(0, Ordering::SeqCst);
            entry.pending_batch = None;
            entry.pending_query = Some(data);
        } else {
            if state.queue.len() >= self.shared.config.max_queued_plugins.max(1) {
                state.queue.pop_front();
            }
            let tokens = Arc::new(PluginTokens::new());
            tokens.latest_query.store(request_id, Ordering::SeqCst);
            state.queue.push_back(QueuedEntry {
                plugin_id,
                tokens,
                pending_query: Some(data),
                pending_batch: None,
                pending_action: None,
            });
            needs_scheduler = true;
        }
        drop(state);
        if needs_scheduler {
            self.shared.wake.notify_all();
        }
        request_id
    }

    /// Enqueues one bounded inline batch for `plugin`. All scope queries in
    /// the batch run sequentially inside the plugin's lane, and every request
    /// emits its own `QueryFinished` event while the batch token is current.
    /// A newer normal query supersedes the batch, and a newer batch supersedes
    /// both older batches and normal queries for the same plugin.
    pub fn query_batch(
        &self,
        plugin: Arc<InstalledPlugin>,
        settings_cache: PluginSettingsCache,
        requests: Vec<(String, String)>,
        limit: u16,
    ) -> Vec<u64> {
        const MAX_INLINE_BATCH_REQUESTS: usize = 16;
        let requests = requests
            .into_iter()
            .take(MAX_INLINE_BATCH_REQUESTS)
            .collect::<Vec<_>>();
        if requests.is_empty() {
            return Vec::new();
        }
        let count = requests.len() as u64;
        let first_id = self.shared.next_query_id.fetch_add(count, Ordering::SeqCst) + 1;
        let request_ids = (0..count)
            .map(|offset| first_id + offset)
            .collect::<Vec<_>>();
        let batch_token = first_id;
        let pending = requests
            .into_iter()
            .zip(request_ids.iter().copied())
            .map(|((scope_id, query), request_id)| PendingQueryData {
                request_id,
                plugin: Arc::clone(&plugin),
                settings_cache: settings_cache.clone(),
                scope_id,
                query,
                limit,
            })
            .collect::<Vec<_>>();
        let batch = PendingQueryBatch {
            token: batch_token,
            requests: pending,
        };
        let plugin_id = plugin.package.id.clone();
        let mut state = lock_scheduler(&self.shared.state);
        if !state.accepting {
            return request_ids;
        }
        if let Some(lane) = state.lanes.get(&plugin_id) {
            lane.tokens.latest_query.store(0, Ordering::SeqCst);
            lane.tokens
                .latest_batch
                .store(batch_token, Ordering::SeqCst);
            lane.mailbox.set_batch(batch);
            return request_ids;
        }
        let mut needs_scheduler = false;
        if let Some(index) = state
            .queue
            .iter()
            .position(|entry| entry.plugin_id == plugin_id)
        {
            let entry = &mut state.queue[index];
            entry.tokens.latest_query.store(0, Ordering::SeqCst);
            entry
                .tokens
                .latest_batch
                .store(batch_token, Ordering::SeqCst);
            entry.pending_query = None;
            entry.pending_batch = Some(batch);
        } else {
            if state.queue.len() >= self.shared.config.max_queued_plugins.max(1) {
                state.queue.pop_front();
            }
            let tokens = Arc::new(PluginTokens::new());
            tokens.latest_batch.store(batch_token, Ordering::SeqCst);
            state.queue.push_back(QueuedEntry {
                plugin_id,
                tokens,
                pending_query: None,
                pending_batch: Some(batch),
                pending_action: None,
            });
            needs_scheduler = true;
        }
        drop(state);
        if needs_scheduler {
            self.shared.wake.notify_all();
        }
        request_ids
    }

    pub fn execute(
        &self,
        plugin: Arc<InstalledPlugin>,
        settings_cache: PluginSettingsCache,
        command_id: String,
        argument: String,
    ) -> u64 {
        let request_id = self.shared.next_action_id.fetch_add(1, Ordering::SeqCst) + 1;
        let data = PendingActionData {
            request_id,
            plugin,
            settings_cache,
            command_id,
            argument,
        };
        let plugin_id = data.plugin.package.id.clone();
        let mut state = lock_scheduler(&self.shared.state);
        if !state.accepting {
            return request_id;
        }
        if let Some(lane) = state.lanes.get(&plugin_id) {
            lane.tokens
                .latest_action
                .store(request_id, Ordering::SeqCst);
            lane.mailbox.set_action(data);
            return request_id;
        }
        let mut needs_scheduler = false;
        if let Some(index) = state
            .queue
            .iter()
            .position(|entry| entry.plugin_id == plugin_id)
        {
            let entry = &mut state.queue[index];
            entry
                .tokens
                .latest_action
                .store(request_id, Ordering::SeqCst);
            entry.pending_action = Some(data);
        } else {
            if state.queue.len() >= self.shared.config.max_queued_plugins.max(1) {
                state.queue.pop_front();
            }
            let tokens = Arc::new(PluginTokens::new());
            tokens.latest_action.store(request_id, Ordering::SeqCst);
            state.queue.push_back(QueuedEntry {
                plugin_id,
                tokens,
                pending_query: None,
                pending_batch: None,
                pending_action: Some(data),
            });
            needs_scheduler = true;
        }
        drop(state);
        if needs_scheduler {
            self.shared.wake.notify_all();
        }
        request_id
    }

    /// Cancels pending/in-flight inline query batches for `plugin_ids`
    /// without affecting normal single queries or actions. The lane loop and
    /// worker cancellation closure compare against `latest_batch`, so storing
    /// zero stops the current batch at the next boundary and aborts the
    /// running query when the backend polls its cancel callback.
    pub fn cancel_inline_batches(&self, plugin_ids: &[String]) {
        if plugin_ids.is_empty() {
            return;
        }
        let mut state = lock_scheduler(&self.shared.state);
        if !state.accepting {
            return;
        }
        for plugin_id in plugin_ids {
            if let Some(lane) = state.lanes.get(plugin_id) {
                lane.tokens.latest_batch.store(0, Ordering::SeqCst);
            }
            if let Some(index) = state
                .queue
                .iter()
                .position(|entry| &entry.plugin_id == plugin_id)
            {
                let entry = &mut state.queue[index];
                entry.tokens.latest_batch.store(0, Ordering::SeqCst);
                entry.pending_batch = None;
            }
        }
        // Drop queue entries left without any pending work so a later lane
        // spawn never starts a worker just to sit idle.
        state.queue.retain(|entry| {
            entry.pending_query.is_some()
                || entry.pending_batch.is_some()
                || entry.pending_action.is_some()
        });
    }

    pub fn unload_plugin(&self, plugin_id: String, purge_storage: bool) {
        let mut state = lock_scheduler(&self.shared.state);
        if !state.accepting {
            return;
        }
        if let Some(lane) = state.lanes.get(&plugin_id) {
            lane.tokens.latest_query.fetch_add(1, Ordering::SeqCst);
            lane.tokens.latest_batch.store(0, Ordering::SeqCst);
            lane.tokens.latest_action.fetch_add(1, Ordering::SeqCst);
            lane.mailbox.request_unload(purge_storage);
            return;
        }
        if let Some(index) = state
            .queue
            .iter()
            .position(|entry| entry.plugin_id == plugin_id)
        {
            let entry = state.queue.remove(index).expect("queue index is valid");
            entry.tokens.latest_query.fetch_add(1, Ordering::SeqCst);
            entry.tokens.latest_batch.store(0, Ordering::SeqCst);
            entry.tokens.latest_action.fetch_add(1, Ordering::SeqCst);
        }
        let mut needs_scheduler = false;
        if purge_storage
            && !state
                .pending_purges
                .iter()
                .any(|pending| pending == &plugin_id)
            && state.pending_purges.len() < MAX_PENDING_PURGES
        {
            state.pending_purges.push(plugin_id);
            needs_scheduler = true;
        }
        drop(state);
        if needs_scheduler {
            self.shared.wake.notify_all();
        }
    }

    pub fn unload_all(&self) {
        let mut state = lock_scheduler(&self.shared.state);
        if !state.accepting {
            return;
        }
        for lane in state.lanes.values() {
            lane.tokens.latest_query.fetch_add(1, Ordering::SeqCst);
            lane.tokens.latest_batch.store(0, Ordering::SeqCst);
            lane.tokens.latest_action.fetch_add(1, Ordering::SeqCst);
            lane.mailbox.request_unload_all();
        }
        while let Some(entry) = state.queue.pop_front() {
            entry.tokens.latest_query.fetch_add(1, Ordering::SeqCst);
            entry.tokens.latest_batch.store(0, Ordering::SeqCst);
            entry.tokens.latest_action.fetch_add(1, Ordering::SeqCst);
        }
        drop(state);
        self.shared.wake.notify_all();
    }

    pub fn reap_idle(&self) {
        let state = lock_scheduler(&self.shared.state);
        if !state.accepting {
            return;
        }
        for lane in state.lanes.values() {
            lane.mailbox.request_reap_check();
        }
    }

    /// Releases every idle lane (and therefore its worker process) as soon as
    /// it has no pending work. Used when the launcher hides or the user asks to
    /// free idle caches. Busy lanes finish their current call first; queued
    /// work is never cancelled.
    pub fn release_idle_workers(&self) {
        let state = lock_scheduler(&self.shared.state);
        if !state.accepting {
            return;
        }
        for lane in state.lanes.values() {
            lane.mailbox.request_yield_if_idle();
        }
    }

    pub fn shutdown(&self) {
        {
            let mut state = lock_scheduler(&self.shared.state);
            if state.accepting {
                state.accepting = false;
                state.shutdown = true;
                state.queue.clear();
                state.pending_purges.clear();
                for lane in state.lanes.values() {
                    lane.tokens.latest_query.fetch_add(1, Ordering::SeqCst);
                    lane.tokens.latest_batch.store(0, Ordering::SeqCst);
                    lane.tokens.latest_action.fetch_add(1, Ordering::SeqCst);
                    lane.mailbox.request_shutdown();
                }
            }
        }
        self.shared.wake.notify_all();
        if let Ok(mut join) = self.join.lock()
            && let Some(handle) = join.take()
        {
            let _ = handle.join();
        }
    }
}

fn run_plugin_scheduler(shared: Arc<SchedulerShared>) {
    loop {
        let (retired, purges) = {
            let mut state = lock_scheduler(&shared.state);
            (
                std::mem::take(&mut state.retired),
                std::mem::take(&mut state.pending_purges),
            )
        };
        for lane in retired {
            let _ = lane.join.join();
        }
        for plugin_id in purges {
            pipit_capability_broker::purge_plugin_storage(&shared.config.storage_dir, &plugin_id);
        }
        let mut state = lock_scheduler(&shared.state);
        let done = state.shutdown
            && state.lanes.is_empty()
            && state.retired.is_empty()
            && state.pending_purges.is_empty();
        if done {
            break;
        }
        while state.lanes.len() < shared.config.max_lanes.max(1) {
            let Some(entry) = state.queue.pop_front() else {
                break;
            };
            if entry.pending_query.is_none()
                && entry.pending_batch.is_none()
                && entry.pending_action.is_none()
            {
                continue;
            }
            spawn_lane_locked(&mut state, &shared, entry);
        }
        // A queued plugin needs a lane slot: ask idle lanes to release their
        // worker after their current batch so the queue cannot wait a full
        // idle timeout behind unrelated plugins.
        if !state.queue.is_empty() && state.lanes.len() >= shared.config.max_lanes.max(1) {
            for lane in state.lanes.values() {
                lane.mailbox.request_yield_if_idle();
            }
        }
        if !state.retired.is_empty() || !state.pending_purges.is_empty() {
            continue;
        }
        state = shared
            .wake
            .wait(state)
            .unwrap_or_else(|err| err.into_inner());
    }
}

fn spawn_lane_locked(
    state: &mut SchedulerState,
    shared: &Arc<SchedulerShared>,
    entry: QueuedEntry,
) {
    let plugin_id = entry.plugin_id;
    let tokens = entry.tokens;
    let starts_inline = entry.pending_batch.is_some()
        && entry.pending_query.is_none()
        && entry.pending_action.is_none();
    let mailbox = Arc::new(LaneMailbox::new(
        entry.pending_query,
        entry.pending_batch,
        entry.pending_action,
    ));
    let lane_shared = Arc::clone(shared);
    let lane_plugin_id = plugin_id.clone();
    let lane_tokens = Arc::clone(&tokens);
    let lane_mailbox = Arc::clone(&mailbox);
    let join = match thread::Builder::new()
        .name(format!("pipit-plugin-lane-{plugin_id}"))
        .spawn(move || {
            run_plugin_lane(
                lane_shared,
                lane_plugin_id,
                lane_tokens,
                lane_mailbox,
                starts_inline,
            )
        }) {
        Ok(join) => join,
        Err(_) => return,
    };
    state.lanes.insert(
        plugin_id,
        LaneControl {
            mailbox,
            tokens,
            join,
        },
    );
}

fn detach_current_lane(
    state: &mut SchedulerState,
    plugin_id: &str,
    mailbox: &Arc<LaneMailbox>,
    wake: &Condvar,
) {
    let is_current = state
        .lanes
        .get(plugin_id)
        .is_some_and(|lane| Arc::ptr_eq(&lane.mailbox, mailbox));
    if is_current && let Some(lane) = state.lanes.remove(plugin_id) {
        state.retired.push(lane);
        wake.notify_all();
    }
}

fn run_plugin_lane(
    shared: Arc<SchedulerShared>,
    plugin_id: String,
    tokens: Arc<PluginTokens>,
    mailbox: Arc<LaneMailbox>,
    starts_inline: bool,
) {
    let mut backend: Box<dyn PluginLaneBackend> = match &shared.config.backend_factory {
        Some(factory) => factory(&plugin_id),
        None => Box::new(SupervisorLaneBackend {
            supervisor: PluginSupervisor::new(shared.config.supervisor.clone()),
            storage_dir: shared.config.storage_dir.clone(),
        }),
    };
    // Inline-only lanes shut down their worker after the short inline idle
    // timeout; any scoped query or action upgrades the lane to the full idle
    // timeout so user-invoked plugin scopes stay warm.
    let mut inline_only = starts_inline;
    let mut idle_since = Instant::now();
    loop {
        let idle_timeout = if inline_only {
            shared.config.inline_idle_timeout
        } else {
            shared.config.idle_timeout
        };
        let step = lane_take_work(&shared, &plugin_id, &mailbox, idle_timeout, idle_since);
        match step {
            LaneLoopStep::Exit => break,
            LaneLoopStep::Run(LaneWork::Query(query)) => {
                inline_only = false;
                if tokens.latest_query.load(Ordering::SeqCst) == query.request_id {
                    let result = backend.query(
                        &query.plugin,
                        &query.settings_cache,
                        &query.scope_id,
                        &query.query,
                        query.limit,
                        &|| tokens.latest_query.load(Ordering::SeqCst) != query.request_id,
                    );
                    if tokens.latest_query.load(Ordering::SeqCst) == query.request_id {
                        (shared.callback)(PluginServiceEvent::QueryFinished {
                            request_id: query.request_id,
                            plugin_id: query.plugin.package.id.clone(),
                            scope_id: query.scope_id,
                            query: query.query,
                            result,
                        });
                    }
                }
                idle_since = Instant::now();
            }
            LaneLoopStep::Run(LaneWork::QueryBatch(batch)) => {
                inline_only = true;
                for query in batch.requests {
                    if tokens.latest_batch.load(Ordering::SeqCst) != batch.token {
                        break;
                    }
                    let result = backend.query(
                        &query.plugin,
                        &query.settings_cache,
                        &query.scope_id,
                        &query.query,
                        query.limit,
                        &|| tokens.latest_batch.load(Ordering::SeqCst) != batch.token,
                    );
                    if tokens.latest_batch.load(Ordering::SeqCst) != batch.token {
                        break;
                    }
                    (shared.callback)(PluginServiceEvent::QueryFinished {
                        request_id: query.request_id,
                        plugin_id: query.plugin.package.id.clone(),
                        scope_id: query.scope_id,
                        query: query.query,
                        result,
                    });
                }
                idle_since = Instant::now();
            }
            LaneLoopStep::Run(LaneWork::Execute(action)) => {
                inline_only = false;
                if tokens.latest_action.load(Ordering::SeqCst) == action.request_id {
                    let result = backend.execute(
                        &action.plugin,
                        &action.settings_cache,
                        &action.command_id,
                        &action.argument,
                        &|| tokens.latest_action.load(Ordering::SeqCst) != action.request_id,
                    );
                    if tokens.latest_action.load(Ordering::SeqCst) == action.request_id {
                        (shared.callback)(PluginServiceEvent::ActionFinished {
                            request_id: action.request_id,
                            plugin_id: action.plugin.package.id.clone(),
                            result,
                        });
                    }
                }
                idle_since = Instant::now();
            }
            LaneLoopStep::Run(LaneWork::Unload { purge_storage }) => {
                backend.unload_plugin(&plugin_id);
                if purge_storage {
                    pipit_capability_broker::purge_plugin_storage(
                        &shared.config.storage_dir,
                        &plugin_id,
                    );
                }
                finish_lane_after_unload(&shared, &plugin_id, &tokens, &mailbox, &mut *backend);
                break;
            }
            LaneLoopStep::Run(LaneWork::UnloadAll) => {
                backend.unload_all();
                finish_lane_after_unload(&shared, &plugin_id, &tokens, &mailbox, &mut *backend);
                break;
            }
            LaneLoopStep::Run(LaneWork::Shutdown) => {
                backend.unload_all();
                break;
            }
            LaneLoopStep::Run(LaneWork::ReapCheck) => {
                backend.reap_idle();
            }
        }
    }
}

fn lane_take_work(
    shared: &Arc<SchedulerShared>,
    plugin_id: &str,
    mailbox: &Arc<LaneMailbox>,
    idle_timeout: Duration,
    idle_since: Instant,
) -> LaneLoopStep {
    let idle_deadline = idle_since + idle_timeout;
    loop {
        let mut state = lock_scheduler(&shared.state);
        let mut mb = mailbox.state.lock().unwrap_or_else(|err| err.into_inner());
        if mb.shutdown {
            mb.shutdown = false;
            mb.pending_query = None;
            mb.pending_batch = None;
            mb.pending_action = None;
            mb.pending_unload = None;
            mb.unload_all = false;
            mb.reap_check = false;
            detach_current_lane(&mut state, plugin_id, mailbox, &shared.wake);
            return LaneLoopStep::Run(LaneWork::Shutdown);
        }
        if let Some(purge_storage) = mb.pending_unload.take() {
            mb.unload_all = false;
            return LaneLoopStep::Run(LaneWork::Unload { purge_storage });
        }
        if mb.unload_all {
            mb.unload_all = false;
            return LaneLoopStep::Run(LaneWork::UnloadAll);
        }
        if let Some(action) = mb.pending_action.take() {
            return LaneLoopStep::Run(LaneWork::Execute(action));
        }
        if let Some(batch) = mb.pending_batch.take() {
            return LaneLoopStep::Run(LaneWork::QueryBatch(batch));
        }
        if let Some(query) = mb.pending_query.take() {
            return LaneLoopStep::Run(LaneWork::Query(query));
        }
        if mb.reap_check {
            mb.reap_check = false;
            return LaneLoopStep::Run(LaneWork::ReapCheck);
        }
        if mb.yield_if_idle {
            mb.yield_if_idle = false;
            detach_current_lane(&mut state, plugin_id, mailbox, &shared.wake);
            return LaneLoopStep::Exit;
        }
        let now = Instant::now();
        if now >= idle_deadline {
            detach_current_lane(&mut state, plugin_id, mailbox, &shared.wake);
            return LaneLoopStep::Exit;
        }
        let remaining = idle_deadline.saturating_duration_since(now);
        drop(state);
        let (guard, _) = mailbox
            .wake
            .wait_timeout(mb, remaining)
            .unwrap_or_else(|err| err.into_inner());
        drop(guard);
    }
}

fn finish_lane_after_unload(
    shared: &Arc<SchedulerShared>,
    plugin_id: &str,
    tokens: &Arc<PluginTokens>,
    mailbox: &Arc<LaneMailbox>,
    backend: &mut dyn PluginLaneBackend,
) {
    loop {
        let repeat_purge = {
            let mut state = lock_scheduler(&shared.state);
            let mut mb = mailbox.state.lock().unwrap_or_else(|err| err.into_inner());
            let mut repeat = None;
            if let Some(purge) = mb.pending_unload.take() {
                repeat = Some(purge || mb.unload_all);
                mb.unload_all = false;
            } else if mb.unload_all {
                mb.unload_all = false;
                repeat = Some(false);
            }
            if repeat.is_none() {
                let shutdown = mb.shutdown || !state.accepting;
                mb.shutdown = false;
                mb.reap_check = false;
                let leftovers = if shutdown {
                    mb.pending_query = None;
                    mb.pending_batch = None;
                    mb.pending_action = None;
                    None
                } else {
                    let pending_query = mb.pending_query.take();
                    let pending_batch = mb.pending_batch.take();
                    let pending_action = mb.pending_action.take();
                    if pending_query.is_none()
                        && pending_batch.is_none()
                        && pending_action.is_none()
                    {
                        None
                    } else {
                        Some((pending_query, pending_batch, pending_action))
                    }
                };
                detach_current_lane(&mut state, plugin_id, mailbox, &shared.wake);
                if let Some((pending_query, pending_batch, pending_action)) = leftovers {
                    if state.queue.len() >= shared.config.max_queued_plugins.max(1) {
                        state.queue.pop_front();
                    }
                    state.queue.push_back(QueuedEntry {
                        plugin_id: plugin_id.to_owned(),
                        tokens: Arc::clone(tokens),
                        pending_query,
                        pending_batch,
                        pending_action,
                    });
                    shared.wake.notify_all();
                }
            }
            repeat
        };
        let Some(purge_storage) = repeat_purge else {
            return;
        };
        backend.unload_plugin(plugin_id);
        if purge_storage {
            pipit_capability_broker::purge_plugin_storage(&shared.config.storage_dir, plugin_id);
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

/// Query timeout for a plugin from its manifest (`[plugin] query_timeout_ms`;
/// V1-V4 manifests default to 2000 ms and V5 validates 1000..=8000).
fn plugin_query_timeout(package: &PluginPackage) -> Duration {
    Duration::from_millis(u64::from(package.query_timeout_ms))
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
        plugin.package.manifest_version,
        &plugin.package.permissions,
        &settings_vec,
        generation,
        scope_id,
        query,
        limit,
        Some(plugin_query_timeout(&plugin.package)),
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
        plugin.package.manifest_version,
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

    fn installed_from_manifest(manifest: &str) -> InstalledPlugin {
        InstalledPlugin {
            package: plugin_packages::parse_package(manifest).expect("test package"),
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }
    }

    fn plugin_with_id(id: &str) -> InstalledPlugin {
        installed_from_manifest(&format!(
            "PIPIT-PLUGIN-V3\n[plugin]\nid = {id}\nname = {id}\nversion = 1.0.0\n\
             [scope.test]\nlabel = Test\n"
        ))
    }

    fn pending_query_for(
        plugin: &Arc<InstalledPlugin>,
        request_id: u64,
        query: &str,
    ) -> PendingQueryData {
        PendingQueryData {
            request_id,
            plugin: Arc::clone(plugin),
            settings_cache: HashMap::new(),
            scope_id: "test".to_owned(),
            query: query.to_owned(),
            limit: 10,
        }
    }

    fn pending_action_for(
        plugin: &Arc<InstalledPlugin>,
        request_id: u64,
        command_id: &str,
    ) -> PendingActionData {
        PendingActionData {
            request_id,
            plugin: Arc::clone(plugin),
            settings_cache: HashMap::new(),
            command_id: command_id.to_owned(),
            argument: "{}".to_owned(),
        }
    }

    #[derive(Clone, Debug)]
    enum RecordedEvent {
        Query {
            request_id: u64,
            plugin_id: String,
            scope_id: String,
            query: String,
            result: Result<Vec<DynamicPluginItem>, String>,
        },
        Action {
            request_id: u64,
            plugin_id: String,
            result: Result<DynamicActionOutcome, String>,
        },
    }

    struct EventLog {
        events: Mutex<Vec<RecordedEvent>>,
        wake: Condvar,
    }

    impl EventLog {
        fn new() -> Self {
            Self {
                events: Mutex::new(Vec::new()),
                wake: Condvar::new(),
            }
        }

        fn callback(self: &Arc<Self>) -> impl Fn(PluginServiceEvent) + Send + Sync + 'static {
            let log = Arc::clone(self);
            move |event| {
                let recorded = match event {
                    PluginServiceEvent::QueryFinished {
                        request_id,
                        plugin_id,
                        scope_id,
                        query,
                        result,
                    } => RecordedEvent::Query {
                        request_id,
                        plugin_id,
                        scope_id,
                        query,
                        result,
                    },
                    PluginServiceEvent::ActionFinished {
                        request_id,
                        plugin_id,
                        result,
                    } => RecordedEvent::Action {
                        request_id,
                        plugin_id,
                        result,
                    },
                };
                let mut events = log.events.lock().unwrap_or_else(|err| err.into_inner());
                events.push(recorded);
                log.wake.notify_all();
            }
        }

        fn wait_for(&self, predicate: impl Fn(&RecordedEvent) -> bool) -> RecordedEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut events = self.events.lock().unwrap_or_else(|err| err.into_inner());
            loop {
                if let Some(event) = events.iter().find(|event| predicate(event)) {
                    return event.clone();
                }
                let now = Instant::now();
                if now >= deadline {
                    panic!("timed out waiting for plugin event; got {events:?}");
                }
                let (guard, _) = self
                    .wake
                    .wait_timeout(events, deadline - now)
                    .unwrap_or_else(|err| err.into_inner());
                events = guard;
            }
        }

        fn wait_for_query(&self, request_id: u64) -> RecordedEvent {
            self.wait_for(|event| {
                matches!(event, RecordedEvent::Query { request_id: id, .. } if *id == request_id)
            })
        }

        fn wait_for_action(&self, request_id: u64) -> RecordedEvent {
            self.wait_for(|event| {
                matches!(event, RecordedEvent::Action { request_id: id, .. } if *id == request_id)
            })
        }

        fn snapshot(&self) -> Vec<RecordedEvent> {
            self.events
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .clone()
        }
    }

    #[derive(Default)]
    struct FakeState {
        trace: Vec<String>,
        releases: HashSet<String>,
        lane_created: Vec<String>,
        lane_dropped: Vec<String>,
        active_lanes: usize,
        max_active_lanes: usize,
        unloaded: Vec<String>,
        unload_all: usize,
        reap_idle: usize,
        query_started: Vec<(String, String)>,
        query_cancelled: Vec<(String, String)>,
        execute_started: Vec<(String, String)>,
    }

    struct FakeLog {
        state: Mutex<FakeState>,
        wake: Condvar,
    }

    impl FakeLog {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                state: Mutex::new(FakeState::default()),
                wake: Condvar::new(),
            })
        }

        fn with<R>(&self, inspect: impl FnOnce(&FakeState) -> R) -> R {
            let state = self.state.lock().unwrap_or_else(|err| err.into_inner());
            inspect(&state)
        }

        fn modify(&self, change: impl FnOnce(&mut FakeState)) {
            let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
            change(&mut state);
            self.wake.notify_all();
        }

        fn wait_until(&self, label: &str, predicate: impl Fn(&FakeState) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
            loop {
                if predicate(&state) {
                    return;
                }
                let now = Instant::now();
                if now >= deadline {
                    panic!("timed out waiting for {label}; trace: {:?}", state.trace);
                }
                let (guard, _) = self
                    .wake
                    .wait_timeout(state, deadline - now)
                    .unwrap_or_else(|err| err.into_inner());
                state = guard;
            }
        }

        fn wait_step(&self) {
            let state = self.state.lock().unwrap_or_else(|err| err.into_inner());
            let _ = self
                .wake
                .wait_timeout(state, Duration::from_millis(5))
                .unwrap_or_else(|err| err.into_inner());
        }

        fn lane_created(&self, plugin_id: &str) {
            self.modify(|state| {
                state.trace.push(format!("lane-created {plugin_id}"));
                state.lane_created.push(plugin_id.to_owned());
                state.active_lanes += 1;
                state.max_active_lanes = state.max_active_lanes.max(state.active_lanes);
            });
        }

        fn lane_dropped(&self, plugin_id: &str) {
            self.modify(|state| {
                state.trace.push(format!("lane-dropped {plugin_id}"));
                state.lane_dropped.push(plugin_id.to_owned());
                state.active_lanes = state.active_lanes.saturating_sub(1);
            });
        }

        fn release(&self, plugin_id: &str) {
            self.modify(|state| {
                state.trace.push(format!("release {plugin_id}"));
                state.releases.insert(plugin_id.to_owned());
            });
        }

        fn is_released(&self, plugin_id: &str) -> bool {
            self.with(|state| state.releases.contains(plugin_id))
        }

        fn query_started(&self, plugin_id: &str, query: &str) {
            self.modify(|state| {
                state.trace.push(format!("query-start {plugin_id} {query}"));
                state
                    .query_started
                    .push((plugin_id.to_owned(), query.to_owned()));
            });
        }

        fn query_cancelled(&self, plugin_id: &str, query: &str) {
            self.modify(|state| {
                state
                    .trace
                    .push(format!("query-cancel {plugin_id} {query}"));
                state
                    .query_cancelled
                    .push((plugin_id.to_owned(), query.to_owned()));
            });
        }

        fn execute_started(&self, plugin_id: &str, command_id: &str) {
            self.modify(|state| {
                state
                    .trace
                    .push(format!("execute-start {plugin_id} {command_id}"));
                state
                    .execute_started
                    .push((plugin_id.to_owned(), command_id.to_owned()));
            });
        }

        fn unloaded(&self, plugin_id: &str) {
            self.modify(|state| {
                state.trace.push(format!("unloaded {plugin_id}"));
                state.unloaded.push(plugin_id.to_owned());
            });
        }

        fn unload_all(&self) {
            self.modify(|state| {
                state.trace.push("unload-all".to_owned());
                state.unload_all += 1;
            });
        }

        fn reap_idle(&self) {
            self.modify(|state| {
                state.trace.push("reap-idle".to_owned());
                state.reap_idle += 1;
            });
        }
    }

    struct FakeBackend {
        plugin_id: String,
        log: Arc<FakeLog>,
    }

    impl FakeBackend {
        fn new(plugin_id: &str, log: Arc<FakeLog>) -> Self {
            log.lane_created(plugin_id);
            Self {
                plugin_id: plugin_id.to_owned(),
                log,
            }
        }
    }

    impl Drop for FakeBackend {
        fn drop(&mut self) {
            self.log.lane_dropped(&self.plugin_id);
        }
    }

    fn fake_item(plugin_id: &str, query: &str) -> DynamicPluginItem {
        DynamicPluginItem {
            id: format!("{plugin_id}:{query}"),
            title: query.to_owned(),
            subtitle: plugin_id.to_owned(),
            icon_kind: "code".to_owned(),
            action_kind: "copy_text".to_owned(),
            action_value: query.to_owned(),
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
        }
    }

    impl PluginLaneBackend for FakeBackend {
        fn query(
            &mut self,
            plugin: &InstalledPlugin,
            _settings_cache: &PluginSettingsCache,
            _scope_id: &str,
            query: &str,
            _limit: u16,
            cancel: &dyn Fn() -> bool,
        ) -> Result<Vec<DynamicPluginItem>, String> {
            let plugin_id = plugin.package.id.clone();
            self.log.query_started(&plugin_id, query);
            if query.starts_with("block-until-cancel") {
                while !cancel() {
                    self.log.wait_step();
                }
                self.log.query_cancelled(&plugin_id, query);
                return Err("plugin call cancelled".to_owned());
            }
            if query.starts_with("block-until-release") {
                loop {
                    if cancel() {
                        self.log.query_cancelled(&plugin_id, query);
                        return Err("plugin call cancelled".to_owned());
                    }
                    if self.log.is_released(&plugin_id) {
                        break;
                    }
                    self.log.wait_step();
                }
            }
            Ok(vec![fake_item(&plugin_id, query)])
        }

        fn execute(
            &mut self,
            plugin: &InstalledPlugin,
            _settings_cache: &PluginSettingsCache,
            command_id: &str,
            argument: &str,
            cancel: &dyn Fn() -> bool,
        ) -> Result<DynamicActionOutcome, String> {
            let plugin_id = plugin.package.id.clone();
            self.log.execute_started(&plugin_id, command_id);
            if command_id.starts_with("block-until-cancel") {
                while !cancel() {
                    self.log.wait_step();
                }
                self.log.query_cancelled(&plugin_id, command_id);
                return Err("plugin call cancelled".to_owned());
            }
            if command_id.starts_with("block-until-release") {
                loop {
                    if cancel() {
                        return Err("plugin call cancelled".to_owned());
                    }
                    if self.log.is_released(&plugin_id) {
                        break;
                    }
                    self.log.wait_step();
                }
            }
            Ok(DynamicActionOutcome {
                status: "executed".to_owned(),
                copy_text: Some(argument.to_owned()),
                open_url: None,
                notify_title: None,
                notify_body: None,
            })
        }

        fn unload_plugin(&mut self, plugin_id: &str) {
            self.log.unloaded(plugin_id);
        }

        fn unload_all(&mut self) {
            self.log.unload_all();
        }

        fn reap_idle(&mut self) {
            self.log.reap_idle();
        }
    }

    fn fake_factory(log: &Arc<FakeLog>) -> LaneBackendFactory {
        let log = Arc::clone(log);
        Arc::new(move |plugin_id: &str| {
            Box::new(FakeBackend::new(plugin_id, Arc::clone(&log))) as Box<dyn PluginLaneBackend>
        })
    }

    fn fake_service(
        test_name: &str,
        max_lanes: usize,
        idle_timeout: Duration,
        max_queued_plugins: usize,
    ) -> (PluginServiceHandle, Arc<FakeLog>, Arc<EventLog>, PathBuf) {
        fake_service_with_inline_idle(
            test_name,
            max_lanes,
            idle_timeout,
            idle_timeout,
            max_queued_plugins,
        )
    }

    fn fake_service_with_inline_idle(
        test_name: &str,
        max_lanes: usize,
        idle_timeout: Duration,
        inline_idle_timeout: Duration,
        max_queued_plugins: usize,
    ) -> (PluginServiceHandle, Arc<FakeLog>, Arc<EventLog>, PathBuf) {
        let storage_dir = std::env::temp_dir().join(format!(
            "pipit-plugin-runtime-{test_name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&storage_dir);
        let _ = std::fs::create_dir_all(&storage_dir);
        let log = FakeLog::new();
        let events = Arc::new(EventLog::new());
        let config = PluginServiceConfig {
            max_lanes,
            idle_timeout,
            inline_idle_timeout,
            max_queued_plugins,
            supervisor: SupervisorConfig::default(),
            storage_dir: storage_dir.clone(),
            backend_factory: Some(fake_factory(&log)),
        };
        let handle = PluginServiceHandle::start_with_config(events.callback(), config);
        (handle, log, events, storage_dir)
    }

    #[test]
    fn production_lane_limits_match_adr_0049() {
        let config = PluginServiceConfig::production(PathBuf::from("plugin-data"));
        assert_eq!(config.max_lanes, 4);
        assert_eq!(config.idle_timeout, Duration::from_secs(30));
        assert_eq!(config.inline_idle_timeout, Duration::from_secs(5));
        assert_eq!(config.max_queued_plugins, 64);
        assert_eq!(config.supervisor.max_active_workers, 1);
        assert_eq!(config.supervisor.execute_timeout, Duration::from_secs(5));
        assert!(config.backend_factory.is_none());
    }

    #[test]
    fn plugin_query_timeout_uses_manifest_or_default() {
        let v4 = installed_from_manifest(
            "PIPIT-PLUGIN-V4\n[plugin]\nid = com.example.v4\nname = V4\nversion = 1.0.0\n\
             [scope.find]\nlabel = Find\n",
        );
        assert_eq!(v4.package.manifest_version, 4);
        assert_eq!(
            plugin_query_timeout(&v4.package),
            Duration::from_millis(2000)
        );

        let v5_long = installed_from_manifest(
            "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.v5\nname = V5\nversion = 1.0.0\n\
             query_timeout_ms = 8000\n[permissions]\nnetwork = api.example.com\n\
             [scope.find]\nlabel = Find\n",
        );
        assert_eq!(v5_long.package.manifest_version, 5);
        assert_eq!(
            plugin_query_timeout(&v5_long.package),
            Duration::from_millis(8000)
        );

        let v5_default = installed_from_manifest(
            "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.v5d\nname = V5D\nversion = 1.0.0\n\
             [permissions]\nnetwork = api.example.com\n[scope.find]\nlabel = Find\n",
        );
        assert_eq!(
            plugin_query_timeout(&v5_default.package),
            Duration::from_millis(2000)
        );

        let v5_min = installed_from_manifest(
            "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.v5m\nname = V5M\nversion = 1.0.0\n\
             query_timeout_ms = 1000\n[permissions]\nnetwork = api.example.com\n\
             [scope.find]\nlabel = Find\n",
        );
        assert_eq!(
            plugin_query_timeout(&v5_min.package),
            Duration::from_millis(1000)
        );
    }

    #[test]
    fn lane_mailbox_merges_latest_work_and_prioritizes_unload_flags() {
        let plugin = Arc::new(plugin_with_id("com.example.aaa"));
        let mailbox = LaneMailbox::new(
            Some(pending_query_for(&plugin, 1, "initial")),
            None,
            Some(pending_action_for(&plugin, 2, "initial-action")),
        );
        {
            let state = mailbox.state.lock().unwrap();
            assert_eq!(state.pending_query.as_ref().map(|q| q.request_id), Some(1));
            assert_eq!(state.pending_action.as_ref().map(|a| a.request_id), Some(2));
        }
        mailbox.set_query(pending_query_for(&plugin, 3, "second"));
        mailbox.set_action(pending_action_for(&plugin, 4, "a2"));
        mailbox.set_query(pending_query_for(&plugin, 5, "third"));
        mailbox.request_reap_check();
        {
            let state = mailbox.state.lock().unwrap();
            assert_eq!(state.pending_query.as_ref().map(|q| q.request_id), Some(5));
            assert_eq!(
                state.pending_query.as_ref().map(|q| q.query.as_str()),
                Some("third")
            );
            assert_eq!(state.pending_action.as_ref().map(|a| a.request_id), Some(4));
            assert_eq!(
                state.pending_action.as_ref().map(|a| a.command_id.as_str()),
                Some("a2")
            );
            assert!(state.reap_check);
            assert!(!state.unload_all);
            assert!(!state.shutdown);
        }
        mailbox.request_unload(false);
        mailbox.request_unload(true);
        {
            let state = mailbox.state.lock().unwrap();
            assert!(state.pending_query.is_none());
            assert!(state.pending_action.is_none());
            assert_eq!(state.pending_unload, Some(true));
        }
        mailbox.request_unload_all();
        {
            let state = mailbox.state.lock().unwrap();
            assert!(state.unload_all);
            assert_eq!(state.pending_unload, Some(true));
        }
        mailbox.request_shutdown();
        {
            let state = mailbox.state.lock().unwrap();
            assert!(state.shutdown);
            assert!(!state.unload_all);
            assert!(!state.reap_check);
            assert!(state.pending_query.is_none());
            assert!(state.pending_action.is_none());
            assert!(state.pending_unload.is_none());
        }
    }

    #[test]
    fn latest_only_merging_suppresses_superseded_query_and_action_events() {
        let (handle, log, events, storage_dir) =
            fake_service("latest-only", 1, Duration::from_secs(30), 8);
        let plugin = Arc::new(plugin_with_id("com.example.aaa"));

        let first = handle.query(
            Arc::clone(&plugin),
            HashMap::new(),
            "test".to_owned(),
            "block-until-release".to_owned(),
            10,
        );
        log.wait_until("first query in flight", |state| {
            state
                .query_started
                .iter()
                .any(|(id, query)| id == "com.example.aaa" && query == "block-until-release")
        });
        let stale = handle.query(
            Arc::clone(&plugin),
            HashMap::new(),
            "test".to_owned(),
            "stale".to_owned(),
            10,
        );
        let newest = handle.query(
            Arc::clone(&plugin),
            HashMap::new(),
            "test".to_owned(),
            "newest".to_owned(),
            10,
        );
        match events.wait_for_query(newest) {
            RecordedEvent::Query {
                plugin_id,
                scope_id,
                query,
                result,
                ..
            } => {
                assert_eq!(plugin_id, "com.example.aaa");
                assert_eq!(scope_id, "test");
                assert_eq!(query, "newest");
                assert!(result.is_ok());
            }
            other => panic!("unexpected event {other:?}"),
        }
        log.wait_until("in-flight query cancelled", |state| {
            state
                .query_cancelled
                .iter()
                .any(|(id, query)| id == "com.example.aaa" && query == "block-until-release")
        });

        let action_first = handle.execute(
            Arc::clone(&plugin),
            HashMap::new(),
            "block-until-release".to_owned(),
            "arg".to_owned(),
        );
        log.wait_until("first action in flight", |state| {
            state
                .execute_started
                .iter()
                .any(|(id, cmd)| id == "com.example.aaa" && cmd == "block-until-release")
        });
        let action_stale = handle.execute(
            Arc::clone(&plugin),
            HashMap::new(),
            "cmd-stale".to_owned(),
            "arg".to_owned(),
        );
        let action_newest = handle.execute(
            Arc::clone(&plugin),
            HashMap::new(),
            "cmd-newest".to_owned(),
            "arg".to_owned(),
        );
        match events.wait_for_action(action_newest) {
            RecordedEvent::Action {
                plugin_id, result, ..
            } => {
                assert_eq!(plugin_id, "com.example.aaa");
                assert!(result.is_ok());
            }
            other => panic!("unexpected event {other:?}"),
        }

        let snapshot = events.snapshot();
        assert_eq!(snapshot.len(), 2, "{snapshot:?}");
        assert!(!snapshot.iter().any(|event| matches!(
            event,
            RecordedEvent::Query { request_id, .. }
                if *request_id == first || *request_id == stale
        )));
        assert!(!snapshot.iter().any(|event| matches!(
            event,
            RecordedEvent::Action { request_id, .. }
                if *request_id == action_first || *request_id == action_stale
        )));
        assert!(log.with(|state| {
            !state
                .execute_started
                .iter()
                .any(|(_, cmd)| cmd == "cmd-stale")
        }));

        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn dispatch_queue_merges_by_plugin_and_evicts_oldest_when_full() {
        let (handle, log, events, storage_dir) =
            fake_service("dispatch-queue", 1, Duration::from_secs(30), 2);
        let plugin_a = Arc::new(plugin_with_id("com.example.aaa"));
        let plugin_b = Arc::new(plugin_with_id("com.example.bbb"));
        let plugin_c = Arc::new(plugin_with_id("com.example.ccc"));
        let plugin_d = Arc::new(plugin_with_id("com.example.ddd"));

        let a1 = handle.query(
            Arc::clone(&plugin_a),
            HashMap::new(),
            "test".to_owned(),
            "block-until-cancel".to_owned(),
            10,
        );
        log.wait_until("plugin A lane in flight", |state| {
            state
                .query_started
                .iter()
                .any(|(id, _)| id == "com.example.aaa")
        });

        let _b1 = handle.query(
            Arc::clone(&plugin_b),
            HashMap::new(),
            "test".to_owned(),
            "b-old".to_owned(),
            10,
        );
        let _b2 = handle.query(
            Arc::clone(&plugin_b),
            HashMap::new(),
            "test".to_owned(),
            "b-new".to_owned(),
            10,
        );
        let c1 = handle.query(
            Arc::clone(&plugin_c),
            HashMap::new(),
            "test".to_owned(),
            "c".to_owned(),
            10,
        );
        {
            let state = lock_scheduler(&handle.shared.state);
            assert_eq!(
                state
                    .queue
                    .iter()
                    .map(|entry| entry.plugin_id.as_str())
                    .collect::<Vec<_>>(),
                ["com.example.bbb", "com.example.ccc"]
            );
            assert_eq!(
                state.queue[0]
                    .pending_query
                    .as_ref()
                    .map(|query| query.query.as_str()),
                Some("b-new")
            );
        }
        let d1 = handle.query(
            Arc::clone(&plugin_d),
            HashMap::new(),
            "test".to_owned(),
            "d".to_owned(),
            10,
        );
        {
            let state = lock_scheduler(&handle.shared.state);
            assert_eq!(
                state
                    .queue
                    .iter()
                    .map(|entry| entry.plugin_id.as_str())
                    .collect::<Vec<_>>(),
                ["com.example.ccc", "com.example.ddd"]
            );
        }

        handle.unload_plugin("com.example.aaa".to_owned(), false);
        events.wait_for_query(c1);
        handle.unload_plugin("com.example.ccc".to_owned(), false);
        events.wait_for_query(d1);
        log.wait_until("plugin D finished", |state| {
            state
                .query_started
                .iter()
                .any(|(id, _)| id == "com.example.ddd")
        });
        assert!(log.with(|state| {
            !state
                .query_started
                .iter()
                .any(|(id, _)| id == "com.example.bbb")
        }));
        let snapshot = events.snapshot();
        assert!(!snapshot.iter().any(|event| matches!(
            event,
            RecordedEvent::Query { plugin_id, .. } if plugin_id == "com.example.bbb"
        )));
        assert!(!snapshot.iter().any(|event| matches!(
            event,
            RecordedEvent::Query { request_id, .. } if *request_id == a1
        )));

        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn lane_limit_bounds_concurrency_and_frees_slots_after_unload() {
        let (handle, log, events, storage_dir) =
            fake_service("lane-limit", 2, Duration::from_secs(30), 8);
        let plugin_a = Arc::new(plugin_with_id("com.example.aaa"));
        let plugin_b = Arc::new(plugin_with_id("com.example.bbb"));
        let plugin_c = Arc::new(plugin_with_id("com.example.ccc"));

        let _a1 = handle.query(
            Arc::clone(&plugin_a),
            HashMap::new(),
            "test".to_owned(),
            "block-until-release".to_owned(),
            10,
        );
        let b1 = handle.query(
            Arc::clone(&plugin_b),
            HashMap::new(),
            "test".to_owned(),
            "block-until-release".to_owned(),
            10,
        );
        let c1 = handle.query(
            Arc::clone(&plugin_c),
            HashMap::new(),
            "test".to_owned(),
            "c".to_owned(),
            10,
        );
        log.wait_until("two lanes active", |state| {
            let started = state
                .query_started
                .iter()
                .filter(|(_, query)| query == "block-until-release")
                .count();
            started == 2 && state.active_lanes == 2
        });
        assert_eq!(log.with(|state| state.max_active_lanes), 2);
        assert!(log.with(|state| {
            !state
                .query_started
                .iter()
                .any(|(id, _)| id == "com.example.ccc")
        }));

        handle.unload_plugin("com.example.aaa".to_owned(), false);
        events.wait_for_query(c1);
        assert!(log.with(|state| state.max_active_lanes <= 2));
        log.release("com.example.bbb");
        events.wait_for_query(b1);
        let snapshot = events.snapshot();
        assert!(
            !snapshot
                .iter()
                .any(|event| matches!(event, RecordedEvent::Query { plugin_id, .. } if plugin_id == "com.example.aaa")),
            "unloaded lane must not emit events: {snapshot:?}"
        );

        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn idle_lane_reclaims_its_slot_and_queued_plugin_is_promoted() {
        let (handle, log, events, storage_dir) =
            fake_service("idle-reclaim", 1, Duration::from_millis(60), 8);
        let plugin_a = Arc::new(plugin_with_id("com.example.aaa"));
        let plugin_b = Arc::new(plugin_with_id("com.example.bbb"));

        let a1 = handle.query(
            Arc::clone(&plugin_a),
            HashMap::new(),
            "test".to_owned(),
            "a".to_owned(),
            10,
        );
        events.wait_for_query(a1);
        let b1 = handle.query(
            Arc::clone(&plugin_b),
            HashMap::new(),
            "test".to_owned(),
            "b".to_owned(),
            10,
        );
        log.wait_until("idle lane A exited so B could start", |state| {
            state
                .query_started
                .iter()
                .any(|(id, _)| id == "com.example.bbb")
        });
        events.wait_for_query(b1);
        log.wait_until("only B's lane remains", |state| {
            state.lane_dropped.iter().any(|id| id == "com.example.aaa")
        });
        handle.shutdown();
        log.wait_until("all lanes exited", |state| state.active_lanes == 0);
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn inline_batch_lane_exits_on_short_inline_idle_timeout() {
        let (handle, log, events, storage_dir) = fake_service_with_inline_idle(
            "inline-idle-exit",
            1,
            Duration::from_secs(30),
            Duration::from_millis(80),
            8,
        );
        let plugin = Arc::new(plugin_with_id("com.example.aaa"));
        let ids = handle.query_batch(
            Arc::clone(&plugin),
            HashMap::new(),
            vec![("scope".to_owned(), "a".to_owned())],
            10,
        );
        events.wait_for_query(ids[0]);
        log.wait_until(
            "inline lane exits after short inline idle timeout",
            |state| state.lane_dropped.iter().any(|id| id == "com.example.aaa"),
        );
        handle.shutdown();
        log.wait_until("all lanes exited", |state| state.active_lanes == 0);
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn queued_plugin_preempts_idle_lane_without_waiting_full_idle_timeout() {
        let (handle, log, events, storage_dir) =
            fake_service("queued-preempts-idle", 1, Duration::from_secs(30), 8);
        let plugin_a = Arc::new(plugin_with_id("com.example.aaa"));
        let plugin_b = Arc::new(plugin_with_id("com.example.bbb"));
        let a1 = handle.query(
            Arc::clone(&plugin_a),
            HashMap::new(),
            "test".to_owned(),
            "a".to_owned(),
            10,
        );
        events.wait_for_query(a1);
        let started = Instant::now();
        let ids = handle.query_batch(
            Arc::clone(&plugin_b),
            HashMap::new(),
            vec![("scope".to_owned(), "b".to_owned())],
            10,
        );
        events.wait_for_query(ids[0]);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "queued plugin waited {:?} behind an idle lane",
            started.elapsed()
        );
        log.wait_until("idle lane A yielded for queued B", |state| {
            state.lane_dropped.iter().any(|id| id == "com.example.aaa")
        });
        handle.shutdown();
        log.wait_until("all lanes exited", |state| state.active_lanes == 0);
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn release_idle_workers_releases_idle_lanes_without_cancelling_busy_work() {
        let (handle, log, events, storage_dir) =
            fake_service("release-idle-workers", 2, Duration::from_secs(30), 8);
        let plugin_a = Arc::new(plugin_with_id("com.example.aaa"));
        let plugin_b = Arc::new(plugin_with_id("com.example.bbb"));
        let a1 = handle.query(
            Arc::clone(&plugin_a),
            HashMap::new(),
            "test".to_owned(),
            "block-until-release".to_owned(),
            10,
        );
        log.wait_until("busy query started", |state| {
            state
                .query_started
                .iter()
                .any(|(id, q)| id == "com.example.aaa" && q == "block-until-release")
        });
        let b1 = handle.query(
            Arc::clone(&plugin_b),
            HashMap::new(),
            "test".to_owned(),
            "b".to_owned(),
            10,
        );
        events.wait_for_query(b1);

        handle.release_idle_workers();
        log.wait_until("idle lane B released", |state| {
            state.lane_dropped.iter().any(|id| id == "com.example.bbb")
        });
        assert!(
            !log.with(|state| {
                state
                    .query_cancelled
                    .iter()
                    .any(|(_, q)| q == "block-until-release")
            }),
            "release_idle_workers must not cancel a busy lane"
        );
        log.release("com.example.aaa");
        events.wait_for_query(a1);
        log.wait_until("both lanes released", |state| state.active_lanes == 0);
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn reap_idle_wakes_idle_lane_and_reaches_backend() {
        let (handle, log, events, storage_dir) =
            fake_service("reap-idle", 1, Duration::from_secs(30), 8);
        let plugin = Arc::new(plugin_with_id("com.example.aaa"));
        let request_id = handle.query(
            Arc::clone(&plugin),
            HashMap::new(),
            "test".to_owned(),
            "a".to_owned(),
            10,
        );
        events.wait_for_query(request_id);
        handle.reap_idle();
        log.wait_until("backend reap_idle", |state| state.reap_idle >= 1);
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn slow_lane_does_not_block_another_plugin_lane() {
        let (handle, log, events, storage_dir) =
            fake_service("slow-lane", 2, Duration::from_secs(30), 8);
        let plugin_a = Arc::new(plugin_with_id("com.example.aaa"));
        let plugin_b = Arc::new(plugin_with_id("com.example.bbb"));

        let a1 = handle.query(
            Arc::clone(&plugin_a),
            HashMap::new(),
            "test".to_owned(),
            "block-until-release".to_owned(),
            10,
        );
        log.wait_until("plugin A slow query started", |state| {
            state
                .query_started
                .iter()
                .any(|(id, _)| id == "com.example.aaa")
        });
        let b1 = handle.query(
            Arc::clone(&plugin_b),
            HashMap::new(),
            "test".to_owned(),
            "b".to_owned(),
            10,
        );
        match events.wait_for_query(b1) {
            RecordedEvent::Query { query, result, .. } => {
                assert_eq!(query, "b");
                assert!(result.is_ok());
            }
            other => panic!("unexpected event {other:?}"),
        }
        assert!(
            !events
                .snapshot()
                .iter()
                .any(|event| matches!(event, RecordedEvent::Query { request_id, .. } if *request_id == a1)),
            "slow lane should still be in flight while B completed"
        );
        assert!(!log.is_released("com.example.aaa"));

        log.release("com.example.aaa");
        events.wait_for_query(a1);
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn callbacks_are_thread_safe_from_concurrent_lanes() {
        let (handle, log, events, storage_dir) =
            fake_service("callbacks", 2, Duration::from_secs(30), 8);
        let plugin_a = Arc::new(plugin_with_id("com.example.aaa"));
        let plugin_b = Arc::new(plugin_with_id("com.example.bbb"));
        let a1 = handle.query(
            Arc::clone(&plugin_a),
            HashMap::new(),
            "test".to_owned(),
            "block-until-release".to_owned(),
            10,
        );
        let b1 = handle.query(
            Arc::clone(&plugin_b),
            HashMap::new(),
            "test".to_owned(),
            "block-until-release".to_owned(),
            10,
        );
        log.wait_until("both lanes in flight", |state| {
            state
                .query_started
                .iter()
                .filter(|(_, query)| query == "block-until-release")
                .count()
                == 2
        });
        log.release("com.example.aaa");
        log.release("com.example.bbb");
        events.wait_for_query(a1);
        events.wait_for_query(b1);
        let snapshot = events.snapshot();
        assert_eq!(snapshot.len(), 2, "{snapshot:?}");
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn unload_plugin_cancels_inflight_suppresses_events_and_purges_storage() {
        let (handle, log, events, storage_dir) =
            fake_service("unload-plugin", 1, Duration::from_secs(30), 8);
        let plugin = Arc::new(plugin_with_id("com.example.aaa"));
        let kv_path = pipit_capability_broker::kv_store_path(&storage_dir, "com.example.aaa");
        std::fs::write(&kv_path, b"stored").unwrap();

        let cancelled = handle.query(
            Arc::clone(&plugin),
            HashMap::new(),
            "test".to_owned(),
            "block-until-cancel".to_owned(),
            10,
        );
        log.wait_until("query in flight", |state| {
            state
                .query_started
                .iter()
                .any(|(id, _)| id == "com.example.aaa")
        });
        handle.unload_plugin("com.example.aaa".to_owned(), true);
        log.wait_until("backend unloaded", |state| {
            state.unloaded.iter().any(|id| id == "com.example.aaa")
        });
        log.wait_until("lane exited", |state| {
            state.lane_dropped.iter().any(|id| id == "com.example.aaa")
        });
        assert!(log.with(|state| {
            state
                .query_cancelled
                .iter()
                .any(|(id, _)| id == "com.example.aaa")
        }));
        assert!(!kv_path.exists(), "purge_storage must remove kv data");
        assert!(
            !events
                .snapshot()
                .iter()
                .any(|event| matches!(event, RecordedEvent::Query { request_id, .. } if *request_id == cancelled)),
            "cancelled unload must suppress QueryFinished"
        );

        let fresh = handle.query(
            Arc::clone(&plugin),
            HashMap::new(),
            "test".to_owned(),
            "after-unload".to_owned(),
            10,
        );
        events.wait_for_query(fresh);
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn unload_all_cancels_lanes_and_queue_and_service_keeps_working() {
        let (handle, log, events, storage_dir) =
            fake_service("unload-all", 1, Duration::from_secs(30), 8);
        let plugin_a = Arc::new(plugin_with_id("com.example.aaa"));
        let plugin_b = Arc::new(plugin_with_id("com.example.bbb"));
        let plugin_c = Arc::new(plugin_with_id("com.example.ccc"));

        let _a1 = handle.query(
            Arc::clone(&plugin_a),
            HashMap::new(),
            "test".to_owned(),
            "block-until-cancel".to_owned(),
            10,
        );
        log.wait_until("plugin A in flight", |state| {
            state
                .query_started
                .iter()
                .any(|(id, _)| id == "com.example.aaa")
        });
        let _b1 = handle.query(
            Arc::clone(&plugin_b),
            HashMap::new(),
            "test".to_owned(),
            "queued".to_owned(),
            10,
        );
        handle.unload_all();
        log.wait_until("unload_all reached lane", |state| state.unload_all >= 1);
        log.wait_until("lane exited", |state| {
            state.lane_dropped.iter().any(|id| id == "com.example.aaa")
        });
        assert!(events.snapshot().is_empty(), "{:?}", events.snapshot());
        assert!(log.with(|state| {
            !state
                .query_started
                .iter()
                .any(|(id, _)| id == "com.example.bbb")
        }));

        let c1 = handle.query(
            Arc::clone(&plugin_c),
            HashMap::new(),
            "test".to_owned(),
            "fresh".to_owned(),
            10,
        );
        events.wait_for_query(c1);
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn shutdown_cancels_inflight_joins_lanes_and_stops_accepting() {
        let (handle, log, events, storage_dir) =
            fake_service("shutdown", 1, Duration::from_secs(30), 8);
        let plugin_a = Arc::new(plugin_with_id("com.example.aaa"));
        let plugin_b = Arc::new(plugin_with_id("com.example.bbb"));
        let _a1 = handle.query(
            Arc::clone(&plugin_a),
            HashMap::new(),
            "test".to_owned(),
            "block-until-cancel".to_owned(),
            10,
        );
        log.wait_until("plugin A in flight", |state| {
            state
                .query_started
                .iter()
                .any(|(id, _)| id == "com.example.aaa")
        });
        let started = Instant::now();
        handle.shutdown();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "shutdown waited too long: {:?}",
            started.elapsed()
        );
        assert!(log.with(|state| { state.lane_dropped.iter().any(|id| id == "com.example.aaa") }));
        assert!(events.snapshot().is_empty());

        let _ignored = handle.query(
            Arc::clone(&plugin_b),
            HashMap::new(),
            "test".to_owned(),
            "ignored".to_owned(),
            10,
        );
        {
            let state = lock_scheduler(&handle.shared.state);
            assert!(!state.accepting);
            assert!(state.lanes.is_empty());
            assert!(state.queue.is_empty());
        }
        assert!(log.with(|state| { !state.lane_created.iter().any(|id| id == "com.example.bbb") }));
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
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

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn cmd_script_launch_outer_quotes_the_raw_command_line() {
        let invocation = build_process_invocation(
            Path::new(r"C:\Tools\agent.cmd"),
            &["resume".to_owned(), "session-1".to_owned()],
        )
        .unwrap();

        assert_eq!(invocation.program, PathBuf::from("cmd.exe"));
        assert_eq!(invocation.args, ["/D", "/S", "/C"]);
        assert_eq!(
            invocation.raw_command_line.as_deref(),
            Some("\"\"C:\\Tools\\agent.cmd\" \"resume\" \"session-1\"\"")
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn windows_terminal_selection_prefers_wt_then_powershell_then_cmd() {
        let wt = PathBuf::from(r"C:\Users\Me\AppData\Local\Microsoft\WindowsApps\wt.exe");
        let pwsh = PathBuf::from(r"C:\Program Files\PowerShell\7\pwsh.exe");
        let powershell =
            PathBuf::from(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
        let cmd = PathBuf::from(r"C:\Windows\System32\cmd.exe");

        assert_eq!(
            select_windows_terminal(|name| (name == "wt").then(|| wt.clone())),
            Some((WindowsTerminalKind::WindowsTerminal, wt.clone()))
        );
        assert_eq!(
            select_windows_terminal(|name| match name {
                "powershell" => Some(powershell.clone()),
                "cmd" => Some(cmd.clone()),
                _ => None,
            }),
            Some((WindowsTerminalKind::PowerShell, powershell.clone()))
        );
        assert_eq!(
            select_windows_terminal(|name| match name {
                "pwsh.exe" => Some(pwsh.clone()),
                "cmd" => Some(cmd.clone()),
                _ => None,
            }),
            Some((WindowsTerminalKind::PowerShell, pwsh))
        );
        assert_eq!(
            select_windows_terminal(|name| (name == "cmd").then(|| cmd.clone())),
            Some((WindowsTerminalKind::Cmd, cmd))
        );
        assert_eq!(select_windows_terminal(|_| None), None);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn windows_terminal_invocations_cover_wt_powershell_and_cmd() {
        let terminal = Path::new(r"C:\Windows\System32\cmd.exe");
        let target = Path::new(r"C:\Tools\agent.cmd");
        let args = ["resume".to_owned(), "session-1".to_owned()];

        let (wt, cwd) = build_windows_terminal_invocation(
            WindowsTerminalKind::WindowsTerminal,
            Path::new(r"C:\wt.exe"),
            Path::new(r"C:\Tools\agent.exe"),
            &args,
            Some(r"D:\work\demo"),
        )
        .unwrap();
        assert_eq!(wt.program, PathBuf::from(r"C:\wt.exe"));
        assert_eq!(
            wt.args,
            [
                "-d",
                r"D:\work\demo",
                "--",
                r"C:\Tools\agent.exe",
                "resume",
                "session-1"
            ]
        );
        assert!(wt.raw_command_line.is_none());
        assert!(cwd.is_none());

        let (powershell, cwd) = build_windows_terminal_invocation(
            WindowsTerminalKind::PowerShell,
            terminal,
            target,
            &[args[0].clone(), "it's".to_owned()],
            Some(r"D:\work\demo"),
        )
        .unwrap();
        assert_eq!(
            powershell.args,
            [
                "-NoLogo",
                "-NoExit",
                "-NoProfile",
                "-Command",
                "& 'C:\\Tools\\agent.cmd' 'resume' 'it''s'"
            ]
        );
        assert!(powershell.raw_command_line.is_none());
        assert_eq!(cwd.as_deref(), Some(r"D:\work\demo"));

        let (cmd, cwd) = build_windows_terminal_invocation(
            WindowsTerminalKind::Cmd,
            terminal,
            target,
            &args,
            Some(r"D:\work\demo"),
        )
        .unwrap();
        assert_eq!(cmd.args, ["/D", "/S", "/K"]);
        assert_eq!(
            cmd.raw_command_line.as_deref(),
            Some("\"\"C:\\Tools\\agent.cmd\" \"resume\" \"session-1\"\"")
        );
        assert_eq!(cwd.as_deref(), Some(r"D:\work\demo"));
        assert!(
            build_windows_terminal_invocation(
                WindowsTerminalKind::Cmd,
                terminal,
                target,
                &["& calc".to_owned()],
                None,
            )
            .is_err()
        );
        assert!(
            build_windows_terminal_invocation(
                WindowsTerminalKind::Cmd,
                terminal,
                Path::new(r"C:\Tools\agent.txt"),
                &[],
                None,
            )
            .is_err()
        );
        // Control characters and smart quotes are rejected by the PowerShell
        // command builder so they cannot terminate the single-quoted token.
        assert!(
            build_windows_terminal_invocation(
                WindowsTerminalKind::PowerShell,
                terminal,
                Path::new(r"C:\Tools\agent.exe"),
                &["bad\narg".to_owned()],
                None,
            )
            .is_err()
        );
        assert!(
            build_windows_terminal_invocation(
                WindowsTerminalKind::PowerShell,
                terminal,
                Path::new(r"C:\Tools\agent.exe"),
                &["bad\u{2019}arg".to_owned()],
                None,
            )
            .is_err()
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn known_windows_program_candidates_mirror_detection_paths() {
        let env = |key: &str| -> Option<std::ffi::OsString> {
            match key {
                "LOCALAPPDATA" => Some(std::ffi::OsString::from(r"C:\Users\Me\AppData\Local")),
                "APPDATA" => Some(std::ffi::OsString::from(r"C:\Users\Me\AppData\Roaming")),
                "PROGRAMFILES" => Some(std::ffi::OsString::from(r"C:\Program Files")),
                "SYSTEMROOT" => Some(std::ffi::OsString::from(r"C:\Windows")),
                "USERPROFILE" => Some(std::ffi::OsString::from(r"C:\Users\Me")),
                _ => None,
            }
        };
        assert!(
            known_windows_program_candidates_with("wt", env).contains(&PathBuf::from(
                r"C:\Users\Me\AppData\Local\Microsoft\WindowsApps\wt.exe"
            ))
        );
        let code = known_windows_program_candidates_with("code", env);
        assert!(code.contains(&PathBuf::from(
            r"C:\Users\Me\AppData\Local\Programs\Microsoft VS Code\Code.exe"
        )));
        assert!(code.contains(&PathBuf::from(
            r"C:\Program Files\Microsoft VS Code\Code.exe"
        )));
        assert!(
            known_windows_program_candidates_with("cursor", env).contains(&PathBuf::from(
                r"C:\Users\Me\AppData\Local\Programs\cursor\Cursor.exe"
            ))
        );
        assert!(
            known_windows_program_candidates_with("codex", env)
                .contains(&PathBuf::from(r"C:\Users\Me\AppData\Roaming\npm\codex.cmd"))
        );
        assert!(
            known_windows_program_candidates_with("pwsh", env)
                .contains(&PathBuf::from(r"C:\Program Files\PowerShell\7\pwsh.exe"))
        );
        assert!(
            known_windows_program_candidates_with("powershell", env).contains(&PathBuf::from(
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"
            ))
        );
        assert!(
            known_windows_program_candidates_with("cmd", env)
                .contains(&PathBuf::from(r"C:\Windows\System32\cmd.exe"))
        );
        assert!(
            known_windows_program_candidates_with("claude", env)
                .contains(&PathBuf::from(r"C:\Users\Me\.claude\local\claude.exe"))
        );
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

    #[test]
    fn inline_batch_runs_each_scope_sequentially_and_emits_per_scope_events() {
        let (handle, log, events, storage_dir) =
            fake_service("inline-batch-all", 1, Duration::from_secs(30), 8);
        let plugin = Arc::new(plugin_with_id("com.pipit.developer-tools"));
        let requests = vec![
            ("encode".to_owned(), "first".to_owned()),
            ("calculate".to_owned(), "second".to_owned()),
            ("convert".to_owned(), "third".to_owned()),
        ];
        let ids = handle.query_batch(Arc::clone(&plugin), HashMap::new(), requests, 20);
        assert_eq!(ids.len(), 3);
        assert_eq!(ids[1], ids[0] + 1);
        assert_eq!(ids[2], ids[0] + 2);
        for (index, (request_id, (scope, query))) in ids
            .iter()
            .zip([
                ("encode", "first"),
                ("calculate", "second"),
                ("convert", "third"),
            ])
            .enumerate()
        {
            assert_eq!(*request_id, ids[index]);
            match events.wait_for_query(*request_id) {
                RecordedEvent::Query {
                    request_id: got_id,
                    plugin_id,
                    scope_id,
                    query: got_query,
                    result,
                } => {
                    assert_eq!(got_id, *request_id);
                    assert_eq!(plugin_id, "com.pipit.developer-tools");
                    assert_eq!(scope_id, scope);
                    assert_eq!(got_query, query);
                    assert!(result.is_ok());
                }
                other => panic!("unexpected event {other:?}"),
            }
        }
        log.wait_until("three sequential batch queries", |state| {
            state.query_started.len() >= 3
        });
        let started: Vec<String> = log.with(|state| {
            state
                .query_started
                .iter()
                .map(|(_, query)| query.clone())
                .collect()
        });
        assert_eq!(started, ["first", "second", "third"]);
        assert_eq!(
            events
                .snapshot()
                .iter()
                .filter(|event| matches!(event, RecordedEvent::Query { .. }))
                .count(),
            3
        );
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn normal_query_supersedes_inflight_inline_batch() {
        let (handle, log, events, storage_dir) =
            fake_service("inline-batch-normal-wins", 1, Duration::from_secs(30), 8);
        let plugin = Arc::new(plugin_with_id("com.pipit.developer-tools"));
        let batch_ids = handle.query_batch(
            Arc::clone(&plugin),
            HashMap::new(),
            vec![
                ("encode".to_owned(), "block-until-release".to_owned()),
                ("calculate".to_owned(), "second".to_owned()),
            ],
            20,
        );
        assert_eq!(batch_ids.len(), 2);
        log.wait_until("inline batch request in flight", |state| {
            state
                .query_started
                .iter()
                .any(|(_, query)| query == "block-until-release")
        });
        let normal_id = handle.query(
            Arc::clone(&plugin),
            HashMap::new(),
            "all".to_owned(),
            "fresh".to_owned(),
            10,
        );
        match events.wait_for_query(normal_id) {
            RecordedEvent::Query {
                plugin_id,
                scope_id,
                query,
                result,
                ..
            } => {
                assert_eq!(plugin_id, "com.pipit.developer-tools");
                assert_eq!(scope_id, "all");
                assert_eq!(query, "fresh");
                assert!(result.is_ok());
            }
            other => panic!("unexpected event {other:?}"),
        }
        log.wait_until("superseded batch cancelled", |state| {
            state
                .query_cancelled
                .iter()
                .any(|(_, query)| query == "block-until-release")
        });
        let snapshot = events.snapshot();
        assert!(
            snapshot.iter().all(|event| {
                !matches!(
                    event,
                    RecordedEvent::Query { request_id, .. } if batch_ids.contains(request_id)
                )
            }),
            "superseded batch must not emit stale events: {snapshot:?}"
        );
        assert_eq!(
            snapshot
                .iter()
                .filter(|event| matches!(event, RecordedEvent::Query { .. }))
                .count(),
            1
        );
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn newer_inline_batch_supersedes_active_batch() {
        let (handle, log, events, storage_dir) =
            fake_service("inline-batch-newer-wins", 1, Duration::from_secs(30), 8);
        let plugin = Arc::new(plugin_with_id("com.pipit.developer-tools"));
        let old_ids = handle.query_batch(
            Arc::clone(&plugin),
            HashMap::new(),
            vec![("encode".to_owned(), "block-until-release".to_owned())],
            20,
        );
        assert_eq!(old_ids.len(), 1);
        log.wait_until("old batch request in flight", |state| {
            state
                .query_started
                .iter()
                .any(|(_, query)| query == "block-until-release")
        });
        let new_ids = handle.query_batch(
            Arc::clone(&plugin),
            HashMap::new(),
            vec![
                ("calculate".to_owned(), "new-first".to_owned()),
                ("convert".to_owned(), "new-second".to_owned()),
            ],
            20,
        );
        assert_eq!(new_ids.len(), 2);
        assert!(new_ids.iter().all(|id| !old_ids.contains(id)));
        for (request_id, scope, query) in new_ids
            .iter()
            .zip(["calculate", "convert"])
            .zip(["new-first", "new-second"])
            .map(|((id, scope), query)| (*id, scope, query))
        {
            match events.wait_for_query(request_id) {
                RecordedEvent::Query {
                    scope_id,
                    query: got_query,
                    result,
                    ..
                } => {
                    assert_eq!(scope_id, scope);
                    assert_eq!(got_query, query);
                    assert!(result.is_ok());
                }
                other => panic!("unexpected event {other:?}"),
            }
        }
        log.wait_until("old batch cancelled", |state| {
            state
                .query_cancelled
                .iter()
                .any(|(_, query)| query == "block-until-release")
        });
        let snapshot = events.snapshot();
        assert!(
            snapshot.iter().all(|event| {
                !matches!(
                    event,
                    RecordedEvent::Query { request_id, .. } if old_ids.contains(request_id)
                )
            }),
            "old batch must not emit stale events: {snapshot:?}"
        );
        assert_eq!(
            snapshot
                .iter()
                .filter(|event| matches!(event, RecordedEvent::Query { .. }))
                .count(),
            2
        );
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn unload_cancels_active_inline_batch_and_drops_pending_events() {
        let (handle, log, events, storage_dir) =
            fake_service("inline-batch-unload", 1, Duration::from_secs(30), 8);
        let plugin = Arc::new(plugin_with_id("com.pipit.developer-tools"));
        let ids = handle.query_batch(
            Arc::clone(&plugin),
            HashMap::new(),
            vec![
                ("encode".to_owned(), "block-until-release".to_owned()),
                ("json".to_owned(), "never-answer".to_owned()),
            ],
            20,
        );
        assert_eq!(ids.len(), 2);
        log.wait_until("batch request in flight", |state| {
            state
                .query_started
                .iter()
                .any(|(_, query)| query == "block-until-release")
        });
        handle.unload_plugin("com.pipit.developer-tools".to_owned(), false);
        log.wait_until("plugin unloaded", |state| {
            state
                .unloaded
                .iter()
                .any(|id| id == "com.pipit.developer-tools")
        });
        log.wait_until("batch request cancelled", |state| {
            state
                .query_cancelled
                .iter()
                .any(|(_, query)| query == "block-until-release")
        });
        assert!(
            events.snapshot().is_empty(),
            "unloaded batch must not emit stale events: {:?}",
            events.snapshot()
        );
        handle.shutdown();
        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn lane_mailbox_batch_and_query_are_mutually_exclusive_and_unload_clears_batch() {
        let plugin = Arc::new(plugin_with_id("com.example.aaa"));
        let batch = || PendingQueryBatch {
            token: 9,
            requests: vec![pending_query_for(&plugin, 9, "batch")],
        };
        let mailbox = LaneMailbox::new(None, Some(batch()), None);
        {
            let state = mailbox.state.lock().unwrap();
            assert!(state.pending_batch.is_some());
        }
        mailbox.set_query(pending_query_for(&plugin, 10, "single"));
        {
            let state = mailbox.state.lock().unwrap();
            assert_eq!(state.pending_query.as_ref().map(|q| q.request_id), Some(10));
            assert!(state.pending_batch.is_none());
        }
        mailbox.set_batch(batch());
        {
            let state = mailbox.state.lock().unwrap();
            assert!(state.pending_query.is_none());
            assert_eq!(
                state.pending_batch.as_ref().map(|batch| batch.token),
                Some(9)
            );
        }
        mailbox.request_unload(false);
        {
            let state = mailbox.state.lock().unwrap();
            assert!(state.pending_batch.is_none());
            assert!(state.pending_query.is_none());
            assert_eq!(state.pending_unload, Some(false));
        }
    }

    #[test]
    fn plugin_failure_event_maps_only_whitelisted_failures() {
        let supervisor = PluginSupervisor::new(SupervisorConfig::default());
        assert_eq!(
            plugin_failure_event(
                &supervisor,
                "com.example.a",
                "query",
                PLUGIN_TIMEOUT_MESSAGE
            ),
            Some(("plugin.timeout", "plugin=com.example.a op=query".to_owned()))
        );
        assert_eq!(
            plugin_failure_event(
                &supervisor,
                "com.example.a",
                "execute",
                PLUGIN_TIMEOUT_OR_IO_MESSAGE
            ),
            Some((
                "plugin.timeout",
                "plugin=com.example.a op=execute".to_owned()
            ))
        );
        assert_eq!(
            plugin_failure_event(
                &supervisor,
                "com.example.a",
                "query",
                PLUGIN_INIT_FAILURE_MESSAGE
            ),
            Some(("plugin.timeout", "plugin=com.example.a op=init".to_owned()))
        );
        assert_eq!(
            plugin_failure_event(
                &supervisor,
                "com.example.a",
                "query",
                PLUGIN_BREAKER_OPEN_MESSAGE
            ),
            Some((
                "plugin.breaker_open",
                "plugin=com.example.a failures=0".to_owned()
            ))
        );
        // Any other error text (which can carry plugin output) is never logged.
        assert_eq!(
            plugin_failure_event(&supervisor, "com.example.a", "query", "query secret text"),
            None
        );
    }
}

/// Test-only lane backend that blocks a query inside its lane thread until the
/// test releases it, simulating a cold-start scan. Kernel tests use it to
/// prove the query path returns on the caller thread without running the scan
/// there (K6′ cold start).
#[cfg(test)]
pub(crate) mod cold_start_lane {
    use super::*;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    #[derive(Default)]
    pub(crate) struct ColdStartLaneState {
        started: Mutex<Vec<String>>,
        started_cv: Condvar,
        released: Mutex<bool>,
        release_cv: Condvar,
    }

    impl ColdStartLaneState {
        /// Waits until `expected` queries reached the lane thread and returns
        /// their "plugin:scope:query" keys.
        pub(crate) fn wait_started(&self, expected: usize) -> Vec<String> {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut started = self.started.lock().unwrap();
            loop {
                if started.len() >= expected {
                    return started.clone();
                }
                let now = Instant::now();
                if now >= deadline {
                    return started.clone();
                }
                let (guard, _) = self
                    .started_cv
                    .wait_timeout(started, deadline - now)
                    .unwrap();
                started = guard;
            }
        }

        pub(crate) fn release(&self) {
            let mut released = self.released.lock().unwrap();
            *released = true;
            self.release_cv.notify_all();
        }
    }

    struct ColdStartBackend {
        state: Arc<ColdStartLaneState>,
    }

    impl PluginLaneBackend for ColdStartBackend {
        fn query(
            &mut self,
            plugin: &InstalledPlugin,
            _settings_cache: &PluginSettingsCache,
            scope_id: &str,
            query: &str,
            _limit: u16,
            cancel: &dyn Fn() -> bool,
        ) -> Result<Vec<DynamicPluginItem>, String> {
            {
                let mut started = self.state.started.lock().unwrap();
                started.push(format!("{}:{scope_id}:{query}", plugin.package.id));
                self.state.started_cv.notify_all();
            }
            let mut released = self.state.released.lock().unwrap();
            // A synchronous implementation would block here for the full
            // deadline; the test asserts the caller thread never waited.
            let deadline = Instant::now() + Duration::from_secs(2);
            while !*released && Instant::now() < deadline {
                if cancel() {
                    return Err("plugin call cancelled".to_owned());
                }
                let (guard, _) = self
                    .state
                    .release_cv
                    .wait_timeout(released, Duration::from_millis(10))
                    .unwrap();
                released = guard;
            }
            Ok(vec![DynamicPluginItem {
                id: format!("cold:{}:{scope_id}:{query}", plugin.package.id),
                title: format!("hit {query}"),
                subtitle: plugin.package.name.clone(),
                icon_kind: "code".to_owned(),
                action_kind: "copy_text".to_owned(),
                action_value: query.to_owned(),
                action_argument: String::new(),
                secondary_actions: Vec::new(),
                detail: None,
            }])
        }

        fn execute(
            &mut self,
            _plugin: &InstalledPlugin,
            _settings_cache: &PluginSettingsCache,
            _command_id: &str,
            _argument: &str,
            _cancel: &dyn Fn() -> bool,
        ) -> Result<DynamicActionOutcome, String> {
            Ok(DynamicActionOutcome {
                status: "executed".to_owned(),
                copy_text: None,
                open_url: None,
                notify_title: None,
                notify_body: None,
            })
        }

        fn unload_plugin(&mut self, _plugin_id: &str) {}
        fn unload_all(&mut self) {}
        fn reap_idle(&mut self) {}
    }

    /// Real scheduler + lane threads with a backend whose query blocks on the
    /// lane until `release()` (cold-start scan stand-in).
    pub(crate) fn service_with_blocking_scan(
        callback: impl Fn(PluginServiceEvent) + Send + Sync + 'static,
    ) -> (PluginServiceHandle, Arc<ColdStartLaneState>) {
        let state = Arc::new(ColdStartLaneState::default());
        let backend_state = Arc::clone(&state);
        let config = PluginServiceConfig {
            max_lanes: MAX_PLUGIN_LANES,
            idle_timeout: Duration::from_secs(30),
            inline_idle_timeout: INLINE_PLUGIN_LANE_IDLE_TIMEOUT,
            max_queued_plugins: MAX_QUEUED_PLUGINS,
            supervisor: SupervisorConfig::default(),
            storage_dir: std::env::temp_dir().join("pipit-cold-start-lane-test"),
            backend_factory: Some(Arc::new(move |_plugin_id: &str| {
                Box::new(ColdStartBackend {
                    state: Arc::clone(&backend_state),
                }) as Box<dyn PluginLaneBackend>
            })),
        };
        let handle = PluginServiceHandle::start_with_config(callback, config);
        (handle, state)
    }
}
