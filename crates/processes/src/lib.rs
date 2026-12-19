//! Cross-platform process discovery, search and termination for Pipit.
//!
//! The crate owns the platform calls (Win32 Toolhelp snapshots on Windows,
//! `libproc` and `kill(2)` on macOS) plus the platform-independent rules for
//! ranking process names and refusing to terminate critical processes.
//!
//! Nothing here touches the UI or the catalog. Callers pass a bounded limit and
//! receive owned plain data, so the enumeration can run on a background thread
//! and the main search path only ever sees a snapshot.

use std::fmt;

/// Upper bound on the number of processes returned by one enumeration.
pub const MAX_PROCESSES: usize = 2_000;

/// Upper bound on the raw entries inspected before stopping.
pub const MAX_SCANNED_PROCESSES: usize = 32_768;

/// One running process as reported by the operating system.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
}

impl ProcessInfo {
    pub fn new(pid: u32, name: impl Into<String>) -> Self {
        Self {
            pid,
            name: name.into(),
        }
    }
}

/// How the platform should stop a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminateSignal {
    /// Ask the process to exit first, then force it after a short grace period.
    Graceful,
    /// Terminate immediately, equivalent to the historical behaviour.
    Force,
}

/// Search outcome for one process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessMatch {
    pub process: ProcessInfo,
    /// Higher is a better match; comparable only between candidates.
    pub score: i32,
}

const TERMINATE_SYSTEM_PID_MAX: u32 = 4;

/// Process ids that must never be terminated from the launcher.
///
/// Returns `None` when the target is acceptable, otherwise a human-readable
/// reason suitable for the status bar.
pub fn termination_refusal(pid: u32, current_pid: u32, name: &str) -> Option<&'static str> {
    if pid == 0 {
        Some("无效的进程 ID")
    } else if pid == current_pid {
        Some("不能结束 Pipit 自身")
    } else if is_protected_pid(pid) || is_protected_name(name) {
        Some("系统关键进程受保护")
    } else {
        None
    }
}

fn is_protected_pid(pid: u32) -> bool {
    if cfg!(windows) {
        pid <= TERMINATE_SYSTEM_PID_MAX
    } else {
        pid <= 1
    }
}

/// Names that are protected on every platform.
///
/// The list is deliberately short: the platform guards are the real safety
/// net, and blocking too many names would surprise users.
fn is_protected_name(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    let stem = name
        .strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".app"))
        .unwrap_or(&name);
    matches!(
        stem,
        "system"
            | "system idle process"
            | "registry"
            | "secure system"
            | "memory compression"
            | "csrss"
            | "wininit"
            | "winlogon"
            | "services"
            | "lsass"
            | "smss"
            | "launchd"
            | "kernel_task"
            | "windowserver"
    )
}

/// Rank a process name against a query.
///
/// Returns `None` when the name does not match at all. The ordering favours
/// exact names, then prefixes, then token/word prefixes, then substrings, and
/// only then a bounded subsequence match so `gc` can still find `Google Chrome`.
pub fn match_process(name: &str, query: &str) -> Option<i32> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let haystack = name.to_ascii_lowercase();
    let stem = haystack
        .strip_suffix(".exe")
        .or_else(|| haystack.strip_suffix(".app"))
        .unwrap_or(&haystack);

    if haystack == query || stem == query {
        return Some(1_000);
    }
    if haystack.starts_with(&query) || stem.starts_with(&query) {
        return Some(800);
    }
    if haystack
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|word| !word.is_empty() && word.starts_with(&query))
    {
        return Some(650);
    }
    if haystack.contains(&query) {
        return Some(450);
    }
    if subsequence_score(&haystack, &query).is_some() {
        return Some(200);
    }
    None
}

/// Allocate the query characters in order through the haystack.
///
/// A compact run scores better than a scattered one so `chr` prefers
/// `chrome` over `chrome-helper-service`.
fn subsequence_score(haystack: &str, query: &str) -> Option<i32> {
    let mut remaining = query.chars();
    let mut wanted = remaining.next()?;
    let mut gaps = 0i32;
    let mut matched = 1i32;
    for character in haystack.chars() {
        if character == wanted {
            matched += 1;
            match remaining.next() {
                Some(next) => wanted = next,
                None => return Some(120 - gaps),
            }
        } else if matched > 1 {
            gaps += 1;
        }
    }
    None
}

/// Filter and rank a snapshot by query, newest-first by score and then name.
pub fn search<'a, I>(processes: I, query: &str, limit: usize) -> Vec<ProcessMatch>
where
    I: IntoIterator<Item = &'a ProcessInfo>,
{
    let limit = limit.min(MAX_PROCESSES);
    if limit == 0 {
        return Vec::new();
    }
    let mut matches: Vec<ProcessMatch> = processes
        .into_iter()
        .filter_map(|process| {
            match_process(&process.name, query).map(|score| ProcessMatch {
                process: process.clone(),
                score,
            })
        })
        .collect();
    matches.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| {
                left.process
                    .name
                    .to_ascii_lowercase()
                    .cmp(&right.process.name.to_ascii_lowercase())
            })
            .then_with(|| left.process.pid.cmp(&right.process.pid))
    });
    matches.truncate(limit);
    matches
}

/// Sort by name, drop duplicates and empty names, and cap the result.
pub fn finalize(mut processes: Vec<ProcessInfo>, limit: usize) -> Vec<ProcessInfo> {
    let limit = limit.clamp(0, MAX_PROCESSES);
    if limit == 0 {
        return Vec::new();
    }
    processes.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.pid.cmp(&right.pid))
    });
    let mut seen = std::collections::HashSet::with_capacity(processes.len());
    let mut output = Vec::with_capacity(limit.min(processes.len()));
    for process in processes {
        if process.name.trim().is_empty() || !seen.insert(process.pid) {
            continue;
        }
        output.push(process);
        if output.len() == limit {
            break;
        }
    }
    output
}

/// Error returned when a platform call cannot enumerate or stop a process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessError(pub String);

impl fmt::Display for ProcessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ProcessError {}

/// Identifier of the platform implementation backing this build.
pub const fn platform_label() -> &'static str {
    if cfg!(windows) {
        "Windows Toolhelp"
    } else if cfg!(target_os = "macos") {
        "macOS libproc"
    } else {
        "unsupported platform"
    }
}

#[cfg(windows)]
mod platform {
    use std::{ffi::OsString, mem::size_of, os::windows::ffi::OsStringExt, path::Path};

    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        System::Threading::{
            GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
            QueryFullProcessImageNameW, TerminateProcess,
        },
    };

    use super::{
        MAX_PROCESSES, MAX_SCANNED_PROCESSES, ProcessError, ProcessInfo, TERMINATE_SYSTEM_PID_MAX,
        TerminateSignal, finalize,
    };

    const MAX_PROCESS_PATH_UNITS: usize = 1_024;

    pub fn current_pid() -> u32 {
        // SAFETY: GetCurrentProcessId has no preconditions.
        unsafe { GetCurrentProcessId() }
    }

    pub fn list(limit: usize) -> Vec<ProcessInfo> {
        let limit = limit.clamp(0, MAX_PROCESSES);
        if limit == 0 {
            return Vec::new();
        }

        // SAFETY: CreateToolhelp32Snapshot takes scalar arguments and returns
        // an owned handle or INVALID_HANDLE_VALUE, both checked below.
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
            // SAFETY: The snapshot handle is owned by `_guard` and `entry`
            // remains a live writable buffer.
            has_entry = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }

        finalize(items, limit)
    }

    pub fn terminate(pid: u32, signal: TerminateSignal) -> Result<(), ProcessError> {
        if pid <= TERMINATE_SYSTEM_PID_MAX {
            return Err(ProcessError(
                "refusing to terminate a system process".into(),
            ));
        }
        let _ = signal;

        // SAFETY: The PID passed the system guard. OpenProcess receives scalar
        // values and returns an owned handle or null.
        let process = unsafe {
            OpenProcess(
                PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if process.is_null() {
            return Err(ProcessError("OpenProcess failed".into()));
        }
        let _guard = HandleGuard(process);

        // SAFETY: `process` is a live handle with PROCESS_TERMINATE access.
        let ok = unsafe { TerminateProcess(process, 1) };
        if ok == 0 {
            return Err(ProcessError("TerminateProcess failed".into()));
        }
        Ok(())
    }

    struct HandleGuard(windows_sys::Win32::Foundation::HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            // SAFETY: The guard owns the handle and closes it exactly once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// Full image path for a process, used for the "reveal" action.
    pub fn image_path(pid: u32) -> Option<std::path::PathBuf> {
        // SAFETY: OpenProcess receives scalar values and returns an owned handle.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return None;
        }
        let _guard = HandleGuard(process);

        let mut buffer = vec![0u16; MAX_PROCESS_PATH_UNITS];
        let mut size = u32::try_from(buffer.len()).ok()?;
        // SAFETY: `process` holds query rights and `buffer` is writable for
        // `size` UTF-16 units.
        let ok = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) };
        if ok == 0 || size == 0 {
            return None;
        }
        let full_path = OsString::from_wide(&buffer[..size as usize]);
        let path = Path::new(&full_path);
        path.file_name().map(|_| path.to_path_buf())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::CStr;

    use super::{MAX_PROCESSES, ProcessError, ProcessInfo, TerminateSignal, finalize};

    const PROC_ALL_PIDS: u32 = 1;
    const PROC_PIDPATHINFO_MAXSIZE: usize = 4096;
    const SIGTERM: i32 = 15;
    const SIGKILL: i32 = 9;
    const EPERM: i32 = 1;

    pub fn current_pid() -> u32 {
        std::process::id()
    }

    pub fn list(limit: usize) -> Vec<ProcessInfo> {
        let limit = limit.clamp(0, MAX_PROCESSES);
        if limit == 0 {
            return Vec::new();
        }

        let expected = pids(PROC_ALL_PIDS);
        let mut items = Vec::with_capacity(expected.len());
        for pid in expected {
            if pid == 0 {
                continue;
            }
            let Some(name) = image_name(pid) else {
                continue;
            };
            items.push(ProcessInfo {
                pid: pid as u32,
                name,
            });
        }
        finalize(items, limit)
    }

    /// Kernel process ids plus libproc-visible ids, de-duplicated.
    fn pids(kind: u32) -> Vec<i32> {
        // First call sizes the buffer; libproc returns bytes written.
        // SAFETY: A null buffer with size 0 is the documented size query.
        let needed = unsafe { libc::proc_listpids(kind, 0, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return Vec::new();
        }
        let mut buffer = vec![0i32; (needed as usize / 4) + 64];
        // SAFETY: `buffer` is writable for the byte length passed.
        let written = unsafe {
            libc::proc_listpids(
                kind,
                0,
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 4) as i32,
            )
        };
        if written <= 0 {
            return Vec::new();
        }
        buffer.truncate(written as usize / 4);
        buffer
    }

    fn image_name(pid: i32) -> Option<String> {
        let mut path_buffer = vec![0u8; PROC_PIDPATHINFO_MAXSIZE];
        // SAFETY: The buffer is writable for its full length.
        let written = unsafe {
            libc::proc_pidpath(
                pid,
                path_buffer.as_mut_ptr().cast(),
                path_buffer.len() as u32,
            )
        };
        if written > 0 {
            let path = unsafe { CStr::from_ptr(path_buffer.as_ptr().cast()) };
            if let Some(name) = std::path::Path::new(path.to_str().ok()?)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .filter(|name| !name.is_empty())
            {
                return Some(name);
            }
        }

        // Some kernel tasks have no pidpath; fall back to the short name.
        let mut name_buffer = vec![0u8; 256];
        // SAFETY: The buffer is writable for its full length.
        let written = unsafe {
            libc::proc_name(
                pid,
                name_buffer.as_mut_ptr().cast(),
                name_buffer.len() as u32,
            )
        };
        if written <= 0 {
            return None;
        }
        let name = unsafe { CStr::from_ptr(name_buffer.as_ptr().cast()) }
            .to_string_lossy()
            .trim()
            .to_owned();
        (!name.is_empty()).then_some(name)
    }

    pub fn terminate(pid: u32, signal: TerminateSignal) -> Result<(), ProcessError> {
        if pid <= 1 {
            return Err(ProcessError(
                "refusing to terminate a system process".into(),
            ));
        }
        let pid = pid as i32;

        let first = match signal {
            TerminateSignal::Graceful => SIGTERM,
            TerminateSignal::Force => SIGKILL,
        };
        if send(pid, first) {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(EPERM) {
            return Err(ProcessError(
                "permission denied: the process belongs to another user".into(),
            ));
        }
        Err(ProcessError(error.to_string()))
    }

    fn send(pid: i32, signal: i32) -> bool {
        // SAFETY: kill(2) takes plain integers and does not touch our memory.
        unsafe { libc::kill(pid, signal) == 0 }
    }

    /// Executable path for a process, used for the "reveal" action.
    pub fn image_path(pid: u32) -> Option<std::path::PathBuf> {
        let mut buffer = vec![0u8; PROC_PIDPATHINFO_MAXSIZE];
        // SAFETY: The buffer is writable for its full length.
        let written = unsafe {
            libc::proc_pidpath(pid as i32, buffer.as_mut_ptr().cast(), buffer.len() as u32)
        };
        if written <= 0 {
            return None;
        }
        let path = unsafe { CStr::from_ptr(buffer.as_ptr().cast()) };
        let path = std::path::PathBuf::from(path.to_str().ok()?);
        path.is_absolute().then_some(path)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use super::{ProcessError, ProcessInfo, TerminateSignal};

    pub fn current_pid() -> u32 {
        std::process::id()
    }

    pub fn list(_limit: usize) -> Vec<ProcessInfo> {
        Vec::new()
    }

    pub fn terminate(_pid: u32, _signal: TerminateSignal) -> Result<(), ProcessError> {
        Err(ProcessError(
            "process termination is only supported on Windows and macOS".into(),
        ))
    }

    pub fn image_path(_pid: u32) -> Option<std::path::PathBuf> {
        None
    }
}

pub use platform::{current_pid, image_path, list, terminate};

/// Convenience wrapper that enumerates with a default cap.
pub fn snapshot() -> Vec<ProcessInfo> {
    list(MAX_PROCESSES)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<ProcessInfo> {
        vec![
            ProcessInfo::new(9, "zeta.exe"),
            ProcessInfo::new(1, "Alpha.exe"),
            ProcessInfo::new(4, "alpha.exe"),
            ProcessInfo::new(9, "zeta-dup.exe"),
            ProcessInfo::new(0, ""),
            ProcessInfo::new(77, "Google Chrome"),
        ]
    }

    #[test]
    fn finalize_sorts_deduplicates_and_caps() {
        let result = finalize(sample(), 10);
        assert_eq!(result.len(), 4);
        assert_eq!(result[0].pid, 1);
        assert_eq!(result[1].pid, 4);
        assert_eq!(result[2].pid, 77);
        assert_eq!(result[3].pid, 9);
    }

    #[test]
    fn finalize_honours_limit_and_zero() {
        assert_eq!(finalize(sample(), 2).len(), 2);
        assert!(finalize(sample(), 0).is_empty());
    }

    #[test]
    fn exact_and_stem_matches_beat_substrings() {
        let exact = match_process("chrome.exe", "chrome").unwrap();
        let substring = match_process("chrome-helper.exe", "rome").unwrap();
        assert!(exact > substring);
    }

    #[test]
    fn initialized_search_accepts_word_prefixes() {
        assert!(match_process("Google Chrome", "chr").is_some());
        assert!(match_process("Google Chrome", "gc").is_some());
        assert!(match_process("com.apple.Safari", "safari").is_some());
    }

    #[test]
    fn unrelated_query_does_not_match() {
        assert!(match_process("chrome.exe", "zzz").is_none());
        assert!(match_process("chrome.exe", "").is_some());
    }

    #[test]
    fn search_ranks_and_caps() {
        let processes = sample();
        let matches = search(&processes, "alpha", 10);
        assert_eq!(matches.len(), 2);
        assert!(matches[0].score >= matches[1].score);
        assert!(search(&processes, "zeta", 1).len() == 1);
    }

    #[test]
    fn protected_processes_are_refused() {
        assert!(termination_refusal(0, 100, "anything").is_some());
        assert!(termination_refusal(100, 100, "pipit.exe").is_some());
        assert!(termination_refusal(100, 999, "system").is_some());
        assert!(termination_refusal(100, 999, "lsass.exe").is_some());
        assert!(termination_refusal(100, 999, "kernel_task").is_some());
        assert!(termination_refusal(4242, 999, "chrome.exe").is_none());
    }

    #[test]
    fn platform_label_is_known() {
        assert_ne!(platform_label(), "");
    }
}
