//! Unit tests for the kernel action effect port.

use std::path::Path;

use super::*;
use crate::host::ClipboardError;
use crate::kernel::test_support::{result, test_kernel_state};
use crate::settings::LaunchBehavior;

#[derive(Default)]
struct RecordingEffects {
    log: Vec<String>,
    copy_error: Option<ClipboardError>,
    confirm_result: bool,
    refresh_result: bool,
}

impl ActionEffects for RecordingEffects {
    fn hide(&mut self) {
        self.log.push("hide".into());
    }

    fn set_status(&mut self, status: &str) {
        self.log.push(format!("status:{status}"));
    }

    fn request_redraw(&mut self) {
        self.log.push("redraw".into());
    }

    fn show_error(&mut self, message: String) {
        self.log.push(format!("error:{message}"));
    }

    fn quit(&mut self) {
        self.log.push("quit".into());
    }

    fn notify(&mut self, title: &str, body: &str) {
        self.log.push(format!("notify:{title}:{body}"));
    }

    fn confirm(&mut self, title: &str, message: &str) -> bool {
        self.log.push(format!("confirm:{title}:{message}"));
        self.confirm_result
    }

    fn open_file(&mut self, path: &Path) -> Result<(), String> {
        self.log.push(format!("open_file:{}", path.display()));
        Ok(())
    }

    fn launch_path(&mut self, path: &Path, behavior: LaunchBehavior, process_names: &[String]) {
        self.log.push(format!(
            "launch_path:{}:{behavior:?}:{}",
            path.display(),
            process_names.join(",")
        ));
    }

    fn open_path_new_instance(&mut self, path: &Path) {
        self.log
            .push(format!("open_path_new_instance:{}", path.display()));
    }

    fn open_path_as_admin(&mut self, path: &Path) {
        self.log
            .push(format!("open_path_as_admin:{}", path.display()));
    }

    fn reveal_path(&mut self, path: &Path) -> Result<(), String> {
        self.log.push(format!("reveal_path:{}", path.display()));
        Ok(())
    }

    fn open_path_in_terminal(&mut self, path: &Path) {
        self.log
            .push(format!("open_path_in_terminal:{}", path.display()));
    }

    fn move_to_recycle_bin(&mut self, path: &Path) -> Result<(), String> {
        self.log
            .push(format!("move_to_recycle_bin:{}", path.display()));
        Ok(())
    }

    fn launch_program(
        &mut self,
        program: &'static str,
        behavior: LaunchBehavior,
        process_names: &[String],
    ) {
        self.log.push(format!(
            "launch_program:{program}:{behavior:?}:{}",
            process_names.join(",")
        ));
    }

    fn focus_window(&mut self, hwnd: isize) {
        self.log.push(format!("focus_window:{hwnd}"));
    }

    fn apply_window_layout(&mut self, hwnd: isize, layout: WindowLayout) -> Result<(), String> {
        self.log
            .push(format!("apply_window_layout:{hwnd}:{layout:?}"));
        Ok(())
    }

    fn open_uri(&mut self, uri: &str) {
        self.log.push(format!("open_uri:{uri}"));
    }

    fn open_settings_uri(&mut self, uri: &str) {
        self.log.push(format!("open_settings_uri:{uri}"));
    }

    fn copy_text(&mut self, text: &str) -> Result<(), ClipboardError> {
        self.log.push(format!("copy_text:{text}"));
        match &self.copy_error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    fn terminate_process(&mut self, pid: u32) -> Result<(), String> {
        self.log.push(format!("terminate_process:{pid}"));
        Ok(())
    }

    fn lock_workstation(&mut self) -> Result<(), String> {
        self.log.push("lock_workstation".into());
        Ok(())
    }

    fn open_recycle_bin(&mut self) -> Result<(), String> {
        self.log.push("open_recycle_bin".into());
        Ok(())
    }

    fn empty_recycle_bin(&mut self) -> Result<(), String> {
        self.log.push("empty_recycle_bin".into());
        Ok(())
    }

    fn sleep_system(&mut self) -> Result<(), String> {
        self.log.push("sleep_system".into());
        Ok(())
    }

    fn restart_system(&mut self) -> Result<(), String> {
        self.log.push("restart_system".into());
        Ok(())
    }

    fn power_off_system(&mut self) -> Result<(), String> {
        self.log.push("power_off_system".into());
        Ok(())
    }

    fn log_off_user(&mut self) -> Result<(), String> {
        self.log.push("log_off_user".into());
        Ok(())
    }

    fn refresh_file_index(&mut self) -> bool {
        self.log.push("refresh_file_index".into());
        self.refresh_result
    }
}

#[test]
fn open_uri_routes_system_settings_and_urls_to_distinct_effects() {
    let mut state = test_kernel_state();
    let mut effects = RecordingEffects::default();
    assert!(execute_effect_action(
        Action::OpenUri("ms-settings:display".into()),
        &mut state,
        7,
        &mut effects,
    ));
    assert_eq!(
        effects.log,
        ["hide", "open_settings_uri:ms-settings:display"]
    );

    let mut effects = RecordingEffects::default();
    assert!(execute_effect_action(
        Action::OpenUri("https://example.com".into()),
        &mut state,
        8,
        &mut effects,
    ));
    assert_eq!(effects.log, ["hide", "open_uri:https://example.com"]);
}

#[test]
fn non_effect_arms_are_left_to_the_shell_without_side_effects() {
    let mut state = test_kernel_state();
    let mut effects = RecordingEffects::default();
    assert!(!execute_effect_action(
        Action::FillQuery("code".into()),
        &mut state,
        1,
        &mut effects,
    ));
    assert!(!execute_effect_action(
        Action::OpenSettings,
        &mut state,
        1,
        &mut effects,
    ));
    assert!(!execute_secondary_effect_action(
        Action::DeleteSearchHistory("x".into()),
        &mut state,
        1,
        &mut effects,
    ));
    assert!(effects.log.is_empty());
}

#[test]
fn open_path_launch_policy_is_decided_in_the_kernel() {
    let mut state = test_kernel_state();
    let mut file = result(Action::OpenPath("C:\\docs\\report.pdf".into()), "report");
    file.item.id = 5;
    state.current_results = vec![file];
    let mut effects = RecordingEffects::default();
    assert!(execute_effect_action(
        Action::OpenPath("C:\\docs\\report.pdf".into()),
        &mut state,
        5,
        &mut effects,
    ));
    assert_eq!(
        effects.log,
        ["hide", "launch_path:C:\\docs\\report.pdf:OpenNew:"]
    );

    let mut state = test_kernel_state();
    let app_path = if cfg!(windows) {
        r"C:\Apps\Code.exe"
    } else {
        "/Applications/Code.app"
    };
    let mut app = result(Action::OpenPath(app_path.into()), "VS Code");
    app.item.id = 9;
    app.item.group = "应用".into();
    state.current_results = vec![app];
    state.settings.default_launch_behavior = LaunchBehavior::FocusExisting;
    let mut effects = RecordingEffects::default();
    assert!(execute_effect_action(
        Action::OpenPath(app_path.into()),
        &mut state,
        9,
        &mut effects,
    ));
    let expected = format!("launch_path:{app_path}:FocusExisting:Code,VS Code");
    assert_eq!(effects.log, ["hide", expected.as_str()]);
}

#[test]
fn missing_clipboard_entry_reports_error_without_copying() {
    let mut state = test_kernel_state();
    let mut effects = RecordingEffects::default();
    assert!(execute_effect_action(
        Action::CopyClipboardEntry(42),
        &mut state,
        1,
        &mut effects,
    ));
    assert_eq!(effects.log, ["error:该剪贴板条目已不存在"]);
}

#[test]
fn copy_failures_keep_action_specific_error_prefixes() {
    let error = ClipboardError::WriteFailed("boom".into());
    let mut state = test_kernel_state();

    let mut effects = RecordingEffects {
        copy_error: Some(error.clone()),
        ..Default::default()
    };
    assert!(execute_effect_action(
        Action::CopyText("text".into()),
        &mut state,
        1,
        &mut effects,
    ));
    assert_eq!(effects.log, ["copy_text:text", "error:无法复制结果：boom"]);

    let mut effects = RecordingEffects {
        copy_error: Some(error.clone()),
        ..Default::default()
    };
    assert!(execute_secondary_effect_action(
        Action::OpenUri("https://example.com".into()),
        &mut state,
        1,
        &mut effects,
    ));
    assert_eq!(
        effects.log,
        ["copy_text:https://example.com", "error:无法复制链接：boom"]
    );

    let mut effects = RecordingEffects {
        copy_error: Some(error),
        ..Default::default()
    };
    assert!(execute_secondary_effect_action(
        Action::CopyText("text".into()),
        &mut state,
        1,
        &mut effects,
    ));
    assert_eq!(effects.log, ["copy_text:text", "error:无法复制内容：boom"]);
}

#[test]
fn terminate_process_refusal_short_circuits_before_confirmation() {
    let mut state = test_kernel_state();
    let mut effects = RecordingEffects {
        confirm_result: true,
        ..Default::default()
    };
    assert!(execute_effect_action(
        Action::TerminateProcess {
            pid: std::process::id(),
            name: "pipit".into(),
        },
        &mut state,
        1,
        &mut effects,
    ));
    assert_eq!(effects.log, ["error:无法结束进程：不能结束 Pipit 自身"]);
}

#[test]
fn confirmation_declined_cancels_destructive_effects() {
    let mut state = test_kernel_state();
    let mut effects = RecordingEffects::default();
    assert!(execute_effect_action(
        Action::LogOffUser,
        &mut state,
        1,
        &mut effects,
    ));
    assert_eq!(effects.log.len(), 1);
    assert!(effects.log[0].starts_with("confirm:Pipit:"));
}

#[test]
fn refresh_failure_uses_existing_error_wording() {
    let mut state = test_kernel_state();
    let mut effects = RecordingEffects::default();
    assert!(execute_effect_action(
        Action::RefreshFileIndex,
        &mut state,
        1,
        &mut effects,
    ));
    assert_eq!(
        effects.log,
        ["refresh_file_index", "error:无法开始刷新文件索引"]
    );
}

#[test]
fn window_layout_hides_only_on_success() {
    let mut state = test_kernel_state();
    let mut effects = RecordingEffects::default();
    assert!(execute_effect_action(
        Action::Layout(12, WindowLayout::Left),
        &mut state,
        1,
        &mut effects,
    ));
    assert_eq!(effects.log, ["apply_window_layout:12:Left", "hide"]);
}

#[test]
fn unsupported_action_reports_error_without_copying_or_hiding() {
    let mut state = test_kernel_state();
    let mut effects = RecordingEffects::default();
    assert!(execute_effect_action(
        Action::Unsupported("不支持的动态动作类型 `bogus`".into()),
        &mut state,
        1,
        &mut effects,
    ));
    assert_eq!(effects.log, ["error:不支持的动态动作类型 `bogus`"]);
    assert!(!state.frecency.has(1));
}
