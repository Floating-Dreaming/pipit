//! Discovery and startup synchronization for first-party plugins shipped beside
//! the application executable.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::plugin_packages::{
    self, InstalledPlugin, PACKAGE_EXTENSION, PluginPackage, PluginRuntime,
};
use pipit_protocol::native::NativeTarget;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BundledPolicy {
    Required,
    Optional,
}

pub const BUNDLED_PLUGIN_IDS: [&str; 5] = [
    "com.pipit.agent-sessions",
    "com.pipit.developer-tools",
    "com.pipit.ide-projects",
    "com.pipit.system-tools",
    "com.pipit.web-search",
];
pub const OPTIONAL_BUNDLED_PLUGIN_IDS: [&str; 1] = ["com.pipit.translate"];
pub const MAX_BUNDLED_ENTRIES: usize = 8;
const MAX_FAILURE_TEXT_CHARS: usize = 240;

pub fn bundled_policy_for(id: &str) -> Option<BundledPolicy> {
    if BUNDLED_PLUGIN_IDS.contains(&id) {
        Some(BundledPolicy::Required)
    } else if OPTIONAL_BUNDLED_PLUGIN_IDS.contains(&id) {
        Some(BundledPolicy::Optional)
    } else {
        None
    }
}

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
    pub skipped_uninstalled: Vec<String>,
    pub failed: Vec<BundledSyncFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestorableBundledPackage {
    pub id: String,
    pub name: String,
    pub version: String,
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
        if bundled_policy_for(&package.id).is_none() {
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
    let bundled_dir = crate::host::host().bundled_plugins_dir();
    trusted_bundled_ids_in(bundled_dir.as_deref())
}

/// Bundled packages keyed by id with the exact bytes shipped beside the
/// executable. Trust for bundled identity/policy/inline routing is bound to
/// these bytes, not to the package id or manifest fields.
pub fn trusted_bundled_packages_in(bundled_dir: Option<&Path>) -> HashMap<String, Vec<u8>> {
    discover_bundled_packages(bundled_dir)
        .packages
        .into_iter()
        .map(|package| (package.id, package.bytes))
        .collect()
}

pub fn trusted_bundled_packages() -> HashMap<String, Vec<u8>> {
    let bundled_dir = crate::host::host().bundled_plugins_dir();
    trusted_bundled_packages_in(bundled_dir.as_deref())
}

/// One-time migration of legacy built-in opt-out settings
/// (`plugin.builtin.transforms/calculator/units/system_settings=false`) into
/// persisted disabled state for the bundled first-party plugins that now own
/// those features. The marker in `state.conf` makes the migration run once, so
/// a later manual re-enable (including via `pipit plugin enable`) is never
/// overwritten. Opt-outs whose target plugin is not installed yet are deferred
/// without writing the marker, so a later run can still apply them once the
/// bundled package is installed.
pub fn migrate_legacy_plugin_opt_outs_in(
    installed_dir: &Path,
    settings: &crate::settings::AppSettings,
) -> Result<plugin_packages::PluginState, String> {
    let mut state = plugin_packages::load_plugin_state_in(installed_dir);
    if state.legacy_opt_outs_migrated {
        return Ok(state);
    }
    let plugins = &settings.plugins;
    let developer_opt_out = !plugins.transforms || !plugins.calculator || !plugins.units;
    let system_opt_out = !plugins.system_settings;
    let developer_installed =
        installed_package_is_valid_in(installed_dir, "com.pipit.developer-tools");
    let system_installed = installed_package_is_valid_in(installed_dir, "com.pipit.system-tools");
    if (developer_opt_out && !developer_installed) || (system_opt_out && !system_installed) {
        return Ok(state);
    }
    if developer_opt_out {
        state
            .disabled
            .insert("com.pipit.developer-tools".to_owned());
    }
    if system_opt_out {
        state.disabled.insert("com.pipit.system-tools".to_owned());
    }
    state.legacy_opt_outs_migrated = true;
    plugin_packages::save_plugin_state_in(installed_dir, &state)?;
    Ok(state)
}

pub fn sync_bundled_plugins() -> BundledSyncReport {
    sync_bundled_plugins_with_settings(&crate::settings::AppSettings::load())
}

pub fn sync_bundled_plugins_with_settings(
    settings: &crate::settings::AppSettings,
) -> BundledSyncReport {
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
    let bundled_dir = crate::host::host().bundled_plugins_dir();
    let data_dir = crate::host::host().plugin_data_dir();
    sync_bundled_plugins_in_with_data_and_settings(
        bundled_dir.as_deref(),
        &installed_dir,
        &worker_dir,
        data_dir.as_deref(),
        Some(settings),
    )
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn sync_bundled_plugins_in(
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    worker_dir: &Path,
) -> BundledSyncReport {
    sync_bundled_plugins_in_with_data(bundled_dir, installed_dir, worker_dir, None)
}

pub fn sync_bundled_plugins_in_with_data(
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
) -> BundledSyncReport {
    sync_bundled_plugins_in_with_data_and_settings(
        bundled_dir,
        installed_dir,
        worker_dir,
        data_dir,
        None,
    )
}

/// Shared sync implementation. When `settings` is provided, the one-time
/// legacy opt-out migration runs right after package installation/upgrade
/// (GUI startup and the plugin CLI both go through this path), so a CLI
/// re-enable before the first GUI launch is not clobbered by a later
/// migration.
pub fn sync_bundled_plugins_in_with_data_and_settings(
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
    settings: Option<&crate::settings::AppSettings>,
) -> BundledSyncReport {
    let discovery = discover_bundled_packages(bundled_dir);
    let mut report = BundledSyncReport {
        failed: discovery.failures,
        ..Default::default()
    };
    let mut state = plugin_packages::load_plugin_state_in(installed_dir);
    let mut state_dirty = false;
    let discovered_ids: HashSet<&str> = discovery
        .packages
        .iter()
        .map(|package| package.id.as_str())
        .collect();
    let mut tombstoned: Vec<String> = state
        .uninstalled
        .iter()
        .filter(|id| {
            bundled_policy_for(id) == Some(BundledPolicy::Optional)
                && discovered_ids.contains(id.as_str())
        })
        .cloned()
        .collect();
    tombstoned.sort();
    let mut skipped_ids = HashSet::new();
    for id in tombstoned {
        report.skipped_uninstalled.push(id.clone());
        skipped_ids.insert(id.clone());
        if state.disabled.remove(&id) {
            state_dirty = true;
        }
        if let Err(error) =
            reconcile_tombstoned_optional_in(&id, installed_dir, worker_dir, data_dir)
        {
            report.failed.push(bounded_failure(&id, error));
        }
    }
    if state_dirty && let Err(error) = plugin_packages::save_plugin_state_in(installed_dir, &state)
    {
        report.failed.push(bounded_failure("state.conf", error));
    }
    for bundled in discovery.packages {
        if skipped_ids.contains(&bundled.id) {
            continue;
        }
        let target = installed_dir.join(format!("{}.{PACKAGE_EXTENSION}", bundled.id));
        let existing = match fs::symlink_metadata(&target) {
            Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
                match plugin_packages::validate_package_file(&target) {
                    Ok((package, bytes)) if package.id == bundled.id => Some((package, bytes)),
                    _ => None,
                }
            }
            _ => None,
        };
        let upgrade = match existing.as_ref() {
            None => false,
            Some((existing_package, existing_bytes)) => {
                match compare_versions(&existing_package.version, &bundled.package.version) {
                    Some(Ordering::Less) => true,
                    // Same version but different bytes (for example an older
                    // manifest-format build still stamped with the same
                    // version) is stale for an allowlisted bundled id and must
                    // be replaced so byte-provenance trust is restored.
                    Some(Ordering::Equal) if existing_bytes != &bundled.bytes => true,
                    Some(Ordering::Equal) | Some(Ordering::Greater) | None => {
                        report.kept.push(bundled.id);
                        continue;
                    }
                }
            }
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
    if let Some(settings) = settings
        && let Err(error) = migrate_legacy_plugin_opt_outs_in(installed_dir, settings)
    {
        report.failed.push(bounded_failure("state.conf", error));
    }
    report
}

fn reconcile_tombstoned_optional_in(
    id: &str,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
) -> Result<(), String> {
    plugin_packages::remove_installed_package_artifacts_in(id, installed_dir, worker_dir, data_dir)
}

fn installed_package_is_valid_in(installed_dir: &Path, id: &str) -> bool {
    let Some(target) = plugin_packages::package_file_path_in(installed_dir, id) else {
        return false;
    };
    matches!(
        fs::symlink_metadata(&target),
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink()
    ) && matches!(
        plugin_packages::validate_package_file(&target),
        Ok((package, _)) if package.id == id
    )
}

pub fn restorable_optional_packages_in(
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    _worker_dir: &Path,
) -> Vec<RestorableBundledPackage> {
    let discovery = discover_bundled_packages(bundled_dir);
    let mut restorable = Vec::new();
    for bundled in discovery.packages {
        if restorable.len() >= MAX_BUNDLED_ENTRIES {
            break;
        }
        if bundled_policy_for(&bundled.id) != Some(BundledPolicy::Optional) {
            continue;
        }
        if installed_package_is_valid_in(installed_dir, &bundled.id) {
            continue;
        }
        restorable.push(RestorableBundledPackage {
            id: bundled.id.clone(),
            name: bundled.package.name.clone(),
            version: bundled.package.version.clone(),
        });
    }
    restorable.sort_by(|left, right| left.id.cmp(&right.id));
    restorable
}

pub fn restorable_optional_packages() -> Vec<RestorableBundledPackage> {
    let Some(installed_dir) = plugin_packages::installed_plugins_dir() else {
        return Vec::new();
    };
    let Some(worker_dir) = plugin_packages::plugin_worker_dir() else {
        return Vec::new();
    };
    let bundled_dir = crate::host::host().bundled_plugins_dir();
    restorable_optional_packages_in(bundled_dir.as_deref(), &installed_dir, &worker_dir)
}

pub fn load_installed_with_bundled_dir(
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    worker_dir: &Path,
) -> Vec<InstalledPlugin> {
    let trusted_bundled = trusted_bundled_packages_in(bundled_dir);
    plugin_packages::load_installed_from(installed_dir, worker_dir, &trusted_bundled)
}

pub fn uninstall_plugin_with_bundled_policy(
    id: &str,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
    trusted_bundled: &HashMap<String, Vec<u8>>,
) -> Result<(), String> {
    let bundled_provenance = trusted_bundled.get(id).is_some_and(|bundled_bytes| {
        plugin_packages::installed_package_matches_bundled_in(installed_dir, id, bundled_bytes)
    });
    if bundled_provenance {
        match bundled_policy_for(id) {
            Some(BundledPolicy::Required) => {
                return Err(format!(
                    "随附首方插件 `{id}` 随应用提供，不能卸载；可在插件中心停用"
                ));
            }
            Some(BundledPolicy::Optional) => {
                return uninstall_optional_bundled_plugin_in(
                    id,
                    installed_dir,
                    worker_dir,
                    data_dir,
                );
            }
            None => {}
        }
    }
    plugin_packages::uninstall_package_in(id, installed_dir, worker_dir, data_dir)
}

fn uninstall_optional_bundled_plugin_in(
    id: &str,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
) -> Result<(), String> {
    let path = plugin_packages::package_file_path_in(installed_dir, id)
        .ok_or_else(|| format!("插件 ID `{id}` 非法"))?;
    if !path.exists() {
        return Err(plugin_packages::missing_plugin_package_message(id));
    }
    let previous = plugin_packages::load_plugin_state_in(installed_dir);
    let mut next = previous.clone();
    next.disabled.remove(id);
    next.uninstalled.insert(id.to_owned());
    plugin_packages::save_plugin_state_in(installed_dir, &next)?;
    if let Err(error) = plugin_packages::remove_installed_package_artifacts_in(
        id,
        installed_dir,
        worker_dir,
        data_dir,
    ) {
        let _ = plugin_packages::save_plugin_state_in(installed_dir, &previous);
        return Err(error);
    }
    Ok(())
}

fn validate_required_bundled_install(
    candidate: &PluginPackage,
    installed_dir: &Path,
) -> Result<(), String> {
    let target = plugin_packages::package_file_path_in(installed_dir, &candidate.id)
        .ok_or_else(|| format!("插件 ID `{}` 非法", candidate.id))?;
    match plugin_packages::validate_package_file(&target) {
        Ok((current, _)) => match compare_versions(&candidate.version, &current.version) {
            Some(Ordering::Greater) => Ok(()),
            Some(Ordering::Equal) | Some(Ordering::Less) => Err(format!(
                "拒绝安装随附插件 {} v{}：当前已安装 v{}，仅接受严格更高的版本",
                candidate.id, candidate.version, current.version
            )),
            None => Err(format!(
                "拒绝安装随附插件 {} v{}：无法比较当前版本 v{}",
                candidate.id, candidate.version, current.version
            )),
        },
        Err(_) if !target.exists() => Ok(()),
        Err(_) => Err(format!(
            "拒绝安装随附插件 {} v{}：当前已安装文件无法解析",
            candidate.id, candidate.version
        )),
    }
}

fn install_optional_bundled_package(
    path: &Path,
    installed_dir: &Path,
    worker_dir: &Path,
    candidate: &PluginPackage,
) -> Result<PluginPackage, String> {
    let target = plugin_packages::package_file_path_in(installed_dir, &candidate.id)
        .ok_or_else(|| format!("插件 ID `{}` 非法", candidate.id))?;
    let was_installed = target.exists();
    let state_before = plugin_packages::load_plugin_state_in(installed_dir);
    let pkg = plugin_packages::install_package_file_in(path, installed_dir, worker_dir)?;
    let mut next = state_before.clone();
    let was_uninstalled = next.uninstalled.remove(&pkg.id);
    if was_uninstalled || !was_installed {
        next.disabled.remove(&pkg.id);
    }
    if next != state_before
        && let Err(error) = plugin_packages::save_plugin_state_in(installed_dir, &next)
    {
        let _ = plugin_packages::save_plugin_state_in(installed_dir, &state_before);
        if !was_installed {
            let _ = plugin_packages::remove_installed_package_artifacts_in(
                &pkg.id,
                installed_dir,
                worker_dir,
                None,
            );
        }
        return Err(error);
    }
    Ok(pkg)
}

pub fn install_package_with_bundled_policy(
    path: &Path,
    installed_dir: &Path,
    worker_dir: &Path,
    bundled_ids: &HashSet<String>,
) -> Result<PluginPackage, String> {
    let (candidate, _) = plugin_packages::validate_package_file(path)?;
    let policy = if bundled_ids.contains(&candidate.id) {
        bundled_policy_for(&candidate.id)
    } else {
        None
    };
    match policy {
        Some(BundledPolicy::Required) => {
            validate_required_bundled_install(&candidate, installed_dir)?;
            plugin_packages::install_package_file_in(path, installed_dir, worker_dir)
        }
        Some(BundledPolicy::Optional) => {
            install_optional_bundled_package(path, installed_dir, worker_dir, &candidate)
        }
        None => plugin_packages::install_package_file_in(path, installed_dir, worker_dir),
    }
}

pub fn restore_optional_plugin_in(
    id: &str,
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    worker_dir: &Path,
) -> Result<PluginPackage, String> {
    if bundled_policy_for(id) != Some(BundledPolicy::Optional) {
        return Err(format!("内置插件 `{id}` 不是可恢复的可选内置插件"));
    }
    let Some(dir) = bundled_dir else {
        return Err(format!("未找到随附的可选内置插件包 `{id}`"));
    };
    let discovery = discover_bundled_packages(Some(dir));
    if !discovery.packages.iter().any(|package| package.id == id) {
        return Err(format!("未找到随附的可选内置插件包 `{id}`"));
    }
    let path = dir.join(format!("{id}.{PACKAGE_EXTENSION}"));
    let trusted_ids = trusted_bundled_ids_in(Some(dir));
    install_package_with_bundled_policy(&path, installed_dir, worker_dir, &trusted_ids)
}

fn current_storage_paths() -> Result<(PathBuf, PathBuf, Option<PathBuf>), String> {
    let installed_dir = plugin_packages::installed_plugins_dir()
        .ok_or_else(|| "找不到 Pipit 插件目录".to_owned())?;
    let worker_dir = plugin_packages::plugin_worker_dir()
        .ok_or_else(|| "找不到 Pipit 插件 worker 目录".to_owned())?;
    let data_dir = crate::host::host().plugin_data_dir();
    Ok((installed_dir, worker_dir, data_dir))
}

pub fn install_package_for_current_profile(path: &Path) -> Result<PluginPackage, String> {
    let (installed_dir, worker_dir, _) = current_storage_paths()?;
    let bundled_ids = trusted_bundled_ids();
    install_package_with_bundled_policy(path, &installed_dir, &worker_dir, &bundled_ids)
}

pub fn uninstall_plugin_for_current_profile(id: &str) -> Result<(), String> {
    let (installed_dir, worker_dir, data_dir) = current_storage_paths()?;
    let trusted_bundled = trusted_bundled_packages();
    uninstall_plugin_with_bundled_policy(
        id,
        &installed_dir,
        &worker_dir,
        data_dir.as_deref(),
        &trusted_bundled,
    )
}

pub fn restore_optional_plugin_for_current_profile(id: &str) -> Result<PluginPackage, String> {
    let (installed_dir, worker_dir, _) = current_storage_paths()?;
    let bundled_dir = crate::host::host().bundled_plugins_dir();
    restore_optional_plugin_in(id, bundled_dir.as_deref(), &installed_dir, &worker_dir)
}

#[cfg(test)]
mod tests {
    use super::{
        BUNDLED_PLUGIN_IDS, BundledPolicy, OPTIONAL_BUNDLED_PLUGIN_IDS, bundled_policy_for,
        compare_versions, install_package_with_bundled_policy, load_installed_with_bundled_dir,
        restorable_optional_packages_in, restore_optional_plugin_in, sync_bundled_plugins_in,
        sync_bundled_plugins_in_with_data, trusted_bundled_ids_in, trusted_bundled_packages_in,
        uninstall_plugin_with_bundled_policy,
    };
    use crate::plugin_packages::{self, create_stored_zip};
    use pipit_protocol::native::NativeTarget;
    use std::cmp::Ordering;
    use std::collections::HashSet;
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
    fn sync_matrix_preserves_higher_and_replaces_stale_equal_or_lower_bytes() {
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
        let lower_before = fs::read(&lower).unwrap();
        write_state(
            &installed,
            &[
                "com.pipit.developer-tools",
                "com.pipit.ide-projects",
                "com.pipit.system-tools",
            ],
        );

        let report = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(report.kept, ["com.pipit.agent-sessions"]);
        assert_eq!(
            report.upgraded,
            ["com.pipit.developer-tools", "com.pipit.ide-projects"]
        );
        assert_eq!(
            report.installed,
            ["com.pipit.system-tools", "com.pipit.web-search"]
        );
        assert!(report.failed.is_empty());
        assert_eq!(fs::read(&higher).unwrap(), higher_before);
        assert_ne!(fs::read(&equal).unwrap(), equal_before);
        assert_ne!(fs::read(&lower).unwrap(), lower_before);
        for id in ["com.pipit.developer-tools", "com.pipit.ide-projects"] {
            assert_eq!(
                fs::read(installed.join(format!("{id}.pipitpkg"))).unwrap(),
                fs::read(bundled.join(format!("{id}.pipitpkg"))).unwrap()
            );
        }
        assert!(installed.join("com.pipit.system-tools.pipitpkg").exists());

        let plugins = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert_eq!(plugins.len(), 5);
        for plugin in &plugins {
            let expected_bundled =
                !matches!(plugin.package.id.as_str(), "com.pipit.agent-sessions");
            assert_eq!(
                plugin.bundled, expected_bundled,
                "only byte-identical bundled packages are trusted: {}",
                plugin.package.id
            );
            let expected_enabled = matches!(
                plugin.package.id.as_str(),
                "com.pipit.agent-sessions" | "com.pipit.web-search"
            );
            assert_eq!(plugin.enabled, expected_enabled, "{}", plugin.package.id);
        }
    }

    #[test]
    fn sync_keeps_identical_equal_version_and_replaces_different_equal_version_bytes() {
        let root = TempRoot::new("equal-bytes");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, "com.pipit.developer-tools", "1.0.0", 1);
        write_package(&bundled, "com.pipit.system-tools", "1.0.0", 2);
        // First sync installs byte-identical copies; a second sync must keep
        // both without rewriting them.
        let first = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(first.installed.len(), 2);
        assert!(first.upgraded.is_empty());
        let second = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(
            second.kept,
            ["com.pipit.developer-tools", "com.pipit.system-tools"]
        );
        assert!(second.installed.is_empty());
        assert!(second.upgraded.is_empty());

        // Replace one installed package with stale equal-version bytes while
        // keeping the other identical; only the stale one is upgraded.
        write_package(&installed, "com.pipit.developer-tools", "1.0.0", 9);
        let stale = fs::read(installed.join("com.pipit.developer-tools.pipitpkg")).unwrap();
        let third = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(third.kept, ["com.pipit.system-tools"]);
        assert_eq!(third.upgraded, ["com.pipit.developer-tools"]);
        assert!(third.installed.is_empty());
        assert_ne!(
            fs::read(installed.join("com.pipit.developer-tools.pipitpkg")).unwrap(),
            stale
        );
        let plugins = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert!(plugins.iter().all(|plugin| plugin.bundled));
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
        let trusted_packages = trusted_bundled_packages_in(Some(&bundled));
        let trusted_ids = trusted_bundled_ids_in(Some(&bundled));
        let error = super::uninstall_plugin_with_bundled_policy(
            id,
            &installed,
            &workers,
            Some(&data),
            &trusted_packages,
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
        super::install_package_with_bundled_policy(&user_path, &installed, &workers, &trusted_ids)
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
            &trusted_packages,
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

    const OPTIONAL_ID: &str = "com.pipit.translate";
    const REQUIRED_ID: &str = "com.pipit.agent-sessions";

    fn write_state_entries(installed_dir: &Path, entries: &[(&str, &str)]) {
        fs::create_dir_all(installed_dir).expect("create installed dir");
        let text = entries
            .iter()
            .map(|(id, state)| format!("{id}={state}\n"))
            .collect::<String>();
        fs::write(installed_dir.join("state.conf"), text).expect("write state");
    }

    fn write_plugin_artifacts(data: &Path, id: &str) {
        fs::create_dir_all(data).unwrap();
        fs::write(data.join(format!("{id}.conf")), "key=value\n").unwrap();
        fs::write(data.join(format!("{id}.secrets.dat")), b"secrets").unwrap();
        fs::write(data.join(format!("{id}.kv.dat")), b"kv").unwrap();
    }

    fn assert_plugin_artifacts_removed(data: &Path, id: &str) {
        assert!(!data.join(format!("{id}.conf")).exists());
        assert!(!data.join(format!("{id}.secrets.dat")).exists());
        assert!(!data.join(format!("{id}.kv.dat")).exists());
    }

    fn worker_files_for(workers: &Path, id: &str) -> Vec<PathBuf> {
        fs::read_dir(workers)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.starts_with(&format!("{id}.")))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn bundled_policy_constants_and_lookup() {
        assert_eq!(
            bundled_policy_for("com.pipit.system-tools"),
            Some(BundledPolicy::Required)
        );
        assert_eq!(
            bundled_policy_for(OPTIONAL_ID),
            Some(BundledPolicy::Optional)
        );
        assert_eq!(bundled_policy_for("com.example.user"), None);
        assert_eq!(OPTIONAL_BUNDLED_PLUGIN_IDS, [OPTIONAL_ID]);
        for id in BUNDLED_PLUGIN_IDS {
            assert_eq!(bundled_policy_for(id), Some(BundledPolicy::Required));
        }
    }

    #[test]
    fn optional_sync_follows_required_version_rules_and_tombstone_skips_upgrades() {
        let root = TempRoot::new("optional-sync");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        let data = root.path().join("data");
        write_package(&bundled, REQUIRED_ID, "1.0.0", 1);
        write_package(&bundled, OPTIONAL_ID, "0.2.0", 2);

        let first =
            sync_bundled_plugins_in_with_data(Some(&bundled), &installed, &workers, Some(&data));
        assert!(first.failed.is_empty(), "{:?}", first.failed);
        assert_eq!(first.installed, [REQUIRED_ID, OPTIONAL_ID]);
        let plugins = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        let optional = plugins
            .iter()
            .find(|plugin| plugin.package.id == OPTIONAL_ID)
            .expect("optional installed");
        assert!(optional.bundled);
        assert!(optional.enabled);
        assert_eq!(optional.bundled_policy, Some(BundledPolicy::Optional));
        let required = plugins
            .iter()
            .find(|plugin| plugin.package.id == REQUIRED_ID)
            .expect("required installed");
        assert_eq!(required.bundled_policy, Some(BundledPolicy::Required));

        // Disabled is preserved across an Optional upgrade.
        super::plugin_packages::set_plugin_enabled_in(&installed, OPTIONAL_ID, false).unwrap();
        write_package(&bundled, OPTIONAL_ID, "0.3.0", 3);
        let upgraded =
            sync_bundled_plugins_in_with_data(Some(&bundled), &installed, &workers, Some(&data));
        assert!(upgraded.failed.is_empty(), "{:?}", upgraded.failed);
        assert_eq!(upgraded.upgraded, [OPTIONAL_ID]);
        let plugins = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        let optional = plugins
            .iter()
            .find(|plugin| plugin.package.id == OPTIONAL_ID)
            .expect("optional upgraded");
        assert_eq!(optional.package.version, "0.3.0");
        assert!(!optional.enabled, "disabled must survive optional upgrade");

        // Equal version is kept byte-for-byte.
        let equal_before = fs::read(installed.join(format!("{OPTIONAL_ID}.pipitpkg"))).unwrap();
        let equal =
            sync_bundled_plugins_in_with_data(Some(&bundled), &installed, &workers, Some(&data));
        assert!(equal.kept.contains(&OPTIONAL_ID.to_owned()));
        assert_eq!(
            fs::read(installed.join(format!("{OPTIONAL_ID}.pipitpkg"))).unwrap(),
            equal_before
        );

        // A higher installed version is kept.
        let higher = write_package(&installed, OPTIONAL_ID, "0.6.0", 4);
        let higher_before = fs::read(&higher).unwrap();
        write_package(&bundled, OPTIONAL_ID, "0.5.0", 5);
        let kept =
            sync_bundled_plugins_in_with_data(Some(&bundled), &installed, &workers, Some(&data));
        assert!(kept.kept.contains(&OPTIONAL_ID.to_owned()));
        assert_eq!(fs::read(&higher).unwrap(), higher_before);

        // Tombstone skips even a higher bundled version and reconciles leftovers.
        write_state_entries(&installed, &[(OPTIONAL_ID, "uninstalled")]);
        write_plugin_artifacts(&data, OPTIONAL_ID);
        assert!(!worker_files_for(&workers, OPTIONAL_ID).is_empty());
        let skipped =
            sync_bundled_plugins_in_with_data(Some(&bundled), &installed, &workers, Some(&data));
        assert!(skipped.failed.is_empty(), "{:?}", skipped.failed);
        assert_eq!(skipped.skipped_uninstalled, [OPTIONAL_ID]);
        assert!(!skipped.installed.contains(&OPTIONAL_ID.to_owned()));
        assert!(!skipped.upgraded.contains(&OPTIONAL_ID.to_owned()));
        assert!(!installed.join(format!("{OPTIONAL_ID}.pipitpkg")).exists());
        assert!(worker_files_for(&workers, OPTIONAL_ID).is_empty());
        assert_plugin_artifacts_removed(&data, OPTIONAL_ID);
        assert!(installed.join(format!("{REQUIRED_ID}.pipitpkg")).exists());
        let state = fs::read_to_string(installed.join("state.conf")).unwrap();
        assert!(state.contains("com.pipit.translate=uninstalled"));
        assert!(!state.contains("com.pipit.translate=disabled"));
        assert!(!state.contains("com.pipit.agent-sessions=uninstalled"));

        // Tombstone keeps skipping on later syncs without reinstalling.
        let again =
            sync_bundled_plugins_in_with_data(Some(&bundled), &installed, &workers, Some(&data));
        assert_eq!(again.skipped_uninstalled, [OPTIONAL_ID]);
        assert!(!installed.join(format!("{OPTIONAL_ID}.pipitpkg")).exists());
    }

    #[test]
    fn optional_tombstone_cleanup_failure_is_reported_without_reinstall() {
        let root = TempRoot::new("optional-tombstone-fail");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        let data = root.path().join("data");
        write_package(&bundled, OPTIONAL_ID, "0.1.0", 1);
        write_state_entries(&installed, &[(OPTIONAL_ID, "uninstalled")]);
        let blocked = installed.join(format!("{OPTIONAL_ID}.pipitpkg"));
        fs::create_dir_all(&blocked).unwrap();

        let report =
            sync_bundled_plugins_in_with_data(Some(&bundled), &installed, &workers, Some(&data));
        assert_eq!(report.skipped_uninstalled, [OPTIONAL_ID]);
        assert!(!report.installed.contains(&OPTIONAL_ID.to_owned()));
        assert!(
            report
                .failed
                .iter()
                .any(|failure| failure.id == OPTIONAL_ID && !failure.error.is_empty()),
            "{:?}",
            report.failed
        );
        assert!(
            blocked.is_dir(),
            "blocked path must not be replaced by reinstall"
        );

        fs::remove_dir_all(&blocked).unwrap();
        let retried =
            sync_bundled_plugins_in_with_data(Some(&bundled), &installed, &workers, Some(&data));
        assert!(retried.failed.is_empty(), "{:?}", retried.failed);
        assert!(
            retried
                .skipped_uninstalled
                .contains(&OPTIONAL_ID.to_owned())
        );
        assert!(!installed.join(format!("{OPTIONAL_ID}.pipitpkg")).exists());
    }

    #[test]
    fn optional_worker_failure_is_isolated_from_required_sync() {
        let root = TempRoot::new("optional-isolation");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, REQUIRED_ID, "1.0.0", 1);
        write_package(&bundled, OPTIONAL_ID, "0.1.0", 2);
        let optional_package = parse_package_bytes(
            &fs::read(bundled.join(format!("{OPTIONAL_ID}.pipitpkg"))).unwrap(),
            root.path(),
        );
        let digest = plugin_packages::native_worker_digest(
            optional_package.native_bytes.as_deref().unwrap(),
        );
        let blocked = workers.join(plugin_packages::native_worker_file_name(
            OPTIONAL_ID,
            &digest,
            optional_package.native_target.unwrap(),
        ));
        fs::create_dir_all(&blocked).unwrap();

        let report = sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert_eq!(report.installed, [REQUIRED_ID]);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].id, OPTIONAL_ID);
        assert!(installed.join(format!("{REQUIRED_ID}.pipitpkg")).exists());
        assert!(!installed.join(format!("{OPTIONAL_ID}.pipitpkg")).exists());
    }

    #[test]
    fn optional_uninstall_writes_tombstone_cleans_artifacts_and_rolls_back_on_failure() {
        let root = TempRoot::new("optional-uninstall");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        let data = root.path().join("data");
        write_package(&bundled, REQUIRED_ID, "1.0.0", 1);
        write_package(&bundled, OPTIONAL_ID, "0.1.0", 2);
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        write_plugin_artifacts(&data, OPTIONAL_ID);
        let trusted = trusted_bundled_packages_in(Some(&bundled));
        assert!(!worker_files_for(&workers, OPTIONAL_ID).is_empty());

        uninstall_plugin_with_bundled_policy(
            OPTIONAL_ID,
            &installed,
            &workers,
            Some(&data),
            &trusted,
        )
        .unwrap();
        assert!(!installed.join(format!("{OPTIONAL_ID}.pipitpkg")).exists());
        assert!(worker_files_for(&workers, OPTIONAL_ID).is_empty());
        assert_plugin_artifacts_removed(&data, OPTIONAL_ID);
        let state = fs::read_to_string(installed.join("state.conf")).unwrap();
        assert_eq!(state.trim(), "com.pipit.translate=uninstalled");
        assert!(installed.join(format!("{REQUIRED_ID}.pipitpkg")).exists());
        assert!(!worker_files_for(&workers, REQUIRED_ID).is_empty());
        assert!(
            restorable_optional_packages_in(Some(&bundled), &installed, &workers)
                .iter()
                .any(|package| package.id == OPTIONAL_ID)
        );

        let resync =
            sync_bundled_plugins_in_with_data(Some(&bundled), &installed, &workers, Some(&data));
        assert!(resync.skipped_uninstalled.contains(&OPTIONAL_ID.to_owned()));
        assert!(!installed.join(format!("{OPTIONAL_ID}.pipitpkg")).exists());

        // Rollback when the package deletion fails keeps the previous state.
        fs::write(
            installed.join(format!("{OPTIONAL_ID}.pipitpkg")),
            b"placeholder",
        )
        .unwrap();
        write_state_entries(&installed, &[(OPTIONAL_ID, "disabled")]);
        let package_path = installed.join(format!("{OPTIONAL_ID}.pipitpkg"));
        fs::remove_file(&package_path).unwrap();
        fs::create_dir_all(&package_path).unwrap();
        let error = uninstall_plugin_with_bundled_policy(
            OPTIONAL_ID,
            &installed,
            &workers,
            Some(&data),
            &trusted,
        )
        .unwrap_err();
        assert!(error.contains("卸载插件失败"), "{error}");
        let state = fs::read_to_string(installed.join("state.conf")).unwrap();
        assert!(state.contains("com.pipit.translate=disabled"));
        assert!(!state.contains("=uninstalled"));
        assert!(package_path.is_dir());
    }

    #[test]
    fn bare_exe_translate_uninstall_stays_a_user_plugin_without_tombstone() {
        let root = TempRoot::new("bare-translate");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, OPTIONAL_ID, "0.1.0", 1);
        let package_path = bundled.join(format!("{OPTIONAL_ID}.pipitpkg"));
        let empty_ids = HashSet::new();
        let empty_packages = std::collections::HashMap::new();

        install_package_with_bundled_policy(&package_path, &installed, &workers, &empty_ids)
            .unwrap();
        let loaded = load_installed_with_bundled_dir(None, &installed, &workers);
        assert_eq!(loaded.len(), 1);
        assert!(!loaded[0].bundled);
        assert_eq!(loaded[0].bundled_policy, None);

        uninstall_plugin_with_bundled_policy(
            OPTIONAL_ID,
            &installed,
            &workers,
            None,
            &empty_packages,
        )
        .unwrap();
        assert!(!installed.join(format!("{OPTIONAL_ID}.pipitpkg")).exists());
        let state_text = fs::read_to_string(installed.join("state.conf")).unwrap_or_default();
        assert!(!state_text.contains("uninstalled"));
    }

    #[test]
    fn bare_exe_install_clears_stale_tombstone_and_later_sync_keeps_package() {
        let root = TempRoot::new("stale-tombstone");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        let data = root.path().join("data");
        write_package(&bundled, REQUIRED_ID, "1.0.0", 1);
        write_package(&bundled, OPTIONAL_ID, "0.1.0", 2);
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        let trusted = trusted_bundled_packages_in(Some(&bundled));
        uninstall_plugin_with_bundled_policy(
            OPTIONAL_ID,
            &installed,
            &workers,
            Some(&data),
            &trusted,
        )
        .unwrap();
        assert!(
            plugin_packages::load_plugin_state_in(&installed)
                .uninstalled
                .contains(OPTIONAL_ID)
        );

        // The bare exe shares the profile but has no bundled package directory,
        // so the same package installs as a plain user plugin.
        let package = bundled.join(format!("{OPTIONAL_ID}.pipitpkg"));
        let bare_ids = HashSet::new();
        install_package_with_bundled_policy(&package, &installed, &workers, &bare_ids).unwrap();
        let state = plugin_packages::load_plugin_state_in(&installed);
        assert!(
            !state.uninstalled.contains(OPTIONAL_ID),
            "fresh install must clear the stale tombstone"
        );
        // Disabling after the bare-exe install must stick; a stale tombstone
        // would have suppressed the disabled entry.
        super::plugin_packages::set_plugin_enabled_in(&installed, OPTIONAL_ID, false).unwrap();
        let state = plugin_packages::load_plugin_state_in(&installed);
        assert!(state.disabled.contains(OPTIONAL_ID));

        // The installed app's next bundled sync no longer reconciles a tombstone.
        let report =
            sync_bundled_plugins_in_with_data(Some(&bundled), &installed, &workers, Some(&data));
        assert!(
            report.skipped_uninstalled.is_empty(),
            "{:?}",
            report.skipped_uninstalled
        );
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert!(installed.join(format!("{OPTIONAL_ID}.pipitpkg")).exists());
        let loaded = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        let translate = loaded
            .iter()
            .find(|plugin| plugin.package.id == OPTIONAL_ID)
            .expect("installed package must survive sync");
        assert!(!translate.enabled, "explicit disable survives sync");
        assert!(
            translate.bundled,
            "identical bytes regain bundled provenance"
        );
    }

    #[test]
    fn uninstall_surfaces_worker_and_data_cleanup_failures() {
        let root = TempRoot::new("cleanup-errors");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        let data = root.path().join("data");
        write_package(&bundled, REQUIRED_ID, "1.0.0", 1);
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        write_plugin_artifacts(&data, REQUIRED_ID);
        let worker = worker_files_for(&workers, REQUIRED_ID)
            .pop()
            .expect("worker file");
        let conf = data.join(format!("{REQUIRED_ID}.conf"));
        let secrets = data.join(format!("{REQUIRED_ID}.secrets.dat"));
        let kv = data.join(format!("{REQUIRED_ID}.kv.dat"));
        for blocked in [&worker, &conf, &secrets, &kv] {
            fs::remove_file(blocked).unwrap();
            fs::create_dir_all(blocked).unwrap();
        }

        let error = plugin_packages::remove_installed_package_artifacts_in(
            REQUIRED_ID,
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap_err();
        assert!(error.contains("worker"), "{error}");
        assert!(error.contains("插件配置"), "{error}");
        assert!(error.contains("插件密钥"), "{error}");
        assert!(error.contains("插件存储"), "{error}");
        assert!(!installed.join(format!("{REQUIRED_ID}.pipitpkg")).exists());

        // Cleanup was best-effort: every failure was reported and a retry
        // after clearing the blockers succeeds idempotently.
        for blocked in [&worker, &conf, &secrets, &kv] {
            fs::remove_dir_all(blocked).unwrap();
        }
        plugin_packages::remove_installed_package_artifacts_in(
            REQUIRED_ID,
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
    }

    #[test]
    fn optional_explicit_install_accepts_any_version_clears_tombstone_and_keeps_disabled() {
        let root = TempRoot::new("optional-install");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        let data = root.path().join("data");
        write_package(&bundled, OPTIONAL_ID, "0.2.0", 1);
        let bundled_path = bundled.join(format!("{OPTIONAL_ID}.pipitpkg"));
        let trusted = trusted_bundled_ids_in(Some(&bundled));
        let trusted_packages = trusted_bundled_packages_in(Some(&bundled));
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);

        uninstall_plugin_with_bundled_policy(
            OPTIONAL_ID,
            &installed,
            &workers,
            Some(&data),
            &trusted_packages,
        )
        .unwrap();
        install_package_with_bundled_policy(&bundled_path, &installed, &workers, &trusted).unwrap();
        let state = super::plugin_packages::load_plugin_state_in(&installed);
        assert!(!state.uninstalled.contains(OPTIONAL_ID));
        let loaded = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert!(loaded[0].enabled, "restored install defaults to enabled");
        assert_eq!(loaded[0].package.version, "0.2.0");

        // Disabled state survives explicit Optional reinstall, including a lower version.
        super::plugin_packages::set_plugin_enabled_in(&installed, OPTIONAL_ID, false).unwrap();
        let lower = write_package(root.path(), OPTIONAL_ID, "0.1.0", 3);
        install_package_with_bundled_policy(&lower, &installed, &workers, &trusted).unwrap();
        let loaded = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert_eq!(loaded[0].package.version, "0.1.0");
        assert!(
            !loaded[0].enabled,
            "disabled is preserved on explicit install"
        );

        // Uninstalling while disabled writes only the tombstone; restoring re-enables.
        install_package_with_bundled_policy(&bundled_path, &installed, &workers, &trusted).unwrap();
        uninstall_plugin_with_bundled_policy(
            OPTIONAL_ID,
            &installed,
            &workers,
            Some(&data),
            &trusted_packages,
        )
        .unwrap();
        let state = super::plugin_packages::load_plugin_state_in(&installed);
        assert!(state.uninstalled.contains(OPTIONAL_ID));
        assert!(!state.disabled.contains(OPTIONAL_ID));
        install_package_with_bundled_policy(&lower, &installed, &workers, &trusted).unwrap();
        let loaded = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert!(loaded[0].enabled);

        // Explicit restore entry point clears the tombstone and enables the plugin.
        install_package_with_bundled_policy(&bundled_path, &installed, &workers, &trusted).unwrap();
        uninstall_plugin_with_bundled_policy(
            OPTIONAL_ID,
            &installed,
            &workers,
            Some(&data),
            &trusted_packages,
        )
        .unwrap();
        restore_optional_plugin_in(OPTIONAL_ID, Some(&bundled), &installed, &workers).unwrap();
        let state = super::plugin_packages::load_plugin_state_in(&installed);
        assert!(!state.uninstalled.contains(OPTIONAL_ID));
        let loaded = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert!(loaded[0].enabled);
        assert_eq!(loaded[0].package.version, "0.2.0");
        assert_eq!(loaded[0].bundled_policy, Some(BundledPolicy::Optional));

        assert!(
            restore_optional_plugin_in(REQUIRED_ID, Some(&bundled), &installed, &workers).is_err()
        );
        assert!(restore_optional_plugin_in(OPTIONAL_ID, None, &installed, &workers).is_err());
    }

    #[test]
    fn required_explicit_install_still_requires_strictly_higher_version() {
        let root = TempRoot::new("required-install");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, REQUIRED_ID, "1.0.0", 1);
        let trusted = trusted_bundled_ids_in(Some(&bundled));
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        for version in ["0.9.0", "1.0.0"] {
            let candidate = write_package(root.path(), REQUIRED_ID, version, 2);
            let error =
                install_package_with_bundled_policy(&candidate, &installed, &workers, &trusted)
                    .unwrap_err();
            assert!(error.contains("拒绝安装随附插件"), "{error}");
        }
        let higher = write_package(root.path(), REQUIRED_ID, "2.0.0", 3);
        install_package_with_bundled_policy(&higher, &installed, &workers, &trusted).unwrap();
        let loaded = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert_eq!(loaded[0].package.version, "2.0.0");
    }

    #[test]
    fn restorable_optional_packages_lists_only_valid_uninstalled_optional_packages() {
        let root = TempRoot::new("restorable");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, REQUIRED_ID, "1.0.0", 1);
        write_package(&bundled, OPTIONAL_ID, "0.1.0", 2);
        assert!(restorable_optional_packages_in(None, &installed, &workers).is_empty());

        let restorable = restorable_optional_packages_in(Some(&bundled), &installed, &workers);
        assert_eq!(restorable.len(), 1);
        assert_eq!(restorable[0].id, OPTIONAL_ID);
        assert_eq!(restorable[0].version, "0.1.0");
        assert_eq!(restorable[0].name, OPTIONAL_ID);

        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        assert!(
            restorable_optional_packages_in(Some(&bundled), &installed, &workers).is_empty(),
            "installed optional package is not restorable"
        );

        // A corrupt installed file counts as not installed.
        fs::write(installed.join(format!("{OPTIONAL_ID}.pipitpkg")), b"broken").unwrap();
        assert_eq!(
            restorable_optional_packages_in(Some(&bundled), &installed, &workers).len(),
            1
        );

        // A bad bundled package disappears from the restorable list.
        fs::write(bundled.join(format!("{OPTIONAL_ID}.pipitpkg")), b"broken").unwrap();
        assert!(restorable_optional_packages_in(Some(&bundled), &installed, &workers).is_empty());
    }

    #[test]
    fn load_installed_reconciles_tombstoned_optional_package_and_workers() {
        let root = TempRoot::new("load-reconcile");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, REQUIRED_ID, "1.0.0", 1);
        write_package(&bundled, OPTIONAL_ID, "0.1.0", 2);
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        // Simulate a crash after writing the tombstone and before deleting files.
        write_state_entries(
            &installed,
            &[(OPTIONAL_ID, "disabled"), (OPTIONAL_ID, "uninstalled")],
        );
        let plugins = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].package.id, REQUIRED_ID);
        assert!(!installed.join(format!("{OPTIONAL_ID}.pipitpkg")).exists());
        assert!(worker_files_for(&workers, OPTIONAL_ID).is_empty());
        let state = super::plugin_packages::load_plugin_state_in(&installed);
        assert!(state.uninstalled.contains(OPTIONAL_ID));
        assert!(!state.disabled.contains(OPTIONAL_ID));
        assert!(
            restorable_optional_packages_in(Some(&bundled), &installed, &workers)
                .iter()
                .any(|package| package.id == OPTIONAL_ID)
        );
    }

    #[test]
    fn legacy_builtin_opt_outs_migrate_once_into_bundled_plugin_state() {
        let root = TempRoot::new("legacy-opt-out");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, "com.pipit.developer-tools", "0.1.0", 1);
        write_package(&bundled, "com.pipit.system-tools", "0.1.0", 2);
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);

        let mut settings = crate::settings::AppSettings::default();
        settings.plugins.calculator = false;
        settings.plugins.units = false;
        settings.plugins.transforms = false;
        settings.plugins.system_settings = false;
        let migrated = super::migrate_legacy_plugin_opt_outs_in(&installed, &settings).unwrap();
        assert!(migrated.legacy_opt_outs_migrated);
        assert!(migrated.disabled.contains("com.pipit.developer-tools"));
        assert!(migrated.disabled.contains("com.pipit.system-tools"));
        let state_text = fs::read_to_string(installed.join("state.conf")).unwrap();
        assert!(state_text.contains("# legacy_opt_outs_migrated"));
        let loaded = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert_eq!(loaded.len(), 2);
        assert!(loaded.iter().all(|plugin| !plugin.enabled));

        // Re-enabling in the plugin center must survive later starts with the
        // same legacy settings file (migration is one-time).
        plugin_packages::set_plugin_enabled_in(&installed, "com.pipit.developer-tools", true)
            .unwrap();
        let again = super::migrate_legacy_plugin_opt_outs_in(&installed, &settings).unwrap();
        assert!(!again.disabled.contains("com.pipit.developer-tools"));
        assert!(again.disabled.contains("com.pipit.system-tools"));
        let loaded = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        let developer = loaded
            .iter()
            .find(|plugin| plugin.package.id == "com.pipit.developer-tools")
            .unwrap();
        assert!(developer.enabled, "one-time migration must not re-disable");
        let state = plugin_packages::load_plugin_state_in(&installed);
        assert!(state.legacy_opt_outs_migrated);

        // Only system_settings=false disables system-tools and leaves
        // developer-tools enabled.
        let root = TempRoot::new("legacy-opt-out-system");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, "com.pipit.developer-tools", "0.1.0", 1);
        write_package(&bundled, "com.pipit.system-tools", "0.1.0", 2);
        sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
        let mut settings = crate::settings::AppSettings::default();
        settings.plugins.system_settings = false;
        let migrated = super::migrate_legacy_plugin_opt_outs_in(&installed, &settings).unwrap();
        assert!(!migrated.disabled.contains("com.pipit.developer-tools"));
        assert!(migrated.disabled.contains("com.pipit.system-tools"));
        let loaded = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        let developer = loaded
            .iter()
            .find(|plugin| plugin.package.id == "com.pipit.developer-tools")
            .unwrap();
        let system = loaded
            .iter()
            .find(|plugin| plugin.package.id == "com.pipit.system-tools")
            .unwrap();
        assert!(developer.enabled);
        assert!(!system.enabled);

        // Default (all-enabled) settings still record the one-time marker.
        let root = TempRoot::new("legacy-opt-out-default");
        let installed = root.path().join("installed");
        let migrated = super::migrate_legacy_plugin_opt_outs_in(
            &installed,
            &crate::settings::AppSettings::default(),
        )
        .unwrap();
        assert!(migrated.disabled.is_empty());
        assert!(migrated.legacy_opt_outs_migrated);
        assert!(plugin_packages::load_plugin_state_in(&installed).legacy_opt_outs_migrated);
    }

    #[test]
    fn legacy_opt_out_migration_defers_until_target_plugin_is_installed() {
        let root = TempRoot::new("legacy-opt-out-deferred");
        let bundled = root.path().join("bundled");
        let installed = root.path().join("installed");
        let workers = root.path().join("workers");
        write_package(&bundled, "com.pipit.developer-tools", "0.2.0", 1);
        let mut settings = crate::settings::AppSettings::default();
        settings.plugins.transforms = false;
        // Target package is absent: opt-out intent must not be lost and the
        // one-time marker must not be written yet.
        let deferred = super::migrate_legacy_plugin_opt_outs_in(&installed, &settings).unwrap();
        assert!(!deferred.legacy_opt_outs_migrated);
        assert!(deferred.disabled.is_empty());
        assert!(!installed.join("state.conf").exists());

        // Once bundled sync installs the package, the same sync applies the
        // deferred opt-out and records the marker.
        let report = super::sync_bundled_plugins_in_with_data_and_settings(
            Some(&bundled),
            &installed,
            &workers,
            None,
            Some(&settings),
        );
        assert!(report.failed.is_empty());
        let state = plugin_packages::load_plugin_state_in(&installed);
        assert!(state.legacy_opt_outs_migrated);
        assert!(state.disabled.contains("com.pipit.developer-tools"));
        let loaded = load_installed_with_bundled_dir(Some(&bundled), &installed, &workers);
        assert_eq!(loaded.len(), 1);
        assert!(!loaded[0].enabled);
    }
}
