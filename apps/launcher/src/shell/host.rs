//! Shell implementations of the kernel's two ports.
//!
//! - [`ShellHost`] implements [`pipit_kernel::host::KernelHost`] with the
//!   target-selected platform crate, clipboard, and launcher metrics helpers.
//! - [`ShellActionEffects`] implements
//!   [`pipit_kernel::kernel::effects::ActionEffects`] with Slint view calls,
//!   platform OS effects, and async effect threads.
//!
//! Both keep OS and view calls in the shell while the kernel decides which
//! effect runs and with what arguments.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pipit_kernel::commands::WindowLayout;
use pipit_kernel::host::{
    ClipboardError, IconRaster, KernelHost, ProcessInvocation, ProcessSample, ProcessSummary,
    WindowSummary,
};
use pipit_kernel::kernel::effects::ActionEffects;
use pipit_kernel::settings::LaunchBehavior;
use pipit_platform_windows as platform;
use pipit_protocol::plugin::PluginPermissions;
use pipit_protocol::rpc::WindowControlAction;
use pipit_ui::LauncherWindow;

use crate::shell::adapters;

/// Installs the platform-backed host for the lifetime of the process.
pub(crate) fn install() {
    let _ = pipit_kernel::host::install_host(Arc::new(ShellHost));
}

/// Platform-backed implementation of [`KernelHost`].
pub(crate) struct ShellHost;

fn host_icon(icon: platform::IconRaster) -> IconRaster {
    IconRaster {
        width: icon.width,
        height: icon.height,
        rgba: icon.rgba,
    }
}

impl KernelHost for ShellHost {
    fn home_dir(&self) -> Option<PathBuf> {
        platform::home_dir()
    }

    fn data_dir(&self) -> Option<PathBuf> {
        platform::paths::current().map(|paths| paths.data_dir().to_path_buf())
    }

    fn settings_file(&self) -> Option<PathBuf> {
        platform::paths::current().map(|paths| paths.settings_file())
    }

    fn quicklinks_file(&self) -> Option<PathBuf> {
        platform::paths::current().map(|paths| paths.quicklinks_file())
    }

    fn search_history_file(&self) -> Option<PathBuf> {
        platform::paths::current().map(|paths| paths.search_history_file())
    }

    fn installed_plugins_dir(&self) -> Option<PathBuf> {
        platform::paths::current().map(|paths| paths.installed_plugins_dir())
    }

    fn plugin_data_dir(&self) -> Option<PathBuf> {
        platform::paths::current().map(|paths| paths.plugin_data_dir())
    }

    fn plugin_workers_dir(&self) -> Option<PathBuf> {
        platform::paths::current().map(|paths| paths.plugin_workers_dir())
    }

    fn bundled_plugins_dir(&self) -> Option<PathBuf> {
        platform::bundled_plugin_packages_dir()
    }

    fn log_event(&self, kind: &str, detail: &str) {
        crate::crash_log::log_event(kind, detail);
    }

    fn make_executable(&self, path: &Path) -> Result<(), String> {
        platform::make_executable(path)
    }

    fn atomic_replace_file(&self, replacement: &Path, target: &Path) -> Result<(), String> {
        platform::atomic_replace_file(replacement, target)
    }

    fn protect_secret(&self, plaintext: &[u8]) -> Result<Vec<u8>, String> {
        #[cfg(any(windows, target_os = "macos"))]
        {
            platform::dpapi::protect_bytes(plaintext)
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = plaintext;
            Err("secret protection is unavailable on this platform".to_owned())
        }
    }

    fn unprotect_secret(&self, protected: &[u8]) -> Option<Vec<u8>> {
        #[cfg(any(windows, target_os = "macos"))]
        {
            platform::dpapi::unprotect_bytes(protected)
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = protected;
            None
        }
    }

    fn load_or_extract_icon_raster(&self, path: &Path, key: u64) -> Option<IconRaster> {
        platform::load_or_extract_icon_raster(path, key)
            .ok()
            .map(host_icon)
    }

    fn decode_and_normalize_png(&self, bytes: &[u8]) -> Result<IconRaster, String> {
        platform::icons::decode_and_normalize_png(bytes).map(host_icon)
    }

    fn process_sample(&self) -> Result<ProcessSample, String> {
        crate::windows_metrics::sample_current_process()
    }

    fn current_process_handle_count(&self) -> u32 {
        crate::windows_metrics::current_process_handle_count()
    }

    fn process_tree_working_set_bytes(&self) -> u64 {
        crate::windows_metrics::process_tree_working_set_bytes()
    }

    fn send_http_request(
        &self,
        method: &str,
        url: &str,
        body: &[u8],
        content_type: Option<&str>,
        timeout_ms: u32,
        max_bytes: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        platform::send_http_request(method, url, body, content_type, timeout_ms, max_bytes)
    }

    fn send_http_get_follow_redirects(
        &self,
        url: &str,
        timeout_ms: u32,
        max_bytes: usize,
        max_redirects: u32,
    ) -> Result<(u16, Vec<u8>), String> {
        platform::send_http_get_follow_redirects(url, timeout_ms, max_bytes, max_redirects)
    }

    fn show_notification(&self, title: &str, body: &str) -> Result<(), String> {
        platform::show_notification(title, body)
    }

    fn copy_text_to_clipboard(&self, text: &str) -> Result<(), ClipboardError> {
        let mut clipboard = arboard::Clipboard::new()
            .map_err(|error| ClipboardError::Unavailable(error.to_string()))?;
        clipboard
            .set_text(text.to_owned())
            .map_err(|error| ClipboardError::WriteFailed(error.to_string()))
    }

    fn spawn_process_invocation(
        &self,
        invocation: &ProcessInvocation,
        cwd: Option<&Path>,
        hidden: bool,
    ) -> Result<(), String> {
        let mut command = std::process::Command::new(&invocation.program);
        command.args(&invocation.args);
        if let Some(raw) = &invocation.raw_command_line {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                command.raw_arg(raw);
            }
            #[cfg(not(windows))]
            {
                let _ = raw;
                return Err("raw script command lines are only supported on Windows".to_owned());
            }
        }
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        #[cfg(windows)]
        if hidden {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(not(windows))]
        let _ = hidden;
        command.spawn().map(|_| ()).map_err(|e| e.to_string())
    }

    fn resolve_app_path(&self, program: &str) -> Option<PathBuf> {
        platform::resolve_app_path(program)
    }

    fn resolve_plugin_program_macos(
        &self,
        program: &str,
        prefer_app_bundle: bool,
    ) -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            platform::resolve_plugin_program(program, prefer_app_bundle)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (program, prefer_app_bundle);
            None
        }
    }

    fn build_plugin_invocation(
        &self,
        executable: &Path,
        args: &[String],
    ) -> Result<ProcessInvocation, String> {
        #[cfg(target_os = "macos")]
        {
            let invocation = platform::build_plugin_invocation(executable, args)?;
            Ok(ProcessInvocation {
                program: invocation.program,
                args: invocation.args,
                raw_command_line: None,
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (executable, args);
            Err("plugin invocation is only used on macOS".to_owned())
        }
    }

    fn build_terminal_invocation(
        &self,
        executable: &Path,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Result<ProcessInvocation, String> {
        #[cfg(target_os = "macos")]
        {
            let invocation =
                platform::build_terminal_invocation(executable, args, cwd.and_then(Path::to_str))?;
            Ok(ProcessInvocation {
                program: invocation.program,
                args: invocation.args,
                raw_command_line: None,
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (executable, args, cwd);
            Err("terminal invocation is only used on macOS".to_owned())
        }
    }

    fn list_windows(&self, limit: usize) -> Vec<WindowSummary> {
        platform::list_windows(limit)
            .into_iter()
            .map(|window| WindowSummary {
                hwnd: window.hwnd,
                title: window.title,
                process_name: window.process_name,
                pid: window.pid,
            })
            .collect()
    }

    fn last_foreground_window(&self) -> isize {
        platform::last_foreground_window()
    }

    fn window_control(&self, hwnd: isize, action: WindowControlAction) -> Result<(), String> {
        match action {
            WindowControlAction::Focus => platform::focus_window(hwnd),
            WindowControlAction::Minimize => platform::minimize_window(hwnd),
            WindowControlAction::Maximize => platform::maximize_window(hwnd),
            WindowControlAction::Restore => platform::restore_window(hwnd),
            WindowControlAction::SnapLeft => platform::snap_window_left(hwnd),
            WindowControlAction::SnapRight => platform::snap_window_right(hwnd),
            WindowControlAction::SnapTopLeft => platform::snap_window_top_left(hwnd),
            WindowControlAction::SnapTopRight => platform::snap_window_top_right(hwnd),
            WindowControlAction::Center => platform::center_window_on_monitor(hwnd),
        }
    }

    fn list_processes(&self, limit: usize) -> Vec<ProcessSummary> {
        platform::list_processes(limit)
            .into_iter()
            .map(|process| ProcessSummary {
                pid: process.pid,
                name: process.name,
            })
            .collect()
    }

    fn terminate_process(&self, pid: u32) -> Result<(), String> {
        pipit_processes::terminate(pid, pipit_processes::TerminateSignal::Force)
            .map_err(|error| error.to_string())
    }

    fn confirm(&self, title: &str, message: &str) -> bool {
        // Plugin-triggered confirmations run on the plugin service thread; keep
        // the launcher's focus-loss auto-hide out of the way while the native
        // dialog is open.
        pipit_ui::begin_external_native_dialog();
        let confirmed = platform::confirm(title, message);
        pipit_ui::end_external_native_dialog();
        confirmed
    }

    fn lock_workstation(&self) -> Result<(), String> {
        platform::lock_workstation()
    }

    fn open_recycle_bin(&self) -> Result<(), String> {
        platform::open_recycle_bin()
    }

    fn empty_recycle_bin(&self) -> Result<(), String> {
        platform::empty_recycle_bin()
    }

    fn sleep_system(&self) -> Result<(), String> {
        platform::sleep_system()
    }

    fn restart_system(&self) -> Result<(), String> {
        platform::restart_system()
    }

    fn power_off_system(&self) -> Result<(), String> {
        platform::power_off_system()
    }

    fn log_off_user(&self) -> Result<(), String> {
        platform::log_off_user()
    }

    fn open_settings_uri(&self, uri: &str) -> Result<(), String> {
        platform::open_settings_uri(uri)
    }

    fn plugin_permission_issues(&self, permissions: &PluginPermissions) -> Vec<String> {
        let mut issues = Vec::new();
        let home = platform::home_dir();
        for root in &permissions.filesystem_read {
            if let Some(issue) = filesystem_read_permission_issue(root, home.as_deref()) {
                issues.push(issue);
            }
        }
        issues
    }
}

fn expand_declared_root(root: &str, home: Option<&Path>) -> Option<PathBuf> {
    let trimmed = root.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = if trimmed == "~" {
        home?.to_path_buf()
    } else if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        home?.join(rest)
    } else {
        PathBuf::from(trimmed)
    };
    path.is_absolute().then_some(path)
}

/// Probes a declared `filesystem_read` root. A missing path means the
/// application is not installed and is not an error. Existing paths that the
/// OS refuses to read (macOS TCC returns EPERM, exposed as PermissionDenied)
/// are real permission problems that would otherwise make a plugin silently
/// return empty results.
fn filesystem_read_permission_issue(root: &str, home: Option<&Path>) -> Option<String> {
    let path = expand_declared_root(root, home)?;
    let metadata = match std::fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            return Some(permission_denied_message(root));
        }
        Err(_) => return None,
    };
    let denied = if metadata.is_dir() {
        match std::fs::read_dir(&path) {
            Ok(mut entries) => matches!(
                entries.next(),
                Some(Err(error)) if error.kind() == std::io::ErrorKind::PermissionDenied
            ),
            Err(error) => error.kind() == std::io::ErrorKind::PermissionDenied,
        }
    } else {
        matches!(
            std::fs::File::open(&path),
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied
        )
    };
    denied.then(|| permission_denied_message(root))
}

#[cfg(target_os = "macos")]
fn permission_denied_message(root: &str) -> String {
    format!(
        "缺少「完全磁盘访问权限」，无法读取 {root}：请在 系统设置 → 隐私与安全性 → 完全磁盘访问权限 中允许 Pipit"
    )
}

#[cfg(not(target_os = "macos"))]
fn permission_denied_message(root: &str) -> String {
    format!("系统拒绝读取 {root}，请检查该路径的访问权限")
}

/// Slint + platform implementation of the kernel's action effect port.
pub(crate) struct ShellActionEffects<'a> {
    pub(crate) view: &'a LauncherWindow,
    /// 隐藏请求先记下来，等调用方释放 `AppState` 的可变借用后再执行：
    /// `view.hide()` 会同步 emit `SettingsCancelHotkeyRecording`，处理器
    /// 再次借用 `AppState`，同层再 `borrow_mut()` 会直接 panic。
    pub(crate) hide_requested: bool,
}

impl<'a> ShellActionEffects<'a> {
    pub(crate) fn new(view: &'a LauncherWindow) -> Self {
        ShellActionEffects {
            view,
            hide_requested: false,
        }
    }
}

impl ActionEffects for ShellActionEffects<'_> {
    fn hide(&mut self) {
        self.hide_requested = true;
    }

    fn set_status(&mut self, status: &str) {
        self.view.set_status(status);
    }

    fn request_redraw(&mut self) {
        self.view.request_redraw();
    }

    fn show_error(&mut self, message: String) {
        adapters::show_action_error(self.view, message);
    }

    fn quit(&mut self) {
        crate::crash_log::note_confirmed_quit();
        let _ = slint::quit_event_loop();
    }

    fn notify(&mut self, title: &str, body: &str) {
        let _ = platform::show_notification(title, body);
    }

    fn confirm(&mut self, title: &str, message: &str) -> bool {
        // Suppress focus-loss auto-hide and re-activate the launcher after the
        // native confirmation dialog closes (same guard as file pickers).
        self.view.begin_native_dialog();
        let confirmed = platform::confirm(title, message);
        self.view.finish_native_dialog();
        confirmed
    }

    fn open_file(&mut self, path: &Path) -> Result<(), String> {
        platform::open_path(path)
    }

    fn launch_path(&mut self, path: &Path, behavior: LaunchBehavior, process_names: &[String]) {
        let path = path.to_path_buf();
        let process_names = process_names.to_vec();
        let files_handle = self.view.files_handle();
        let _ = std::thread::Builder::new()
            .name("pipit-open-path".to_owned())
            .spawn(move || {
                if behavior == LaunchBehavior::FocusExisting
                    && !process_names.is_empty()
                    && let Some(hwnd) = platform::find_window_by_process_names(
                        &process_names.iter().map(String::as_str).collect::<Vec<_>>(),
                    )
                    && platform::focus_window(hwnd).is_ok()
                {
                    return;
                }
                if let Err(error) = platform::open_path(&path) {
                    files_handle.report_open_failure(path.to_string_lossy().into_owned(), error);
                }
            });
    }

    fn open_path_new_instance(&mut self, path: &Path) {
        let path = path.to_path_buf();
        let files_handle = self.view.files_handle();
        let _ = std::thread::Builder::new()
            .name("pipit-open-path-new".to_owned())
            .spawn(move || {
                if let Err(error) = platform::open_path(&path) {
                    files_handle.report_open_failure(path.to_string_lossy().into_owned(), error);
                }
            });
    }

    fn open_path_as_admin(&mut self, path: &Path) {
        let path = path.to_path_buf();
        let files_handle = self.view.files_handle();
        let _ = std::thread::Builder::new()
            .name("pipit-open-admin".to_owned())
            .spawn(move || {
                if let Err(error) = platform::open_path_as_admin(&path) {
                    files_handle.report_open_failure(path.to_string_lossy().into_owned(), error);
                }
            });
    }

    fn reveal_path(&mut self, path: &Path) -> Result<(), String> {
        platform::reveal_path(path)
    }

    fn open_path_in_terminal(&mut self, path: &Path) {
        let path = path.to_path_buf();
        let _ = std::thread::Builder::new()
            .name("pipit-open-terminal".to_owned())
            .spawn(move || {
                let _ = platform::open_in_terminal(&path);
            });
    }

    fn move_to_recycle_bin(&mut self, path: &Path) -> Result<(), String> {
        platform::move_to_recycle_bin(path)
    }

    fn launch_program(
        &mut self,
        program: &'static str,
        behavior: LaunchBehavior,
        process_names: &[String],
    ) {
        let process_names = process_names.to_vec();
        let _ = std::thread::Builder::new()
            .name("pipit-launch-program".to_owned())
            .spawn(move || {
                if behavior == LaunchBehavior::FocusExisting
                    && let Some(hwnd) = platform::find_window_by_process_names(
                        &process_names.iter().map(String::as_str).collect::<Vec<_>>(),
                    )
                    && platform::focus_window(hwnd).is_ok()
                {
                    return;
                }
                let _ = std::process::Command::new(program).spawn();
            });
    }

    fn focus_window(&mut self, hwnd: isize) {
        let _ = std::thread::Builder::new()
            .name("pipit-focus-window".to_owned())
            .spawn(move || {
                let _ = platform::focus_window(hwnd);
            });
    }

    fn apply_window_layout(&mut self, hwnd: isize, layout: WindowLayout) -> Result<(), String> {
        adapters::apply_window_layout_result(hwnd, layout)
    }

    fn open_uri(&mut self, uri: &str) {
        let uri = uri.to_owned();
        let _ = std::thread::Builder::new()
            .name("pipit-open-uri".to_owned())
            .spawn(move || {
                let _ = platform::open_url(&uri);
            });
    }

    fn open_settings_uri(&mut self, uri: &str) {
        let uri = uri.to_owned();
        let _ = std::thread::Builder::new()
            .name("pipit-open-uri".to_owned())
            .spawn(move || {
                let _ = platform::open_settings_uri(&uri);
            });
    }

    fn copy_text(&mut self, text: &str) -> Result<(), ClipboardError> {
        pipit_kernel::host::host().copy_text_to_clipboard(text)
    }

    fn terminate_process(&mut self, pid: u32) -> Result<(), String> {
        pipit_processes::terminate(pid, pipit_processes::TerminateSignal::Force)
            .map_err(|error| error.to_string())
    }

    fn lock_workstation(&mut self) -> Result<(), String> {
        platform::lock_workstation()
    }

    fn open_recycle_bin(&mut self) -> Result<(), String> {
        platform::open_recycle_bin()
    }

    fn empty_recycle_bin(&mut self) -> Result<(), String> {
        platform::empty_recycle_bin()
    }

    fn sleep_system(&mut self) -> Result<(), String> {
        platform::sleep_system()
    }

    fn restart_system(&mut self) -> Result<(), String> {
        platform::restart_system()
    }

    fn power_off_system(&mut self) -> Result<(), String> {
        platform::power_off_system()
    }

    fn log_off_user(&mut self) -> Result<(), String> {
        platform::log_off_user()
    }

    fn refresh_file_index(&mut self) -> bool {
        adapters::start_file_index_refresh(self.view)
    }
}

#[cfg(test)]
mod tests {
    use super::{expand_declared_root, filesystem_read_permission_issue};
    use std::path::PathBuf;

    fn unique_temp_dir(label: &str) -> PathBuf {
        let unique = format!(
            "pipit-permission-test-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        );
        std::env::temp_dir().join(unique)
    }

    #[test]
    fn declared_root_expansion_handles_home_missing_and_absolute_paths() {
        let home = unique_temp_dir("home");
        assert_eq!(
            expand_declared_root("~/Library/Safari", Some(&home)),
            Some(home.join("Library").join("Safari"))
        );
        assert_eq!(
            expand_declared_root("~\\AppData", Some(&home)),
            Some(home.join("AppData"))
        );
        let absolute = home.join("absolute");
        assert_eq!(
            expand_declared_root(absolute.to_string_lossy().as_ref(), None),
            Some(absolute)
        );
        assert_eq!(expand_declared_root("~/x", None), None);
        assert_eq!(expand_declared_root("relative/path", Some(&home)), None);
        assert_eq!(expand_declared_root("", Some(&home)), None);
    }

    #[test]
    fn missing_declared_root_is_not_a_permission_issue() {
        let missing = unique_temp_dir("missing");
        let root = missing.to_string_lossy().into_owned();
        assert_eq!(filesystem_read_permission_issue(&root, None), None);
    }

    #[test]
    fn readable_declared_root_is_not_a_permission_issue() {
        let dir = unique_temp_dir("readable");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("history.db");
        std::fs::write(&file, b"data").unwrap();
        assert_eq!(filesystem_read_permission_issue("~/", Some(&dir)), None);
        assert_eq!(
            filesystem_read_permission_issue(file.to_string_lossy().as_ref(), None),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
