//! Action effect port.
//!
//! The kernel decides *which* effect an [`Action`] triggers and *with what
//! arguments* (launch policy, confirmation text, error wording), then calls
//! [`ActionEffects`]. The shell adapter implements the trait with OS and view
//! calls. View/page/navigation arms stay in the shell; the OS-effect arms are
//! handled here by [`execute_effect_action`].

use std::path::{Path, PathBuf};

use crate::commands::{Action, WindowLayout};
use crate::host::ClipboardError;
use crate::settings::LaunchBehavior;

use super::history;
use super::launch::{launch_policy_for_path, launch_policy_for_program};
use super::state::{KernelState, SearchBackend};

/// True when a URI belongs to a known operating-system settings scheme.
/// Host-owned validation shared by action routing and plugin system actions.
pub(crate) fn is_settings_uri(uri: &str) -> bool {
    let starts = |prefix: &str| {
        uri.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    starts("ms-settings:") || starts("x-apple.systempreferences:")
}

/// Effect boundary implemented by the shell adapter.
///
/// View feedback methods (`hide`, `set_status`, `request_redraw`,
/// `show_error`, `quit`) apply changes to the shell UI; the remaining methods
/// perform the OS effect selected by the kernel. None of them take `state`, so
/// the kernel can keep a mutable borrow of [`KernelState`] while executing.
pub trait ActionEffects {
    fn hide(&mut self);
    fn set_status(&mut self, status: &str);
    fn request_redraw(&mut self);
    fn show_error(&mut self, message: String);
    fn quit(&mut self);

    fn notify(&mut self, title: &str, body: &str);
    fn confirm(&mut self, title: &str, message: &str) -> bool;

    /// Synchronously opens a file or folder and returns any OS error.
    fn open_file(&mut self, path: &Path) -> Result<(), String>;
    /// Launches a result path asynchronously, honoring the launch policy.
    fn launch_path(&mut self, path: &Path, behavior: LaunchBehavior, process_names: &[String]);
    fn open_path_new_instance(&mut self, path: &Path);
    fn open_path_as_admin(&mut self, path: &Path);
    fn reveal_path(&mut self, path: &Path) -> Result<(), String>;
    fn open_path_in_terminal(&mut self, path: &Path);
    fn move_to_recycle_bin(&mut self, path: &Path) -> Result<(), String>;
    fn launch_program(
        &mut self,
        program: &'static str,
        behavior: LaunchBehavior,
        process_names: &[String],
    );
    fn focus_window(&mut self, hwnd: isize);
    fn apply_window_layout(&mut self, hwnd: isize, layout: WindowLayout) -> Result<(), String>;
    fn open_uri(&mut self, uri: &str);
    fn open_settings_uri(&mut self, uri: &str);
    fn copy_text(&mut self, text: &str) -> Result<(), ClipboardError>;
    fn terminate_process(&mut self, pid: u32) -> Result<(), String>;
    fn lock_workstation(&mut self) -> Result<(), String>;
    fn open_recycle_bin(&mut self) -> Result<(), String>;
    fn empty_recycle_bin(&mut self) -> Result<(), String>;
    fn sleep_system(&mut self) -> Result<(), String>;
    fn restart_system(&mut self) -> Result<(), String>;
    fn power_off_system(&mut self) -> Result<(), String>;
    fn log_off_user(&mut self) -> Result<(), String>;
    /// Starts a background file-index refresh; returns `false` when the
    /// refresh thread could not be started.
    fn refresh_file_index(&mut self) -> bool;
}

/// Executes OS-effect action arms in the kernel domain.
///
/// Returns `true` when the action was handled here, `false` when the shell
/// must handle it (view/page/navigation/state-mutation arms). A `false` return
/// leaves `state`, the view, and OS state untouched.
pub fn execute_effect_action(
    action: Action,
    state: &mut KernelState,
    key: u64,
    effects: &mut dyn ActionEffects,
) -> bool {
    match action {
        Action::Notify { title, body } => {
            effects.notify(&title, &body);
            effects.set_status("已发送通知");
        }
        Action::OpenQuickLinksFile => {
            let path = if let SearchBackend::Commands(catalog) = &state.backend {
                catalog.quicklinks().path().map(PathBuf::from)
            } else {
                None
            };
            if let Some(path) = path {
                match effects.open_file(&path) {
                    Ok(()) => {
                        history::record_successful_action(state, key);
                        effects.hide();
                    }
                    Err(error) => {
                        effects.show_error(format!("无法打开快捷链接文件：{error}"));
                    }
                }
            }
        }
        Action::OpenSearchFoldersFile => match crate::file_index::ensure_folders_file() {
            Ok(path) => match effects.open_file(&path) {
                Ok(()) => {
                    history::record_successful_action(state, key);
                    effects.hide();
                }
                Err(error) => {
                    effects.show_error(format!("无法打开搜索文件夹配置：{error}"));
                }
            },
            Err(error) => {
                effects.show_error(format!("无法创建搜索文件夹配置：{error}"));
            }
        },
        Action::OpenDataFolder => match crate::file_index::ensure_data_dir() {
            Ok(directory) => match effects.open_file(&directory) {
                Ok(()) => {
                    history::record_successful_action(state, key);
                    effects.hide();
                }
                Err(error) => {
                    effects.show_error(format!("无法打开数据目录：{error}"));
                }
            },
            Err(error) => {
                effects.show_error(format!("无法创建数据目录：{error}"));
            }
        },
        Action::RefreshFileIndex => {
            if effects.refresh_file_index() {
                effects.set_status("正在刷新文件索引…");
                effects.request_redraw();
            } else {
                effects.show_error("无法开始刷新文件索引".to_owned());
            }
        }
        Action::Layout(hwnd, layout) => match effects.apply_window_layout(hwnd, layout) {
            Ok(()) => effects.hide(),
            Err(error) => {
                let verb = match layout {
                    WindowLayout::Topmost => "无法置顶窗口",
                    WindowLayout::UnpinTopmost => "无法取消窗口置顶",
                    _ => "无法调整窗口",
                };
                effects.show_error(format!("{verb}：{error}"));
            }
        },
        Action::FocusWindow(hwnd) => {
            history::record_successful_action(state, key);
            effects.hide();
            effects.focus_window(hwnd);
        }
        Action::TerminateProcess { pid, name } => {
            if let Some(reason) =
                pipit_processes::termination_refusal(pid, pipit_processes::current_pid(), &name)
            {
                effects.show_error(format!("无法结束进程：{reason}"));
                return true;
            }
            let confirmed = effects.confirm(
                "Pipit",
                &format!("结束进程 {name} ({pid})？未保存的数据可能丢失。"),
            );
            if confirmed {
                match effects.terminate_process(pid) {
                    Ok(()) => {
                        history::record_successful_action(state, key);
                        effects.hide();
                    }
                    Err(error) => {
                        effects.show_error(format!("无法结束进程：{error}"));
                    }
                }
            }
        }
        Action::LockWorkstation => {
            effects.hide();
            if let Err(error) = effects.lock_workstation() {
                effects.show_error(format!("无法锁定屏幕：{error}"));
            } else {
                history::record_successful_action(state, key);
            }
        }
        Action::OpenRecycleBin => match effects.open_recycle_bin() {
            Ok(()) => {
                history::record_successful_action(state, key);
                effects.hide();
            }
            Err(error) => effects.show_error(format!("无法打开回收站：{error}")),
        },
        Action::EmptyRecycleBin => {
            if effects.confirm(
                "Pipit",
                "确定要清空回收站吗？此操作不可撤销，所有已删除文件将被永久移除。",
            ) {
                match effects.empty_recycle_bin() {
                    Ok(()) => {
                        history::record_successful_action(state, key);
                        effects.hide();
                    }
                    Err(error) => {
                        effects.show_error(format!("无法清空回收站：{error}"));
                    }
                }
            }
        }
        Action::SleepSystem => {
            if effects.confirm("Pipit", "确定让电脑进入睡眠吗？") {
                effects.hide();
                if let Err(error) = effects.sleep_system() {
                    effects.show_error(format!("无法进入睡眠：{error}"));
                } else {
                    history::record_successful_action(state, key);
                }
            }
        }
        Action::RestartSystem => {
            if effects.confirm("Pipit", "确定重新启动电脑吗？请先保存正在编辑的文件。")
            {
                match effects.restart_system() {
                    Ok(()) => {
                        history::record_successful_action(state, key);
                        effects.hide();
                    }
                    Err(error) => effects.show_error(format!("无法重启电脑：{error}")),
                }
            }
        }
        Action::PowerOffSystem => {
            if effects.confirm("Pipit", "确定关闭电脑吗？请先保存正在编辑的文件。")
            {
                match effects.power_off_system() {
                    Ok(()) => {
                        history::record_successful_action(state, key);
                        effects.hide();
                    }
                    Err(error) => effects.show_error(format!("无法关机：{error}")),
                }
            }
        }
        Action::LogOffUser => {
            if effects.confirm("Pipit", "确定注销当前用户吗？未保存的工作可能丢失。")
            {
                match effects.log_off_user() {
                    Ok(()) => {
                        history::record_successful_action(state, key);
                        effects.hide();
                    }
                    Err(error) => effects.show_error(format!("无法注销：{error}")),
                }
            }
        }
        Action::ConfirmQuit => {
            if effects.confirm(
                "Pipit",
                "确定完全关闭 Pipit？关闭后需要重新启动才能再次使用。",
            ) {
                effects.quit();
            }
        }
        Action::Launch(program) => {
            history::record_successful_action(state, key);
            effects.hide();
            let (behavior, process_names) = launch_policy_for_program(program, &state.settings);
            effects.launch_program(program, behavior, &process_names);
        }
        Action::OpenPath(path) => {
            history::record_successful_action(state, key);
            effects.hide();
            let (behavior, process_names) =
                launch_policy_for_path(&path, &state.current_results, key, &state.settings);
            effects.launch_path(&path, behavior, &process_names);
        }
        Action::OpenPathNewInstance(path) => {
            history::record_successful_action(state, key);
            effects.hide();
            effects.open_path_new_instance(&path);
        }
        Action::OpenPathAsAdmin(path) => {
            history::record_successful_action(state, key);
            effects.hide();
            effects.open_path_as_admin(&path);
        }
        Action::RevealPath(path) => match effects.reveal_path(&path) {
            Ok(()) => {
                history::record_successful_action(state, key);
                effects.hide();
            }
            Err(error) => effects.show_error(format!("无法定位文件：{error}")),
        },
        Action::OpenPathInTerminal(path) => {
            history::record_successful_action(state, key);
            effects.hide();
            effects.open_path_in_terminal(&path);
        }
        #[cfg(not(target_os = "macos"))]
        Action::MoveToRecycleBin(path) => {
            if effects.confirm(
                "Pipit",
                &format!("确定把“{}”移到回收站吗？", path.display()),
            ) {
                match effects.move_to_recycle_bin(&path) {
                    Ok(()) => {
                        history::record_successful_action(state, key);
                        effects.hide();
                    }
                    Err(error) => effects.show_error(format!("无法移到回收站：{error}")),
                }
            }
        }
        Action::OpenUri(uri) => {
            history::record_successful_action(state, key);
            effects.hide();
            if is_settings_uri(&uri) {
                effects.open_settings_uri(&uri);
            } else {
                effects.open_uri(&uri);
            }
        }
        Action::CopyText(text) => match effects.copy_text(&text) {
            Ok(()) => {
                history::record_successful_action(state, key);
                effects.hide();
            }
            Err(error) => effects.show_error(format!("无法复制结果：{error}")),
        },
        Action::Unsupported(message) => effects.show_error(message),
        Action::CopyClipboardEntry(sequence) => {
            let Some(entry) = state
                .clipboard_entries
                .iter()
                .find(|entry| entry.sequence == sequence)
            else {
                effects.show_error("该剪贴板条目已不存在".to_owned());
                return true;
            };
            let pipit_protocol::view::ClipboardPayload::Text { text } = &entry.payload else {
                // Image entries are pasted back by the shell: it decodes the
                // staged PNG off the UI thread, writes it to the OS clipboard,
                // and suppresses the self-triggered clipboard update.
                return false;
            };
            let text = text.clone();
            match effects.copy_text(&text) {
                Ok(()) => {
                    history::record_successful_action(state, key);
                    effects.hide();
                }
                Err(error) => effects.show_error(format!("无法复制到剪贴板：{error}")),
            }
        }
        _ => return false,
    }
    true
}

/// Executes the OS-effect secondary-action arms (reveal on open, copy on
/// open-link/copy). Returns `true` when handled; other secondary arms stay in
/// the shell.
pub fn execute_secondary_effect_action(
    action: Action,
    state: &mut KernelState,
    key: u64,
    effects: &mut dyn ActionEffects,
) -> bool {
    match action {
        Action::OpenPath(path) => match effects.reveal_path(&path) {
            Ok(()) => {
                history::record_successful_action(state, key);
                effects.hide();
            }
            Err(error) => effects.show_error(format!("无法定位文件：{error}")),
        },
        Action::OpenUri(uri) => match effects.copy_text(&uri) {
            Ok(()) => {
                history::record_successful_action(state, key);
                effects.hide();
            }
            Err(error) => effects.show_error(format!("无法复制链接：{error}")),
        },
        Action::CopyText(text) => match effects.copy_text(&text) {
            Ok(()) => {
                history::record_successful_action(state, key);
                effects.hide();
            }
            Err(error) => effects.show_error(format!("无法复制内容：{error}")),
        },
        _ => return false,
    }
    true
}

#[cfg(test)]
#[path = "tests/effects.rs"]
mod tests;
