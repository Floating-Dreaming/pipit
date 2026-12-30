pub use pipit_kernel::host::ProcessSample;

#[cfg(windows)]
pub fn sample_current_process() -> Result<ProcessSample, String> {
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    let counters_size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX2>())
        .map_err(|_| "PROCESS_MEMORY_COUNTERS_EX2 does not fit in a u32".to_owned())?;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: counters_size,
        ..PROCESS_MEMORY_COUNTERS_EX2::default()
    };

    // SAFETY: GetCurrentProcess returns the valid pseudo-handle for this process and
    // requires no closing. GetProcessMemoryInfo writes at most `cb` bytes to the
    // aligned, initialized EX2 buffer whose declared size is `size_of::<EX2>()`.
    let memory_ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut counters).cast(),
            counters.cb,
        )
    };
    if memory_ok == 0 {
        return Err(last_windows_error("GetProcessMemoryInfo"));
    }

    let mut creation_time = FILETIME::default();
    let mut exit_time = FILETIME::default();
    let mut kernel_time = FILETIME::default();
    let mut user_time = FILETIME::default();

    // SAFETY: The current-process pseudo-handle is valid and remains open for the
    // process lifetime. All four output pointers refer to live, aligned FILETIME
    // values, and GetProcessTimes writes exactly those four values on success.
    let times_ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &raw mut creation_time,
            &raw mut exit_time,
            &raw mut kernel_time,
            &raw mut user_time,
        )
    };
    if times_ok == 0 {
        return Err(last_windows_error("GetProcessTimes"));
    }

    process_sample_from_counters(
        &counters,
        filetime_to_u64(user_time),
        filetime_to_u64(kernel_time),
    )
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn sample_current_process() -> Result<ProcessSample, String> {
    Err("Windows process metrics are unavailable on this target".to_owned())
}

/// Working set of this process plus every descendant process (plugin worker
/// processes launched by the supervisor). Mirrors the 65 MB process-tree gate.
#[cfg(windows)]
pub fn process_tree_working_set_bytes() -> u64 {
    use std::collections::{HashMap, HashSet, VecDeque};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let mut total = sample_current_process()
        .map(|sample| sample.working_set_bytes)
        .unwrap_or(0);
    // SAFETY: the snapshot handle is checked and closed on every path; entries
    // are zero-initialised with their declared size before each call.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot.is_null() || snapshot as isize == -1 {
        return total;
    }
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..PROCESSENTRY32W::default()
    };
    // SAFETY: `entry` is a live, correctly sized PROCESSENTRY32W and the
    // snapshot handle is valid until CloseHandle below.
    let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) };
    while more != 0 {
        if entry.th32ProcessID != 0 && entry.th32ParentProcessID != 0 {
            children
                .entry(entry.th32ParentProcessID)
                .or_default()
                .push(entry.th32ProcessID);
        }
        more = unsafe { Process32NextW(snapshot, &raw mut entry) };
    }
    // SAFETY: snapshot came from CreateToolhelp32Snapshot and is closed once.
    unsafe { CloseHandle(snapshot) };

    let root = std::process::id();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([root]);
    while let Some(pid) = queue.pop_front() {
        if !seen.insert(pid) {
            continue;
        }
        if pid != root
            && let Ok(sample) = sample_process_by_pid(pid)
        {
            total = total.saturating_add(sample.working_set_bytes);
        }
        if let Some(kids) = children.get(&pid) {
            queue.extend(kids.iter().copied());
        }
    }
    total
}

#[cfg(not(windows))]
pub fn process_tree_working_set_bytes() -> u64 {
    sample_current_process()
        .map(|sample| sample.working_set_bytes)
        .unwrap_or(0)
}

#[cfg(windows)]
pub fn sample_process_by_pid(pid: u32) -> Result<ProcessSample, String> {
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    // SAFETY: OpenProcess returns either null or a valid process handle that we close before returning.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return Err(last_windows_error("OpenProcess"));
    }

    let counters_size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX2>())
        .map_err(|_| "PROCESS_MEMORY_COUNTERS_EX2 does not fit in a u32".to_owned())?;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: counters_size,
        ..PROCESS_MEMORY_COUNTERS_EX2::default()
    };
    let mut creation_time = FILETIME::default();
    let mut exit_time = FILETIME::default();
    let mut kernel_time = FILETIME::default();
    let mut user_time = FILETIME::default();

    // SAFETY: `handle` is live and open with PROCESS_QUERY_LIMITED_INFORMATION, and all output buffers are valid.
    let (memory_ok, times_ok) = unsafe {
        let m = GetProcessMemoryInfo(
            handle,
            std::ptr::from_mut(&mut counters).cast(),
            counters.cb,
        );
        let t = GetProcessTimes(
            handle,
            &raw mut creation_time,
            &raw mut exit_time,
            &raw mut kernel_time,
            &raw mut user_time,
        );
        let _ = CloseHandle(handle);
        (m, t)
    };
    if memory_ok == 0 {
        return Err(last_windows_error("GetProcessMemoryInfo"));
    }
    if times_ok == 0 {
        return Err(last_windows_error("GetProcessTimes"));
    }
    process_sample_from_counters(
        &counters,
        filetime_to_u64(user_time),
        filetime_to_u64(kernel_time),
    )
}

#[cfg(windows)]
pub fn current_process_handle_count() -> u32 {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    let mut count: u32 = 0;
    // SAFETY: Current-process pseudo-handle is always valid and `count` is a live u32.
    let ok = unsafe { GetProcessHandleCount(GetCurrentProcess(), &raw mut count) };
    if ok == 0 { 0 } else { count }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn current_process_handle_count() -> u32 {
    0
}

#[cfg(windows)]
fn last_windows_error(operation: &str) -> String {
    let error = unsafe {
        // SAFETY: GetLastError has no preconditions and reads thread-local state
        // belonging to the calling thread.
        windows_sys::Win32::Foundation::GetLastError()
    };
    format!("{operation} failed with Win32 error {error}")
}

#[cfg(windows)]
fn filetime_to_u64(time: windows_sys::Win32::Foundation::FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

#[cfg(windows)]
fn process_sample_from_counters(
    counters: &windows_sys::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS_EX2,
    user_cpu_100ns: u64,
    kernel_cpu_100ns: u64,
) -> Result<ProcessSample, String> {
    Ok(ProcessSample {
        private_working_set_bytes: counter_value(
            counters.PrivateWorkingSetSize,
            "PrivateWorkingSetSize",
        )?,
        private_commit_bytes: counter_value(counters.PrivateUsage, "PrivateUsage")?,
        working_set_bytes: counter_value(counters.WorkingSetSize, "WorkingSetSize")?,
        shared_commit_bytes: counters.SharedCommitUsage,
        user_cpu_100ns,
        kernel_cpu_100ns,
    })
}

#[cfg(windows)]
fn counter_value(value: usize, field: &str) -> Result<u64, String> {
    u64::try_from(value).map_err(|_| format!("PROCESS_MEMORY_COUNTERS_EX2.{field} overflowed u64"))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};
    use windows_sys::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS_EX2;

    #[test]
    fn samples_positive_memory_for_the_current_process() {
        let sample = sample_current_process().expect("current process metrics should be available");

        assert!(sample.private_working_set_bytes > 0);
        assert!(sample.working_set_bytes > 0);
        assert!(sample.private_working_set_bytes <= sample.working_set_bytes);

        let by_pid = sample_process_by_pid(std::process::id()).expect("pid sample should work");
        assert!(by_pid.working_set_bytes > 0);
        assert!(current_process_handle_count() > 0);
        let tree = process_tree_working_set_bytes();
        assert!(
            tree >= sample.private_working_set_bytes,
            "tree working set {tree} must at least cover this process"
        );
    }

    #[test]
    fn maps_each_win32_field_without_swap_or_truncation() {
        let counters = PROCESS_MEMORY_COUNTERS_EX2 {
            PrivateWorkingSetSize: 0x1111,
            PrivateUsage: 0x2222,
            WorkingSetSize: 0x3333,
            SharedCommitUsage: 0x4444_5555_6666_7777,
            ..PROCESS_MEMORY_COUNTERS_EX2::default()
        };

        let sample = process_sample_from_counters(&counters, 0x5555_6666_7777_8888, 0x9999)
            .expect("test counter values fit in u64");

        assert_eq!(sample.private_working_set_bytes, 0x1111);
        assert_eq!(sample.private_commit_bytes, 0x2222);
        assert_eq!(sample.working_set_bytes, 0x3333);
        assert_eq!(sample.shared_commit_bytes, 0x4444_5555_6666_7777);
        assert_eq!(sample.user_cpu_100ns, 0x5555_6666_7777_8888);
        assert_eq!(sample.kernel_cpu_100ns, 0x9999);
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn extended_counters_match_the_x64_win32_abi_layout() {
        assert_eq!(size_of::<PROCESS_MEMORY_COUNTERS_EX2>(), 96);
        assert_eq!(offset_of!(PROCESS_MEMORY_COUNTERS_EX2, cb), 0);
        assert_eq!(
            offset_of!(PROCESS_MEMORY_COUNTERS_EX2, PrivateWorkingSetSize),
            80
        );
        assert_eq!(
            offset_of!(PROCESS_MEMORY_COUNTERS_EX2, SharedCommitUsage),
            88
        );
    }
}

#[cfg(target_os = "macos")]
pub fn sample_current_process() -> Result<ProcessSample, String> {
    let [internal, footprint, resident, external, user, kernel] =
        pipit_platform_windows::mac_sample().ok_or("无法读取 macOS 进程统计")?;
    Ok(ProcessSample {
        private_working_set_bytes: internal,
        private_commit_bytes: footprint,
        working_set_bytes: resident,
        shared_commit_bytes: external,
        user_cpu_100ns: user,
        kernel_cpu_100ns: kernel,
    })
}
#[cfg(target_os = "macos")]
pub fn current_process_handle_count() -> u32 {
    pipit_platform_windows::mac_fd_count()
}
