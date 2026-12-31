//! Host port: the kernel's only boundary to operating-system services.
//!
//! `pipit-kernel` never depends on a platform crate. Domain modules resolve
//! paths, protect secrets, decode icons, sample process metrics and forward
//! capability/plugin effects through [`KernelHost`]. The launcher shell
//! installs the concrete platform-backed implementation at startup; unit tests
//! and embedded callers fall back to [`DefaultHost`], which is pure std and
//! fails closed for OS-only operations.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use pipit_protocol::plugin::PluginPermissions;
use pipit_protocol::rpc::WindowControlAction;

/// Plain raster returned by icon decoding/extraction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconRaster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Process memory/CPU counters sampled by the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessSample {
    pub private_working_set_bytes: u64,
    pub private_commit_bytes: u64,
    pub working_set_bytes: u64,
    pub shared_commit_bytes: u64,
    pub user_cpu_100ns: u64,
    pub kernel_cpu_100ns: u64,
}

/// Fully resolved process invocation decided by the kernel and spawned by the
/// host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessInvocation {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub raw_command_line: Option<String>,
}

/// Plain window summary returned by the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowSummary {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
    pub pid: u32,
}

/// Plain process summary returned by the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessSummary {
    pub pid: u32,
    pub name: String,
}

/// Clipboard failure preserving whether the clipboard could be opened or the
/// text write itself failed, so callers keep their existing error messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardError {
    Unavailable(String),
    WriteFailed(String),
}

impl std::fmt::Display for ClipboardError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(message) | Self::WriteFailed(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ClipboardError {}

/// Operating-system services required by the kernel domain modules.
pub trait KernelHost: Send + Sync {
    fn home_dir(&self) -> Option<PathBuf>;
    fn data_dir(&self) -> Option<PathBuf>;
    fn settings_file(&self) -> Option<PathBuf>;
    fn quicklinks_file(&self) -> Option<PathBuf>;
    fn search_history_file(&self) -> Option<PathBuf>;
    fn installed_plugins_dir(&self) -> Option<PathBuf>;
    fn plugin_data_dir(&self) -> Option<PathBuf>;
    fn plugin_workers_dir(&self) -> Option<PathBuf>;
    fn bundled_plugins_dir(&self) -> Option<PathBuf>;

    /// Records one whitelisted runtime event for local diagnostics. Hosts
    /// without a local event sink keep the default no-op.
    fn log_event(&self, _kind: &str, _detail: &str) {}

    fn make_executable(&self, path: &Path) -> Result<(), String>;
    fn atomic_replace_file(&self, replacement: &Path, target: &Path) -> Result<(), String>;

    fn protect_secret(&self, plaintext: &[u8]) -> Result<Vec<u8>, String>;
    fn unprotect_secret(&self, protected: &[u8]) -> Option<Vec<u8>>;

    fn load_or_extract_icon_raster(&self, path: &Path, key: u64) -> Option<IconRaster>;
    fn decode_and_normalize_png(&self, bytes: &[u8]) -> Result<IconRaster, String>;

    fn process_sample(&self) -> Result<ProcessSample, String>;
    fn current_process_handle_count(&self) -> u32;

    /// Working-set bytes of the current process plus every child worker
    /// process it spawned. Falls back to the current process alone when the
    /// platform cannot enumerate children.
    fn process_tree_working_set_bytes(&self) -> u64 {
        self.process_sample()
            .map(|sample| sample.working_set_bytes)
            .unwrap_or(0)
    }

    #[allow(clippy::too_many_arguments)]
    fn send_http_request(
        &self,
        method: &str,
        url: &str,
        body: &[u8],
        content_type: Option<&str>,
        timeout_ms: u32,
        max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String>;
    /// GET-only HTTP transport that follows redirects explicitly. Hosts that
    /// do not provide it fail closed so update checks simply report an error.
    fn send_http_get_follow_redirects(
        &self,
        _url: &str,
        _timeout_ms: u32,
        _max_bytes: usize,
        _max_redirects: u32,
    ) -> Result<(u16, Vec<u8>), String> {
        Err("unsupported".to_owned())
    }
    fn show_notification(&self, title: &str, body: &str) -> Result<(), String>;
    fn copy_text_to_clipboard(&self, text: &str) -> Result<(), ClipboardError>;
    fn spawn_process_invocation(
        &self,
        invocation: &ProcessInvocation,
        cwd: Option<&Path>,
        hidden: bool,
    ) -> Result<(), String>;
    fn resolve_app_path(&self, program: &str) -> Option<PathBuf>;
    fn resolve_plugin_program_macos(
        &self,
        program: &str,
        prefer_app_bundle: bool,
    ) -> Option<PathBuf>;
    fn build_plugin_invocation(
        &self,
        executable: &Path,
        args: &[String],
    ) -> Result<ProcessInvocation, String>;
    fn build_terminal_invocation(
        &self,
        executable: &Path,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Result<ProcessInvocation, String>;
    fn list_windows(&self, limit: usize) -> Vec<WindowSummary>;
    fn last_foreground_window(&self) -> isize;
    fn window_control(&self, hwnd: isize, action: WindowControlAction) -> Result<(), String>;
    fn list_processes(&self, limit: usize) -> Vec<ProcessSummary>;
    fn terminate_process(&self, pid: u32) -> Result<(), String>;
    fn confirm(&self, title: &str, message: &str) -> bool;
    fn lock_workstation(&self) -> Result<(), String>;
    fn open_recycle_bin(&self) -> Result<(), String>;
    fn empty_recycle_bin(&self) -> Result<(), String>;
    fn sleep_system(&self) -> Result<(), String>;
    fn restart_system(&self) -> Result<(), String>;
    fn power_off_system(&self) -> Result<(), String>;
    fn log_off_user(&self) -> Result<(), String>;
    fn open_settings_uri(&self, uri: &str) -> Result<(), String>;

    /// Returns user-facing messages for operating-system permissions required
    /// by a plugin's declared capabilities that are not currently granted
    /// (for example macOS Full Disk Access for a browser history database or
    /// Accessibility for window control). Hosts without OS permission checks
    /// return an empty list.
    fn plugin_permission_issues(&self, _permissions: &PluginPermissions) -> Vec<String> {
        Vec::new()
    }
}

static INSTALLED_HOST: OnceLock<Arc<dyn KernelHost>> = OnceLock::new();
static DEFAULT_HOST: DefaultHost = DefaultHost;

/// Installs the process-wide host implementation. Returns `false` if a host
/// was already installed (the first installation wins).
pub fn install_host(host: Arc<dyn KernelHost>) -> bool {
    INSTALLED_HOST.set(host).is_ok()
}

/// Returns the installed host, or the pure-std fallback when none is installed.
pub fn host() -> &'static dyn KernelHost {
    match INSTALLED_HOST.get() {
        Some(host) => host.as_ref(),
        None => &DEFAULT_HOST,
    }
}

/// Pure-std fallback host used by unit tests and embedded callers.
///
/// Only `home_dir` is resolved (from `USERPROFILE`/`HOME`); all other path
/// lookups return `None`. `make_executable` is a no-op, and
/// `atomic_replace_file` falls back to a non-atomic remove-and-rename when a
/// direct rename fails. OS-only effects (secrets, icon decoding, process
/// metrics, HTTP, notifications) fail closed.
pub struct DefaultHost;

impl DefaultHost {
    fn home_dir() -> Option<PathBuf> {
        let value = if cfg!(windows) {
            std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
        } else {
            std::env::var_os("HOME")
        }?;
        let path = PathBuf::from(value);
        path.is_absolute().then_some(path)
    }
}

impl KernelHost for DefaultHost {
    fn home_dir(&self) -> Option<PathBuf> {
        Self::home_dir()
    }

    fn data_dir(&self) -> Option<PathBuf> {
        None
    }

    fn settings_file(&self) -> Option<PathBuf> {
        None
    }

    fn quicklinks_file(&self) -> Option<PathBuf> {
        None
    }

    fn search_history_file(&self) -> Option<PathBuf> {
        None
    }

    fn installed_plugins_dir(&self) -> Option<PathBuf> {
        None
    }

    fn plugin_data_dir(&self) -> Option<PathBuf> {
        None
    }

    fn plugin_workers_dir(&self) -> Option<PathBuf> {
        None
    }

    fn bundled_plugins_dir(&self) -> Option<PathBuf> {
        None
    }

    fn make_executable(&self, _path: &Path) -> Result<(), String> {
        Ok(())
    }

    fn atomic_replace_file(&self, replacement: &Path, target: &Path) -> Result<(), String> {
        if std::fs::rename(replacement, target).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(target);
        std::fs::rename(replacement, target)
            .map_err(|error| format!("atomic replace failed: {error}"))
    }

    fn protect_secret(&self, _plaintext: &[u8]) -> Result<Vec<u8>, String> {
        Err("secret protection is unavailable without a platform host".to_owned())
    }

    fn unprotect_secret(&self, _protected: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn load_or_extract_icon_raster(&self, _path: &Path, _key: u64) -> Option<IconRaster> {
        None
    }

    fn decode_and_normalize_png(&self, _bytes: &[u8]) -> Result<IconRaster, String> {
        Err("icon decoding is unavailable without a platform host".to_owned())
    }

    fn process_sample(&self) -> Result<ProcessSample, String> {
        Err("process metrics are unavailable without a platform host".to_owned())
    }

    fn current_process_handle_count(&self) -> u32 {
        0
    }

    fn process_tree_working_set_bytes(&self) -> u64 {
        0
    }

    fn send_http_request(
        &self,
        _method: &str,
        _url: &str,
        _body: &[u8],
        _content_type: Option<&str>,
        _timeout_ms: u32,
        _max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        Err("HTTP transport is unavailable without a platform host".to_owned())
    }

    fn show_notification(&self, _title: &str, _body: &str) -> Result<(), String> {
        Err("notifications are unavailable without a platform host".to_owned())
    }

    fn copy_text_to_clipboard(&self, _text: &str) -> Result<(), ClipboardError> {
        Err(ClipboardError::Unavailable(
            "clipboard access is unavailable without a platform host".to_owned(),
        ))
    }

    fn spawn_process_invocation(
        &self,
        _invocation: &ProcessInvocation,
        _cwd: Option<&Path>,
        _hidden: bool,
    ) -> Result<(), String> {
        Err("process launch is unavailable without a platform host".to_owned())
    }

    fn resolve_app_path(&self, _program: &str) -> Option<PathBuf> {
        None
    }

    fn resolve_plugin_program_macos(
        &self,
        _program: &str,
        _prefer_app_bundle: bool,
    ) -> Option<PathBuf> {
        None
    }

    fn build_plugin_invocation(
        &self,
        executable: &Path,
        args: &[String],
    ) -> Result<ProcessInvocation, String> {
        // Pure argv planning for macOS application bundles; the platform host
        // overrides this with the same contract.
        if args.iter().any(|arg| arg.contains('\0')) {
            return Err("process arguments contain an embedded NUL".to_owned());
        }
        let is_app_bundle = executable
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("app"));
        if is_app_bundle {
            let bundle = executable
                .to_str()
                .ok_or_else(|| "application bundle path is not valid UTF-8".to_owned())?;
            let mut open_args = vec!["-a".to_owned(), bundle.to_owned()];
            let (flags, documents): (Vec<&String>, Vec<&String>) =
                args.iter().partition(|arg| arg.starts_with('-'));
            for document in documents {
                open_args.push(document.clone());
            }
            if !flags.is_empty() {
                open_args.push("--args".to_owned());
                open_args.extend(flags.into_iter().cloned());
            }
            return Ok(ProcessInvocation {
                program: PathBuf::from("/usr/bin/open"),
                args: open_args,
                raw_command_line: None,
            });
        }
        Ok(ProcessInvocation {
            program: executable.to_path_buf(),
            args: args.to_vec(),
            raw_command_line: None,
        })
    }

    fn build_terminal_invocation(
        &self,
        _executable: &Path,
        _args: &[String],
        _cwd: Option<&Path>,
    ) -> Result<ProcessInvocation, String> {
        Err("terminal invocation is unavailable without a platform host".to_owned())
    }

    fn list_windows(&self, _limit: usize) -> Vec<WindowSummary> {
        Vec::new()
    }

    fn last_foreground_window(&self) -> isize {
        0
    }

    fn window_control(&self, _hwnd: isize, _action: WindowControlAction) -> Result<(), String> {
        Err("window control is unavailable without a platform host".to_owned())
    }

    fn list_processes(&self, _limit: usize) -> Vec<ProcessSummary> {
        Vec::new()
    }

    fn terminate_process(&self, _pid: u32) -> Result<(), String> {
        Err("process termination is unavailable without a platform host".to_owned())
    }

    fn confirm(&self, _title: &str, _message: &str) -> bool {
        false
    }

    fn lock_workstation(&self) -> Result<(), String> {
        Err("lock workstation is unavailable without a platform host".to_owned())
    }

    fn open_recycle_bin(&self) -> Result<(), String> {
        Err("recycle bin is unavailable without a platform host".to_owned())
    }

    fn empty_recycle_bin(&self) -> Result<(), String> {
        Err("recycle bin is unavailable without a platform host".to_owned())
    }

    fn sleep_system(&self) -> Result<(), String> {
        Err("sleep is unavailable without a platform host".to_owned())
    }

    fn restart_system(&self) -> Result<(), String> {
        Err("restart is unavailable without a platform host".to_owned())
    }

    fn power_off_system(&self) -> Result<(), String> {
        Err("power off is unavailable without a platform host".to_owned())
    }

    fn log_off_user(&self) -> Result<(), String> {
        Err("log off is unavailable without a platform host".to_owned())
    }

    fn open_settings_uri(&self, _uri: &str) -> Result<(), String> {
        Err("settings URI is unavailable without a platform host".to_owned())
    }
}
