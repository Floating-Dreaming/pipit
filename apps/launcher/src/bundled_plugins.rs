//! Discovery and startup synchronization for first-party plugins shipped beside
//! the application executable.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::plugin_packages::{
    self, InstalledPlugin, PACKAGE_EXTENSION, PluginPackage, PluginRuntime,
};
use pipit_protocol::native::NativeTarget;

pub const BUNDLED_PLUGIN_IDS: [&str; 4] = [
    "com.pipit.agent-sessions",
    "com.pipit.developer-tools",
    "com.pipit.ide-projects",
    "com.pipit.system-tools",
];
pub const MAX_BUNDLED_ENTRIES: usize = 8;
const MAX_FAILURE_TEXT_CHARS: usize = 240;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundledSyncFailure {
    pub id: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BundledSyncReport {
    pub installed: Vec<String>,
    pub upgraded: Vec<String>,
    pub kept: Vec<String>,
    pub failed: Vec<BundledSyncFailure>,
}

impl BundledSyncReport {
    pub fn warning_message(&self) -> Option<String> {
        if self.failed.is_empty() {
            return None;
        }
        Some(format!(
            "随附插件同步警告：{}",
            self.failed
                .iter()
                .map(|failure| format!("{}（{}）", failure.id, failure.error))
                .collect::<Vec<_>>()
                .join("；")
        ))
    }
}

#[derive(Clone)]
struct BundledPackage {
    id: String,
    package: PluginPackage,
    bytes: Vec<u8>,
}

struct BundledDiscovery {
    packages: Vec<BundledPackage>,
    failures: Vec<BundledSyncFailure>,
}

fn bounded_failure(id: impl Into<String>, error: impl AsRef<str>) -> BundledSyncFailure {
    BundledSyncFailure {
        id: id.into(),
        error: error
            .as_ref()
            .trim()
            .chars()
            .take(MAX_FAILURE_TEXT_CHARS)
            .collect(),
    }
}

fn is_bundled_package_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(PACKAGE_EXTENSION))
}

fn discover_bundled_packages(bundled_dir: Option<&Path>) -> BundledDiscovery {
    let mut failures = Vec::new();
    let Some(dir) = bundled_dir else {
        return BundledDiscovery {
            packages: Vec::new(),
            failures,
        };
    };
    let metadata = match fs::symlink_metadata(dir) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return BundledDiscovery {
                packages: Vec::new(),
                failures,
            };
        }
        Err(error) => {
            failures.push(bounded_failure(
                "bundled-dir",
                format!("无法检查随附插件目录: {error}"),
            ));
            return BundledDiscovery {
                packages: Vec::new(),
                failures,
            };
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        failures.push(bounded_failure(
            "bundled-dir",
            "随附插件目录不是普通目录，已跳过",
        ));
        return BundledDiscovery {
            packages: Vec::new(),
            failures,
        };
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            failures.push(bounded_failure(
                "bundled-dir",
                format!("无法读取随附插件目录: {error}"),
            ));
            return BundledDiscovery {
                packages: Vec::new(),
                failures,
            };
        }
    };

    let mut packages = Vec::new();
    let mut seen_ids = HashSet::new();
    for entry in entries.take(MAX_BUNDLED_ENTRIES) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                failures.push(bounded_failure(
                    "bundled-dir",
                    format!("无法读取随附目录条目: {error}"),
                ));
                continue;
            }
        };
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(&file_name)
            .to_owned();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                failures.push(bounded_failure(
                    stem,
                    format!("无法检查随附插件文件: {error}"),
                ));
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            failures.push(bounded_failure(stem, "随附插件文件是符号链接，已跳过"));
            continue;
        }
        if !metadata.is_file() {
            failures.push(bounded_failure(stem, "随附插件条目不是普通文件，已跳过"));
            continue;
        }
        if !is_bundled_package_file(&path) {
            failures.push(bounded_failure(
                stem,
                "随附插件目录中的非 .pipitpkg 文件已跳过",
            ));
            continue;
        }
        let (package, bytes) = match plugin_packages::validate_package_file(&path) {
            Ok(parsed) => parsed,
            Err(error) => {
                failures.push(bounded_failure(stem, error));
                continue;
            }
        };
        if package.id != stem {
            failures.push(bounded_failure(
                stem,
                format!("文件名与插件包 ID `{}` 不一致，已跳过", package.id),
            ));
            continue;
        }
        if !BUNDLED_PLUGIN_IDS.contains(&package.id.as_str()) {
            failures.push(bounded_failure(
                package.id,
                "不是固定随附首方插件 ID，已跳过",
            ));
            continue;
        }
        if seen_ids.contains(&package.id) {
            failures.push(bounded_failure(package.id, "重复的随附首方插件 ID，已跳过"));
            continue;
        }
        if package.runtime == PluginRuntime::Native {
            let Some(host) = NativeTarget::current() else {
                failures.push(bounded_failure(
                    package.id,
                    "当前平台不支持原生插件目标，已跳过",
                ));
                continue;
            };
            let Some(target) = package.native_target else {
                failures.push(bounded_failure(
                    package.id,
                    "随附包不包含当前目标三元组的原生 worker，已跳过",
                ));
                continue;
            };
            if !target.matches_host(host) || package.native_bytes.is_none() {
                failures.push(bounded_failure(
                    package.id,
                    "随附包原生目标与当前宿主不匹配，已跳过",
                ));
                continue;
            }
        }
        seen_ids.insert(package.id.clone());
        packages.push(BundledPackage {
            id: package.id.clone(),
            package,
            bytes,
        });
    }
    packages.sort_by(|left, right| left.id.cmp(&right.id));
    BundledDiscovery { packages, failures }
}

pub fn compare_versions(left: &str, right: &str) -> Option<Ordering> {
    fn parse(value: &str) -> Option<Vec<u64>> {
        if value.is_empty() {
            return None;
        }
        value
            .split('.')
            .map(|segment| {
                if segment.is_empty() || !segment.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                segment.parse::<u64>().ok()
            })
            .collect()
    }
    let left = parse(left)?;
    let right = parse(right)?;
    let len = left.len().max(right.len());
    for index in 0..len {
        let left_part = left.get(index).copied().unwrap_or(0);
        let right_part = right.get(index).copied().unwrap_or(0);
        match left_part.cmp(&right_part) {
            Ordering::Equal => continue,
            ordering => return Some(ordering),
        }
    }
    Some(Ordering::Equal)
}

pub fn trusted_bundled_ids_in(bundled_dir: Option<&Path>) -> HashSet<String> {
    discover_bundled_packages(bundled_dir)
        .packages
        .into_iter()
        .map(|package| package.id)
        .collect()
}

pub fn trusted_bundled_ids() -> HashSet<String> {
    let bundled_dir = pipit_platform_windows::bundled_plugin_packages_dir();
    trusted_bundled_ids_in(bundled_dir.as_deref())
}

pub fn sync_bundled_plugins() -> BundledSyncReport {
    let Some(installed_dir) = plugin_packages::installed_plugins_dir() else {
        return BundledSyncReport {
            failed: vec![bounded_failure("bundled-dir", "找不到 Pipit 插件目录")],
            ..Default::default()
        };
    };
    let Some(worker_dir) = plugin_packages::plugin_worker_dir() else {
        return BundledSyncReport {
            failed: vec![bounded_failure(
                "bundled-dir",
                "找不到 Pipit 插件 worker 目录",
            )],
            ..Default::default()
        };
    };
    let bundled_dir = pipit_platform_windows::bundled_plugin_packages_dir();
    sync_bundled_plugins_in(bundled_dir.as_deref(), &installed_dir, &worker_dir)
}

pub fn sync_bundled_plugins_in(
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    worker_dir: &Path,
) -> BundledSyncReport {
    let discovery = discover_bundled_packages(bundled_dir);
    let mut report = BundledSyncReport {
        failed: discovery.failures,
        ..Default::default()
    };
    for bundled in discovery.packages {
        let target = installed_dir.join(format!("{}.{PACKAGE_EXTENSION}", bundled.id));
        let existing = match fs::symlink_metadata(&target) {
            Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
                match plugin_packages::validate_package_file(&target) {
                    Ok((package, _)) if package.id == bundled.id => Some(package),
                    _ => None,
                }
            }
            _ => None,
        };
        let upgrade = match existing.as_ref() {
            None => false,
            Some(existing) => match compare_versions(&existing.version, &bundled.package.version) {
                Some(Ordering::Less) => true,
                Some(Ordering::Equal) | Some(Ordering::Greater) | None => {
                    report.kept.push(bundled.id);
                    continue;
                }
            },
        };
        let worker = if bundled.package.runtime == PluginRuntime::Native {
            match plugin_packages::materialize_native_worker_in(worker_dir, &bundled.package) {
                Ok(worker) => Some(worker),
                Err(error) => {
                    report.failed.push(bounded_failure(bundled.id, error));
                    continue;
                }
            }
        } else {
            None
        };
        if let Err(error) = plugin_packages::write_package_file_atomic_in(
            installed_dir,
            &bundled.id,
            &bundled.bytes,
        ) {
            if let Some(worker) = &worker
                && worker.created
            {
                let _ = fs::remove_file(&worker.path);
            }
            report.failed.push(bounded_failure(bundled.id, error));
            continue;
        }
        if let Some(worker) = &worker {
            plugin_packages::remove_stale_native_workers_in(worker_dir, &bundled.id, &worker.path);
        }
        if upgrade {
            report.upgraded.push(bundled.id);
        } else {
            report.installed.push(bundled.id);
        }
    }
    report
}

pub fn load_installed_with_bundled_dir(
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    worker_dir: &Path,
) -> Vec<InstalledPlugin> {
    let trusted_ids = trusted_bundled_ids_in(bundled_dir);
    plugin_packages::load_installed_from(installed_dir, worker_dir, &trusted_ids)
}

pub fn uninstall_plugin_with_bundled_policy(
    id: &str,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
    bundled_ids: &HashSet<String>,
) -> Result<(), String> {
    if bundled_ids.contains(id) {
        return Err(format!(
            "随附首方插件 `{id}` 随应用提供，不能卸载；可在插件中心停用"
        ));
    }
    plugin_packages::uninstall_package_in(id, installed_dir, worker_dir, data_dir)
}

pub fn install_package_with_bundled_policy(
    path: &Path,
    installed_dir: &Path,
    worker_dir: &Path,
    bundled_ids: &HashSet<String>,
) -> Result<PluginPackage, String> {
    let (candidate, _) = plugin_packages::validate_package_file(path)?;
    if bundled_ids.contains(&candidate.id) {
        let target = plugin_packages::package_file_path_in(installed_dir, &candidate.id)
            .ok_or_else(|| format!("插件 ID `{}` 非法", candidate.id))?;
        match plugin_packages::validate_package_file(&target) {
            Ok((current, _)) => match compare_versions(&candidate.version, &current.version) {
                Some(Ordering::Greater) => {}
                Some(Ordering::Equal) | Some(Ordering::Less) => {
                    return Err(format!(
                        "拒绝安装随附插件 {} v{}：当前已安装 v{}，仅接受严格更高的版本",
                        candidate.id, candidate.version, current.version
                    ));
                }
                None => {
                    return Err(format!(
                        "拒绝安装随附插件 {} v{}：无法比较当前版本 v{}",
                        candidate.id, candidate.version, current.version
                    ));
                }
            },
            Err(_) if !target.exists() => {}
            Err(_) => {
                return Err(format!(
                    "拒绝安装随附插件 {} v{}：当前已安装文件无法解析",
                    candidate.id, candidate.version
                ));
            }
        }
    }
    plugin_packages::install_package_file_in(path, installed_dir, worker_dir)
}

fn current_storage_paths() -> Result<(PathBuf, PathBuf, Option<PathBuf>), String> {
    let installed_dir = plugin_packages::installed_plugins_dir()
        .ok_or_else(|| "找不到 Pipit 插件目录".to_owned())?;
    let worker_dir = plugin_packages::plugin_worker_dir()
        .ok_or_else(|| "找不到 Pipit 插件 worker 目录".to_owned())?;
    let data_dir = pipit_platform_windows::paths::current().map(|paths| paths.plugin_data_dir());
    Ok((installed_dir, worker_dir, data_dir))
}

pub fn install_package_for_current_profile(path: &Path) -> Result<PluginPackage, String> {
    let (installed_dir, worker_dir, _) = current_storage_paths()?;
    let bundled_ids = trusted_bundled_ids();
    install_package_with_bundled_policy(path, &installed_dir, &worker_dir, &bundled_ids)
}

pub fn uninstall_plugin_for_current_profile(id: &str) -> Result<(), String> {
    let (installed_dir, worker_dir, data_dir) = current_storage_paths()?;
    let bundled_ids = trusted_bundled_ids();
    uninstall_plugin_with_bundled_policy(
        id,
        &installed_dir,
        &worker_dir,
        data_dir.as_deref(),
        &bundled_ids,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        BUNDLED_PLUGIN_IDS, compare_versions, load_installed_with_bundled_dir,
        sync_bundled_plugins_in, trusted_bundled_ids_in,
    };
    use crate::plugin_packages::{self, create_stored_zip};
    use pipit_protocol::native::NativeTarget;
    use std::cmp::Ordering;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);

    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "pipit-bundled-{label}-{}-{}",
                std::process::id(),
                NEXT_TEST_DIR.fetch_add(1, AtomicOrdering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create test root");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn executable_bytes(target: NativeTarget, marker: u8) -> Vec<u8> {
        if target.is_windows() {
            vec![b'M', b'Z', marker, 0, 0, 0]
        } else if matches!(
            target,
            NativeTarget::MacosAarch64 | NativeTarget::MacosX86_64
        ) {
            vec![0xcf, 0xfa, 0xed, 0xfe, marker, 0, 0, 0]
        } else {
            vec![0x7f, b'E', b'L', b'F', marker, 0, 0, 0]
        }
    }

    fn package_bytes_for_target(
        id: &str,
        version: &str,
        target: NativeTarget,
        marker: u8,
    ) -> Vec<u8> {
        let manifest = format!(
            "PIPIT-PLUGIN-V3\n[plugin]\nid = {id}\nname = {id}\nversion = {version}\nauthor = Pipit\nruntime = native\n"
        );
        let entry = target.archive_entry_name();
        let executable = executable_bytes(target, marker);
        create_stored_zip(&[
            ("manifest.pipit", manifest.as_bytes()),
            (entry.as_str(), executable.as_slice()),
        ])
    }

    fn host_package_bytes(id: &str, version: &str, marker: u8) -> Vec<u8> {
        package_bytes_for_target(
            id,
            version,
            NativeTarget::current().expect("supported test host"),
            marker,
        )
    }

    fn write_package(dir: &Path, id: &str, version: &str, marker: u8) -> PathBuf {
        fs::create_dir_all(dir).expect("create package dir");
        let path = dir.join(format!("{id}.pipitpkg"));
        fs::write(&path, host_package_bytes(id, version, marker)).expect("write package");
        path
    }

    fn write_state(installed_dir: &Path, disabled: &[&str]) {
        fs::create_dir_all(installed_dir).expect("create installed dir");
        let text = disabled
            .iter()
            .map(|id| format!("{id}=disabled\n"))
            .collect::<String>();
        fs::write(installed_dir.join("state.conf"), text).expect("write state");
    }

    fn parse_package_bytes(bytes: &[u8], root: &Path) -> plugin_packages::PluginPackage {
        let path = root.join("manifest-only.pipitpkg");
        fs::write(&path, bytes).expect("write temp package");
        plugin_packages::validate_package_file(&path)
            .expect("valid test package")
            .0
    }

    #[test]
    fn version_comparison_is_numeric_and_conservative() {
        assert_eq!(compare_versions("0.10.0", "0.9.0"), Some(Ordering::Greater));
        assert_eq!(compare_versions("0.9.0", "0.10.0"), Some(Ordering::Less));
        assert_eq!(compare_versions("1.2.3", "1.2.3"), Some(Ordering::Equal));
        assert_eq!(compare_versions("1.0.0", "1.0"), Some(Ordering::Equal));
        assert_eq!(compare_versions("v1.0.0", "1.0.0"), None);
        assert_eq!(compare_versions("1..0", "1.0.0"), None);
        assert_eq!(compare_versions("1.0.0-beta", "1.0.0"), None);
        assert_eq!(compare_versions("", "1.0.0"), None);
    }

    #[test]
    fn discovery_rejects_bad_unknown_mismatched_and_wrong_target_files_without_deleting() {
        let root = TempRoot::new("discovery");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, "com.pipit.agent-sessions", "1.0.0", 1);
        write_package(&bundled, "com.example.unknown", "1.0.0", 2);
        let mismatched = host_package_bytes("com.pipit.developer-tools", "1.0.0", 3);
        fs::write(bundled.join("com.pipit.ide-projects.pipitpkg"), mismatched).unwrap();
        fs::write(
            bundled.join("com.pipit.system-tools.pipitpkg"),
            b"not a zip package",
        )
        .unwrap();
        let host = NativeTarget::current().unwrap();
        let other = if host == NativeTarget::WindowsX86_64Gnu {
            NativeTarget::MacosAarch64
        } else {
            NativeTarget::WindowsX86_64Gnu
        };
        fs::write(
            bundled.join("com.pipit.developer-tools.pipitpkg"),
            package_bytes_for_target("com.pipit.developer-tools", "1.0.0", other, 4),
        )
        .unwrap();
        fs::create_dir_all(bundled.join("com.pipit.extra.pipitpkg")).unwrap();

        let trusted = trusted_bundled_ids_in(Some(&bundled));
        assert_eq!(
            trusted,
            std::collections::HashSet::from(["com.pipit.agent-sessions".to_owned()])
        );

        let report = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(report.installed, ["com.pipit.agent-sessions"]);
        assert!(!report.failed.is_empty());
        assert!(report.failed.len() >= 5);
        for file in [
            "com.example.unknown.pipitpkg",
            "com.pipit.ide-projects.pipitpkg",
            "com.pipit.system-tools.pipitpkg",
            "com.pipit.developer-tools.pipitpkg",
            "com.pipit.extra.pipitpkg",
        ] {
            assert!(
                bundled.join(file).exists(),
                "invalid bundled entry must remain: {file}"
            );
        }
        assert!(
            report
                .failed
                .iter()
                .any(|failure| failure.error.contains("文件名"))
        );
        assert!(
            report
                .failed
                .iter()
                .any(|failure| failure.error.contains("目标三元组"))
        );
    }

    #[test]
    fn missing_bundled_directory_is_an_empty_result() {
        let root = TempRoot::new("missing");
        let missing = root.path().join("does-not-exist");
        assert!(trusted_bundled_ids_in(Some(&missing)).is_empty());
        let report = sync_bundled_plugins_in(
            Some(&missing),
            &root.path().join("installed"),
            &root.path().join("workers"),
        );
        assert!(report.failed.is_empty());
        assert!(report.installed.is_empty());
        assert!(report.upgraded.is_empty());
        assert!(report.kept.is_empty());
    }

    #[test]
    fn sync_matrix_preserves_higher_equal_disabled_and_upgrades_lower() {
        let root = TempRoot::new("matrix");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        for (index, id) in BUNDLED_PLUGIN_IDS.into_iter().enumerate() {
            write_package(&bundled, id, "1.0.0", 10 + index as u8);
        }
        let higher = write_package(&installed, "com.pipit.agent-sessions", "2.0.0", 21);
        let equal = write_package(&installed, "com.pipit.developer-tools", "1.0.0", 22);
        let lower = write_package(&installed, "com.pipit.ide-projects", "0.9.0", 23);
        let higher_before = fs::read(&higher).unwrap();
        let equal_before = fs::read(&equal).unwrap();
        let _ = &lower;
        write_state(
            &installed,
            &[
                "com.pipit.developer-tools",
                "com.pipit.ide-projects",
                "com.pipit.system-tools",
            ],
        );

        let report = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(
            report.kept,
            ["com.pipit.agent-sessions", "com.pipit.developer-tools"]
        );
        assert_eq!(report.upgraded, ["com.pipit.ide-projects"]);
        assert_eq!(report.installed, ["com.pipit.system-tools"]);
        assert!(report.failed.is_empty());
        assert_eq!(fs::read(&higher).unwrap(), higher_before);
        assert_eq!(fs::read(&equal).unwrap(), equal_before);
        assert_eq!(
            fs::read(installed.join("com.pipit.ide-projects.pipitpkg")).unwrap(),
            fs::read(bundled.join("com.pipit.ide-projects.pipitpkg")).unwrap()
        );
        assert!(installed.join("com.pipit.system-tools.pipitpkg").exists());

        let plugins = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert_eq!(plugins.len(), 4);
        for plugin in &plugins {
            assert!(plugin.bundled, "trusted first-party ID must be bundled");
            let expected_enabled = plugin.package.id == "com.pipit.agent-sessions";
            assert_eq!(plugin.enabled, expected_enabled, "{}", plugin.package.id);
        }
    }

    #[test]
    fn sync_replaces_invalid_existing_and_isolates_failures() {
        let root = TempRoot::new("isolation");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, "com.pipit.agent-sessions", "1.0.0", 1);
        write_package(&bundled, "com.pipit.developer-tools", "1.0.0", 2);
        write_package(&bundled, "com.example.unknown", "1.0.0", 3);
        fs::create_dir_all(&installed).unwrap();
        fs::write(
            installed.join("com.pipit.agent-sessions.pipitpkg"),
            b"broken existing package",
        )
        .unwrap();
        fs::create_dir_all(installed.join("com.pipit.developer-tools.pipitpkg")).unwrap();

        let report = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(report.installed, ["com.pipit.agent-sessions"]);
        assert!(
            report
                .failed
                .iter()
                .any(|failure| failure.id == "com.pipit.developer-tools")
        );
        assert!(
            report
                .failed
                .iter()
                .any(|failure| failure.id == "com.example.unknown")
        );
        assert_eq!(
            fs::read(installed.join("com.pipit.agent-sessions.pipitpkg")).unwrap(),
            fs::read(bundled.join("com.pipit.agent-sessions.pipitpkg")).unwrap()
        );
        assert!(
            installed
                .join("com.pipit.developer-tools.pipitpkg")
                .is_dir()
        );
        assert!(
            fs::read_dir(&workers)
                .map(|rd| {
                    rd.flatten().all(|entry| {
                        !entry
                            .file_name()
                            .to_string_lossy()
                            .starts_with("com.pipit.developer-tools.")
                    })
                })
                .unwrap_or(true)
        );
        assert!(bundled.join("com.example.unknown.pipitpkg").exists());
    }

    #[test]
    fn worker_materialization_keeps_old_until_cleanup_and_failure_preserves_old_worker() {
        let root = TempRoot::new("workers");
        let workers = root.path().join("workers");
        let id = "com.pipit.agent-sessions";
        let old_package = parse_package_bytes(&host_package_bytes(id, "1.0.0", 1), root.path());
        let new_package = parse_package_bytes(&host_package_bytes(id, "1.1.0", 2), root.path());
        let old = plugin_packages::materialize_native_worker_in(&workers, &old_package).unwrap();
        assert!(old.path.exists());
        let new = plugin_packages::materialize_native_worker_in(&workers, &new_package).unwrap();
        assert!(new.path.exists());
        assert!(
            old.path.exists(),
            "materializing a new worker must not delete the old one early"
        );
        plugin_packages::remove_stale_native_workers_in(&workers, id, &new.path);
        assert!(!old.path.exists());
        assert!(new.path.exists());

        let failing_package = parse_package_bytes(&host_package_bytes(id, "1.2.0", 3), root.path());
        let bytes = failing_package.native_bytes.as_deref().unwrap();
        let digest = plugin_packages::native_worker_digest(bytes);
        let name = plugin_packages::native_worker_file_name(
            id,
            &digest,
            failing_package.native_target.unwrap(),
        );
        let blocked = workers.join(&name);
        fs::create_dir_all(&blocked).unwrap();
        assert!(plugin_packages::materialize_native_worker_in(&workers, &failing_package).is_err());
        assert!(
            new.path.exists(),
            "failed materialization must keep old worker"
        );
        assert!(
            fs::read_dir(&workers)
                .unwrap()
                .flatten()
                .all(|entry| !entry.file_name().to_string_lossy().ends_with(".tmp"))
        );
        let _ = fs::remove_dir_all(blocked);
    }

    #[test]
    fn sync_worker_failure_keeps_old_worker_and_package_and_retries_cleanly() {
        let root = TempRoot::new("retry");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        let id = "com.pipit.agent-sessions";
        write_package(&bundled, id, "1.0.0", 1);
        let first = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(first.installed, [id]);
        let package_path = installed.join(format!("{id}.pipitpkg"));
        let old_package_bytes = fs::read(&package_path).unwrap();
        let old_worker: PathBuf = fs::read_dir(&workers)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .next()
            .expect("old worker");
        assert!(old_worker.exists());

        write_package(&bundled, id, "1.1.0", 2);
        let new_package = parse_package_bytes(
            &fs::read(bundled.join(format!("{id}.pipitpkg"))).unwrap(),
            root.path(),
        );
        let digest =
            plugin_packages::native_worker_digest(new_package.native_bytes.as_deref().unwrap());
        let blocked = workers.join(plugin_packages::native_worker_file_name(
            id,
            &digest,
            new_package.native_target.unwrap(),
        ));
        fs::create_dir_all(&blocked).unwrap();

        let failed = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(failed.failed.len(), 1);
        assert_eq!(failed.failed[0].id, id);
        assert_eq!(fs::read(&package_path).unwrap(), old_package_bytes);
        assert!(old_worker.exists());
        assert!(blocked.is_dir());

        fs::remove_dir_all(&blocked).unwrap();
        let retried = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(retried.upgraded, [id]);
        assert!(retried.failed.is_empty());
        assert!(!old_worker.exists(), "old worker cleaned after commit");
        assert_ne!(fs::read(&package_path).unwrap(), old_package_bytes);
    }

    #[test]
    fn load_installed_cleans_orphans_only_for_current_package_id() {
        let root = TempRoot::new("orphans");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        let id = "com.pipit.agent-sessions";
        write_package(&bundled, id, "1.0.0", 1);
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        let extension = if NativeTarget::current().unwrap().is_windows() {
            ".exe"
        } else {
            ""
        };
        let orphan = workers.join(format!("{id}.deadbeefdeadbeef{extension}"));
        let other_orphan = workers.join(format!("com.example.other.deadbeefdeadbeef{extension}"));
        fs::write(&orphan, b"orphan").unwrap();
        fs::write(&other_orphan, b"other").unwrap();
        let plugins = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert_eq!(plugins.len(), 1);
        assert!(!orphan.exists());
        assert!(other_orphan.exists());
    }

    #[test]
    fn bundled_uninstall_policy_preserves_package_worker_state_and_data() {
        let root = TempRoot::new("uninstall");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        let data = root.path().join("data");
        let id = "com.pipit.agent-sessions";
        write_package(&bundled, id, "1.0.0", 1);
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        write_state(&installed, &[id]);
        fs::create_dir_all(&data).unwrap();
        let conf = data.join(format!("{id}.conf"));
        fs::write(&conf, "key=value\n").unwrap();
        let package_bytes = fs::read(installed.join(format!("{id}.pipitpkg"))).unwrap();
        let worker_files: Vec<_> = fs::read_dir(&workers)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        assert!(!worker_files.is_empty());
        let trusted = trusted_bundled_ids_in(Some(&bundled));
        let error = super::uninstall_plugin_with_bundled_policy(
            id,
            &installed,
            &workers,
            Some(&data),
            &trusted,
        )
        .unwrap_err();
        assert!(error.contains("不能卸载"));
        assert_eq!(
            fs::read(installed.join(format!("{id}.pipitpkg"))).unwrap(),
            package_bytes
        );
        assert!(worker_files.iter().all(|path| path.exists()));
        assert!(
            fs::read_to_string(installed.join("state.conf"))
                .unwrap()
                .contains(id)
        );
        assert!(conf.exists());

        let user_id = "com.example.user";
        let user_bytes = host_package_bytes(user_id, "1.0.0", 5);
        let user_path = root.path().join("user.pipitpkg");
        fs::write(&user_path, &user_bytes).unwrap();
        super::install_package_with_bundled_policy(&user_path, &installed, &workers, &trusted)
            .unwrap();
        let user_worker = plugin_packages::materialize_native_worker_in(
            &workers,
            &parse_package_bytes(
                &fs::read(installed.join(format!("{user_id}.pipitpkg"))).unwrap(),
                root.path(),
            ),
        )
        .unwrap();
        assert!(user_worker.path.exists());
        super::uninstall_plugin_with_bundled_policy(
            user_id,
            &installed,
            &workers,
            Some(&data),
            &trusted,
        )
        .unwrap();
        assert!(!installed.join(format!("{user_id}.pipitpkg")).exists());
        assert!(!user_worker.path.exists());
    }

    #[test]
    fn bundled_identity_comes_from_trusted_directory_not_author() {
        let root = TempRoot::new("identity");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, "com.pipit.agent-sessions", "1.0.0", 1);
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        write_package(&installed, "com.example.user", "1.0.0", 2);
        write_state(&installed, &[]);
        let plugins = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        let agent = plugins
            .iter()
            .find(|plugin| plugin.package.id == "com.pipit.agent-sessions")
            .expect("bundled plugin");
        let user = plugins
            .iter()
            .find(|plugin| plugin.package.id == "com.example.user")
            .expect("user plugin");
        assert!(agent.bundled);
        assert!(
            !user.bundled,
            "author=Pipit must not grant bundled identity"
        );
        let no_bundle = load_installed_with_bundled_dir(None, &installed, &workers);
        assert!(no_bundle.iter().all(|plugin| !plugin.bundled));
    }
}
