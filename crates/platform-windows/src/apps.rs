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
const MAX_RESULTS: usize = 2_000;
const MAX_CANDIDATES: usize = 4_096;
const MAX_SCAN_DEPTH: usize = 4;
const MAX_DIRECTORIES: usize = 2_048;
const MAX_SCANNED_ENTRIES: usize = 20_000;
const MAX_ENTRIES_PER_DIRECTORY: usize = 2_000;
const MAX_URL_BYTES: usize = 2_048;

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
    for root in start_menu_roots() {
        scan_directory(&root, ROOT_GROUP, 0, &mut budget, &mut candidates);
        if candidates.len() >= MAX_CANDIDATES {
            break;
        }
    }

    finalize_candidates(candidates, limit)
}

pub fn open_path(path: &Path) -> Result<(), String> {
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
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

pub fn open_path_as_admin(path: &Path) -> Result<(), String> {
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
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
    std::process::Command::new("powershell.exe")
        .args(["-NoExit"])
        .current_dir(working_directory)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("failed to start PowerShell: {error}"))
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

fn start_menu_roots() -> Vec<PathBuf> {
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
            r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Microsoft Office\Excel.LNK",
        );
        let app = app_from_path(path, "Microsoft Office").unwrap();

        assert_eq!(app.name, "Excel");
        assert_eq!(app.group, "Microsoft Office");
        assert_eq!(app.path, path);
        assert!(app.key.starts_with("app-"));
        assert_eq!(app.key.len(), 4 + 16);

        assert!(
            app_from_path(
                Path::new(r"C:\ProgramData\Start Menu\Programs\notes.txt"),
                "Tools"
            )
            .is_none()
        );
        assert!(
            app_from_path(
                Path::new(r"C:\ProgramData\Start Menu\Programs\Read Me.url"),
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
}
