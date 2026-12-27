//! Incremental, file-level auto-update core.
//!
//! The release pipeline publishes `update-manifest.txt` alongside the release
//! assets. The manifest lists every installed file with its expected SHA-256
//! and size plus the asset name to download from GitHub Releases. An update
//! check compares the manifest version with the running version, hashes the
//! installed files, and plans to download only the files whose local SHA-256
//! differs (or that are missing). Downloads are bounded, verified by size and
//! SHA-256, staged under `<data_dir>/update/<version>/`, and applied in place
//! with `.old` backups that roll back on failure and are cleaned up on the
//! next check.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use crate::bundled_plugins::compare_versions;
use crate::cli::UpdateSubcommand;
use crate::host::KernelHost;
use pipit_protocol::view::{UpdateCheckSummary, UpdateInstallSummary, UpdateUiSnapshot};

/// Where the release pipeline publishes the latest update manifest.
pub const MANIFEST_URL: &str =
    "https://github.com/Floating-Dreaming/pipit/releases/latest/download/update-manifest.txt";
/// Prefix for release asset downloads: `<prefix>/<tag>/<asset>`.
pub const RELEASE_ASSET_BASE_URL: &str =
    "https://github.com/Floating-Dreaming/pipit/releases/download";
/// Required first line of every manifest.
pub const MANIFEST_HEADER: &str = "pipit-update-manifest v1";

pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
pub const MAX_MANIFEST_FILES: usize = 32;
/// Upper bound for a single release asset (and the download transfer cap).
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Extra bytes allowed beyond the declared size so a truncated or oversized
/// response is detected by the size check instead of being silently cut off.
pub const DOWNLOAD_SLACK_BYTES: u64 = 1024;
pub const HTTP_TIMEOUT_MS: u32 = 15_000;
pub const MAX_REDIRECTS: u32 = 5;

const MAX_RELATIVE_PATH_BYTES: usize = 256;
const MAX_RELATIVE_PATH_COMPONENTS: usize = 8;
const MAX_VERSION_BYTES: usize = 32;
const MAX_TAG_BYTES: usize = 64;
const MAX_ASSET_BYTES: usize = 128;
const MAX_STAGING_DEPTH: usize = 4;

/// One installed file entry from the update manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestFile {
    /// Install-relative path using `/` separators (e.g. `pipit.exe` or
    /// `plugin-packages/com.pipit.agent-sessions.pipitpkg`).
    pub path: String,
    /// Lowercase hex SHA-256 of the released file.
    pub sha256: String,
    /// Exact byte length of the released file.
    pub size: u64,
    /// Release asset name to download for this file.
    pub asset: String,
}

/// Parsed `pipit-update-manifest v1` document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateManifest {
    pub version: String,
    pub tag: String,
    pub files: Vec<ManifestFile>,
}

fn manifest_error(detail: &str) -> String {
    format!("更新清单格式错误：{detail}")
}

fn validate_version(version: &str) -> Result<(), String> {
    if version.is_empty() || version.len() > MAX_VERSION_BYTES {
        return Err(format!("版本号无效：{version}"));
    }
    for segment in version.split('.') {
        if segment.is_empty()
            || !segment.bytes().all(|byte| byte.is_ascii_digit())
            || segment.parse::<u64>().is_err()
        {
            return Err(format!("版本号无效：{version}"));
        }
    }
    Ok(())
}

fn validate_tag(tag: &str) -> Result<(), String> {
    if tag.is_empty()
        || tag.len() > MAX_TAG_BYTES
        || tag.starts_with('.')
        || tag.ends_with('.')
        || tag.contains("..")
        || !tag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    {
        return Err(format!("版本标签无效：{tag}"));
    }
    Ok(())
}

fn validate_sha256(sha256: &str) -> Result<(), String> {
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(format!("SHA-256 无效：{sha256}"));
    }
    Ok(())
}

fn validate_asset(asset: &str) -> Result<(), String> {
    if asset.is_empty()
        || asset.len() > MAX_ASSET_BYTES
        || asset == "."
        || asset == ".."
        || !asset
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    {
        return Err(format!("资源文件名无效：{asset}"));
    }
    Ok(())
}

fn is_reserved_windows_name(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    if upper.len() == 4
        && (upper.starts_with("COM") || upper.starts_with("LPT"))
        && upper.as_bytes()[3].is_ascii_digit()
        && upper.as_bytes()[3] != b'0'
    {
        return true;
    }
    false
}

/// Validates an install-relative path from a manifest (or a staging tree):
/// forward-slash separated, no absolute prefix, no `..`/`.` components, no
/// backslashes, no Windows-reserved characters or device names.
fn validate_relative_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > MAX_RELATIVE_PATH_BYTES {
        return Err(format!("文件路径无效：{path}"));
    }
    if path.starts_with('/') || path.ends_with('/') || path.contains('\\') {
        return Err(format!("文件路径无效：{path}"));
    }
    if !path
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'/'))
    {
        return Err(format!("文件路径包含非法字符：{path}"));
    }
    let components: Vec<&str> = path.split('/').collect();
    if components.len() > MAX_RELATIVE_PATH_COMPONENTS {
        return Err(format!("文件路径层级过深：{path}"));
    }
    for component in components {
        if component.is_empty() || component == "." || component == ".." {
            return Err(format!("文件路径无效：{path}"));
        }
        if component.ends_with('.') || component.ends_with(' ') {
            return Err(format!("文件路径无效：{path}"));
        }
        let stem = component.split('.').next().unwrap_or(component);
        if is_reserved_windows_name(stem) {
            return Err(format!("文件路径使用了保留名称：{path}"));
        }
    }
    Ok(())
}

fn resolve_relative_path(root: &Path, relative: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for component in relative.split('/') {
        path.push(component);
    }
    path
}

/// Parses `key=value` tokens of one manifest line. Rejects tokens without
/// `=`, empty keys, and duplicate keys within the same line.
fn parse_tokens(line: &str, line_number: usize) -> Result<Vec<(&str, &str)>, String> {
    let mut tokens: Vec<(&str, &str)> = Vec::new();
    for token in line.split_whitespace() {
        let (key, value) = token
            .split_once('=')
            .ok_or_else(|| manifest_error(&format!("第 {line_number} 行包含无效字段：{token}")))?;
        if key.is_empty() {
            return Err(manifest_error(&format!("第 {line_number} 行包含空字段名")));
        }
        if tokens.iter().any(|(existing, _)| *existing == key) {
            return Err(manifest_error(&format!(
                "第 {line_number} 行重复字段：{key}"
            )));
        }
        tokens.push((key, value));
    }
    Ok(tokens)
}

impl UpdateManifest {
    /// Parses and validates a manifest. Every token order within a line is
    /// accepted; `version`/`tag` lines may appear in any order after the
    /// header.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_MANIFEST_BYTES {
            return Err(manifest_error("清单超过大小上限"));
        }
        if text.is_empty() {
            return Err(manifest_error("清单为空"));
        }
        if text.contains('\r') {
            return Err(manifest_error("清单必须使用 LF 换行"));
        }
        let mut lines: Vec<&str> = text.split('\n').collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        let header = lines
            .first()
            .copied()
            .ok_or_else(|| manifest_error("缺少清单头"))?;
        if header != MANIFEST_HEADER {
            return Err(manifest_error("清单头无效"));
        }

        let mut version: Option<String> = None;
        let mut tag: Option<String> = None;
        let mut files: Vec<ManifestFile> = Vec::new();
        let mut seen_paths: HashSet<String> = HashSet::new();

        for (index, line) in lines.iter().enumerate().skip(1) {
            let line_number = index + 1;
            if line.trim().is_empty() {
                return Err(manifest_error(&format!("第 {line_number} 行为空行")));
            }
            let tokens = parse_tokens(line, line_number)?;
            let is_file_line = tokens.iter().any(|(key, _)| *key == "file");
            if is_file_line {
                let mut path: Option<&str> = None;
                let mut sha256: Option<&str> = None;
                let mut size: Option<&str> = None;
                let mut asset: Option<&str> = None;
                for (key, value) in &tokens {
                    match *key {
                        "file" => path = Some(value),
                        "sha256" => sha256 = Some(value),
                        "size" => size = Some(value),
                        "asset" => asset = Some(value),
                        other => {
                            return Err(manifest_error(&format!(
                                "第 {line_number} 行包含未知字段：{other}"
                            )));
                        }
                    }
                }
                let invalid =
                    |detail: String| manifest_error(&format!("第 {line_number} 行：{detail}"));
                let path = path.ok_or_else(|| invalid("缺少 file 字段".to_owned()))?;
                let sha256 = sha256.ok_or_else(|| invalid("缺少 sha256 字段".to_owned()))?;
                let size = size.ok_or_else(|| invalid("缺少 size 字段".to_owned()))?;
                let asset = asset.ok_or_else(|| invalid("缺少 asset 字段".to_owned()))?;
                validate_relative_path(path).map_err(invalid)?;
                validate_sha256(sha256).map_err(invalid)?;
                validate_asset(asset).map_err(invalid)?;
                if size.is_empty() || !size.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(invalid(format!("size 字段无效：{size}")));
                }
                let size = size
                    .parse::<u64>()
                    .map_err(|_| invalid(format!("size 字段无效：{size}")))?;
                if size == 0 || size > MAX_FILE_BYTES {
                    return Err(invalid(format!("文件大小超出允许范围：{size}")));
                }
                if files.len() >= MAX_MANIFEST_FILES {
                    return Err(manifest_error(&format!(
                        "文件数量超过上限（{MAX_MANIFEST_FILES}）"
                    )));
                }
                if !seen_paths.insert(path.to_ascii_lowercase()) {
                    return Err(manifest_error(&format!("重复的文件路径：{path}")));
                }
                files.push(ManifestFile {
                    path: path.to_owned(),
                    sha256: sha256.to_owned(),
                    size,
                    asset: asset.to_owned(),
                });
            } else {
                for (key, value) in &tokens {
                    match *key {
                        "version" => {
                            if version.is_some() {
                                return Err(manifest_error(&format!(
                                    "第 {line_number} 行重复字段：version"
                                )));
                            }
                            validate_version(value).map_err(|detail| {
                                manifest_error(&format!("第 {line_number} 行：{detail}"))
                            })?;
                            version = Some((*value).to_owned());
                        }
                        "tag" => {
                            if tag.is_some() {
                                return Err(manifest_error(&format!(
                                    "第 {line_number} 行重复字段：tag"
                                )));
                            }
                            validate_tag(value).map_err(|detail| {
                                manifest_error(&format!("第 {line_number} 行：{detail}"))
                            })?;
                            tag = Some((*value).to_owned());
                        }
                        other => {
                            return Err(manifest_error(&format!(
                                "第 {line_number} 行包含未知字段：{other}"
                            )));
                        }
                    }
                }
            }
        }

        let version = version.ok_or_else(|| manifest_error("缺少 version 字段"))?;
        let tag = tag.ok_or_else(|| manifest_error("缺少 tag 字段"))?;
        Ok(Self {
            version,
            tag,
            files,
        })
    }

    /// Formats the manifest in the canonical wire format (UTF-8, LF).
    pub fn format(&self) -> String {
        let mut output = String::new();
        output.push_str(MANIFEST_HEADER);
        output.push('\n');
        output.push_str(&format!("version={}\ntag={}\n", self.version, self.tag));
        for file in &self.files {
            output.push_str(&format!(
                "file={} sha256={} size={} asset={}\n",
                file.path, file.sha256, file.size, file.asset
            ));
        }
        output
    }

    pub fn file(&self, path: &str) -> Option<&ManifestFile> {
        self.files.iter().find(|file| file.path == path)
    }

    pub fn asset_url(&self, asset: &str) -> Result<String, String> {
        asset_download_url(&self.tag, asset)
    }
}

/// Builds the GitHub Releases asset download URL for `tag`/`asset`.
pub fn asset_download_url(tag: &str, asset: &str) -> Result<String, String> {
    validate_tag(tag)?;
    validate_asset(asset)?;
    Ok(format!("{RELEASE_ASSET_BASE_URL}/{tag}/{asset}"))
}

/// Why a manifest file needs to be downloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileChange {
    /// The installed file does not exist.
    Missing,
    /// The installed file exists but differs in size or SHA-256 (or is not a
    /// regular file).
    Modified,
}

/// A single file selected for download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedFile {
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub asset: String,
    pub change: FileChange,
}

/// Result of an update check: version comparison plus the incremental plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateCheck {
    pub current_version: String,
    pub latest_version: String,
    pub tag: String,
    /// True when the manifest version is newer than `current_version`.
    pub available: bool,
    /// Only the files that must be downloaded (changed or missing locally).
    pub files: Vec<PlannedFile>,
    /// Manifest files that already match locally and are skipped.
    pub unchanged_files: usize,
    /// Sum of `size` over `files`.
    pub total_bytes: u64,
}

impl UpdateCheck {
    /// Plain UI-facing summary (versions and change counts only).
    pub fn summary(&self) -> UpdateCheckSummary {
        UpdateCheckSummary {
            current_version: self.current_version.clone(),
            latest_version: self.latest_version.clone(),
            tag: self.tag.clone(),
            available: self.available,
            file_count: self.files.len(),
            total_bytes: self.total_bytes,
        }
    }
}

/// `<data_dir>/update`, the parent of per-version staging directories.
pub fn update_root_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("update")
}

/// Staging directory for a specific release version under `update_root`.
pub fn staging_dir_for(update_root: &Path, version: &str) -> PathBuf {
    update_root.join(version)
}

/// Runtime phase of the in-app updater. The shell owns one of these in its
/// app state and converts it to a [`UpdateUiSnapshot`] for the About page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatePhase {
    /// No check has run in this session.
    Idle,
    /// A check is running on a background thread.
    Checking,
    /// The running version is current; the payload records the versions seen.
    UpToDate(UpdateCheckSummary),
    /// A newer release with downloadable files was found.
    Available(UpdateCheckSummary),
    /// Planned files are downloading, verifying and staging in the background.
    Downloading(UpdateCheckSummary),
    /// The staged update is verified and applies on the next restart.
    Staged { version: String, files: usize },
    /// The last operation failed; the string is the user-facing message.
    Failed(String),
}

/// Formats a byte count for the About page (B / KB / MB).
pub fn format_update_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let bytes_f = bytes as f64;
    if bytes_f >= MB {
        format!("{:.1} MB", bytes_f / MB)
    } else if bytes_f >= KB {
        format!("{:.1} KB", bytes_f / KB)
    } else {
        format!("{bytes} B")
    }
}

impl UpdatePhase {
    /// Maps a fresh check result to the next phase.
    pub fn from_check(check: &UpdateCheck) -> Self {
        let summary = check.summary();
        if check.available {
            Self::Available(summary)
        } else {
            Self::UpToDate(summary)
        }
    }

    /// Maps a background check result posted back to the UI thread.
    pub fn from_check_result(result: Result<UpdateCheckSummary, String>) -> Self {
        match result {
            Ok(summary) if summary.available => Self::Available(summary),
            Ok(summary) => Self::UpToDate(summary),
            Err(error) => Self::check_failed(&error),
        }
    }

    /// Maps a background install (download + verify + stage) result.
    pub fn from_install_result(result: Result<UpdateInstallSummary, String>) -> Self {
        match result {
            Ok(summary) => Self::Staged {
                version: summary.version,
                files: summary.files,
            },
            Err(error) => Self::install_failed(&error),
        }
    }

    pub fn check_failed(error: &str) -> Self {
        Self::Failed(format!("检查更新失败：{error}"))
    }

    pub fn install_failed(error: &str) -> Self {
        Self::Failed(format!("下载更新失败：{error}"))
    }

    pub fn apply_failed(error: &str) -> Self {
        Self::Failed(format!("应用更新失败：{error}"))
    }

    pub fn restart_failed(error: &str) -> Self {
        Self::Failed(format!(
            "更新已应用，但无法自动启动新版本（{error}）。请手动重启 Pipit。"
        ))
    }

    /// True while a background check or download is in flight.
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading(_))
    }

    /// UI-facing snapshot rendered by the About page controls.
    pub fn ui_snapshot(&self) -> UpdateUiSnapshot {
        let mut snapshot = UpdateUiSnapshot {
            status: String::new(),
            busy: false,
            available: false,
            downloading: false,
            staged: false,
            error: false,
        };
        match self {
            Self::Idle => snapshot.status = "尚未检查更新".to_owned(),
            Self::Checking => {
                snapshot.status = "正在检查更新…".to_owned();
                snapshot.busy = true;
            }
            Self::UpToDate(summary) => {
                snapshot.status = format!("已是最新版本 v{}", summary.current_version);
            }
            Self::Available(summary) => {
                snapshot.status = format!(
                    "发现新版本 v{}（当前 v{}）· {} 个文件 · {}",
                    summary.latest_version,
                    summary.current_version,
                    summary.file_count,
                    format_update_size(summary.total_bytes)
                );
                snapshot.available = true;
            }
            Self::Downloading(summary) => {
                snapshot.status = format!(
                    "正在下载并安装更新…（v{} · {} 个文件 · {}）",
                    summary.latest_version,
                    summary.file_count,
                    format_update_size(summary.total_bytes)
                );
                snapshot.busy = true;
                snapshot.downloading = true;
            }
            Self::Staged { version, files } => {
                snapshot.status = format!("更新已就绪，重启后生效（v{version} · {files} 个文件）");
                snapshot.staged = true;
            }
            Self::Failed(message) => {
                snapshot.status = message.clone();
                snapshot.error = true;
            }
        }
        snapshot
    }
}

/// Fetches and parses the latest update manifest through the installed host.
pub fn fetch_manifest() -> Result<UpdateManifest, String> {
    fetch_manifest_with_host(crate::host::host())
}

/// Same as [`fetch_manifest`] with an explicit host (used by tests).
pub fn fetch_manifest_with_host(host: &dyn KernelHost) -> Result<UpdateManifest, String> {
    let (status, body) = host.send_http_get_follow_redirects(
        MANIFEST_URL,
        HTTP_TIMEOUT_MS,
        MAX_MANIFEST_BYTES + 1,
        MAX_REDIRECTS,
    )?;
    if status == 404 {
        return Err("未找到更新清单（HTTP 404）".to_owned());
    }
    if status != 200 {
        return Err(format!("获取更新清单失败（HTTP {status}）"));
    }
    if body.len() > MAX_MANIFEST_BYTES {
        return Err("更新清单超过大小上限".to_owned());
    }
    let text = String::from_utf8(body).map_err(|_| "更新清单不是有效的 UTF-8".to_owned())?;
    UpdateManifest::parse(&text)
}

/// Returns the manifest files that are missing or differ locally, in manifest
/// order. Unchanged files are never included.
pub fn plan_update_files(
    install_dir: &Path,
    manifest: &UpdateManifest,
) -> Result<Vec<PlannedFile>, String> {
    let mut planned = Vec::new();
    for file in &manifest.files {
        let local = resolve_relative_path(install_dir, &file.path);
        let change = match std::fs::metadata(&local) {
            Ok(metadata) => {
                if !metadata.is_file() || metadata.len() != file.size {
                    Some(FileChange::Modified)
                } else {
                    let local_hash = sha256_file_hex(&local)?;
                    (local_hash != file.sha256).then_some(FileChange::Modified)
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(FileChange::Missing),
            Err(error) => return Err(format!("无法读取已安装文件 {}：{error}", file.path)),
        };
        if let Some(change) = change {
            planned.push(PlannedFile {
                path: file.path.clone(),
                sha256: file.sha256.clone(),
                size: file.size,
                asset: file.asset.clone(),
                change,
            });
        }
    }
    Ok(planned)
}

/// Checks GitHub Releases for a newer version and computes the incremental
/// download plan for the running installation.
pub fn check_for_update(install_dir: &Path, current_version: &str) -> Result<UpdateCheck, String> {
    check_for_update_with_host(crate::host::host(), install_dir, current_version)
}

/// Same as [`check_for_update`] with an explicit host (used by tests).
pub fn check_for_update_with_host(
    host: &dyn KernelHost,
    install_dir: &Path,
    current_version: &str,
) -> Result<UpdateCheck, String> {
    if !install_dir.is_dir() {
        return Err(format!("安装目录不存在：{}", install_dir.display()));
    }
    if compare_versions(current_version, current_version).is_none() {
        return Err(format!("当前版本号无效：{current_version}"));
    }
    cleanup_stale_backups(install_dir);
    let manifest = fetch_manifest_with_host(host)?;
    let ordering = compare_versions(&manifest.version, current_version).ok_or_else(|| {
        format!(
            "无法比较版本：当前 {current_version}，最新 {}",
            manifest.version
        )
    })?;
    let available = ordering == Ordering::Greater;
    let files = if available {
        plan_update_files(install_dir, &manifest)?
    } else {
        Vec::new()
    };
    let unchanged_files = manifest.files.len() - files.len();
    let total_bytes = files.iter().map(|file| file.size).sum();
    Ok(UpdateCheck {
        current_version: current_version.to_owned(),
        latest_version: manifest.version,
        tag: manifest.tag,
        available,
        files,
        unchanged_files,
        total_bytes,
    })
}

/// Downloads the planned files into `<update_root>/<version>/`, verifying size
/// and SHA-256 of every file, and returns the staging directory.
pub fn download_and_stage(check: &UpdateCheck, update_root: &Path) -> Result<PathBuf, String> {
    download_and_stage_with_host(crate::host::host(), check, update_root)
}

/// Same as [`download_and_stage`] with an explicit host (used by tests).
pub fn download_and_stage_with_host(
    host: &dyn KernelHost,
    check: &UpdateCheck,
    update_root: &Path,
) -> Result<PathBuf, String> {
    validate_version(&check.latest_version)?;
    validate_tag(&check.tag)?;
    if check.files.len() > MAX_MANIFEST_FILES {
        return Err("更新文件数量超过上限".to_owned());
    }
    let staging = staging_dir_for(update_root, &check.latest_version);
    if staging.exists() {
        std::fs::remove_dir_all(&staging)
            .map_err(|error| format!("无法清理旧的暂存目录：{error}"))?;
    }
    std::fs::create_dir_all(&staging).map_err(|error| format!("无法创建暂存目录：{error}"))?;

    let download_result = (|| -> Result<(), String> {
        for file in &check.files {
            validate_relative_path(&file.path)?;
            validate_sha256(&file.sha256)?;
            validate_asset(&file.asset)?;
            if file.size == 0 || file.size > MAX_FILE_BYTES {
                return Err(format!("文件 {} 大小超出允许范围", file.path));
            }
            let url = asset_download_url(&check.tag, &file.asset)?;
            let transfer_cap = file
                .size
                .saturating_add(DOWNLOAD_SLACK_BYTES)
                .min(MAX_FILE_BYTES);
            let max_bytes = usize::try_from(transfer_cap).unwrap_or(usize::MAX);
            let (status, body) = host.send_http_get_follow_redirects(
                &url,
                HTTP_TIMEOUT_MS,
                max_bytes,
                MAX_REDIRECTS,
            )?;
            if status != 200 {
                return Err(format!("下载 {} 失败（HTTP {status}）", file.path));
            }
            if body.len() as u64 != file.size {
                return Err(format!(
                    "下载的 {} 大小不匹配（期望 {} 字节，实际 {} 字节）",
                    file.path,
                    file.size,
                    body.len()
                ));
            }
            if sha256_hex(&body) != file.sha256 {
                return Err(format!("{} 校验失败：SHA-256 不匹配", file.path));
            }
            let destination = resolve_relative_path(&staging, &file.path);
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("无法创建暂存子目录：{error}"))?;
            }
            std::fs::write(&destination, &body)
                .map_err(|error| format!("无法写入暂存文件 {}：{error}", file.path))?;
        }
        Ok(())
    })();

    if let Err(error) = download_result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }
    Ok(staging)
}

/// Summary of files installed by [`apply_staged`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyReport {
    /// Install-relative paths that were replaced or added.
    pub files: Vec<String>,
}

#[derive(Debug)]
struct AppliedEntry {
    target: PathBuf,
    backup: Option<PathBuf>,
}

fn sibling_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.file_name().unwrap_or_default());
    name.push(suffix);
    path.with_file_name(name)
}

fn collect_staged_files(
    current: &Path,
    prefix: &str,
    depth: usize,
    files: &mut Vec<String>,
) -> Result<(), String> {
    if depth > MAX_STAGING_DEPTH {
        return Err("暂存目录层级过深".to_owned());
    }
    let entries =
        std::fs::read_dir(current).map_err(|error| format!("无法读取暂存目录：{error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("无法读取暂存目录项：{error}"))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "暂存文件名不是有效的 UTF-8".to_owned())?;
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        validate_relative_path(&relative)?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("无法读取暂存文件类型 {relative}：{error}"))?;
        if file_type.is_dir() {
            collect_staged_files(&entry.path(), &relative, depth + 1, files)?;
        } else if file_type.is_file() {
            if files.len() >= MAX_MANIFEST_FILES {
                return Err("暂存文件数量超过上限".to_owned());
            }
            files.push(relative);
        } else {
            return Err(format!("暂存目录包含不支持的文件类型：{relative}"));
        }
    }
    Ok(())
}

/// Writes the staged file into place. Tries a direct rename first and falls
/// back to copy + rename-in-place when staging and installation live on
/// different volumes.
fn install_staged_file(source: &Path, target: &Path) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("无法创建目录 {}：{error}", parent.display()))?;
    }
    match std::fs::rename(source, target) {
        Ok(()) => Ok(()),
        Err(rename_error) => {
            let temp = sibling_with_suffix(target, ".new");
            let _ = std::fs::remove_file(&temp);
            if let Err(copy_error) = std::fs::copy(source, &temp) {
                let _ = std::fs::remove_file(&temp);
                return Err(format!(
                    "无法写入 {}：{copy_error}（重命名失败：{rename_error}）",
                    target.display()
                ));
            }
            if let Err(error) = std::fs::rename(&temp, target) {
                let _ = std::fs::remove_file(&temp);
                return Err(format!("无法替换 {}：{error}", target.display()));
            }
            let _ = std::fs::remove_file(source);
            Ok(())
        }
    }
}

/// Restores backed-up targets in reverse order. Returns the first rollback
/// error if any target could not be restored.
fn rollback_entries(applied: &[AppliedEntry]) -> Option<String> {
    let mut first_error = None;
    for entry in applied.iter().rev() {
        match &entry.backup {
            Some(backup) => {
                if entry.target.exists()
                    && let Err(error) = std::fs::remove_file(&entry.target)
                {
                    first_error
                        .get_or_insert(format!("无法移除 {}：{error}", entry.target.display()));
                    continue;
                }
                if let Err(error) = std::fs::rename(backup, &entry.target) {
                    first_error
                        .get_or_insert(format!("无法恢复 {}：{error}", entry.target.display()));
                }
            }
            None => {
                if entry.target.exists() {
                    let _ = std::fs::remove_file(&entry.target);
                }
            }
        }
    }
    first_error
}

/// Applies the files staged in `staging_dir` into `install_dir`.
///
/// Existing targets are first renamed to `<name>.old` (Windows cannot
/// overwrite the running `pipit.exe`), then the staged file is moved into
/// place. On any failure every applied entry is rolled back from its `.old`
/// backup. Successful backups and the staging directory are removed on a
/// best-effort basis; backups that are still locked (the running executable)
/// are removed by [`cleanup_stale_backups`] on the next check or start.
pub fn apply_staged(staging_dir: &Path, install_dir: &Path) -> Result<ApplyReport, String> {
    if !install_dir.is_dir() {
        return Err(format!("安装目录不存在：{}", install_dir.display()));
    }
    match std::fs::metadata(staging_dir) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(format!("暂存路径不是目录：{}", staging_dir.display())),
        Err(error) => return Err(format!("暂存目录不可用：{error}")),
    }
    cleanup_stale_backups(install_dir);

    let mut files = Vec::new();
    collect_staged_files(staging_dir, "", 0, &mut files)?;
    files.sort();

    let mut applied: Vec<AppliedEntry> = Vec::with_capacity(files.len());
    for relative in &files {
        let source = resolve_relative_path(staging_dir, relative);
        let target = resolve_relative_path(install_dir, relative);
        let backup = if target.exists() {
            let backup = sibling_with_suffix(&target, ".old");
            let _ = std::fs::remove_file(&backup);
            if let Err(error) = std::fs::rename(&target, &backup) {
                let rollback_error = rollback_entries(&applied);
                let mut message = format!("无法备份已安装文件 {relative}：{error}");
                if let Some(rollback_error) = rollback_error {
                    message.push_str(&format!("；回滚失败：{rollback_error}"));
                }
                return Err(message);
            }
            Some(backup)
        } else {
            None
        };
        let entry = AppliedEntry {
            target: target.clone(),
            backup,
        };
        if let Err(error) = install_staged_file(&source, &target) {
            let mut rollback_list = applied;
            rollback_list.push(entry);
            let rollback_error = rollback_entries(&rollback_list);
            let mut message = format!("应用更新文件 {relative} 失败：{error}");
            if let Some(rollback_error) = rollback_error {
                message.push_str(&format!("；回滚失败：{rollback_error}"));
            }
            return Err(message);
        }
        applied.push(entry);
    }

    for entry in &applied {
        if let Some(backup) = &entry.backup {
            let _ = std::fs::remove_file(backup);
        }
    }
    let _ = std::fs::remove_dir_all(staging_dir);
    Ok(ApplyReport { files })
}

/// Removes leftover `.old` / `.new` staging artifacts beside the installed
/// executables and inside `plugin-packages`. Only those two locations are
/// scanned, so a portable executable placed in an arbitrary directory cannot
/// touch unrelated files. Failures (for example a still-locked running
/// executable) are ignored.
pub fn cleanup_stale_backups(install_dir: &Path) {
    let directories = [
        install_dir.to_path_buf(),
        install_dir.join("plugin-packages"),
    ];
    for directory in directories {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !(name.ends_with(".old") || name.ends_with(".new")) {
                continue;
            }
            let is_file = entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false);
            if is_file {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// Outcome of a `pipit update ...` CLI command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateCommandOutcome {
    /// Already on the latest (or a newer) version.
    UpToDate,
    /// `update check` found a newer release (CLI exit code 2).
    UpdateAvailable,
    /// `update install` downloaded, verified, staged and applied the update.
    Installed,
}

/// Human-readable summary printed by `pipit update check` / `install`.
pub fn format_update_check(check: &UpdateCheck) -> String {
    let mut output = String::new();
    output.push_str(&format!("当前版本：{}\n", check.current_version));
    output.push_str(&format!("最新版本：{}\n", check.latest_version));
    if !check.available {
        output.push_str("已是最新版本。\n");
        return output;
    }
    if check.files.is_empty() {
        output.push_str(&format!(
            "可更新：{}（{}），无需下载文件（仅版本号变化）。\n",
            check.latest_version, check.tag
        ));
        return output;
    }
    output.push_str(&format!(
        "可更新：{}（{}），需下载 {} 个文件，共 {} 字节：\n",
        check.latest_version,
        check.tag,
        check.files.len(),
        check.total_bytes
    ));
    for file in &check.files {
        let reason = match file.change {
            FileChange::Missing => "缺失",
            FileChange::Modified => "已修改",
        };
        output.push_str(&format!(
            "  {}（{}，{} 字节）\n",
            file.path, reason, file.size
        ));
    }
    output
}

/// Runs `pipit update check` / `pipit update install` using the installed
/// host. `install_dir` is the directory containing the running executable.
pub fn run_update_cli(
    subcmd: UpdateSubcommand,
    install_dir: &Path,
    current_version: &str,
) -> Result<UpdateCommandOutcome, String> {
    run_update_cli_with_host(crate::host::host(), subcmd, install_dir, current_version)
}

/// Same as [`run_update_cli`] with an explicit host (used by tests).
pub fn run_update_cli_with_host(
    host: &dyn KernelHost,
    subcmd: UpdateSubcommand,
    install_dir: &Path,
    current_version: &str,
) -> Result<UpdateCommandOutcome, String> {
    let check = check_for_update_with_host(host, install_dir, current_version)?;
    match subcmd {
        UpdateSubcommand::Check => {
            print!("{}", format_update_check(&check));
            Ok(if check.available {
                UpdateCommandOutcome::UpdateAvailable
            } else {
                UpdateCommandOutcome::UpToDate
            })
        }
        UpdateSubcommand::Install => {
            print!("{}", format_update_check(&check));
            if !check.available {
                return Ok(UpdateCommandOutcome::UpToDate);
            }
            let data_dir = host
                .data_dir()
                .ok_or_else(|| "找不到 Pipit 数据目录".to_owned())?;
            let staging = download_and_stage_with_host(host, &check, &update_root_dir(&data_dir))?;
            let report = apply_staged(&staging, install_dir)?;
            println!(
                "更新已应用：{} → {}（{} 个文件）。请重启 Pipit 使更新生效。",
                check.current_version,
                check.latest_version,
                report.files.len()
            );
            Ok(UpdateCommandOutcome::Installed)
        }
    }
}

/// Incremental SHA-256 hasher (pure Rust, no external dependencies).
#[derive(Clone)]
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_len: u64,
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut schedule = [0u32; 64];
    let (first_words, _) = block.as_chunks::<4>();
    for (index, chunk) in first_words.iter().enumerate() {
        schedule[index] = u32::from_be_bytes(*chunk);
    }
    for index in 16..64 {
        let s0 = schedule[index - 15].rotate_right(7)
            ^ schedule[index - 15].rotate_right(18)
            ^ (schedule[index - 15] >> 3);
        let s1 = schedule[index - 2].rotate_right(17)
            ^ schedule[index - 2].rotate_right(19)
            ^ (schedule[index - 2] >> 10);
        schedule[index] = schedule[index - 16]
            .wrapping_add(s0)
            .wrapping_add(schedule[index - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (&constant, &word) in SHA256_K.iter().zip(schedule.iter()) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(constant)
            .wrapping_add(word);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buffer: [0; 64],
            buffer_len: 0,
            total_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buffer_len > 0 {
            let take = (64 - self.buffer_len).min(data.len());
            self.buffer[self.buffer_len..self.buffer_len + take].copy_from_slice(&data[..take]);
            self.buffer_len += take;
            data = &data[take..];
            if self.buffer_len == 64 {
                let block = self.buffer;
                sha256_compress(&mut self.state, &block);
                self.buffer_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            sha256_compress(&mut self.state, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffer_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buffer[self.buffer_len] = 0x80;
        self.buffer_len += 1;
        if self.buffer_len > 56 {
            self.buffer[self.buffer_len..].fill(0);
            let block = self.buffer;
            sha256_compress(&mut self.state, &block);
            self.buffer = [0; 64];
            self.buffer_len = 0;
        }
        self.buffer[self.buffer_len..56].fill(0);
        self.buffer[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buffer;
        sha256_compress(&mut self.state, &block);
        let mut digest = [0u8; 32];
        let (digest_words, _) = digest.as_chunks_mut::<4>();
        for (chunk, word) in digest_words.iter_mut().zip(self.state) {
            *chunk = word.to_be_bytes();
        }
        digest
    }
}

fn encode_hex(digest: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut output = String::with_capacity(64);
    for byte in digest {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

/// Returns the lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    encode_hex(&hasher.finalize())
}

/// Streams `path` and returns its lowercase hex SHA-256.
pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path)
        .map_err(|error| format!("无法读取 {}：{error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("无法读取 {}：{error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(encode_hex(&hasher.finalize()))
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
