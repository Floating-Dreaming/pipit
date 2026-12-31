use std::{
    collections::HashSet,
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

#[cfg(windows)]
use std::{os::windows::ffi::OsStrExt, ptr::null};
#[cfg(windows)]
use windows_sys::Win32::UI::{
    Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW,
        SHFileOperationW, ShellExecuteW,
    },
    WindowsAndMessaging::SW_SHOWNORMAL,
};

const ROOT_GROUP: &str = "Start Menu";
const DESKTOP_GROUP: &str = "桌面";
const SHELL_APPS_FOLDER_PREFIX: &str = "shell:AppsFolder\\";
const MAX_RESULTS: usize = 2_000;
const MAX_CANDIDATES: usize = 4_096;
const MAX_SCAN_DEPTH: usize = 4;
const MAX_DIRECTORIES: usize = 2_048;
const MAX_SCANNED_ENTRIES: usize = 20_000;
const MAX_ENTRIES_PER_DIRECTORY: usize = 2_000;
const MAX_URL_BYTES: usize = 2_048;
const MAX_SHORTCUT_BYTES: u64 = 256 * 1024;
const MAX_APPS_FOLDER_ENTRIES: usize = 2_000;
const MAX_SHELL_APP_ID_BYTES: usize = 512;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

const _: () = assert!(MAX_RESULTS < MAX_CANDIDATES);
const _: () = assert!(MAX_SCANNED_ENTRIES >= MAX_ENTRIES_PER_DIRECTORY);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledApp {
    pub key: String,
    pub name: String,
    pub path: PathBuf,
    pub group: String,
}

pub fn scan_installed_apps(limit: usize) -> Vec<InstalledApp> {
    let limit = effective_limit(limit);
    if limit == 0 {
        return Vec::new();
    }

    let mut budget = ScanBudget::default();
    let mut candidates = Vec::new();
    for root in application_roots() {
        scan_directory(&root, ROOT_GROUP, 0, &mut budget, &mut candidates);
        if candidates.len() >= MAX_CANDIDATES {
            break;
        }
    }
    scan_desktop_shortcuts(&mut budget, &mut candidates);
    scan_apps_folder(&mut candidates);

    finalize_candidates(candidates, limit)
}

/// True for synthetic app entries returned by the Start-menu AppsFolder
/// enumeration (UWP/MSIX and packaged Win32 apps). Such entries have no real
/// filesystem path; their `path` is `shell:AppsFolder\<AppUserModelID>` and
/// must only be launched through the shell.
pub fn is_shell_app_path(path: &Path) -> bool {
    shell_app_id_from_path(path).is_some()
}

fn shell_app_id_from_path(path: &Path) -> Option<&str> {
    let text = path.to_str()?;
    let prefix = text.get(..SHELL_APPS_FOLDER_PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(SHELL_APPS_FOLDER_PREFIX) {
        return None;
    }
    let id = text.get(SHELL_APPS_FOLDER_PREFIX.len()..)?;
    if id.is_empty()
        || id.len() > MAX_SHELL_APP_ID_BYTES
        || id
            .chars()
            .any(|character| character.is_control() || matches!(character, '"' | '\0'))
    {
        return None;
    }
    Some(id)
}

pub fn open_path(path: &Path) -> Result<(), String> {
    if let Some(app_id) = shell_app_id_from_path(path) {
        return open_shell_app(app_id);
    }
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }
    if shortcut_target_missing(path) {
        return Err("shortcut target does not exist".to_owned());
    }

    #[cfg(windows)]
    {
        let target = wide_path(path);
        shell_execute_wide(&target, "path")
    }

    #[cfg(not(windows))]
    {
        Err("opening paths is only available on Windows".to_owned())
    }
}

pub fn reveal_path(path: &Path) -> Result<(), String> {
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }

    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("explorer.exe");
        if path.is_dir() {
            command.arg(path);
        } else {
            command.arg(format!("/select,\"{}\"", path.display()));
        }
        command
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("failed to open Explorer: {error}"))
    }
    #[cfg(not(windows))]
    {
        Err("revealing paths is only available on Windows".to_owned())
    }
}

pub fn open_path_as_admin(path: &Path) -> Result<(), String> {
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }
    if shortcut_target_missing(path) {
        return Err("shortcut target does not exist".to_owned());
    }

    #[cfg(windows)]
    {
        let target = wide_path(path);
        shell_execute_wide_operation(&target, &wide_null("runas"), "path")
    }

    #[cfg(not(windows))]
    {
        Err("elevated launch is only available on Windows".to_owned())
    }
}

pub fn open_in_terminal(path: &Path) -> Result<(), String> {
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }

    let working_directory = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    #[cfg(windows)]
    {
        std::process::Command::new("powershell.exe")
            .args(["-NoExit"])
            .current_dir(working_directory)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("failed to start PowerShell: {error}"))
    }
    #[cfg(not(windows))]
    {
        let _ = working_directory;
        Err("opening a terminal is only available on Windows".to_owned())
    }
}

pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }
    if !path.is_absolute() {
        return Err("path must be absolute".to_owned());
    }

    #[cfg(windows)]
    {
        let mut from = path.as_os_str().encode_wide().collect::<Vec<_>>();
        if from.contains(&0) {
            return Err("path contains an embedded NUL".to_owned());
        }
        from.push(0);
        from.push(0);
        let operation = SHFILEOPSTRUCTW {
            wFunc: FO_DELETE,
            pFrom: from.as_ptr(),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16,
            ..Default::default()
        };
        let mut operation = operation;
        // SAFETY: `operation.pFrom` points to a double-NUL-terminated UTF-16
        // path that stays live for the call. All other optional pointers are
        // null, and FOF_ALLOWUNDO asks the shell to use the recycle bin.
        let result = unsafe { SHFileOperationW(&raw mut operation) };
        if result != 0 {
            return Err(format!("SHFileOperationW failed with code {result}"));
        }
        if operation.fAnyOperationsAborted != 0 {
            return Err("the shell aborted the delete operation".to_owned());
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        Err("recycle bin operations are only available on Windows".to_owned())
    }
}

pub fn open_url(url: &str) -> Result<(), String> {
    validate_url(url)?;

    #[cfg(windows)]
    {
        let target = wide_null(url);
        shell_execute_wide(&target, "URL")
    }

    #[cfg(not(windows))]
    {
        Err("opening URLs is only available on Windows".to_owned())
    }
}

#[derive(Default)]
struct ScanBudget {
    directories: usize,
    entries: usize,
}

fn application_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::with_capacity(2);
    for variable in ["APPDATA", "ProgramData"] {
        let Some(base) = env::var_os(variable) else {
            continue;
        };
        let root = PathBuf::from(base)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs");
        let normalized = normalize_path_for_key(&root);
        if !roots
            .iter()
            .any(|existing| normalize_path_for_key(existing) == normalized)
        {
            roots.push(root);
        }
    }
    roots
}

fn desktop_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(profile) = env::var_os("USERPROFILE") {
        roots.push(PathBuf::from(profile).join("Desktop"));
    }
    if let Some(public) = env::var_os("PUBLIC") {
        roots.push(PathBuf::from(public).join("Desktop"));
    }
    roots
}

fn scan_desktop_shortcuts(budget: &mut ScanBudget, candidates: &mut Vec<InstalledApp>) {
    for root in desktop_roots() {
        let mut found = Vec::new();
        scan_directory(&root, DESKTOP_GROUP, 0, budget, &mut found);
        append_new_names(candidates, found);
        if candidates.len() >= MAX_CANDIDATES {
            return;
        }
    }
}

fn append_new_names(candidates: &mut Vec<InstalledApp>, extra: Vec<InstalledApp>) {
    let mut known: HashSet<String> = candidates
        .iter()
        .map(|app| app.name.trim().to_lowercase())
        .collect();
    for app in extra {
        if candidates.len() >= MAX_CANDIDATES {
            return;
        }
        if known.insert(app.name.trim().to_lowercase()) {
            candidates.push(app);
        }
    }
}

fn scan_apps_folder(candidates: &mut Vec<InstalledApp>) {
    let mut known: HashSet<String> = candidates
        .iter()
        .map(|app| app.name.trim().to_lowercase())
        .collect();
    for (name, app_id) in apps_folder::enumerate_apps(MAX_APPS_FOLDER_ENTRIES) {
        if candidates.len() >= MAX_CANDIDATES {
            return;
        }
        let name = name.trim().to_owned();
        if name.is_empty() || should_skip_shortcut(&name) {
            continue;
        }
        // The AppsFolder list also contains every classic Start-menu
        // shortcut; keep the existing file-backed entry in that case.
        if !known.insert(name.to_lowercase()) {
            continue;
        }
        let path = PathBuf::from(format!("{SHELL_APPS_FOLDER_PREFIX}{app_id}"));
        candidates.push(InstalledApp {
            key: app_key(&path),
            name,
            path,
            group: ROOT_GROUP.to_owned(),
        });
    }
}

fn scan_directory(
    directory: &Path,
    group: &str,
    depth: usize,
    budget: &mut ScanBudget,
    candidates: &mut Vec<InstalledApp>,
) {
    if candidates.len() >= MAX_CANDIDATES
        || budget.directories >= MAX_DIRECTORIES
        || budget.entries >= MAX_SCANNED_ENTRIES
    {
        return;
    }

    budget.directories += 1;
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };

    let mut entries = entries
        .take(MAX_ENTRIES_PER_DIRECTORY)
        .take_while(|_| {
            if budget.entries >= MAX_SCANNED_ENTRIES {
                false
            } else {
                budget.entries += 1;
                true
            }
        })
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    entries.sort_by_cached_key(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        (name.to_lowercase(), name)
    });

    for entry in entries {
        if candidates.len() >= MAX_CANDIDATES {
            return;
        }

        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir() {
            if depth < MAX_SCAN_DEPTH {
                let next_group = nested_group(depth, group, &entry.file_name());
                scan_directory(&path, &next_group, depth + 1, budget, candidates);
            }
        } else if file_type.is_file()
            && let Some(app) = app_from_path(&path, group)
        {
            candidates.push(app);
        }
    }
}

fn nested_group(parent_depth: usize, parent_group: &str, directory_name: &OsStr) -> String {
    if parent_depth != 0 {
        return parent_group.to_owned();
    }

    let name = directory_name.to_string_lossy();
    let name = name.trim();
    if name.is_empty() {
        ROOT_GROUP.to_owned()
    } else {
        name.to_owned()
    }
}

fn app_from_path(path: &Path, group: &str) -> Option<InstalledApp> {
    if !is_shortcut_path(path) {
        return None;
    }

    let name = path.file_stem()?.to_string_lossy().trim().to_owned();
    if should_skip_shortcut(&name) {
        return None;
    }

    let group = group.trim();
    let group = if group.is_empty() {
        ROOT_GROUP.to_owned()
    } else {
        group.to_owned()
    };

    Some(InstalledApp {
        key: app_key(path),
        name,
        path: path.to_path_buf(),
        group,
    })
}

fn is_shortcut_path(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("lnk") || extension.eq_ignore_ascii_case("url")
        })
}

/// Best-effort check whether an existing `.lnk` or `.url` shortcut points to a
/// local target that no longer exists.
///
/// Returns `false` when the target cannot be determined (for example UWP
/// shortcuts, network links, or URLs with a non-file scheme), so the shell
/// still gets the chance to open it.
pub fn shortcut_target_missing(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(OsStr::to_str) else {
        return false;
    };
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() || metadata.len() > MAX_SHORTCUT_BYTES {
        return false;
    }
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let target = if extension.eq_ignore_ascii_case("lnk") {
        lnk_local_target(&bytes)
    } else if extension.eq_ignore_ascii_case("url") {
        url_shortcut_target(&bytes)
    } else {
        None
    };
    target.is_some_and(|target| !target.exists())
}

const SHELL_LINK_CLSID: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];
const SHELL_LINK_HEADER_SIZE: usize = 0x4C;

fn lnk_local_target(bytes: &[u8]) -> Option<std::path::PathBuf> {
    if bytes.len() < SHELL_LINK_HEADER_SIZE {
        return None;
    }
    let header_size = read_u32_le(bytes, 0)? as usize;
    if header_size != SHELL_LINK_HEADER_SIZE || bytes.get(4..20)? != SHELL_LINK_CLSID.as_slice() {
        return None;
    }
    let flags = read_u32_le(bytes, 20)?;
    let mut offset = SHELL_LINK_HEADER_SIZE;
    if flags & 0x01 != 0 {
        let id_list_size = read_u16_le(bytes, offset)? as usize;
        offset = offset.checked_add(2)?.checked_add(id_list_size)?;
    }
    if flags & 0x02 == 0 {
        return None;
    }
    let info_start = offset;
    let info_size = read_u32_le(bytes, info_start)? as usize;
    if info_size < 0x1C {
        return None;
    }
    let info_end = info_start.checked_add(info_size)?;
    if info_end > bytes.len() {
        return None;
    }
    let info_header_size = read_u32_le(bytes, info_start + 4)? as usize;
    if info_header_size < 0x1C {
        return None;
    }
    let info_flags = read_u32_le(bytes, info_start + 8)?;
    if info_flags & 0x01 == 0 {
        return None;
    }
    let area = &bytes[info_start..info_end];

    let mut target = None;
    if info_header_size >= 0x24 {
        let base_offset = read_u32_le(area, 0x1C).unwrap_or(0) as usize;
        let suffix_offset = read_u32_le(area, 0x20).unwrap_or(0) as usize;
        if base_offset != 0
            && suffix_offset != 0
            && let (Some(base), Some(suffix)) = (
                read_utf16_z(area, base_offset),
                read_utf16_z(area, suffix_offset),
            )
        {
            target = join_shortcut_target(base, suffix);
        }
    }
    if target.is_none() {
        let base_offset = read_u32_le(area, 0x10)? as usize;
        let suffix_offset = read_u32_le(area, 0x18)? as usize;
        if base_offset == 0 {
            return None;
        }
        let base = read_ascii_z(area, base_offset)?;
        let suffix = if suffix_offset == 0 {
            String::new()
        } else {
            read_ascii_z(area, suffix_offset)?
        };
        target = join_shortcut_target(base, suffix);
    }
    target
}

fn join_shortcut_target(base: String, suffix: String) -> Option<std::path::PathBuf> {
    let combined = format!("{base}{suffix}");
    let trimmed = combined.trim();
    if trimmed.is_empty()
        || trimmed.contains('%')
        || trimmed.chars().any(char::is_control)
        || !looks_like_absolute_local_path(trimmed)
    {
        return None;
    }
    Some(std::path::PathBuf::from(trimmed))
}

fn looks_like_absolute_local_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    let drive_absolute = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let unc = value.starts_with(r"\\") && !value.starts_with(r"\\.\");
    drive_absolute || unc
}

fn url_shortcut_target(bytes: &[u8]) -> Option<std::path::PathBuf> {
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        decode_utf16_le(&bytes[2..])
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("URL") {
            continue;
        }
        let value = value.trim();
        if value.len() >= 5 && value[..5].eq_ignore_ascii_case("file:") {
            return file_url_to_path(&value[5..]);
        }
        if looks_like_absolute_local_path(value) {
            return Some(std::path::PathBuf::from(value));
        }
        return None;
    }
    None
}

fn file_url_to_path(rest: &str) -> Option<std::path::PathBuf> {
    let decoded = percent_decode(rest)?;
    let mut path = decoded.replace('/', "\\");
    if let Some(stripped) = path.strip_prefix(r"\\localhost\") {
        path = stripped.to_owned();
    } else if let Some(stripped) = path.strip_prefix(r"\\\") {
        path = stripped.to_owned();
    }
    looks_like_absolute_local_path(&path).then(|| std::path::PathBuf::from(path))
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_value(*bytes.get(index + 1)?)?;
            let low = hex_value(*bytes.get(index + 2)?)?;
            output.push((high << 4) | low);
            index += 3;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(output).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_ascii_z(bytes: &[u8], offset: usize) -> Option<String> {
    let tail = bytes.get(offset..)?;
    let end = tail.iter().position(|&byte| byte == 0)?;
    let slice = &tail[..end];
    if slice.is_empty() {
        return Some(String::new());
    }
    if slice.iter().any(|&byte| byte >= 0x80) {
        return None;
    }
    std::str::from_utf8(slice).ok().map(str::to_owned)
}

fn read_utf16_z(bytes: &[u8], offset: usize) -> Option<String> {
    let tail = bytes.get(offset..)?;
    let mut units = Vec::new();
    let mut index = 0;
    while index + 1 < tail.len() {
        let unit = u16::from_le_bytes([tail[index], tail[index + 1]]);
        if unit == 0 {
            return Some(String::from_utf16_lossy(&units));
        }
        units.push(unit);
        index += 2;
    }
    None
}

fn decode_utf16_le(bytes: &[u8]) -> String {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect::<Vec<_>>();
    String::from_utf16_lossy(&units)
}

fn should_skip_shortcut(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return true;
    }

    const SKIPPED_FRAGMENTS: &[&str] = &[
        "uninstall",
        "uninst",
        "卸载",
        "readme",
        "read me",
        "website",
        "web site",
        "homepage",
        "官网",
        "官方网站",
        "license",
        "licence",
        "eula",
        "许可",
        "帮助",
    ];
    SKIPPED_FRAGMENTS
        .iter()
        .any(|fragment| name.contains(fragment))
        || contains_ascii_word(&name, "help")
}

fn contains_ascii_word(value: &str, word: &str) -> bool {
    value.match_indices(word).any(|(start, _)| {
        let before_is_separator = value
            .get(..start)
            .and_then(|prefix| prefix.chars().next_back())
            .is_none_or(|character| !character.is_ascii_alphanumeric());
        let after_is_separator = value
            .get(start + word.len()..)
            .and_then(|suffix| suffix.chars().next())
            .is_none_or(|character| !character.is_ascii_alphanumeric());
        before_is_separator && after_is_separator
    })
}

fn normalize_path_for_key(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let without_extended_prefix = if let Some(remainder) = raw.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{remainder}")
    } else if let Some(remainder) = raw.strip_prefix("\\\\?\\") {
        remainder.to_owned()
    } else if let Some(remainder) = raw.strip_prefix("\\\\.\\") {
        remainder.to_owned()
    } else {
        raw
    };
    let lowercase = without_extended_prefix.to_lowercase();

    let (prefix, remainder) = if let Some(remainder) = lowercase.strip_prefix("\\\\") {
        ("\\\\", remainder)
    } else if let Some(remainder) = lowercase.strip_prefix('\\') {
        ("\\", remainder)
    } else {
        ("", lowercase.as_str())
    };

    let minimum_parts = if prefix == "\\\\" {
        2
    } else if remainder
        .split('\\')
        .next()
        .is_some_and(|part| part.ends_with(':'))
    {
        1
    } else {
        0
    };
    let mut parts = Vec::new();
    for part in remainder.split('\\') {
        match part {
            "" | "." => {}
            ".." if parts.len() > minimum_parts => {
                parts.pop();
            }
            ".." => {}
            part => parts.push(part),
        }
    }

    let joined = parts.join("\\");
    if prefix.is_empty() && parts.last().is_some_and(|part| part.ends_with(':')) {
        format!("{joined}\\")
    } else {
        format!("{prefix}{joined}")
    }
}

fn app_key(path: &Path) -> String {
    let normalized = normalize_path_for_key(path);
    format!("app-{:016x}", fnv1a64(normalized.as_bytes()))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn finalize_candidates(mut candidates: Vec<InstalledApp>, limit: usize) -> Vec<InstalledApp> {
    let limit = effective_limit(limit);
    if limit == 0 {
        return Vec::new();
    }

    candidates.sort_by_cached_key(|app| {
        (
            app.name.to_lowercase(),
            app.name.clone(),
            app.group.to_lowercase(),
            app.group.clone(),
            app.key.clone(),
        )
    });

    let mut seen_keys = HashSet::new();
    let mut seen_names = HashSet::new();
    let mut apps = Vec::with_capacity(limit);
    for app in candidates {
        let identity = (
            app.name.trim().to_lowercase(),
            app.group.trim().to_lowercase(),
        );
        if !seen_keys.insert(app.key.clone()) || !seen_names.insert(identity) {
            continue;
        }
        apps.push(app);
        if apps.len() == limit {
            break;
        }
    }
    apps
}

fn effective_limit(limit: usize) -> usize {
    limit.min(MAX_RESULTS)
}

fn validate_open_path_syntax(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("path is empty".to_owned());
    }
    if os_str_has_nul(path.as_os_str()) {
        return Err("path contains an embedded NUL".to_owned());
    }
    if !path.is_absolute() {
        return Err("path must be absolute".to_owned());
    }
    Ok(())
}

fn os_str_has_nul(value: &OsStr) -> bool {
    #[cfg(windows)]
    {
        value.encode_wide().any(|unit| unit == 0)
    }

    #[cfg(not(windows))]
    {
        value.to_string_lossy().contains('\0')
    }
}

fn validate_url(url: &str) -> Result<(), String> {
    if url.is_empty() {
        return Err("URL is empty".to_owned());
    }
    if url.len() > MAX_URL_BYTES {
        return Err("URL is too long".to_owned());
    }
    if url
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err("URL contains a control character or whitespace".to_owned());
    }

    let scheme_length = if starts_with_ascii_case_insensitive(url, "https://") {
        "https://".len()
    } else if starts_with_ascii_case_insensitive(url, "http://") {
        "http://".len()
    } else {
        return Err("URL must use the http or https scheme".to_owned());
    };

    let remainder = url
        .get(scheme_length..)
        .ok_or_else(|| "URL has an invalid scheme boundary".to_owned())?;
    let authority_end = remainder.find(['/', '?', '#']).unwrap_or(remainder.len());
    let authority = remainder
        .get(..authority_end)
        .ok_or_else(|| "URL has an invalid authority".to_owned())?;
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);

    if authority.is_empty() || host.is_empty() || host.starts_with(':') || authority.contains('\\')
    {
        return Err("URL must contain a valid http or https host".to_owned());
    }

    Ok(())
}

fn starts_with_ascii_case_insensitive(value: &str, prefix: &str) -> bool {
    value
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|candidate| candidate.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn open_shell_app(app_id: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        let target = wide_null(&format!("\"{SHELL_APPS_FOLDER_PREFIX}{app_id}\""));
        let explorer = wide_null("explorer.exe");
        let operation = wide_null("open");
        // SAFETY: All UTF-16 buffers are live and NUL-terminated for this call;
        // ShellExecuteW receives `explorer.exe` with the shell target as its
        // single parameter and does not retain any pointer after returning.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                explorer.as_ptr(),
                target.as_ptr(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        let error_code = result as usize;
        if error_code <= 32 {
            Err(format!(
                "ShellExecuteW failed to open Start-menu app (code {error_code})"
            ))
        } else {
            Ok(())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = app_id;
        Err("Start-menu apps are only available on Windows".to_owned())
    }
}

#[cfg(windows)]
mod apps_folder {
    use std::{ffi::c_void, ptr::null_mut};

    type HResult = i32;
    type Pwstr = *mut u16;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // FOLDERID_AppsFolder {1e87508d-89c2-42f0-8a7e-645a0f50ca58}
    const FOLDERID_APPS_FOLDER: Guid = Guid {
        data1: 0x1e87_508d,
        data2: 0x89c2,
        data3: 0x42f0,
        data4: [0x8a, 0x7e, 0x64, 0x5a, 0x0f, 0x50, 0xca, 0x58],
    };
    // IID_IShellItem {43826d1e-e718-42ee-bc55-a1e261c37bfe}
    const IID_ISHELL_ITEM: Guid = Guid {
        data1: 0x4382_6d1e,
        data2: 0xe718,
        data3: 0x42ee,
        data4: [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe],
    };
    // IID_IShellFolder {000214e6-0000-0000-c000-000000000046}
    const IID_ISHELL_FOLDER: Guid = Guid {
        data1: 0x0002_14e6,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    // BHID_SFObject {3981e224-f559-11d3-8e3a-00c04f6837d5}
    const BHID_SFOBJECT: Guid = Guid {
        data1: 0x3981_e224,
        data2: 0xf559,
        data3: 0x11d3,
        data4: [0x8e, 0x3a, 0x00, 0xc0, 0x4f, 0x68, 0x37, 0xd5],
    };

    const SIGDN_NORMALDISPLAY: i32 = 0;
    const SIGDN_DESKTOPABSOLUTEPARSING: i32 = -2147319808;
    const SIGDN_PARENTRELATIVEPARSING: i32 = -2147385343;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
    const MAX_NAME_CHARS: usize = 160;
    const MAX_ID_CHARS: usize = 512;

    #[repr(C)]
    struct IShellItemVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HResult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        bind_to_handler: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const Guid,
            *const Guid,
            *mut *mut c_void,
        ) -> HResult,
        get_parent: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HResult,
        get_display_name: unsafe extern "system" fn(*mut c_void, i32, *mut Pwstr) -> HResult,
        get_attributes: unsafe extern "system" fn(*mut c_void, u32, *mut u32) -> HResult,
        compare: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut i32) -> HResult,
    }

    #[repr(C)]
    struct IShellFolderVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HResult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        parse_display_name: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const u16,
            *mut *mut c_void,
            *mut u32,
            *mut u32,
        ) -> HResult,
        enum_objects:
            unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut *mut c_void) -> HResult,
    }

    #[repr(C)]
    struct IEnumIDListVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HResult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        next: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void, *mut u32) -> HResult,
        skip: unsafe extern "system" fn(*mut c_void, u32) -> HResult,
        reset: unsafe extern "system" fn(*mut c_void) -> HResult,
        clone: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HResult,
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHGetKnownFolderItem(
            rfid: *const Guid,
            flags: u32,
            htoken: *mut c_void,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> HResult;
        fn SHCreateItemWithParent(
            parent_pidl: *const c_void,
            parent_folder: *mut c_void,
            child_pidl: *const c_void,
            riid: *const Guid,
            item: *mut *mut c_void,
        ) -> HResult;
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> HResult;
        fn CoUninitialize();
        fn CoTaskMemFree(ptr: *const c_void);
    }

    fn take_interface(vtable: *const IShellItemVtbl, item: *mut c_void) {
        // SAFETY: `item` is a live COM interface pointer and `vtable` points to
        // its immutable vtable; Release drops this reference exactly once.
        unsafe {
            ((*vtable).release)(item);
        }
    }

    fn take_folder(vtable: *const IShellFolderVtbl, folder: *mut c_void) {
        // SAFETY: `folder` is a live COM interface pointer; Release drops this
        // reference exactly once.
        unsafe {
            ((*vtable).release)(folder);
        }
    }

    fn take_enumerator(vtable: *const IEnumIDListVtbl, enumerator: *mut c_void) {
        // SAFETY: `enumerator` is a live COM interface pointer; Release drops
        // this reference exactly once.
        unsafe {
            ((*vtable).release)(enumerator);
        }
    }

    fn display_name(vtable: *const IShellItemVtbl, item: *mut c_void, kind: i32) -> Option<String> {
        let mut raw: Pwstr = null_mut();
        // SAFETY: `item` is live and `raw` is a valid out-pointer; on success
        // the shell allocates a NUL-terminated UTF-16 string owned by us.
        let result = unsafe { ((*vtable).get_display_name)(item, kind, &mut raw) };
        if result < 0 || raw.is_null() {
            return None;
        }
        let mut length = 0usize;
        // SAFETY: The returned string is NUL-terminated; scan with a cap so a
        // malformed result cannot run away.
        let limit = if kind == SIGDN_NORMALDISPLAY {
            MAX_NAME_CHARS
        } else {
            MAX_ID_CHARS
        };
        while length < limit {
            // SAFETY: `raw` points to at least `length + 1` readable units
            // until the terminator we are searching for.
            let unit = unsafe { *raw.add(length) };
            if unit == 0 {
                break;
            }
            length += 1;
        }
        let text = {
            // SAFETY: `length` units were verified readable above.
            let slice = unsafe { std::slice::from_raw_parts(raw, length) };
            String::from_utf16_lossy(slice)
        };
        // SAFETY: `raw` was allocated by the shell with CoTaskMemAlloc.
        unsafe {
            CoTaskMemFree(raw.cast());
        }
        Some(text)
    }

    /// Enumerates the shell `AppsFolder` (the same list the Windows Start menu
    /// uses). Returns `(display name, AppsFolder parsing name/AUMID)` pairs.
    pub(super) fn enumerate_apps(limit: usize) -> Vec<(String, String)> {
        if limit == 0 {
            return Vec::new();
        }
        let mut apps = Vec::new();
        // SAFETY: COM is initialized on this thread for the duration of the
        // enumeration, every out-pointer is a live stack variable, and all
        // interface pointers are released before returning. All failures fall
        // back to an empty list.
        unsafe {
            let init = CoInitializeEx(
                null_mut(),
                COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
            );
            let initialized = init >= 0;
            let mut root: *mut c_void = null_mut();
            if SHGetKnownFolderItem(
                &FOLDERID_APPS_FOLDER,
                0,
                null_mut(),
                &IID_ISHELL_ITEM,
                &mut root,
            ) >= 0
                && !root.is_null()
            {
                let root_vtable = *(root as *const *const IShellItemVtbl);
                let mut folder: *mut c_void = null_mut();
                if ((*root_vtable).bind_to_handler)(
                    root,
                    null_mut(),
                    &BHID_SFOBJECT,
                    &IID_ISHELL_FOLDER,
                    &mut folder,
                ) >= 0
                    && !folder.is_null()
                {
                    let folder_vtable = *(folder as *const *const IShellFolderVtbl);
                    let mut enumerator: *mut c_void = null_mut();
                    // SHCONTF_FOLDERS (0x20) | SHCONTF_NONFOLDERS (0x40)
                    if ((*folder_vtable).enum_objects)(folder, null_mut(), 0x60, &mut enumerator)
                        >= 0
                        && !enumerator.is_null()
                    {
                        let enum_vtable = *(enumerator as *const *const IEnumIDListVtbl);
                        while apps.len() < limit {
                            let mut pidl: *mut c_void = null_mut();
                            let mut fetched = 0u32;
                            let result =
                                ((*enum_vtable).next)(enumerator, 1, &mut pidl, &mut fetched);
                            if result < 0 || fetched == 0 || pidl.is_null() {
                                break;
                            }
                            let mut child: *mut c_void = null_mut();
                            let child_hr = SHCreateItemWithParent(
                                std::ptr::null(),
                                folder,
                                pidl,
                                &IID_ISHELL_ITEM,
                                &mut child,
                            );
                            // SAFETY: EnumObjects allocated this child PIDL with
                            // the shell task allocator.
                            CoTaskMemFree(pidl.cast());
                            if child_hr >= 0 && !child.is_null() {
                                let child_vtable = *(child as *const *const IShellItemVtbl);
                                let name = display_name(child_vtable, child, SIGDN_NORMALDISPLAY);
                                let mut id =
                                    display_name(child_vtable, child, SIGDN_DESKTOPABSOLUTEPARSING);
                                if id
                                    .as_deref()
                                    .is_none_or(|value| value.is_empty() || value.starts_with("::"))
                                {
                                    id = display_name(
                                        child_vtable,
                                        child,
                                        SIGDN_PARENTRELATIVEPARSING,
                                    );
                                }
                                take_interface(child_vtable, child);
                                if let (Some(name), Some(id)) = (name, id)
                                    && !name.trim().is_empty()
                                    && !id.trim().is_empty()
                                {
                                    apps.push((name, id));
                                }
                            }
                        }
                        take_enumerator(enum_vtable, enumerator);
                    }
                    take_folder(folder_vtable, folder);
                }
                take_interface(root_vtable, root);
            }
            if initialized {
                CoUninitialize();
            }
        }
        apps
    }
}

#[cfg(not(windows))]
mod apps_folder {
    pub(super) fn enumerate_apps(_limit: usize) -> Vec<(String, String)> {
        Vec::new()
    }
}

#[cfg(windows)]
fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn shell_execute_wide(target: &[u16], kind: &str) -> Result<(), String> {
    if target.last() != Some(&0) {
        return Err(format!("{kind} was not NUL-terminated"));
    }

    let operation = wide_null("open");
    shell_execute_wide_operation(target, &operation, kind)
}

#[cfg(windows)]
fn shell_execute_wide_operation(
    target: &[u16],
    operation: &[u16],
    kind: &str,
) -> Result<(), String> {
    // SAFETY: Both UTF-16 buffers are live and NUL-terminated for the duration
    // of this call. ShellExecuteW receives separate file/operation pointers and
    // null parameter, directory, and owner-window values; it does not retain
    // any pointer after returning.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    let error_code = result as usize;
    if error_code <= 32 {
        Err(format!(
            "ShellExecuteW failed to run {kind} (code {error_code})"
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(key: &str, name: &str, group: &str, path: &str) -> InstalledApp {
        InstalledApp {
            key: key.to_owned(),
            name: name.to_owned(),
            path: PathBuf::from(path),
            group: group.to_owned(),
        }
    }

    #[test]
    fn shell_app_paths_are_recognized_and_validated() {
        let calculator =
            Path::new(r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App");
        assert!(is_shell_app_path(calculator));
        assert_eq!(
            shell_app_id_from_path(calculator),
            Some(r"Microsoft.WindowsCalculator_8wekyb3d8bbwe!App")
        );
        assert!(is_shell_app_path(Path::new(
            r"SHELL:APPSFOLDER\Example.Package_123!App"
        )));
        assert!(!is_shell_app_path(Path::new(
            r"C:\ProgramData\Apps\demo.lnk"
        )));
        assert!(!is_shell_app_path(Path::new(r"shell:AppsFolder\")));
        assert!(!is_shell_app_path(Path::new("shell:AppsFolder\\bad\"id")));
        assert!(!is_shell_app_path(Path::new("shell:AppsFolder\\a\nb")));
    }

    #[test]
    fn shortcut_filter_removes_maintenance_and_help_entries() {
        for name in [
            "Uninstall Pipit",
            "卸载 Pipit",
            "Help Guide",
            "Product README",
            "Visit Website",
            "License Agreement",
            "EULA",
            "产品帮助",
        ] {
            assert!(should_skip_shortcut(name), "{name:?} should be skipped");
        }

        for name in ["Visual Studio Code", "HelpDesk", "Terminal", "记事本"] {
            assert!(!should_skip_shortcut(name), "{name:?} should be retained");
        }
    }

    #[test]
    fn candidate_extraction_uses_stem_extension_and_group() {
        let path = Path::new(
            r"C:/ProgramData/Microsoft/Windows/Start Menu/Programs/Microsoft Office/Excel.LNK",
        );
        let app = app_from_path(path, "Microsoft Office").unwrap();

        assert_eq!(app.name, "Excel");
        assert_eq!(app.group, "Microsoft Office");
        assert_eq!(app.path, path);
        assert!(app.key.starts_with("app-"));
        assert_eq!(app.key.len(), 4 + 16);

        assert!(
            app_from_path(
                Path::new(r"C:/ProgramData/Start Menu/Programs/notes.txt"),
                "Tools"
            )
            .is_none()
        );
        assert!(
            app_from_path(
                Path::new(r"C:/ProgramData/Start Menu/Programs/Read Me.url"),
                "Tools"
            )
            .is_none()
        );
    }

    #[test]
    fn group_only_uses_the_first_directory_below_programs() {
        assert_eq!(
            nested_group(0, ROOT_GROUP, OsStr::new("Microsoft Office")),
            "Microsoft Office"
        );
        assert_eq!(
            nested_group(1, "Microsoft Office", OsStr::new("Tools")),
            "Microsoft Office"
        );
        assert_eq!(nested_group(0, "", OsStr::new("  ")), ROOT_GROUP);
    }

    #[test]
    fn path_key_is_case_and_separator_normalized_and_uses_fnv1a() {
        assert_eq!(fnv1a64(b"hello"), 0xa430_d846_80aa_bd0b);

        let canonical =
            Path::new(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Tools\Demo App.lnk");
        let variant = Path::new(
            "c:/programdata/microsoft/windows/start menu/programs/./admin/../tools/demo app.LNK",
        );
        let extended = Path::new(
            r"\\?\C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Tools\Demo App.lnk",
        );

        assert_eq!(app_key(canonical), app_key(variant));
        assert_eq!(app_key(canonical), app_key(extended));
        assert_ne!(
            app_key(canonical),
            app_key(Path::new(r"C:\ProgramData\Tools\Demo App.lnk"))
        );
    }

    #[test]
    fn candidate_finalization_sorts_deduplicates_and_applies_a_bounded_limit() {
        let candidates = vec![
            app("key-b", "Beta", "Tools", r"C:\b.lnk"),
            app("key-a", "Alpha", "Tools", r"C:\a.lnk"),
            app("key-a-duplicate", "alpha", "tools", r"C:\copy.lnk"),
            app("key-b", "Beta copy", "Tools", r"C:\b-copy.lnk"),
            app("key-c", "Alpha", "Utilities", r"C:\c.lnk"),
        ];

        let apps = finalize_candidates(candidates, 2);

        assert_eq!(
            apps,
            vec![
                app("key-a", "Alpha", "Tools", r"C:\a.lnk"),
                app("key-c", "Alpha", "Utilities", r"C:\c.lnk"),
            ]
        );
        assert_eq!(effective_limit(0), 0);
        assert_eq!(effective_limit(usize::MAX), MAX_RESULTS);
    }

    #[test]
    fn remembered_names_win_when_a_later_entry_reuses_the_same_key() {
        let candidates = vec![
            app("same", "Alpha", "Tools", r"C:\a.lnk"),
            app("same", "Alpha copy", "Tools", r"C:\a-copy.lnk"),
        ];

        assert_eq!(
            finalize_candidates(candidates, 10),
            vec![app("same", "Alpha", "Tools", r"C:\a.lnk")]
        );
    }

    #[test]
    fn url_validation_only_accepts_bounded_http_and_https_urls() {
        for url in [
            "https://example.com",
            "HTTP://localhost:8080/path?q=1#result",
            "https://user@example.com/中文",
            "http://[::1]:8080/",
        ] {
            assert!(validate_url(url).is_ok(), "{url:?} should be accepted");
        }

        for url in [
            "",
            "ftp://example.com",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "https://",
            "https:///missing-host",
            "https://?query",
            "https://example.com/a b",
            "https://example.com/\nnext",
            "https://example.com\0",
            r"https://example.com\redirect",
        ] {
            assert!(validate_url(url).is_err(), "{url:?} should be rejected");
        }

        let too_long = format!("https://example.com/{}", "a".repeat(MAX_URL_BYTES));
        assert!(validate_url(&too_long).is_err());
    }

    #[test]
    fn path_syntax_requires_an_absolute_nul_free_path() {
        let mut with_nul = std::ffi::OsString::from("C:\\bad");
        with_nul.push("\0name");
        assert!(validate_open_path_syntax(Path::new(&with_nul)).is_err());
        assert!(validate_open_path_syntax(Path::new("")).is_err());

        #[cfg(windows)]
        {
            assert!(validate_open_path_syntax(Path::new(r"C:\Program Files\App.lnk")).is_ok());
            assert!(validate_open_path_syntax(Path::new(r"relative\App.lnk")).is_err());
        }

        #[cfg(not(windows))]
        {
            assert!(validate_open_path_syntax(Path::new("/opt/apps/App.lnk")).is_ok());
            assert!(validate_open_path_syntax(Path::new("relative/App.lnk")).is_err());
        }
    }

    fn synthetic_lnk(ansi_base: &str, ansi_suffix: &str, unicode: Option<(&str, &str)>) -> Vec<u8> {
        let mut header = vec![0u8; SHELL_LINK_HEADER_SIZE];
        header[0..4].copy_from_slice(&(SHELL_LINK_HEADER_SIZE as u32).to_le_bytes());
        header[4..20].copy_from_slice(&SHELL_LINK_CLSID);
        header[20..24].copy_from_slice(&0x02u32.to_le_bytes());

        let info_header_size: u32 = if unicode.is_some() { 0x24 } else { 0x1C };
        let base_offset = info_header_size as usize;
        let suffix_offset = base_offset + ansi_base.len() + 1;
        let ansi_len = ansi_base.len() + 1 + ansi_suffix.len() + 1;
        let mut info_tail = Vec::new();
        info_tail.extend_from_slice(ansi_base.as_bytes());
        info_tail.push(0);
        info_tail.extend_from_slice(ansi_suffix.as_bytes());
        info_tail.push(0);

        let (unicode_base_offset, unicode_suffix_offset) = if let Some((base, suffix)) = unicode {
            let base_pos = base_offset + ansi_len;
            let suffix_pos = base_pos + base.encode_utf16().count() * 2 + 2;
            for unit in base.encode_utf16().chain(std::iter::once(0)) {
                info_tail.extend_from_slice(&unit.to_le_bytes());
            }
            for unit in suffix.encode_utf16().chain(std::iter::once(0)) {
                info_tail.extend_from_slice(&unit.to_le_bytes());
            }
            (base_pos as u32, suffix_pos as u32)
        } else {
            (0, 0)
        };

        let info_size = info_header_size as usize + info_tail.len();
        let mut info = Vec::with_capacity(info_size);
        info.extend_from_slice(&(info_size as u32).to_le_bytes());
        info.extend_from_slice(&info_header_size.to_le_bytes());
        info.extend_from_slice(&0x01u32.to_le_bytes());
        info.extend_from_slice(&(info_header_size).to_le_bytes());
        info.extend_from_slice(&(base_offset as u32).to_le_bytes());
        info.extend_from_slice(&0u32.to_le_bytes());
        info.extend_from_slice(&(suffix_offset as u32).to_le_bytes());
        if unicode.is_some() {
            info.extend_from_slice(&unicode_base_offset.to_le_bytes());
            info.extend_from_slice(&unicode_suffix_offset.to_le_bytes());
        }
        info.extend_from_slice(&info_tail);

        header.extend_from_slice(&info);
        header
    }

    #[test]
    fn lnk_parser_reads_local_target_from_link_info() {
        let plain = synthetic_lnk(r"C:\apps\Demo.exe", "", None);
        assert_eq!(
            lnk_local_target(&plain),
            Some(std::path::PathBuf::from(r"C:\apps\Demo.exe"))
        );

        let with_suffix = synthetic_lnk(r"C:\apps", r"\Demo.exe", None);
        assert_eq!(
            lnk_local_target(&with_suffix),
            Some(std::path::PathBuf::from(r"C:\apps\Demo.exe"))
        );

        let unicode = synthetic_lnk(r"C:\fallback\app.exe", "", Some((r"C:\应用\工具.exe", "")));
        assert_eq!(
            lnk_local_target(&unicode),
            Some(std::path::PathBuf::from(r"C:\应用\工具.exe"))
        );

        assert_eq!(lnk_local_target(b"not a shell link"), None);
        let mut no_link_info = synthetic_lnk(r"C:\apps\Demo.exe", "", None);
        no_link_info[20..24].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(lnk_local_target(&no_link_info), None);
        let mut gbk_base = synthetic_lnk(r"C:\apps\Demo.exe", "", None);
        let gbk_pos = gbk_base.len() - r"C:\apps\Demo.exe".len() - 2;
        gbk_base[gbk_pos] = 0xB2;
        gbk_base[gbk_pos + 1] = 0xE2;
        assert_eq!(lnk_local_target(&gbk_base), None);
    }

    #[test]
    fn url_parser_handles_local_file_urls_and_ignores_web_urls() {
        assert_eq!(
            url_shortcut_target(
                b"[InternetShortcut]\r\nURL=file:///C:/Users/Yang/Desktop/demo%20file.txt\r\n"
            ),
            Some(std::path::PathBuf::from(
                r"C:\Users\Yang\Desktop\demo file.txt"
            ))
        );
        assert_eq!(
            url_shortcut_target(b"URL=file://localhost/C:/tools/app.exe\n"),
            Some(std::path::PathBuf::from(r"C:\tools\app.exe"))
        );
        assert_eq!(
            url_shortcut_target(b"URL=C:\\tools\\app.exe\n"),
            Some(std::path::PathBuf::from(r"C:\tools\app.exe"))
        );
        assert_eq!(
            url_shortcut_target(b"[InternetShortcut]\nURL=https://example.com\n"),
            None
        );
        assert_eq!(
            url_shortcut_target("URL=file:///C:/应用/工具.exe".as_bytes()),
            Some(std::path::PathBuf::from(r"C:\应用\工具.exe"))
        );
    }

    #[test]
    fn shortcut_target_missing_detects_dead_targets_only_for_existing_shortcuts() {
        let unique = format!(
            "pipit-shortcut-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        );
        let directory = std::env::temp_dir().join(unique);
        fs::create_dir_all(&directory).unwrap();

        let dead_lnk = directory.join("dead.lnk");
        fs::write(
            &dead_lnk,
            synthetic_lnk(r"C:\pipit-missing\ghost.exe", "", None),
        )
        .unwrap();
        assert!(shortcut_target_missing(&dead_lnk));

        let dead_url = directory.join("dead.url");
        fs::write(
            &dead_url,
            b"[InternetShortcut]\r\nURL=C:\\pipit-missing\\ghost.exe\r\n",
        )
        .unwrap();
        assert!(shortcut_target_missing(&dead_url));

        let live_url = directory.join("live.url");
        fs::write(
            &live_url,
            b"[InternetShortcut]\r\nURL=https://example.com\r\n",
        )
        .unwrap();
        assert!(!shortcut_target_missing(&live_url));

        let text = directory.join("notes.txt");
        fs::write(
            &text,
            synthetic_lnk(r"C:\pipit-missing\ghost.exe", "", None),
        )
        .unwrap();
        assert!(!shortcut_target_missing(&text));
        assert!(!shortcut_target_missing(&directory.join("missing.lnk")));

        let _ = fs::remove_dir_all(&directory);
    }
}
