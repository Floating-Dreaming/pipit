//! macOS application discovery and path opening through Launch Services.

use std::{
    collections::HashSet,
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

const ROOT_GROUP: &str = "应用程序";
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
    let limit = limit.min(MAX_RESULTS);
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
    finalize_candidates(candidates, limit)
}

fn mac_open(args: &[&OsStr]) -> Result<(), String> {
    let status = std::process::Command::new("/usr/bin/open")
        .args(args)
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("open failed: {status}"))
    }
}

pub fn open_path(path: &Path) -> Result<(), String> {
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }
    mac_open(&[path.as_os_str()])
}

pub fn reveal_path(path: &Path) -> Result<(), String> {
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }
    mac_open(&[OsStr::new("-R"), path.as_os_str()])
}

pub fn open_path_as_admin(path: &Path) -> Result<(), String> {
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }
    Err("elevated launch is not implemented by the macOS adapter".to_owned())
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
    let selection = crate::terminal::select_installed_terminal(false)?;
    let args = crate::terminal::build_open_directory_args(&selection, working_directory)?;
    let args = args.iter().map(|arg| arg.as_os_str()).collect::<Vec<_>>();
    mac_open(&args)
}

pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
    validate_open_path_syntax(path)?;
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }
    Err("moving files to the Trash is not implemented by the macOS adapter".to_owned())
}

pub fn open_url(url: &str) -> Result<(), String> {
    validate_url(url)?;
    mac_open(&[OsStr::new(url)])
}

/// `.lnk` and `.url` target inspection is Windows-specific.
pub fn shortcut_target_missing(_path: &Path) -> bool {
    false
}

#[derive(Default)]
struct ScanBudget {
    directories: usize,
    entries: usize,
}

fn application_roots() -> Vec<PathBuf> {
    let mut roots = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Library/CoreServices/Applications"),
    ];
    if let Some(home) = env::var_os("HOME") {
        roots.push(PathBuf::from(home).join("Applications"));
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
        if file_type.is_symlink() || entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir()
            && path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
        {
            if path.join("Contents/Info.plist").is_file()
                && let Some(name) = path.file_stem()
            {
                candidates.push(InstalledApp {
                    key: app_key(&path),
                    name: name.to_string_lossy().into_owned(),
                    group: group.to_owned(),
                    path,
                });
            }
            continue;
        }
        if file_type.is_dir() && depth < MAX_SCAN_DEPTH {
            let next_group = nested_group(depth, group, &entry.file_name());
            scan_directory(&path, &next_group, depth + 1, budget, candidates);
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

fn validate_open_path_syntax(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("path is empty".to_owned());
    }
    if path.to_string_lossy().contains('\0') {
        return Err("path contains an embedded NUL".to_owned());
    }
    if !path.is_absolute() {
        return Err("path must be absolute".to_owned());
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_validation_accepts_http_and_rejects_unsafe_shapes() {
        assert!(validate_url("https://example.com/path").is_ok());
        assert!(validate_url("file:///tmp/test").is_err());
        assert!(validate_url("https://example.com\n").is_err());
        assert!(validate_url("https://").is_err());
    }

    #[test]
    fn path_validation_requires_an_absolute_bounded_path() {
        assert!(validate_open_path_syntax(Path::new("/Applications")).is_ok());
        assert!(validate_open_path_syntax(Path::new("relative")).is_err());
    }

    #[test]
    fn scan_stops_at_bundles_and_skips_hidden_directories() {
        let root = env::temp_dir().join(format!("pipit-macos-apps-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for item in [
            "Tools/Example.app",
            "Tools/Example.app/Contents/Helper.app",
            ".hidden.app",
        ] {
            let contents = root.join(item).join("Contents");
            fs::create_dir_all(&contents).unwrap();
            fs::write(contents.join("Info.plist"), b"").unwrap();
        }

        let mut found = Vec::new();
        scan_directory(&root, ROOT_GROUP, 0, &mut ScanBudget::default(), &mut found);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Example");
        assert_eq!(found[0].group, "Tools");
    }
}
