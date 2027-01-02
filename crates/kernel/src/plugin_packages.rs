//! Host-side `.pipitpkg` storage, DPAPI secret vault, and settings cache.
//!
//! Pure manifest parsing, ZIP archive reading, template expansion, and keyword
//! conflict detection live in `pipit_protocol`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub use pipit_protocol::archive::*;
use pipit_protocol::native::NativeTarget;
pub use pipit_protocol::plugin::*;

const STATE_FILE_NAME: &str = "state.conf";
const MAX_STATE_BYTES: usize = 64 * 1024;
const MAX_PLUGIN_SETTINGS_BYTES: usize = 32 * 1024;
const MAX_SECRETS_FILE_BYTES: usize = 64 * 1024;
pub const SECRETS_MAGIC: &[u8; 8] = b"PIPITS01";
static NEXT_WORKER_TEMP: AtomicU64 = AtomicU64::new(1);
static NEXT_PACKAGE_TEMP: AtomicU64 = AtomicU64::new(1);

/// In-memory cache of resolved plugin settings (`plugin_id -> key -> value`),
/// combining manifest defaults, non-secret `.conf`, and DPAPI-decrypted secrets.
pub type PluginSettingsCache = HashMap<String, HashMap<String, String>>;

#[derive(Debug, Clone, PartialEq)]
pub struct InstalledPlugin {
    pub package: PluginPackage,
    pub enabled: bool,
    pub bundled: bool,
    pub bundled_policy: Option<crate::bundled_plugins::BundledPolicy>,
}

pub struct MaterializedWorker {
    pub path: PathBuf,
    pub created: bool,
}

pub fn missing_plugin_package_message(id: &str) -> String {
    let name = match id {
        "com.pipit.developer-tools" => "开发者工具",
        "com.pipit.system-tools" => "系统工具",
        "com.pipit.web-search" => "浏览器历史",
        "com.pipit.agent-sessions" => "Agent 会话",
        "com.pipit.ide-projects" => "IDE 项目",
        "com.pipit.translate" => "翻译",
        _ => "",
    };
    if name.is_empty() {
        "尚未安装该插件包，请先安装后再启用".to_owned()
    } else {
        format!("尚未安装「{name}」，请先安装后再启用")
    }
}

pub fn installed_plugins_dir() -> Option<PathBuf> {
    crate::host::host().installed_plugins_dir()
}

fn plugin_data_dir() -> Option<PathBuf> {
    crate::host::host().plugin_data_dir()
}

pub fn plugin_worker_dir() -> Option<PathBuf> {
    crate::host::host().plugin_workers_dir()
}

pub fn native_worker_digest(bytes: &[u8]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash ^= bytes.len() as u64;
    format!("{hash:016x}")
}

pub fn native_worker_file_name(id: &str, digest: &str, target: NativeTarget) -> String {
    if target.is_windows() {
        format!("{id}.{digest}.exe")
    } else {
        format!("{id}.{digest}")
    }
}

fn is_native_worker_file_name(name: &str, id: &str) -> bool {
    let stem = name.strip_suffix(".exe").unwrap_or(name);
    let Some((candidate_id, digest)) = stem.rsplit_once('.') else {
        return false;
    };
    candidate_id == id && digest.len() == 16 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn native_worker_paths_in(worker_dir: &Path, id: &str) -> Vec<PathBuf> {
    if !is_valid_plugin_id(id) {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(worker_dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| is_native_worker_file_name(name, id))
        })
        .collect()
}

pub fn remove_stale_native_workers_in(worker_dir: &Path, id: &str, keep: &Path) {
    for path in native_worker_paths_in(worker_dir, id) {
        if path != keep {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn materialize_native_worker_in(
    worker_dir: &Path,
    package: &PluginPackage,
) -> Result<MaterializedWorker, String> {
    if !is_valid_plugin_id(&package.id) {
        return Err("invalid plugin id for native worker".to_owned());
    }
    let host = NativeTarget::current()
        .ok_or_else(|| "native plugins are not supported on this host target".to_owned())?;
    let target = package.native_target.ok_or_else(|| {
        let available = package
            .available_native_targets
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "native plugin has no executable for host target `{host}`; package targets: {available}"
        )
    })?;
    if !target.matches_host(host) {
        return Err(format!(
            "native plugin target `{target}` cannot run on host target `{host}`"
        ));
    }
    let bytes = package
        .native_bytes
        .as_deref()
        .ok_or_else(|| "native plugin executable is missing".to_owned())?;
    let digest = native_worker_digest(bytes);
    let path = worker_dir.join(native_worker_file_name(&package.id, &digest, target));
    if fs::read(&path).ok().as_deref() == Some(bytes) {
        crate::host::host().make_executable(&path)?;
        return Ok(MaterializedWorker {
            path,
            created: false,
        });
    }
    fs::create_dir_all(worker_dir).map_err(|e| format!("create native worker directory: {e}"))?;
    let sequence = NEXT_WORKER_TEMP.fetch_add(1, Ordering::Relaxed);
    let tmp = worker_dir.join(format!(
        "{}.{}.{}.tmp",
        package.id,
        std::process::id(),
        sequence
    ));
    if let Err(error) = fs::write(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("write native worker: {error}"));
    }
    if let Err(error) = crate::host::host().make_executable(&tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(error);
    }
    let existed = fs::symlink_metadata(&path).is_ok();
    if let Err(error) = crate::host::host().atomic_replace_file(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("activate native worker: {error}"));
    }
    Ok(MaterializedWorker {
        path,
        created: !existed,
    })
}

pub fn materialize_native_worker(package: &PluginPackage) -> Result<PathBuf, String> {
    let worker_dir =
        plugin_worker_dir().ok_or_else(|| "plugin worker directory is unavailable".to_owned())?;
    materialize_native_worker_in(&worker_dir, package).map(|worker| worker.path)
}

fn has_valid_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(PACKAGE_EXTENSION))
}

pub fn plugin_visual(package: &PluginPackage) -> (String, String, u8) {
    let mut hash = 0u32;
    for byte in package.id.bytes() {
        hash = hash.wrapping_mul(33).wrapping_add(u32::from(byte));
    }
    let accent = (hash % 6) as u8;
    let fallback = package
        .name
        .chars()
        .find(|character| !character.is_whitespace())
        .map(|character| character.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "插".to_owned());
    let kind = package.icon.clone().unwrap_or_else(|| {
        if package.theme.is_some() {
            match hash % 4 {
                0 => "theme",
                1 => "theme-ice",
                2 => "theme-iris",
                _ => "theme-warm",
            }
            .to_owned()
        } else {
            "plugin".to_owned()
        }
    });
    (kind, fallback, accent)
}

/// 插件包声明的设置默认值。
pub fn plugin_setting_defaults(package: &PluginPackage) -> HashMap<String, String> {
    package
        .settings
        .iter()
        .map(|spec| (spec.key.clone(), spec.default_value.clone()))
        .collect()
}

/// 已保存配置覆盖插件声明的默认值，缺失键回落到默认值。
#[cfg(test)]
pub fn plugin_settings_with_defaults(
    package: &PluginPackage,
    saved: HashMap<String, String>,
) -> HashMap<String, String> {
    let mut settings = plugin_setting_defaults(package);
    settings.extend(saved);
    settings
}

pub fn load_plugin_settings(id: &str) -> HashMap<String, String> {
    if !is_valid_plugin_id(id) {
        return HashMap::new();
    }
    let Some(dir) = plugin_data_dir() else {
        return HashMap::new();
    };
    load_plain_conf(&dir.join(format!("{id}.conf")))
}

fn load_plain_conf(path: &Path) -> HashMap<String, String> {
    let Ok(meta) = fs::metadata(path) else {
        return HashMap::new();
    };
    if meta.len() > MAX_PLUGIN_SETTINGS_BYTES as u64 {
        return HashMap::new();
    }
    let Ok(text) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for line in text.lines().take(MAX_SETTINGS_PER_PLUGIN * 2) {
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            if is_valid_setting_key(key) {
                map.insert(key.to_owned(), unescape_value(v.trim()));
            }
        }
    }
    map
}

fn save_plain_conf(path: &Path, map: &HashMap<String, String>) -> Result<(), String> {
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let mut out = String::new();
    for k in keys {
        let escaped = map[k]
            .replace('\\', "\\\\")
            .replace('\n', "\\n")
            .replace('\t', "\\t");
        out.push_str(k);
        out.push('=');
        out.push_str(&escaped);
        out.push('\n');
    }
    let tmp = path.with_extension("conf.tmp");
    fs::write(&tmp, out).map_err(|e| format!("写入插件配置失败: {e}"))?;
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|e| format!("提交插件配置失败: {e}"))?;
    }
    Ok(())
}

fn secrets_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.secrets.dat"))
}

fn encode_secrets_payload(map: &HashMap<String, String>) -> Vec<u8> {
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let mut out = Vec::new();
    out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
    for key in keys {
        let val = &map[key];
        let kb = key.as_bytes();
        let vb = val.as_bytes();
        out.extend_from_slice(&(kb.len() as u32).to_le_bytes());
        out.extend_from_slice(&(vb.len() as u32).to_le_bytes());
        out.extend_from_slice(kb);
        out.extend_from_slice(vb);
    }
    out
}

fn decode_secrets_payload(plaintext: &[u8]) -> Option<HashMap<String, String>> {
    if plaintext.len() < 4 {
        return None;
    }
    let count = u32::from_le_bytes(plaintext[0..4].try_into().ok()?) as usize;
    if count > MAX_SETTINGS_PER_PLUGIN * 2 {
        return None;
    }
    let mut cursor = 4usize;
    let mut map = HashMap::with_capacity(count);
    for _ in 0..count {
        let klen = u32::from_le_bytes(
            plaintext
                .get(cursor..cursor.checked_add(4)?)?
                .try_into()
                .ok()?,
        ) as usize;
        cursor += 4;
        let vlen = u32::from_le_bytes(
            plaintext
                .get(cursor..cursor.checked_add(4)?)?
                .try_into()
                .ok()?,
        ) as usize;
        cursor += 4;
        if klen > 64 || vlen > 2048 {
            return None;
        }
        let key = std::str::from_utf8(plaintext.get(cursor..cursor.checked_add(klen)?)?)
            .ok()?
            .to_owned();
        cursor += klen;
        let val = std::str::from_utf8(plaintext.get(cursor..cursor.checked_add(vlen)?)?)
            .ok()?
            .to_owned();
        cursor += vlen;
        if is_valid_setting_key(&key) {
            map.insert(key, val);
        }
    }
    Some(map)
}

pub fn load_secrets_file(path: &Path) -> HashMap<String, String> {
    let Ok(meta) = fs::metadata(path) else {
        return HashMap::new();
    };
    if meta.len() > MAX_SECRETS_FILE_BYTES as u64 {
        return HashMap::new();
    }
    let Ok(bytes) = fs::read(path) else {
        return HashMap::new();
    };
    if bytes.len() <= SECRETS_MAGIC.len() || &bytes[..SECRETS_MAGIC.len()] != SECRETS_MAGIC {
        return HashMap::new();
    }
    let Some(plaintext) = crate::host::host().unprotect_secret(&bytes[SECRETS_MAGIC.len()..])
    else {
        return HashMap::new();
    };
    decode_secrets_payload(&plaintext).unwrap_or_default()
}

pub fn save_secrets_file(path: &Path, map: &HashMap<String, String>) -> Result<(), String> {
    if map.is_empty() {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("删除插件密钥文件失败: {e}")),
        }
    }
    let plaintext = encode_secrets_payload(map);
    let protected = crate::host::host().protect_secret(&plaintext)?;
    let mut blob = Vec::with_capacity(SECRETS_MAGIC.len() + protected.len());
    blob.extend_from_slice(SECRETS_MAGIC);
    blob.extend_from_slice(&protected);
    let tmp = path.with_extension("secrets.tmp");
    fs::write(&tmp, blob).map_err(|e| format!("写入加密插件密钥失败: {e}"))?;
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|e| format!("提交加密插件密钥失败: {e}"))?;
    }
    Ok(())
}

pub fn load_plugin_secret_keys(id: &str) -> HashSet<String> {
    if !is_valid_plugin_id(id) {
        return HashSet::new();
    }
    let Some(dir) = plugin_data_dir() else {
        return HashSet::new();
    };
    load_secrets_file(&secrets_path(&dir, id))
        .into_keys()
        .collect()
}

pub fn load_plugin_settings_for_package(package: &PluginPackage) -> HashMap<String, String> {
    let mut merged = plugin_setting_defaults(package);
    if !is_valid_plugin_id(&package.id) {
        return merged;
    }
    let Some(dir) = plugin_data_dir() else {
        return merged;
    };
    merged.extend(load_plain_conf(&dir.join(format!("{}.conf", package.id))));
    merged.extend(load_secrets_file(&secrets_path(&dir, &package.id)));
    merged
}

pub fn build_settings_cache(installed: &[InstalledPlugin]) -> PluginSettingsCache {
    let mut cache = HashMap::with_capacity(installed.len());
    for plugin in installed {
        if plugin.enabled {
            cache.insert(
                plugin.package.id.clone(),
                load_plugin_settings_for_package(&plugin.package),
            );
        }
    }
    cache
}

pub fn save_plugin_setting_for_package(
    package: &PluginPackage,
    key: &str,
    value: &str,
) -> Result<(), String> {
    if !is_valid_plugin_id(&package.id) {
        return Err(format!("插件 ID `{}` 非法", package.id));
    }
    if !is_valid_setting_key(key) {
        return Err(format!("配置键 `{key}` 非法"));
    }
    let spec = package
        .settings
        .iter()
        .find(|s| s.key == key)
        .ok_or_else(|| format!("插件 `{}` 未声明配置项 `{key}`", package.id))?;
    let normalized = validate_setting_value(spec, value)?;

    let dir = plugin_data_dir().ok_or_else(|| "找不到 Pipit 数据目录".to_owned())?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件配置目录失败: {e}"))?;
    let conf_path = dir.join(format!("{}.conf", package.id));
    let sec_path = secrets_path(&dir, &package.id);

    if spec.secret {
        let mut secrets = load_secrets_file(&sec_path);
        if normalized.is_empty() {
            secrets.remove(key);
        } else {
            secrets.insert(key.to_owned(), normalized);
        }
        save_secrets_file(&sec_path, &secrets)?;

        // Scrub any legacy plaintext copy of this secret from `.conf`.
        let mut plain = load_plain_conf(&conf_path);
        if plain.remove(key).is_some() {
            save_plain_conf(&conf_path, &plain)?;
        }
    } else {
        let mut plain = load_plain_conf(&conf_path);
        plain.insert(key.to_owned(), normalized);
        save_plain_conf(&conf_path, &plain)?;
    }
    Ok(())
}

pub fn validate_package_file(path: &Path) -> Result<(PluginPackage, Vec<u8>), String> {
    if !has_valid_extension(path) {
        return Err(format!(
            "仅支持 `.{PACKAGE_EXTENSION}` 插件包文件，收到: {}",
            path.display()
        ));
    }
    let meta = fs::metadata(path).map_err(|e| format!("无法读取插件包 {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("路径不是文件: {}", path.display()));
    }
    if meta.len() > MAX_ARCHIVE_BYTES as u64 {
        return Err(format!(
            "插件包体积超过上限 ({} > {} 字节)",
            meta.len(),
            MAX_ARCHIVE_BYTES
        ));
    }
    let bytes = fs::read(path).map_err(|e| format!("无法读取插件包内容: {e}"))?;
    let bundle = parse_package_bytes(&bytes)?;
    Ok((bundle.package, bytes))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginState {
    pub disabled: HashSet<String>,
    pub uninstalled: HashSet<String>,
    /// Set once legacy `plugin.builtin.*=false` opt-outs have been copied into
    /// `disabled`, so a later manual re-enable is never undone by the migration.
    pub legacy_opt_outs_migrated: bool,
}

const LEGACY_OPT_OUTS_MIGRATED_MARKER: &str = "# legacy_opt_outs_migrated";

fn is_optional_tombstone_id(id: &str) -> bool {
    crate::bundled_plugins::bundled_policy_for(id)
        == Some(crate::bundled_plugins::BundledPolicy::Optional)
}

pub fn load_plugin_state_in(installed_dir: &Path) -> PluginState {
    let path = installed_dir.join(STATE_FILE_NAME);
    let Ok(meta) = fs::metadata(&path) else {
        return PluginState::default();
    };
    if meta.len() > MAX_STATE_BYTES as u64 {
        return PluginState::default();
    }
    let Ok(text) = fs::read_to_string(path) else {
        return PluginState::default();
    };
    let mut state = PluginState::default();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == LEGACY_OPT_OUTS_MIGRATED_MARKER {
            state.legacy_opt_outs_migrated = true;
            continue;
        }
        let Some((id, value)) = trimmed.split_once('=') else {
            continue;
        };
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        match value.trim() {
            "disabled" => {
                state.uninstalled.remove(id);
                state.disabled.insert(id.to_owned());
            }
            "uninstalled" if is_optional_tombstone_id(id) => {
                state.disabled.remove(id);
                state.uninstalled.insert(id.to_owned());
            }
            _ => {}
        }
    }
    state
}

pub fn save_plugin_state_in(installed_dir: &Path, state: &PluginState) -> Result<(), String> {
    fs::create_dir_all(installed_dir).map_err(|e| format!("创建插件存储目录失败: {e}"))?;
    let mut entries: Vec<(&str, &str)> = Vec::new();
    for id in &state.uninstalled {
        if is_optional_tombstone_id(id) {
            entries.push((id.as_str(), "uninstalled"));
        }
    }
    for id in &state.disabled {
        if !state.uninstalled.contains(id) {
            entries.push((id.as_str(), "disabled"));
        }
    }
    entries.sort_by(|left, right| left.0.cmp(right.0));
    let mut out = String::new();
    if state.legacy_opt_outs_migrated {
        out.push_str(LEGACY_OPT_OUTS_MIGRATED_MARKER);
        out.push('\n');
    }
    for (id, value) in entries {
        out.push_str(id);
        out.push('=');
        out.push_str(value);
        out.push('\n');
    }
    if out.len() > MAX_STATE_BYTES {
        return Err(format!(
            "插件状态超过上限 ({} > {} 字节)",
            out.len(),
            MAX_STATE_BYTES
        ));
    }
    let target = installed_dir.join(STATE_FILE_NAME);
    let tmp = installed_dir.join(format!("{STATE_FILE_NAME}.tmp"));
    fs::write(&tmp, out).map_err(|e| format!("写入插件状态失败: {e}"))?;
    let synced = fs::OpenOptions::new()
        .write(true)
        .open(&tmp)
        .and_then(|file| file.sync_all());
    if let Err(error) = synced {
        let _ = fs::remove_file(&tmp);
        return Err(format!("同步插件状态失败: {error}"));
    }
    if let Err(error) = crate::host::host().atomic_replace_file(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("提交插件状态失败: {error}"));
    }
    Ok(())
}

#[allow(dead_code)]
pub fn load_disabled_set_in(installed_dir: &Path) -> HashSet<String> {
    load_plugin_state_in(installed_dir).disabled
}

#[allow(dead_code)]
pub fn save_disabled_set_in(
    installed_dir: &Path,
    disabled: &HashSet<String>,
) -> Result<(), String> {
    let mut state = load_plugin_state_in(installed_dir);
    state.disabled = disabled.clone();
    for id in disabled {
        state.uninstalled.remove(id);
    }
    save_plugin_state_in(installed_dir, &state)
}

/// Loads installed packages. `trusted_bundled` maps each trusted bundled
/// package id to the exact bytes shipped beside the executable; a package is
/// marked `bundled` (and gets bundled policy and inline trust) only when the
/// installed file is byte-identical to that bundled artifact. A same-id
/// package installed from anywhere else is treated as an ordinary user plugin.
pub fn load_installed_from(
    installed_dir: &Path,
    worker_dir: &Path,
    trusted_bundled: &HashMap<String, Vec<u8>>,
) -> Vec<InstalledPlugin> {
    let Ok(entries) = fs::read_dir(installed_dir) else {
        return Vec::new();
    };
    let mut state = load_plugin_state_in(installed_dir);
    let mut state_dirty = false;
    let mut plugins = Vec::new();

    for entry in entries.flatten() {
        if plugins.len() >= MAX_INSTALLED_PLUGINS {
            break;
        }
        let path = entry.path();
        if !has_valid_extension(&path) {
            continue;
        }
        let Ok((pkg, raw_bytes)) = validate_package_file(&path) else {
            continue;
        };
        let bundled = trusted_bundled
            .get(&pkg.id)
            .is_some_and(|expected| expected.as_slice() == raw_bytes.as_slice());
        let bundled_policy = if bundled {
            crate::bundled_plugins::bundled_policy_for(&pkg.id)
        } else {
            None
        };
        if bundled_policy == Some(crate::bundled_plugins::BundledPolicy::Optional)
            && state.uninstalled.contains(&pkg.id)
        {
            let _ = fs::remove_file(&path);
            for worker in native_worker_paths_in(worker_dir, &pkg.id) {
                let _ = fs::remove_file(worker);
            }
            if state.disabled.remove(&pkg.id) {
                state_dirty = true;
            }
            continue;
        }
        if pkg.runtime == PluginRuntime::Native {
            let Ok(worker) = materialize_native_worker_in(worker_dir, &pkg) else {
                continue;
            };
            remove_stale_native_workers_in(worker_dir, &pkg.id, &worker.path);
        }
        let enabled = !state.disabled.contains(&pkg.id);
        plugins.push(InstalledPlugin {
            package: pkg,
            enabled,
            bundled,
            bundled_policy,
        });
    }

    if state_dirty {
        let _ = save_plugin_state_in(installed_dir, &state);
    }
    plugins.sort_by(|a, b| a.package.name.cmp(&b.package.name));
    plugins
}

pub fn load_installed() -> Vec<InstalledPlugin> {
    let Some(dir) = installed_plugins_dir() else {
        return Vec::new();
    };
    let Some(worker_dir) = plugin_worker_dir() else {
        return Vec::new();
    };
    let trusted_bundled = crate::bundled_plugins::trusted_bundled_packages();
    load_installed_from(&dir, &worker_dir, &trusted_bundled)
}

/// True only when the installed package file exists and is byte-identical to
/// the bundled artifact, i.e. bundled provenance rather than a same-id spoof.
pub fn installed_package_matches_bundled_in(
    installed_dir: &Path,
    id: &str,
    bundled_bytes: &[u8],
) -> bool {
    let Some(path) = package_file_path_in(installed_dir, id) else {
        return false;
    };
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {}
        _ => return false,
    }
    fs::read(&path).is_ok_and(|bytes| bytes.as_slice() == bundled_bytes)
}

pub fn package_file_path_in(installed_dir: &Path, id: &str) -> Option<PathBuf> {
    if !is_valid_plugin_id(id) {
        return None;
    }
    Some(installed_dir.join(format!("{id}.{PACKAGE_EXTENSION}")))
}

pub fn write_package_file_atomic_in(
    installed_dir: &Path,
    id: &str,
    raw_bytes: &[u8],
) -> Result<PathBuf, String> {
    if !is_valid_plugin_id(id) {
        return Err(format!("invalid plugin id: {id}"));
    }
    fs::create_dir_all(installed_dir).map_err(|e| format!("创建插件存储目录失败: {e}"))?;
    let target = installed_dir.join(format!("{id}.{PACKAGE_EXTENSION}"));
    let sequence = NEXT_PACKAGE_TEMP.fetch_add(1, Ordering::Relaxed);
    let tmp = installed_dir.join(format!(".{id}.{}.{}.tmp", std::process::id(), sequence));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("创建插件包临时文件失败: {e}"))?;
    let written = file.write_all(raw_bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = written {
        let _ = fs::remove_file(&tmp);
        return Err(format!("写入插件包失败: {error}"));
    }
    if let Err(error) = crate::host::host().atomic_replace_file(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("保存插件包失败: {error}"));
    }
    Ok(target)
}

pub fn install_package_file_in(
    path: &Path,
    installed_dir: &Path,
    worker_dir: &Path,
) -> Result<PluginPackage, String> {
    let (pkg, raw_bytes) = validate_package_file(path)?;
    if pkg.runtime == PluginRuntime::Wasm && pkg.wasm_bytes.is_none() {
        return Err(
            "`runtime = wasm` 插件必须以 ZIP `.pipitpkg` 打包并包含有效的 `plugin.wasm`（可用 `pipit plugin pack <dir>` 生成）"
                .to_owned(),
        );
    }
    fs::create_dir_all(installed_dir).map_err(|e| format!("创建插件存储目录失败: {e}"))?;

    let target = installed_dir.join(format!("{}.{PACKAGE_EXTENSION}", pkg.id));
    let existed_before = target.exists();
    if !existed_before {
        let count = fs::read_dir(installed_dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| has_valid_extension(&e.path()))
                    .count()
            })
            .unwrap_or(0);
        if count >= MAX_INSTALLED_PLUGINS {
            return Err(format!("已安装插件数量达到上限 ({MAX_INSTALLED_PLUGINS})"));
        }
    }

    let worker = if pkg.runtime == PluginRuntime::Native {
        Some(materialize_native_worker_in(worker_dir, &pkg)?)
    } else {
        None
    };
    if let Err(error) = write_package_file_atomic_in(installed_dir, &pkg.id, &raw_bytes) {
        if let Some(worker) = &worker
            && worker.created
        {
            let _ = fs::remove_file(&worker.path);
        }
        return Err(error);
    }
    if let Some(worker) = &worker {
        remove_stale_native_workers_in(worker_dir, &pkg.id, &worker.path);
    }
    // A fresh install supersedes any stale uninstall tombstone left in a
    // shared profile (for example a bare-exe install over a profile where the
    // installed app uninstalled the optional bundled plugin). Otherwise the
    // next bundled sync would reconcile the tombstone and delete this package.
    let mut state = load_plugin_state_in(installed_dir);
    if state.uninstalled.remove(&pkg.id)
        && let Err(error) = save_plugin_state_in(installed_dir, &state)
    {
        if !existed_before {
            let _ = fs::remove_file(&target);
            if let Some(worker) = &worker
                && worker.created
            {
                let _ = fs::remove_file(&worker.path);
            }
        }
        return Err(error);
    }
    // Disabled state is intentionally preserved across installs and upgrades.
    Ok(pkg)
}

fn remove_file_if_exists(path: &Path) -> Result<(), std::io::Error> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn remove_installed_package_artifacts_in(
    id: &str,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
) -> Result<(), String> {
    let path =
        package_file_path_in(installed_dir, id).ok_or_else(|| format!("插件 ID `{id}` 非法"))?;
    if path.exists() {
        fs::remove_file(&path).map_err(|e| format!("卸载插件失败: {e}"))?;
    }
    // Best-effort cleanup of every remaining artifact, then report whatever
    // failed instead of silently leaving workers/config/secrets/storage behind.
    let mut failures = Vec::new();
    for worker in native_worker_paths_in(worker_dir, id) {
        if let Err(error) = remove_file_if_exists(&worker) {
            failures.push(format!("删除 worker 失败 ({}): {error}", worker.display()));
        }
    }
    if let Some(dir) = data_dir {
        if let Err(error) = remove_file_if_exists(&dir.join(format!("{id}.conf"))) {
            failures.push(format!("删除插件配置失败: {error}"));
        }
        if let Err(error) = remove_file_if_exists(&secrets_path(dir, id)) {
            failures.push(format!("删除插件密钥失败: {error}"));
        }
        if let Err(error) = pipit_capability_broker::try_purge_plugin_storage(dir, id) {
            failures.push(error);
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("清理插件数据不完整: {}", failures.join("；")))
    }
}

pub fn uninstall_package_in(
    id: &str,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
) -> Result<(), String> {
    let path =
        package_file_path_in(installed_dir, id).ok_or_else(|| format!("插件 ID `{id}` 非法"))?;
    if !path.exists() {
        return Err(missing_plugin_package_message(id));
    }
    remove_installed_package_artifacts_in(id, installed_dir, worker_dir, data_dir)?;
    let mut state = load_plugin_state_in(installed_dir);
    let mut changed = state.disabled.remove(id);
    changed |= state.uninstalled.remove(id);
    if changed {
        let _ = save_plugin_state_in(installed_dir, &state);
    }
    Ok(())
}

fn read_native_entry(path: &Path) -> Result<Vec<u8>, String> {
    let size = fs::metadata(path)
        .map_err(|error| format!("unable to inspect {}: {error}", path.display()))?
        .len();
    if size > MAX_NATIVE_BYTES as u64 {
        return Err(format!(
            "native plugin executable exceeds the {MAX_NATIVE_BYTES}-byte limit: {}",
            path.display()
        ));
    }
    fs::read(path).map_err(|error| format!("unable to read {}: {error}", path.display()))
}

fn collect_native_entries(dir: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut entries = Vec::new();
    for target in NativeTarget::ALL {
        if target == NativeTarget::WindowsX86_64Legacy {
            continue;
        }
        let name = target.archive_entry_name();
        let path = dir.join(&name);
        if path.is_file() {
            entries.push((name, read_native_entry(&path)?));
        }
    }
    if entries.is_empty() {
        let legacy = dir.join(NATIVE_ENTRY_NAME);
        if legacy.is_file() {
            entries.push((NATIVE_ENTRY_NAME.to_owned(), read_native_entry(&legacy)?));
        }
    }
    if entries.len() > pipit_protocol::native::MAX_NATIVE_TARGETS {
        return Err(format!(
            "native plugin package exceeds the {} target limit",
            pipit_protocol::native::MAX_NATIVE_TARGETS
        ));
    }
    Ok(entries)
}

/// Packs a plugin directory into a validated `.pipitpkg` ZIP archive.
///
/// Native workers may be placed at
/// `native/<target-triple>/plugin` (or `plugin.exe` on Windows). The legacy
/// root `plugin.exe` layout is also accepted when no target-specific entries
/// are present.
pub fn pack_plugin_directory(
    dir: &Path,
    out_path: Option<&Path>,
) -> Result<(PathBuf, PluginPackage), String> {
    if !dir.is_dir() {
        return Err(format!("目录不存在: `{}`", dir.display()));
    }
    let manifest_path = ["manifest.pipit", "manifest.txt", "manifest.ini"]
        .into_iter()
        .map(|name| dir.join(name))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            "目录缺少清单文件（manifest.pipit / manifest.txt / manifest.ini）".to_owned()
        })?;
    let manifest_bytes = fs::read(&manifest_path).map_err(|e| format!("读取清单文件失败: {e}"))?;

    let icon_bytes = ["assets/icon.png", "icon.png"]
        .into_iter()
        .map(|rel| dir.join(rel))
        .find(|p| p.is_file())
        .map(fs::read)
        .transpose()
        .map_err(|e| format!("读取图标文件失败: {e}"))?;

    let wasm_path = dir.join("plugin.wasm");
    let wasm_bytes = if wasm_path.is_file() {
        Some(fs::read(&wasm_path).map_err(|e| format!("读取 plugin.wasm 失败: {e}"))?)
    } else {
        None
    };

    let native_entries = collect_native_entries(dir)?;

    let mut entries: Vec<(&str, &[u8])> = vec![("manifest.pipit", &manifest_bytes)];
    if let Some(ref icon) = icon_bytes {
        entries.push(("assets/icon.png", icon));
    }
    if let Some(ref wasm) = wasm_bytes {
        entries.push(("plugin.wasm", wasm));
    }
    for (name, data) in &native_entries {
        entries.push((name.as_str(), data.as_slice()));
    }
    let archive = create_stored_zip(&entries);
    let bundle = parse_package_bytes(&archive)?;

    let target = out_path
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.join(format!("{}.{PACKAGE_EXTENSION}", bundle.package.id)));
    fs::write(&target, &archive).map_err(|e| format!("写入插件包失败: {e}"))?;
    Ok((target, bundle.package))
}

/// Scaffolds a minimal standalone plugin directory ready for `pipit plugin pack`.
pub fn init_plugin_directory(dir: &Path, wasm: bool) -> Result<PathBuf, String> {
    if dir.exists() {
        return Err(format!("目标目录已存在: `{}`", dir.display()));
    }
    fs::create_dir_all(dir.join("assets")).map_err(|e| format!("创建插件目录失败: {e}"))?;
    let folder_name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("my-plugin")
        .to_ascii_lowercase()
        .replace(
            |c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_',
            "-",
        );
    let plugin_id = format!("com.example.{folder_name}");
    let manifest = if wasm {
        format!(
            "PIPIT-PLUGIN-V3\n\
[plugin]\n\
id = {plugin_id}\n\
name = {folder_name}\n\
version = 0.1.0\n\
author = Your Name\n\
description = Isolated WASM plugin for Pipit\n\
icon = code\n\
runtime = wasm\n\
host_api = ^1\n\
\n\
[permissions]\n\
storage = true\n\
notify = true\n\
\n\
[command.run]\n\
title = Run {folder_name}\n\
subtitle = Execute in isolated WASM worker\n\
keywords = {folder_name}, run\n\
action = plugin_command\n\
value = run\n\
\n\
[tray.open]\n\
title = Run {folder_name}\n\
action = plugin_command\n\
value = run\n\
default_enabled = false\n"
        )
    } else {
        format!(
            "PIPIT-PLUGIN-V3\n\
[plugin]\n\
id = {plugin_id}\n\
name = {folder_name}\n\
version = 0.1.0\n\
author = Your Name\n\
description = Declarative plugin for Pipit\n\
icon = plugin\n\
runtime = declarative\n\
host_api = ^1\n\
\n\
[command.hello]\n\
title = Hello {folder_name}\n\
subtitle = Copy greeting text\n\
keywords = {folder_name}, hello\n\
action = copy_text\n\
value = Hello from {folder_name}!\n\
\n\
[tray.hello]\n\
title = Hello {folder_name}\n\
action = copy_text\n\
value = Hello from {folder_name}!\n\
default_enabled = false\n"
        )
    };
    let manifest_path = dir.join("manifest.pipit");
    fs::write(&manifest_path, manifest).map_err(|e| format!("写入清单模板失败: {e}"))?;
    Ok(manifest_path)
}

pub fn set_plugin_enabled_in(installed_dir: &Path, id: &str, enabled: bool) -> Result<(), String> {
    let path =
        package_file_path_in(installed_dir, id).ok_or_else(|| format!("插件 ID `{id}` 非法"))?;
    if !path.exists() {
        return Err(missing_plugin_package_message(id));
    }
    let mut state = load_plugin_state_in(installed_dir);
    if enabled {
        state.disabled.remove(id);
    } else if !state.uninstalled.contains(id) {
        state.disabled.insert(id.to_owned());
    }
    save_plugin_state_in(installed_dir, &state)
}

pub fn set_plugin_enabled(id: &str, enabled: bool) -> Result<(), String> {
    let installed_dir =
        installed_plugins_dir().ok_or_else(|| "找不到 Pipit 插件目录".to_owned())?;
    set_plugin_enabled_in(&installed_dir, id, enabled)
}

/// Returns operating-system permission problems for a plugin's declared
/// capabilities (for example macOS TCC denying a browser-history root).
pub fn plugin_permission_issues(installed: &InstalledPlugin) -> Vec<String> {
    crate::host::host().plugin_permission_issues(&installed.package.permissions)
}

/// Auto-disables every enabled plugin whose declared capabilities are blocked
/// by missing OS permissions, persisting the disabled state so it does not
/// keep failing silently on every launch. Returns the affected plugins with
/// their issues so the caller can log or surface a reminder.
pub fn disable_plugins_missing_permissions(
    installed: &mut [InstalledPlugin],
) -> Vec<(String, String, Vec<String>)> {
    let mut disabled = Vec::new();
    for plugin in installed.iter_mut() {
        if !plugin.enabled {
            continue;
        }
        let issues = plugin_permission_issues(plugin);
        if issues.is_empty() {
            continue;
        }
        let _ = set_plugin_enabled(&plugin.package.id, false);
        plugin.enabled = false;
        disabled.push((
            plugin.package.id.clone(),
            plugin.package.name.clone(),
            issues,
        ));
    }
    disabled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_worker_names_are_content_scoped_and_plugin_scoped() {
        let first = native_worker_digest(b"first executable");
        let second = native_worker_digest(b"second executable");
        assert_ne!(first, second);

        let name =
            native_worker_file_name("com.example.tools", &first, NativeTarget::WindowsX86_64Gnu);
        assert!(is_native_worker_file_name(&name, "com.example.tools"));
        assert!(name.ends_with(".exe"));
        let macos =
            native_worker_file_name("com.example.tools", &second, NativeTarget::MacosAarch64);
        assert!(is_native_worker_file_name(&macos, "com.example.tools"));
        assert!(!macos.ends_with(".exe"));
        assert!(!is_native_worker_file_name(&name, "com.example.tool"));
        assert!(!is_native_worker_file_name(
            "com.example.tools.exe",
            "com.example.tools"
        ));
    }

    #[test]
    fn packs_target_specific_native_worker_for_the_current_host() {
        let Some(target) = NativeTarget::current() else {
            return;
        };
        let root = std::env::temp_dir().join(format!(
            "pipit-native-pack-{}-{}",
            std::process::id(),
            NEXT_WORKER_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let relative = target.archive_entry_name();
        let worker = root.join(&relative);
        fs::create_dir_all(worker.parent().unwrap()).unwrap();
        fs::write(
            root.join("manifest.pipit"),
            "PIPIT-PLUGIN-V3\n[plugin]\nid = com.example.native\n\
             name = Native\nversion = 1.0.0\nruntime = native\n",
        )
        .unwrap();
        let executable = if target.is_windows() {
            &b"MZ\0\0"[..]
        } else if matches!(
            target,
            NativeTarget::MacosAarch64 | NativeTarget::MacosX86_64
        ) {
            &b"\xcf\xfa\xed\xfe\0\0\0\0"[..]
        } else {
            &b"\x7fELF\0\0\0\0"[..]
        };
        fs::write(&worker, executable).unwrap();

        let output = root.join("packed.pipitpkg");
        let (archive_path, package) =
            pack_plugin_directory(&root, Some(&output)).expect("target-specific package");
        assert_eq!(archive_path, output);
        assert_eq!(package.native_target, Some(target));
        assert_eq!(package.native_bytes.as_deref(), Some(executable));
        let _ = fs::remove_dir_all(&root);
    }

    const VALID_PKG: &str = "\
PIPIT-PLUGIN-V1
[plugin]
id = com.example.devtools
name = 开发者速查
version = 1.0.0
author = Pipit Community
description = 常用开发文档与命令模板
runtime = declarative

[command.rust-docs]
title = Rust 标准库文档
subtitle = 打开 doc.rust-lang.org/std
keywords = rust, std, docs, wd
prefix = rs
action = open_url
value = https://doc.rust-lang.org/std/?search={query}

[command.cargo-check]
title = Cargo 检查命令
subtitle = 复制 cargo check --workspace
keywords = cargo, check
action = copy_text
value = cargo check --workspace

[command.open-uuid]
title = 快捷生成 UUID
subtitle = 填充 uuid 查询
keywords = uuid, id
action = fill_query
value = uuid
";

    #[test]
    fn parses_valid_package() {
        let pkg = parse_package(VALID_PKG).expect("valid package");
        assert_eq!(pkg.id, "com.example.devtools");
        assert_eq!(pkg.kind, PluginKind::Command);
        assert_eq!(pkg.commands.len(), 3);
    }

    #[test]
    fn parses_v2_theme_and_hybrid_packages_with_settings() {
        let theme_pkg = "\
PIPIT-PLUGIN-V2
[plugin]
id = com.example.nord
name = Nord Frost
version = 2.0.0
kind = theme
[theme]
base = dark
accent = #88C0D0
panel_bg = #1E2430E0
liquid_glass = true
panel_radius = 22
";
        let pkg = parse_package(theme_pkg).expect("valid theme package");
        assert_eq!(pkg.kind, PluginKind::Theme);
        let t = pkg.theme.unwrap();
        assert_eq!(t.base, ThemeBase::Dark);
        assert_eq!(t.accent.as_deref(), Some("#88C0D0"));
        assert_eq!(t.panel_radius, Some(22));
        assert!(pkg.commands.is_empty());

        let hybrid = "\
PIPIT-PLUGIN-V2
[plugin]
id = com.example.hybrid
name = Hybrid Pack
version = 1.0.0
kind = hybrid
[theme]
base = light
accent = #E056A0
[setting.repo]
label = 默认仓库
default = rust-lang/rust
[command.open]
title = 打开仓库
action = open_url
value = https://github.com/{setting.repo}/issues?q={query}
";
        let h = parse_package(hybrid).expect("valid hybrid package");
        assert_eq!(h.kind, PluginKind::Hybrid);
        assert_eq!(h.settings.len(), 1);
        assert_eq!(h.settings[0].key, "repo");
    }

    #[test]
    fn secrets_payload_round_trips_binary_framing() {
        let mut map = HashMap::new();
        map.insert("api_key".to_owned(), "ghp_super_secret".to_owned());
        map.insert("region".to_owned(), "cn-east".to_owned());
        let encoded = encode_secrets_payload(&map);
        let decoded = decode_secrets_payload(&encoded).expect("valid framing");
        assert_eq!(decoded, map);
    }

    #[test]
    fn rejects_invalid_hex_color_in_theme() {
        let bad = "\
PIPIT-PLUGIN-V2
[plugin]
id = com.example.badtheme
name = Bad
version = 1.0.0
kind = theme
[theme]
base = dark
accent = blue
";
        assert!(parse_package(bad).is_err());
    }

    #[test]
    fn expands_template_placeholders() {
        let mut settings = HashMap::new();
        settings.insert("team".to_owned(), "pipit".to_owned());
        let expanded = expand_plugin_template(
            "https://example.com/{setting.team}?q={query}&d={date}",
            "hello world",
            &settings,
            true,
        );
        assert!(expanded.starts_with("https://example.com/pipit?q=hello%20world&d=20"));
        let with_uuid = expand_plugin_template("id={uuid}", "", &settings, false);
        assert_eq!(with_uuid.len(), 3 + 36);
    }

    #[test]
    fn setting_defaults_fill_missing_saved_values_and_saved_values_win() {
        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V1
[plugin]
id = com.test.setting-defaults
name = Defaults
version = 1.0.0
[setting.prefix]
label = 前缀
default = base64
[setting.engine]
label = 引擎
default = bing
[command.run]
title = Run
keywords = run
action = fill_query
value = {setting.prefix} {query}
",
        )
        .unwrap();

        let mut saved = HashMap::new();
        saved.insert("engine".to_owned(), "google".to_owned());
        let settings = plugin_settings_with_defaults(&pkg, saved);

        assert_eq!(settings.get("prefix").map(String::as_str), Some("base64"));
        assert_eq!(settings.get("engine").map(String::as_str), Some("google"));
        assert_eq!(
            expand_plugin_template("{setting.prefix} {query}", "", &settings, false),
            "base64 "
        );
    }

    #[test]
    fn rejects_bad_header() {
        let err = parse_package("[plugin]\nid = com.a.b\n").unwrap_err();
        assert!(err.contains(MAGIC_HEADER_V3));
    }

    #[test]
    fn rejects_reserved_builtin_namespace() {
        let pkg = "\
PIPIT-PLUGIN-V1
id = builtin.clipboard
name = Fake
version = 1.0.0
[command.a]
title = A
action = copy_text
value = hi
";
        assert!(parse_package(pkg).is_err());
    }

    #[test]
    fn rejects_file_url_and_unsafe_action() {
        let file_url = "\
PIPIT-PLUGIN-V1
id = com.example.badurl
name = BadURL
version = 1.0.0
[command.a]
title = Open Local
action = open_url
value = file:///C:/Windows/System32/cmd.exe
";
        assert!(parse_package(file_url).is_err());

        let unsafe_action = "\
PIPIT-PLUGIN-V1
id = com.example.exec
name = BadAction
version = 1.0.0
[command.a]
title = Run Shell
action = run_shell
value = whoami
";
        assert!(parse_package(unsafe_action).is_err());
    }

    #[test]
    fn parses_parent_and_child_scopes_for_agent_session_contract() {
        let pkg = "\
PIPIT-PLUGIN-V2
[plugin]
id = com.example.agent-sessions
name = Agent 会话
version = 1.0.0
kind = command
runtime = declarative

[scope.agent]
label = Agent 会话
keywords = agent, hh, 会话
placeholder = 搜索本地 Agent 会话…
pinned = true

[scope.opencode]
label = OpenCode
parent = agent
keywords = opencode, oc
placeholder = 搜索 OpenCode 会话…
action = copy_text
value = opencode search {query}
";
        let parsed = parse_package(pkg).expect("valid scoped package");
        assert_eq!(parsed.kind, PluginKind::Command);
        assert!(parsed.commands.is_empty());
        assert_eq!(parsed.scopes.len(), 2);
        assert_eq!(parsed.scopes[0].id, "agent");
        assert!(parsed.scopes[0].pinned);
        assert_eq!(parsed.scopes[0].parent, None);
        assert_eq!(parsed.scopes[1].id, "opencode");
        assert_eq!(parsed.scopes[1].parent.as_deref(), Some("agent"));
        assert_eq!(parsed.scopes[1].keywords, vec!["opencode", "oc"]);
        assert!(matches!(
            parsed.scopes[1].action,
            Some(PluginActionSpec::CopyText(_))
        ));
    }

    #[test]
    fn rejects_invalid_scope_parent_and_half_action() {
        let missing_parent = "\
PIPIT-PLUGIN-V2
[plugin]
id = com.example.badscope
name = Bad Scope
version = 1.0.0
[scope.child]
label = Child
parent = missing
";
        assert!(parse_package(missing_parent).is_err());

        let half_action = "\
PIPIT-PLUGIN-V2
[plugin]
id = com.example.halfscope
name = Half Scope
version = 1.0.0
[scope.docs]
label = Docs
action = open_url
";
        assert!(parse_package(half_action).is_err());
    }

    #[test]
    fn rejects_non_pipitpkg_extension() {
        let err = validate_package_file(Path::new("C:/tmp/plugin.txt")).unwrap_err();
        assert!(err.contains(PACKAGE_EXTENSION));
    }

    #[test]
    fn parses_declared_icon_tokens_and_rejects_invalid_ones() {
        let pkg = parse_package(
            "\
PIPIT-PLUGIN-V2
[plugin]
id = com.example.icons
name = Icon Pack
version = 1.0.0
kind = command
icon = code
[command.run]
title = Run
action = copy_text
value = ok
",
        )
        .unwrap();
        assert_eq!(pkg.icon.as_deref(), Some("code"));
        let (kind, glyph, accent) = plugin_visual(&pkg);
        assert_eq!(kind, "code");
        assert_eq!(glyph, "I");
        assert!(accent < 6);

        let long = "x".repeat(25);
        for bad in ["Code", "bad icon", "a.b", "", long.as_str()] {
            let text = format!(
                "PIPIT-PLUGIN-V1\n[plugin]\nid = com.example.badicon\nname = Bad\nversion = 1.0.0\nicon = {bad}\n[command.run]\ntitle = Run\naction = copy_text\nvalue = ok\n"
            );
            assert!(
                parse_package(&text).is_err(),
                "icon {bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn theme_and_command_packages_get_distinct_fallback_icons() {
        let theme = parse_package(
            "\
PIPIT-PLUGIN-V2
[plugin]
id = com.example.theme-fallback
name = Fallback Theme
version = 1.0.0
kind = theme
[theme]
base = dark
accent = #88C0D0
",
        )
        .unwrap();
        let (kind, glyph, accent) = plugin_visual(&theme);
        assert!(matches!(
            kind.as_str(),
            "theme" | "theme-ice" | "theme-iris" | "theme-warm"
        ));
        assert_eq!(glyph, "F");
        assert!(accent < 6);

        let command = parse_package(VALID_PKG).unwrap();
        let (kind, glyph, _) = plugin_visual(&command);
        assert_eq!(kind, "plugin");
        assert_eq!(glyph, "开");
    }

    fn state_test_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pipit-plugin-state-{label}-{}-{}",
            std::process::id(),
            NEXT_WORKER_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn state_file_parses_disabled_uninstalled_mutual_exclusion_and_required_tombstones() {
        let dir = state_test_dir("parse");
        fs::write(
            dir.join(STATE_FILE_NAME),
            "com.example.a=disabled\n\
             com.pipit.translate=uninstalled\n\
             com.pipit.agent-sessions=uninstalled\n\
             com.pipit.translate=disabled\n\
             com.example.b=uninstalled\n\
             com.example.c=unknown\n",
        )
        .unwrap();
        let state = load_plugin_state_in(&dir);
        assert!(state.disabled.contains("com.example.a"));
        assert!(
            state.disabled.contains("com.pipit.translate"),
            "later line wins and disabled/uninstalled are mutually exclusive"
        );
        assert!(!state.uninstalled.contains("com.pipit.translate"));
        assert!(
            !state.uninstalled.contains("com.pipit.agent-sessions"),
            "required IDs never get an uninstalled tombstone"
        );
        assert!(!state.disabled.contains("com.pipit.agent-sessions"));
        assert!(!state.uninstalled.contains("com.example.b"));
        assert!(!state.disabled.contains("com.example.c"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_file_saves_sorted_entries_and_limits_optional_tombstones() {
        let dir = state_test_dir("save");
        let mut state = PluginState::default();
        state.uninstalled.insert("com.pipit.translate".to_owned());
        state
            .uninstalled
            .insert("com.pipit.agent-sessions".to_owned());
        state.disabled.insert("com.example.z".to_owned());
        state.disabled.insert("com.example.a".to_owned());
        state.disabled.insert("com.pipit.translate".to_owned());
        save_plugin_state_in(&dir, &state).unwrap();
        let text = fs::read_to_string(dir.join(STATE_FILE_NAME)).unwrap();
        assert_eq!(
            text,
            "com.example.a=disabled\n\
             com.example.z=disabled\n\
             com.pipit.translate=uninstalled\n"
        );
        assert!(!dir.join(format!("{STATE_FILE_NAME}.tmp")).exists());

        let mut oversized = PluginState::default();
        for index in 0..3000 {
            oversized
                .disabled
                .insert(format!("com.example.plugin-{index:05}"));
        }
        assert!(save_plugin_state_in(&dir, &oversized).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_plugin_enabled_does_not_disturb_uninstalled_tombstone() {
        let dir = state_test_dir("enabled");
        let package = dir.join("com.pipit.translate.pipitpkg");
        let manifest = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.pipit.translate
name = Translate
version = 0.1.0
author = Pipit
runtime = declarative
[command.run]
title = Run
keywords = run
action = copy_text
value = ok
";
        fs::write(
            &package,
            create_stored_zip(&[("manifest.pipit", manifest.as_bytes())]),
        )
        .unwrap();
        let mut state = PluginState::default();
        state.uninstalled.insert("com.pipit.translate".to_owned());
        save_plugin_state_in(&dir, &state).unwrap();

        set_plugin_enabled_in(&dir, "com.pipit.translate", false).unwrap();
        let after_disable = load_plugin_state_in(&dir);
        assert!(after_disable.uninstalled.contains("com.pipit.translate"));
        assert!(after_disable.disabled.is_empty());

        set_plugin_enabled_in(&dir, "com.pipit.translate", true).unwrap();
        let after_enable = load_plugin_state_in(&dir);
        assert!(
            after_enable.uninstalled.contains("com.pipit.translate"),
            "enable must not clear an uninstalled tombstone"
        );
        assert!(after_enable.disabled.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
