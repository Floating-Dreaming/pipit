use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const MAX_DEPTH: usize = 5;
const MAX_ENTRIES_PER_DIRECTORY: usize = 1_000;
const MAX_SCANNED_ENTRIES: usize = 60_000;
const MAX_DIRECTORIES: usize = 4_096;
const DEFAULT_LIMIT: usize = 6_000;
const MAX_CUSTOM_FOLDERS: usize = 32;
const FOLDERS_HEADER: &str = "# 每行写一个要搜索的绝对目录路径；以 # 开头的行为注释。\n# 修改后重启 Pipit 或执行“刷新文件索引”。\n";

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedFile {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    pub group: String,
    pub is_directory: bool,
    modified_at: u64,
}

#[derive(Default)]
struct Budget {
    scanned_entries: usize,
    visited_directories: usize,
    seen: HashSet<u64>,
}

pub fn scan_common_files(limit: usize) -> Vec<IndexedFile> {
    let limit = limit.min(DEFAULT_LIMIT);
    if limit == 0 {
        return Vec::new();
    }

    let mut results = Vec::new();
    let mut budget = Budget::default();
    for root in common_roots() {
        scan_directory(&root, &root, 0, MAX_DEPTH, &mut budget, &mut results);
        if results.len() >= limit || budget.scanned_entries >= MAX_SCANNED_ENTRIES {
            break;
        }
    }
    for root in extra_roots() {
        scan_directory(&root, &root, 0, MAX_DEPTH, &mut budget, &mut results);
        if results.len() >= limit || budget.scanned_entries >= MAX_SCANNED_ENTRIES {
            break;
        }
    }
    results.sort_by(|left, right| {
        right
            .modified_at
            .cmp(&left.modified_at)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.path.cmp(&right.path))
    });
    results.truncate(limit);
    results
}

pub fn search_roots() -> Vec<PathBuf> {
    let mut roots = common_roots();
    roots.extend(extra_roots());
    roots
}

pub fn profile_dir() -> Option<PathBuf> {
    crate::host::host().home_dir()
}

fn common_roots() -> Vec<PathBuf> {
    let Some(profile) = profile_dir() else {
        return Vec::new();
    };
    [
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        if cfg!(target_os = "macos") {
            "Movies"
        } else {
            "Videos"
        },
        "Music",
        "OneDrive",
    ]
    .into_iter()
    .map(|name| profile.join(name))
    .filter(|path| path.is_dir())
    .collect()
}

fn extra_roots() -> Vec<PathBuf> {
    let Some(base) = data_dir() else {
        return Vec::new();
    };
    let path = base.join("folders.txt");
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .take(64)
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .take(32)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_dir())
        .collect()
}

pub fn data_dir() -> Option<PathBuf> {
    crate::host::host().data_dir()
}

pub fn ensure_folders_file() -> Result<PathBuf, String> {
    let directory = ensure_data_dir()?;
    let path = directory.join("folders.txt");
    if !path.exists() {
        fs::write(&path, format!("{FOLDERS_HEADER}# D:\\Projects\n"))
            .map_err(|error| format!("unable to write {}: {error}", path.display()))?;
    }
    Ok(path)
}

pub fn list_custom_folders() -> Vec<String> {
    let Some(path) = data_dir().map(|dir| dir.join("folders.txt")) else {
        return Vec::new();
    };
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_custom_folders(&text)
}

pub fn add_custom_folder(raw: &str) -> Result<Vec<String>, String> {
    let path = ensure_folders_file()?;
    let text = fs::read_to_string(&path).unwrap_or_default();
    let folders = add_folder_to_list(&parse_custom_folders(&text), raw)?;
    write_custom_folders(&path, &folders)?;
    Ok(folders)
}

pub fn remove_custom_folder(raw: &str) -> Result<Vec<String>, String> {
    let path = ensure_folders_file()?;
    let text = fs::read_to_string(&path).unwrap_or_default();
    let folders = remove_folder_from_list(&parse_custom_folders(&text), raw);
    write_custom_folders(&path, &folders)?;
    Ok(folders)
}

fn parse_custom_folders(text: &str) -> Vec<String> {
    text.lines()
        .take(128)
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .take(MAX_CUSTOM_FOLDERS)
        .map(ToOwned::to_owned)
        .collect()
}

fn add_folder_to_list(existing: &[String], raw: &str) -> Result<Vec<String>, String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("请输入目录的绝对路径".to_owned());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("目录路径包含无效控制字符".to_owned());
    }
    let candidate = Path::new(trimmed);
    if !candidate.is_absolute() {
        return Err("请输入绝对路径，例如 D:\\Projects".to_owned());
    }
    if !candidate.is_dir() {
        return Err(format!("目录不存在：{trimmed}"));
    }
    let normalized = candidate.to_string_lossy().into_owned();
    let mut folders = existing.to_vec();
    if folders
        .iter()
        .any(|item| item.eq_ignore_ascii_case(&normalized))
    {
        return Ok(folders);
    }
    if folders.len() >= MAX_CUSTOM_FOLDERS {
        return Err(format!("自定义搜索目录最多 {MAX_CUSTOM_FOLDERS} 个"));
    }
    folders.push(normalized);
    Ok(folders)
}

fn remove_folder_from_list(existing: &[String], raw: &str) -> Vec<String> {
    let target = raw.trim();
    existing
        .iter()
        .filter(|item| !item.eq_ignore_ascii_case(target))
        .cloned()
        .collect()
}

fn write_custom_folders(path: &Path, folders: &[String]) -> Result<(), String> {
    let mut output = String::from(FOLDERS_HEADER);
    output.push_str("# D:\\Projects\n");
    for folder in folders {
        output.push_str(folder);
        output.push('\n');
    }
    let temp = path.with_extension("tmp");
    fs::write(&temp, output).map_err(|error| format!("无法写入目录配置：{error}"))?;
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(path);
        fs::rename(&temp, path).map_err(|error| format!("无法保存目录配置：{error}"))?;
    }
    Ok(())
}

pub fn ensure_data_dir() -> Result<PathBuf, String> {
    let directory =
        data_dir().ok_or_else(|| "the Pipit data directory is unavailable".to_owned())?;
    fs::create_dir_all(&directory)
        .map_err(|error| format!("unable to create {}: {error}", directory.display()))?;
    Ok(directory)
}

fn scan_directory(
    root: &Path,
    directory: &Path,
    depth: usize,
    max_depth: usize,
    budget: &mut Budget,
    results: &mut Vec<IndexedFile>,
) {
    if depth > max_depth
        || results.len() >= DEFAULT_LIMIT
        || budget.scanned_entries >= MAX_SCANNED_ENTRIES
        || budget.visited_directories >= MAX_DIRECTORIES
    {
        return;
    }
    budget.visited_directories += 1;

    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.take(MAX_ENTRIES_PER_DIRECTORY) {
        let Ok(entry) = entry else {
            continue;
        };
        budget.scanned_entries += 1;
        if budget.scanned_entries >= MAX_SCANNED_ENTRIES || results.len() >= DEFAULT_LIMIT {
            return;
        }

        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if should_skip_name(&name) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }

        let path = entry.path();
        let is_directory = file_type.is_dir();
        let metadata = entry.metadata().ok();
        let noise_directory = is_directory && is_noise_directory(&name);
        let display_name = if is_directory {
            name.into_owned()
        } else {
            path.file_stem()
                .unwrap_or(file_name.as_os_str())
                .to_string_lossy()
                .into_owned()
        };
        if display_name.trim().is_empty() {
            continue;
        }
        let group = root.file_name().map_or_else(
            || "文件".to_owned(),
            |value| value.to_string_lossy().into_owned(),
        );
        let id = (1_u64 << 63) | fnv1a64(path.to_string_lossy().to_lowercase().as_bytes());
        if !budget.seen.insert(id) {
            continue;
        }
        let modified_at = metadata
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |duration| duration.as_secs());
        if !noise_directory {
            results.push(IndexedFile {
                id,
                name: display_name,
                path: path.clone(),
                group,
                is_directory,
                modified_at,
            });
        }

        if is_directory {
            if noise_directory {
                continue;
            }
            scan_directory(root, &path, depth + 1, max_depth, budget, results);
        }
    }
}

fn should_skip_name(name: &str) -> bool {
    if name.starts_with('.') {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".tmp")
        || matches!(
            lower.as_str(),
            "appdata"
                | "node_modules"
                | "target"
                | "$recycle.bin"
                | "system volume information"
        )
        // Windows 外壳元数据文件：出现在每个用户目录里，
        // 会让 desktop / thumbs 之类的查询命中无关结果。
        || matches!(
            lower.as_str(),
            "desktop.ini" | "thumbs.db" | "ehthumbs.db" | "ntuser.dat" | "ntuser.ini"
        )
}

fn is_noise_directory(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("wxid_")
        || lower == "cache"
        || lower == "temp"
        || lower == "tmp"
        || lower == "logs"
        || lower == "crashpad"
        || lower == "gpucache"
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::{
        Budget, MAX_DEPTH, add_folder_to_list, is_noise_directory, parse_custom_folders,
        remove_folder_from_list, scan_directory, should_skip_name,
    };

    #[test]
    fn custom_folder_list_validates_deduplicates_and_removes() {
        let existing = parse_custom_folders("# comment\n\nC:\\Windows\n");
        assert_eq!(existing, vec!["C:\\Windows"]);
        assert!(add_folder_to_list(&existing, "relative\\dir").is_err());
        let root = std::env::temp_dir();
        let added = add_folder_to_list(&existing, &root.to_string_lossy()).unwrap();
        assert_eq!(added.len(), 2);
        #[cfg(windows)]
        {
            let deduped =
                add_folder_to_list(&added, &root.to_string_lossy().to_uppercase()).unwrap();
            assert_eq!(deduped.len(), 2);
            let removed = remove_folder_from_list(&deduped, &root.to_string_lossy());
            assert_eq!(removed, vec!["C:\\Windows"]);
        }
        #[cfg(not(windows))]
        {
            let removed = remove_folder_from_list(&added, &root.to_string_lossy());
            assert_eq!(removed, vec!["C:\\Windows"]);
        }
    }

    #[test]
    fn skips_noisy_directories_and_hidden_files() {
        assert!(should_skip_name("node_modules"));
        assert!(should_skip_name("target"));
        assert!(should_skip_name(".git"));
        assert!(should_skip_name("desktop.ini"));
        assert!(should_skip_name("Desktop.INI"));
        assert!(should_skip_name("Thumbs.db"));
        assert!(!should_skip_name("Report.pdf"));
        assert!(!should_skip_name("desktop-notes.txt"));
        assert!(is_noise_directory("wxid_abcdef"));
        assert!(is_noise_directory("Cache"));
        assert!(!is_noise_directory("Documents"));
    }

    #[test]
    fn scan_respects_depth_filters_and_keeps_stable_ids() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock should be after epoch")
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("pipit-file-index-{}-{nonce}", std::process::id()));
        let nested = root.join("项目");
        let skipped = root.join("node_modules");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&skipped).unwrap();
        fs::write(nested.join("报告.txt"), b"hello").unwrap();
        fs::write(root.join(".hidden"), b"secret").unwrap();
        fs::write(skipped.join("ignored.js"), b"ignored").unwrap();

        let mut budget = Budget::default();
        let mut results = Vec::new();
        scan_directory(&root, &root, 0, MAX_DEPTH, &mut budget, &mut results);

        assert!(results.iter().any(|entry| entry.name == "报告"));
        assert!(
            results
                .iter()
                .any(|entry| entry.name == "项目" && entry.is_directory)
        );
        assert!(!results.iter().any(|entry| entry.name.contains("ignored")));
        assert!(!results.iter().any(|entry| entry.name.contains("hidden")));
        let report_id = results
            .iter()
            .find(|entry| entry.name == "报告")
            .unwrap()
            .id;
        assert_ne!(report_id, 0);

        fs::remove_dir_all(&root).unwrap();
    }
}
