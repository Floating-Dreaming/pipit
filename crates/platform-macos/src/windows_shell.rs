//! Window and system-action services exposed by the macOS adapter.

const MAX_WINDOWS: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
    pub pid: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
}

pub use crate::macos::{
    center_window_on_monitor, focus_window, foreground_window, list_windows, maximize_window,
    minimize_window, restore_window, set_window_topmost, snap_window_left, snap_window_right,
    snap_window_top_left, snap_window_top_right,
};

pub fn foreground_is_lock_screen() -> bool {
    false
}

pub fn list_processes(_limit: usize) -> Vec<ProcessInfo> {
    Vec::new()
}

pub fn terminate_process(_pid: u32) -> Result<(), String> {
    Err("process termination is not implemented by the macOS adapter".to_owned())
}

pub fn lock_workstation() -> Result<(), String> {
    Err("workstation locking is not implemented by the macOS adapter".to_owned())
}

pub fn open_recycle_bin() -> Result<(), String> {
    Err("the recycle bin is not available on macOS".to_owned())
}

pub fn empty_recycle_bin() -> Result<(), String> {
    Err("the recycle bin is not available on macOS".to_owned())
}

pub fn sleep_system() -> Result<(), String> {
    Err("system sleep is not implemented by the macOS adapter".to_owned())
}

pub fn restart_system() -> Result<(), String> {
    Err("system restart is not implemented by the macOS adapter".to_owned())
}

pub fn power_off_system() -> Result<(), String> {
    Err("system power-off is not implemented by the macOS adapter".to_owned())
}

pub fn log_off_user() -> Result<(), String> {
    Err("logging off is not implemented by the macOS adapter".to_owned())
}

pub fn cursor_monitor_bounds() -> Option<(i32, i32, i32, i32)> {
    None
}

pub fn find_window_by_process_names(names: &[&str]) -> Option<isize> {
    if names.is_empty() {
        return None;
    }
    let windows = list_windows(MAX_WINDOWS);
    match_window_by_process_names(&windows, names)
}

fn match_window_by_process_names(windows: &[WindowInfo], names: &[&str]) -> Option<isize> {
    let normalized = names
        .iter()
        .map(|name| {
            let lower = name.trim().to_ascii_lowercase();
            lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
        })
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>();
    if normalized.is_empty() {
        return None;
    }
    windows.iter().find_map(|window| {
        let lower = window.process_name.trim().to_ascii_lowercase();
        let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
        normalized
            .iter()
            .any(|candidate| stem == candidate)
            .then_some(window.hwnd)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_name_matching_normalizes_case_and_exe_suffix() {
        let windows = [WindowInfo {
            hwnd: 7,
            pid: 42,
            title: "Browser".into(),
            process_name: "Safari".into(),
        }];
        assert_eq!(
            match_window_by_process_names(&windows, &["safari"]),
            Some(7)
        );
    }
}
