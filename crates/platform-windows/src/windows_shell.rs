#[cfg(any(windows, test))]
use std::collections::HashSet;

const MAX_WINDOWS: usize = 500;
#[cfg(any(windows, test))]
const MAX_PROCESSES: usize = 2_000;
#[cfg(windows)]
const MAX_SCANNED_PROCESSES: usize = 32_768;
#[cfg(windows)]
const MAX_WINDOW_TITLE_UNITS: usize = 512;
#[cfg(windows)]
const MAX_PROCESS_PATH_UNITS: usize = 1_024;
#[cfg(windows)]
const MIN_TRACKED_WINDOW_PX: i32 = 1;
#[cfg(any(windows, test))]
const WS_EX_TOOLWINDOW_MASK: u32 = 0x0000_0080;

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

#[cfg(windows)]
pub fn foreground_is_lock_screen() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};

    // SAFETY: GetForegroundWindow has no preconditions and returns a borrowed
    // window handle owned by the desktop.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return false;
    }
    let mut class_name = [0u16; 64];
    // SAFETY: The buffer is live and its capacity is expressed in UTF-16 code
    // units. GetClassNameW writes at most that many units.
    let length = unsafe { GetClassNameW(hwnd, class_name.as_mut_ptr(), class_name.len() as i32) };
    if length <= 0 {
        return false;
    }
    String::from_utf16_lossy(&class_name[..length as usize])
        .eq_ignore_ascii_case("Windows.UI.Core.CoreWindow")
}

#[cfg(not(windows))]
pub fn foreground_is_lock_screen() -> bool {
    false
}

#[cfg(windows)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct WindowCandidate {
    hwnd: isize,
    pid: u32,
    process_name: String,
    title: String,
}

#[cfg(any(windows, test))]
fn effective_limit(limit: usize, max: usize) -> usize {
    limit.min(max)
}

#[cfg(any(windows, test))]
fn is_system_process(pid: u32) -> bool {
    pid <= 4
}

#[cfg(any(windows, test))]
fn is_safe_termination_target(pid: u32, current_pid: u32) -> bool {
    pid != 0 && !is_system_process(pid) && pid != current_pid
}

#[cfg(any(windows, test))]
fn should_include_window(
    title: &str,
    visible: bool,
    process_name: &str,
    ex_style: u32,
    owner: isize,
) -> bool {
    visible
        && !title.trim().is_empty()
        && ex_style & WS_EX_TOOLWINDOW_MASK == 0
        && !process_name.eq_ignore_ascii_case("pipit.exe")
        && owner == 0
}

#[cfg(any(windows, test))]
fn finalize_processes(mut items: Vec<ProcessInfo>, limit: usize) -> Vec<ProcessInfo> {
    let limit = effective_limit(limit, MAX_PROCESSES);
    if limit == 0 {
        return Vec::new();
    }

    items.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.pid.cmp(&right.pid))
    });

    let mut seen = HashSet::new();
    let mut output = Vec::with_capacity(limit);
    for item in items {
        if item.name.trim().is_empty() || !seen.insert(item.pid) {
            continue;
        }
        output.push(item);
        if output.len() == limit {
            break;
        }
    }
    output
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WorkArea {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[cfg(any(windows, test))]
impl WorkArea {
    fn width(self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    fn height(self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }
}

#[cfg(any(windows, test))]
fn snap_half_left(area: WorkArea) -> WorkArea {
    WorkArea {
        left: area.left,
        top: area.top,
        right: area.left.saturating_add(area.width() / 2),
        bottom: area.bottom,
    }
}

#[cfg(any(windows, test))]
fn snap_half_right(area: WorkArea) -> WorkArea {
    WorkArea {
        left: area.left.saturating_add(area.width() / 2),
        top: area.top,
        right: area.right,
        bottom: area.bottom,
    }
}

#[cfg(any(windows, test))]
fn snap_quarter_top_left(area: WorkArea) -> WorkArea {
    WorkArea {
        left: area.left,
        top: area.top,
        right: area.left.saturating_add(area.width() / 2),
        bottom: area.top.saturating_add(area.height() / 2),
    }
}

#[cfg(any(windows, test))]
fn snap_quarter_top_right(area: WorkArea) -> WorkArea {
    WorkArea {
        left: area.left.saturating_add(area.width() / 2),
        top: area.top,
        right: area.right,
        bottom: area.top.saturating_add(area.height() / 2),
    }
}

#[cfg(any(windows, test))]
fn center_window(area: WorkArea, width: i32, height: i32) -> WorkArea {
    let width = width.max(1).min(area.width().max(1));
    let height = height.max(1).min(area.height().max(1));
    let left = area.left.saturating_add((area.width() - width) / 2);
    let top = area.top.saturating_add((area.height() - height) / 2);
    WorkArea {
        left,
        top,
        right: left.saturating_add(width),
        bottom: top.saturating_add(height),
    }
}

#[cfg(any(windows, test))]
fn clamp_window_to_area(window: WorkArea, area: WorkArea) -> WorkArea {
    let width = window.width().max(1).min(area.width().max(1));
    let height = window.height().max(1).min(area.height().max(1));
    let max_left = area.right.saturating_sub(width);
    let max_top = area.bottom.saturating_sub(height);
    let left = window.left.clamp(area.left, max_left.max(area.left));
    let top = window.top.clamp(area.top, max_top.max(area.top));
    WorkArea {
        left,
        top,
        right: left.saturating_add(width),
        bottom: top.saturating_add(height),
    }
}

#[cfg(windows)]
mod win32 {
    use std::{
        ffi::OsString,
        mem::size_of,
        os::windows::ffi::OsStringExt,
        path::Path,
        ptr::{null, null_mut},
    };

    use windows_sys::Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
            MonitorFromWindow,
        },
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Power::SetSuspendState,
            Shutdown::{
                EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, ExitWindowsEx, LockWorkStation,
                SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_APPLICATION,
                SHTDN_REASON_MINOR_MAINTENANCE,
            },
            Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
            },
        },
        UI::{
            Shell::{
                SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW,
                ShellExecuteW,
            },
            WindowsAndMessaging::{
                EnumWindows, GW_OWNER, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindow,
                GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
                HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
                SW_RESTORE, SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNORMAL, SWP_NOACTIVATE,
                SWP_NOMOVE, SWP_NOSENDCHANGING, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow,
                SetWindowPos, ShowWindow,
            },
        },
    };

    use super::{
        MAX_PROCESS_PATH_UNITS, MAX_PROCESSES, MAX_SCANNED_PROCESSES, MAX_WINDOW_TITLE_UNITS,
        MAX_WINDOWS, MIN_TRACKED_WINDOW_PX, ProcessInfo, WindowCandidate, WindowInfo, WorkArea,
        center_window, clamp_window_to_area, effective_limit, finalize_processes,
        is_safe_termination_target, should_include_window, snap_half_left, snap_half_right,
        snap_quarter_top_left, snap_quarter_top_right,
    };

    pub fn foreground_window() -> isize {
        // SAFETY: GetForegroundWindow has no preconditions and only reads the
        // current foreground window handle for the calling thread's desktop.
        unsafe { GetForegroundWindow() as isize }
    }

    pub fn list_windows(limit: usize) -> Vec<WindowInfo> {
        let limit = effective_limit(limit, MAX_WINDOWS);
        if limit == 0 {
            return Vec::new();
        }

        let current_pid = current_process_id();
        let mut candidates: Vec<WindowCandidate> = Vec::new();
        // SAFETY: The callback pointer is valid for the duration of the call.
        // The lparam points to a live vector whose type matches the callback's
        // cast, and EnumWindows only invokes it synchronously.
        unsafe {
            EnumWindows(
                Some(enum_window_callback),
                &mut candidates as *mut _ as LPARAM,
            );
        }

        let mut output: Vec<WindowInfo> = candidates
            .into_iter()
            .filter_map(|candidate| {
                if candidate.pid == current_pid || candidate.pid == 0 {
                    None
                } else {
                    Some(WindowInfo {
                        hwnd: candidate.hwnd,
                        title: candidate.title,
                        process_name: candidate.process_name,
                        pid: candidate.pid,
                    })
                }
            })
            .collect();

        output.sort_by(|left, right| {
            left.process_name
                .to_lowercase()
                .cmp(&right.process_name.to_lowercase())
                .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
                .then_with(|| left.pid.cmp(&right.pid))
                .then_with(|| left.hwnd.cmp(&right.hwnd))
        });
        output.truncate(limit);
        output
    }

    unsafe extern "system" fn enum_window_callback(hwnd: HWND, lparam: LPARAM) -> i32 {
        // SAFETY: `list_windows` passes a pointer to a live Vec<WindowCandidate>
        // as lparam and keeps it alive and exclusively borrowed for the entire
        // EnumWindows call. The callback is invoked synchronously on this thread.
        let candidates = unsafe { &mut *(lparam as *mut Vec<WindowCandidate>) };

        let handle = hwnd as isize;
        if handle == 0 {
            return 1;
        }

        // SAFETY: The handle came from EnumWindows and is valid for the duration
        // of the callback. All of these APIs accept the HWND by value.
        let visible = unsafe { IsWindowVisible(hwnd) != 0 };
        if !visible {
            return 1;
        }

        let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 };
        let owner = unsafe { GetWindow(hwnd, GW_OWNER) as isize };
        let title_length = unsafe { GetWindowTextLengthW(hwnd) };
        if title_length <= 0 {
            return 1;
        }

        let title = read_window_title(hwnd, title_length as usize);
        if title.is_empty() {
            return 1;
        }

        let Some(pid) = window_process_id(hwnd) else {
            return 1;
        };
        let Some(process_name) = process_image_name(pid) else {
            return 1;
        };
        if !should_include_window(&title, visible, &process_name, ex_style, owner) {
            return 1;
        }

        candidates.push(WindowCandidate {
            hwnd: handle,
            pid,
            process_name,
            title,
        });
        1
    }

    fn read_window_title(hwnd: HWND, reported_length: usize) -> String {
        let capacity = reported_length
            .saturating_add(1)
            .min(MAX_WINDOW_TITLE_UNITS);
        let mut buffer = vec![0u16; capacity];
        // SAFETY: `buffer` has `capacity` writable UTF-16 units, and the count
        // is bounded by the buffer length. GetWindowTextW NUL-terminates when it
        // succeeds and returns the copied character count.
        let length = unsafe {
            GetWindowTextW(
                hwnd,
                buffer.as_mut_ptr(),
                i32::try_from(capacity).unwrap_or(i32::MAX),
            )
        };
        if length <= 0 {
            return String::new();
        }
        let length = (length as usize).min(buffer.len());
        String::from_utf16_lossy(&buffer[..length])
            .trim()
            .to_owned()
    }

    fn window_process_id(hwnd: HWND) -> Option<u32> {
        let mut pid = 0u32;
        // SAFETY: The handle is a live HWND from EnumWindows, and `pid` is a
        // writable u32 for the duration of the call.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        (pid != 0).then_some(pid)
    }

    fn process_image_name(pid: u32) -> Option<String> {
        // SAFETY: OpenProcess is called with a bounded access mask and a
        // caller-provided PID; it returns an owned handle or null.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return None;
        }
        let _guard = HandleGuard(process);

        let mut buffer = vec![0u16; MAX_PROCESS_PATH_UNITS];
        let mut size = u32::try_from(buffer.len()).ok()?;
        // SAFETY: `process` is a valid process handle with query rights, the
        // buffer is writable for `size` UTF-16 units, and `size` points to a
        // live length value.
        let ok = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) };
        if ok == 0 || size == 0 {
            return None;
        }
        let full_path = String::from_utf16_lossy(&buffer[..size as usize]);
        Path::new(&full_path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
    }

    fn current_process_id() -> u32 {
        // SAFETY: GetCurrentProcessId has no preconditions.
        unsafe { GetCurrentProcessId() }
    }

    struct HandleGuard(windows_sys::Win32::Foundation::HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            // SAFETY: The guard owns a non-null handle returned by OpenProcess
            // and closes it exactly once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    fn valid_window(hwnd: isize) -> Option<HWND> {
        if hwnd == 0 {
            return None;
        }
        let handle = hwnd as HWND;
        // SAFETY: IsWindow accepts a handle value and reports validity without
        // dereferencing caller memory.
        (unsafe { IsWindow(handle) } != 0).then_some(handle)
    }

    pub fn focus_window(hwnd: isize) -> Result<(), String> {
        let handle = valid_window(hwnd).ok_or_else(|| "window handle is not valid".to_owned())?;
        // SAFETY: The HWND was validated with IsWindow above. ShowWindow and
        // SetForegroundWindow accept it by value and report failure via BOOL.
        unsafe {
            if IsIconic(handle) != 0 {
                ShowWindow(handle, SW_RESTORE);
            } else {
                ShowWindow(handle, SW_SHOWNORMAL);
            }
            if SetForegroundWindow(handle) == 0 {
                return Err(
                    "Windows refused to bring the target window to the foreground".to_owned(),
                );
            }
        }
        Ok(())
    }

    pub fn maximize_window(hwnd: isize) -> Result<(), String> {
        let handle = valid_window(hwnd).ok_or_else(|| "window handle is not valid".to_owned())?;
        // SAFETY: The handle was validated with IsWindow. The operation accepts
        // the HWND by value and does not retain caller memory.
        unsafe {
            ShowWindow(handle, SW_SHOWMAXIMIZED);
        }
        Ok(())
    }

    pub fn minimize_window(hwnd: isize) -> Result<(), String> {
        let handle = valid_window(hwnd).ok_or_else(|| "window handle is not valid".to_owned())?;
        // SAFETY: The handle was validated with IsWindow.
        unsafe {
            ShowWindow(handle, SW_SHOWMINNOACTIVE);
        }
        Ok(())
    }

    pub fn restore_window(hwnd: isize) -> Result<(), String> {
        let handle = valid_window(hwnd).ok_or_else(|| "window handle is not valid".to_owned())?;
        // SAFETY: The handle was validated with IsWindow.
        unsafe {
            ShowWindow(handle, SW_RESTORE);
        }
        Ok(())
    }

    pub fn set_window_topmost(hwnd: isize, topmost: bool) -> Result<(), String> {
        let handle = valid_window(hwnd).ok_or_else(|| "window handle is not valid".to_owned())?;
        let insert_after = if topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        // SAFETY: The handle was validated with IsWindow. SetWindowPos only
        // changes the z-order; geometry and activation are explicitly left
        // untouched via flags, and no caller memory is retained.
        let ok = unsafe {
            SetWindowPos(
                handle,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
            )
        };
        if ok == 0 {
            return Err("SetWindowPos failed".to_owned());
        }
        Ok(())
    }

    pub fn snap_window_left(hwnd: isize) -> Result<(), String> {
        place_window(hwnd, |area, _window| Ok(snap_half_left(area)))
    }

    pub fn snap_window_right(hwnd: isize) -> Result<(), String> {
        place_window(hwnd, |area, _window| Ok(snap_half_right(area)))
    }

    pub fn snap_window_top_left(hwnd: isize) -> Result<(), String> {
        place_window(hwnd, |area, _window| Ok(snap_quarter_top_left(area)))
    }

    pub fn snap_window_top_right(hwnd: isize) -> Result<(), String> {
        place_window(hwnd, |area, _window| Ok(snap_quarter_top_right(area)))
    }

    pub fn cursor_monitor_bounds() -> Option<(i32, i32, i32, i32)> {
        cursor_work_area().map(|area| (area.left, area.top, area.right, area.bottom))
    }

    /// Work area (taskbar excluded) of the monitor hosting `hwnd`.
    pub fn window_monitor_bounds(hwnd: isize) -> Option<(i32, i32, i32, i32)> {
        let handle = valid_window(hwnd)?;
        monitor_work_area(handle).map(|area| (area.left, area.top, area.right, area.bottom))
    }

    pub fn window_exists(hwnd: isize) -> bool {
        valid_window(hwnd).is_some()
    }

    pub fn is_foreground_window(hwnd: isize) -> bool {
        let Some(handle) = valid_window(hwnd) else {
            return false;
        };
        // SAFETY: GetForegroundWindow has no preconditions and only reads the
        // current foreground window handle for the calling desktop.
        unsafe { GetForegroundWindow() == handle }
    }

    pub fn center_window_on_monitor(hwnd: isize) -> Result<(), String> {
        place_window(hwnd, |area, window| {
            Ok(center_window(area, window.width(), window.height()))
        })
    }

    fn monitor_work_area(hwnd: HWND) -> Option<WorkArea> {
        // SAFETY: MonitorFromWindow and GetMonitorInfoW accept the HWND by
        // value. `MONITORINFO` is initialized with the required cbSize and is
        // writable for the duration of the call.
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if monitor.is_null() {
                return None;
            }
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            Some(rect_to_work_area(info.rcWork))
        }
    }

    pub fn cursor_work_area() -> Option<WorkArea> {
        let mut point = POINT::default();
        // SAFETY: `point` is writable for the duration of the call.
        if unsafe { GetCursorPos(&raw mut point) } == 0 {
            return None;
        }
        // SAFETY: MonitorFromPoint receives a scalar point and a documented
        // nearest-monitor fallback flag.
        let monitor = unsafe {
            MonitorFromPoint(
                POINT {
                    x: point.x,
                    y: point.y,
                },
                MONITOR_DEFAULTTONEAREST,
            )
        };
        if monitor.is_null() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `monitor` was returned by MonitorFromPoint and `info` is
        // initialized with the required size and writable.
        if unsafe { GetMonitorInfoW(monitor, &raw mut info) } == 0 {
            return None;
        }
        Some(rect_to_work_area(info.rcWork))
    }

    fn rect_to_work_area(rect: RECT) -> WorkArea {
        WorkArea {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }

    fn window_rect(hwnd: HWND) -> Option<WorkArea> {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
        let mut rect = RECT::default();
        // SAFETY: `rect` is writable and the HWND is valid for this call.
        let ok = unsafe { GetWindowRect(hwnd, &mut rect) };
        (ok != 0).then(|| rect_to_work_area(rect))
    }

    fn place_window(
        hwnd: isize,
        layout: impl FnOnce(WorkArea, WorkArea) -> Result<WorkArea, String>,
    ) -> Result<(), String> {
        let handle = valid_window(hwnd).ok_or_else(|| "window handle is not valid".to_owned())?;
        // A minimized or maximized window is restored before geometry changes so
        // the requested bounds apply to normal window state.
        // SAFETY: The HWND is valid; IsIconic and IsZoomed accept it by value.
        unsafe {
            if IsIconic(handle) != 0 || IsZoomed(handle) != 0 {
                ShowWindow(handle, SW_RESTORE);
            }
        }
        let area = monitor_work_area(handle)
            .ok_or_else(|| "unable to read monitor work area".to_owned())?;
        let current =
            window_rect(handle).ok_or_else(|| "unable to read window bounds".to_owned())?;
        let target = clamp_window_to_area(layout(area, current)?, area);
        let width = target.width().max(MIN_TRACKED_WINDOW_PX);
        let height = target.height().max(MIN_TRACKED_WINDOW_PX);

        // SAFETY: The HWND was validated and the target rectangle is finite
        // i32 geometry derived from the monitor work area. No z-order change or
        // activation is requested.
        let ok = unsafe {
            SetWindowPos(
                handle,
                null_mut(),
                target.left,
                target.top,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
            )
        };
        if ok == 0 {
            return Err("SetWindowPos failed".to_owned());
        }
        Ok(())
    }

    pub fn list_processes(limit: usize) -> Vec<ProcessInfo> {
        let limit = effective_limit(limit, MAX_PROCESSES);
        if limit == 0 {
            return Vec::new();
        }

        // SAFETY: Toolhelp snapshot creation takes flags and a PID by value;
        // INVALID_HANDLE_VALUE is checked before use.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot.is_null() || snapshot == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let _guard = HandleGuard(snapshot);

        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        // SAFETY: `entry` is a live, correctly sized PROCESSENTRY32W buffer.
        let mut has_entry = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
        let mut items = Vec::new();
        let mut scanned = 0usize;

        while has_entry && scanned < MAX_SCANNED_PROCESSES {
            scanned += 1;
            let length = entry
                .szExeFile
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = OsString::from_wide(&entry.szExeFile[..length])
                .to_string_lossy()
                .trim()
                .to_owned();
            if !name.is_empty() && entry.th32ProcessID != 0 {
                items.push(ProcessInfo {
                    pid: entry.th32ProcessID,
                    name,
                });
            }
            // SAFETY: The snapshot remains owned by `_guard`, and `entry`
            // remains a live writable buffer.
            has_entry = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }

        finalize_processes(items, limit)
    }

    pub fn terminate_process(pid: u32) -> Result<(), String> {
        let current_pid = current_process_id();
        if !is_safe_termination_target(pid, current_pid) {
            return Err("refusing to terminate the current, system, or invalid process".to_owned());
        }

        // SAFETY: The PID passed the current/system guard. OpenProcess receives
        // scalar values only and returns an owned handle or null.
        let process = unsafe {
            OpenProcess(
                PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if process.is_null() {
            return Err("OpenProcess failed".to_owned());
        }
        let _guard = HandleGuard(process);

        // SAFETY: `process` is a live handle with PROCESS_TERMINATE access and
        // the caller supplied the PID. TerminateProcess does not dereference
        // Rust memory.
        let ok = unsafe { TerminateProcess(process, 1) };
        if ok == 0 {
            return Err("TerminateProcess failed".to_owned());
        }
        Ok(())
    }

    pub fn lock_workstation() -> Result<(), String> {
        // SAFETY: LockWorkStation takes no arguments and reports failure with a
        // zero BOOL; it does not access caller memory.
        if unsafe { LockWorkStation() } == 0 {
            return Err("LockWorkStation failed".to_owned());
        }
        Ok(())
    }

    pub fn open_recycle_bin() -> Result<(), String> {
        const EXPLORER: &str = "explorer.exe";
        const TARGET: &str = "shell:RecycleBinFolder";
        let explorer = wide_null(EXPLORER);
        let target = wide_null(TARGET);
        let operation = wide_null("open");
        // SAFETY: The three UTF-16 buffers are live and NUL-terminated for the
        // duration of the call. The operation is literal "open", the parameters
        // are separate and not interpreted as a shell command string, and the
        // owner window is null.
        let result = unsafe {
            ShellExecuteW(
                null_mut(),
                operation.as_ptr(),
                explorer.as_ptr(),
                target.as_ptr(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        if result as usize <= 32 {
            Err("ShellExecuteW failed to open the recycling bin".to_owned())
        } else {
            Ok(())
        }
    }

    pub fn empty_recycle_bin() -> Result<(), String> {
        // SAFETY: Both optional pointer parameters are null, which asks Windows
        // to empty every drive's recycle bin for the current user. The flags
        // suppress Windows' own dialogs because Pipit already asked the user.
        let result = unsafe {
            SHEmptyRecycleBinW(
                null_mut(),
                null(),
                SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
            )
        };
        if result < 0 {
            Err(format!(
                "SHEmptyRecycleBinW failed with HRESULT 0x{:08X}",
                result as u32
            ))
        } else {
            Ok(())
        }
    }

    pub fn sleep_system() -> Result<(), String> {
        // SAFETY: SetSuspendState takes three scalar BOOLEAN values and does
        // not access caller memory. Passing zero for hibernate selects sleep.
        if unsafe { SetSuspendState(0, 0, 0) } == 0 {
            Err("SetSuspendState failed".to_owned())
        } else {
            Ok(())
        }
    }

    pub fn restart_system() -> Result<(), String> {
        enable_shutdown_privilege()?;
        exit_windows(EWX_REBOOT, "restart")
    }

    pub fn power_off_system() -> Result<(), String> {
        enable_shutdown_privilege()?;
        exit_windows(EWX_POWEROFF, "power off")
    }

    pub fn log_off_user() -> Result<(), String> {
        exit_windows(EWX_LOGOFF, "log off")
    }

    fn exit_windows(flags: u32, operation: &str) -> Result<(), String> {
        // SAFETY: ExitWindowsEx takes scalar flags and a reason code and does
        // not access caller memory. Pipit asks for confirmation before calling.
        let ok = unsafe {
            ExitWindowsEx(
                flags,
                SHTDN_REASON_MAJOR_APPLICATION
                    | SHTDN_REASON_MINOR_MAINTENANCE
                    | SHTDN_REASON_FLAG_PLANNED,
            )
        };
        if ok == 0 {
            Err(format!("ExitWindowsEx failed to {operation}"))
        } else {
            Ok(())
        }
    }

    fn enable_shutdown_privilege() -> Result<(), String> {
        use windows_sys::Win32::{
            Security::{
                AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
                SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
            },
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        };

        let mut token = std::ptr::null_mut();
        // SAFETY: The current pseudo-handle is valid and `token` is writable.
        if unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                &raw mut token,
            )
        } == 0
        {
            return Err("unable to open the current process token".to_owned());
        }
        let _guard = HandleGuard(token);

        let privilege_name = wide_null("SeShutdownPrivilege");
        let mut luid = windows_sys::Win32::Foundation::LUID::default();
        // SAFETY: `privilege_name` is NUL-terminated and `luid` is writable.
        let lookup = unsafe {
            LookupPrivilegeValueW(std::ptr::null(), privilege_name.as_ptr(), &raw mut luid)
        };
        if lookup == 0 {
            return Err("unable to look up SeShutdownPrivilege".to_owned());
        }

        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        // SAFETY: `token` is valid and `privileges` is live for this call.
        let adjusted = unsafe {
            AdjustTokenPrivileges(
                token,
                0,
                &raw const privileges,
                std::mem::size_of::<TOKEN_PRIVILEGES>() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if adjusted == 0 {
            return Err("unable to enable SeShutdownPrivilege".to_owned());
        }
        // AdjustTokenPrivileges reports partial success through ERROR_NOT_ALL_ASSIGNED.
        if unsafe { windows_sys::Win32::Foundation::GetLastError() }
            == windows_sys::Win32::Foundation::ERROR_NOT_ALL_ASSIGNED
        {
            return Err("SeShutdownPrivilege is not assigned to this user".to_owned());
        }
        Ok(())
    }

    fn wide_null(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

#[cfg(not(windows))]
mod win32 {
    use super::{ProcessInfo, WindowInfo};

    pub fn foreground_window() -> isize {
        0
    }

    pub fn list_windows(_limit: usize) -> Vec<WindowInfo> {
        Vec::new()
    }

    pub fn focus_window(_hwnd: isize) -> Result<(), String> {
        Err("window operations are only available on Windows".to_owned())
    }

    pub fn maximize_window(_hwnd: isize) -> Result<(), String> {
        Err("window operations are only available on Windows".to_owned())
    }

    pub fn minimize_window(_hwnd: isize) -> Result<(), String> {
        Err("window operations are only available on Windows".to_owned())
    }

    pub fn restore_window(_hwnd: isize) -> Result<(), String> {
        Err("window operations are only available on Windows".to_owned())
    }

    pub fn set_window_topmost(_hwnd: isize, _topmost: bool) -> Result<(), String> {
        Err("window operations are only available on Windows".to_owned())
    }

    pub fn snap_window_left(_hwnd: isize) -> Result<(), String> {
        Err("window operations are only available on Windows".to_owned())
    }

    pub fn snap_window_right(_hwnd: isize) -> Result<(), String> {
        Err("window operations are only available on Windows".to_owned())
    }

    pub fn snap_window_top_left(_hwnd: isize) -> Result<(), String> {
        Err("window operations are only available on Windows".to_owned())
    }

    pub fn snap_window_top_right(_hwnd: isize) -> Result<(), String> {
        Err("window operations are only available on Windows".to_owned())
    }

    pub fn center_window_on_monitor(_hwnd: isize) -> Result<(), String> {
        Err("window operations are only available on Windows".to_owned())
    }

    pub fn list_processes(_limit: usize) -> Vec<ProcessInfo> {
        Vec::new()
    }

    pub fn terminate_process(_pid: u32) -> Result<(), String> {
        Err("process operations are only available on Windows".to_owned())
    }

    pub fn lock_workstation() -> Result<(), String> {
        Err("lock workstation is only available on Windows".to_owned())
    }

    pub fn open_recycle_bin() -> Result<(), String> {
        Err("open recycling bin is only available on Windows".to_owned())
    }

    pub fn empty_recycle_bin() -> Result<(), String> {
        Err("empty recycling bin is only available on Windows".to_owned())
    }

    pub fn sleep_system() -> Result<(), String> {
        Err("sleep is only available on Windows".to_owned())
    }

    pub fn restart_system() -> Result<(), String> {
        Err("restart is only available on Windows".to_owned())
    }

    pub fn power_off_system() -> Result<(), String> {
        Err("power off is only available on Windows".to_owned())
    }

    pub fn log_off_user() -> Result<(), String> {
        Err("log off is only available on Windows".to_owned())
    }

    pub fn cursor_monitor_bounds() -> Option<(i32, i32, i32, i32)> {
        None
    }

    pub fn window_monitor_bounds(_hwnd: isize) -> Option<(i32, i32, i32, i32)> {
        None
    }

    pub fn window_exists(_hwnd: isize) -> bool {
        false
    }

    pub fn is_foreground_window(_hwnd: isize) -> bool {
        false
    }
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

pub use win32::{
    center_window_on_monitor, cursor_monitor_bounds, empty_recycle_bin, focus_window,
    foreground_window, is_foreground_window, list_processes, list_windows, lock_workstation,
    log_off_user, maximize_window, minimize_window, open_recycle_bin, power_off_system,
    restart_system, restore_window, set_window_topmost, sleep_system, snap_window_left,
    snap_window_right, snap_window_top_left, snap_window_top_right, terminate_process,
    window_exists, window_monitor_bounds,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_window_topmost_rejects_invalid_handle() {
        assert!(set_window_topmost(0, true).is_err());
        assert!(set_window_topmost(0, false).is_err());
    }

    #[test]
    fn match_window_by_process_names_matches_case_and_exe_suffix() {
        let windows = vec![
            WindowInfo {
                hwnd: 101,
                title: "微信".into(),
                process_name: "Weixin.exe".into(),
                pid: 1234,
            },
            WindowInfo {
                hwnd: 202,
                title: "QQ".into(),
                process_name: "QQ.exe".into(),
                pid: 5678,
            },
        ];
        assert_eq!(
            match_window_by_process_names(&windows, &["wechat", "weixin"]),
            Some(101)
        );
        assert_eq!(
            match_window_by_process_names(&windows, &["qq.exe"]),
            Some(202)
        );
        assert_eq!(match_window_by_process_names(&windows, &["notepad"]), None);
    }

    #[test]
    fn window_filter_accepts_visible_titled_owned_by_other_process() {
        assert!(should_include_window(
            "Calculator",
            true,
            "calculator.exe",
            0,
            0
        ));
        assert!(!should_include_window(
            "Calculator",
            false,
            "calculator.exe",
            0,
            0
        ));
        assert!(!should_include_window("   ", true, "calculator.exe", 0, 0));
        assert!(!should_include_window(
            "Calculator",
            true,
            "pipit.exe",
            0,
            0
        ));
        assert!(!should_include_window(
            "Tool",
            true,
            "tool.exe",
            WS_EX_TOOLWINDOW_MASK,
            0
        ));
        assert!(!should_include_window("Owned", true, "app.exe", 0, 123));
    }

    #[test]
    fn process_finalization_sorts_deduplicates_and_caps() {
        let items = vec![
            ProcessInfo {
                pid: 9,
                name: "zeta.exe".into(),
            },
            ProcessInfo {
                pid: 1,
                name: "Alpha.exe".into(),
            },
            ProcessInfo {
                pid: 4,
                name: "alpha.exe".into(),
            },
            ProcessInfo {
                pid: 9,
                name: "zeta-dup.exe".into(),
            },
            ProcessInfo {
                pid: 0,
                name: "".into(),
            },
        ];
        let result = finalize_processes(items, 10);
        assert_eq!(result.len(), 3);
        assert_eq!(result[0].pid, 1);
        assert_eq!(result[1].pid, 4);
        assert_eq!(result[2].pid, 9);
    }

    #[test]
    fn layout_snaps_left_and_right_in_work_area() {
        let area = WorkArea {
            left: 100,
            top: 200,
            right: 1300,
            bottom: 1000,
        };
        assert_eq!(
            snap_half_left(area),
            WorkArea {
                left: 100,
                top: 200,
                right: 700,
                bottom: 1000
            }
        );
        assert_eq!(
            snap_half_right(area),
            WorkArea {
                left: 700,
                top: 200,
                right: 1300,
                bottom: 1000
            }
        );
    }

    #[test]
    fn layout_snaps_quarters() {
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(
            snap_quarter_top_left(area),
            WorkArea {
                left: 0,
                top: 0,
                right: 960,
                bottom: 540
            }
        );
        assert_eq!(
            snap_quarter_top_right(area),
            WorkArea {
                left: 960,
                top: 0,
                right: 1920,
                bottom: 540
            }
        );
    }

    #[test]
    fn centering_uses_requested_size_and_work_area() {
        let area = WorkArea {
            left: -1600,
            top: 0,
            right: 0,
            bottom: 900,
        };
        let result = center_window(area, 800, 600);
        assert_eq!(
            result,
            WorkArea {
                left: -1200,
                top: 150,
                right: -400,
                bottom: 750
            }
        );
    }

    #[test]
    fn clamp_keeps_windows_on_work_area() {
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 800,
        };
        let oversized = WorkArea {
            left: -50,
            top: -20,
            right: 1500,
            bottom: 1000,
        };
        assert_eq!(clamp_window_to_area(oversized, area), area);
    }

    #[test]
    fn termination_guard_rejects_system_and_current_process() {
        assert!(!is_safe_termination_target(0, 123));
        assert!(!is_safe_termination_target(4, 123));
        assert!(!is_safe_termination_target(123, 123));
        assert!(is_safe_termination_target(5, 123));
        assert!(is_safe_termination_target(9999, 123));
    }

    #[test]
    fn limits_are_bounded() {
        assert_eq!(effective_limit(usize::MAX, MAX_WINDOWS), MAX_WINDOWS);
        assert_eq!(effective_limit(usize::MAX, MAX_PROCESSES), MAX_PROCESSES);
        assert_eq!(effective_limit(0, MAX_WINDOWS), 0);
    }
}
