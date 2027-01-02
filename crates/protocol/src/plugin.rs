//! Canonical `.pipitpkg` v1 / v2 / v3 / v4 / v5 manifest schema, parser,
//! validator, template expander, and keyword conflict detector.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::archive::{is_zip_archive, read_package_archive};
pub use crate::context_action::{ContextActionTargetKind, is_valid_context_action_id};
use crate::native::NativeTarget;

mod parse;

pub use parse::parse_package;

pub const PACKAGE_EXTENSION: &str = "pipitpkg";
pub const MAGIC_HEADER_V1: &str = "PIPIT-PLUGIN-V1";
pub const MAGIC_HEADER_V2: &str = "PIPIT-PLUGIN-V2";
pub const MAGIC_HEADER_V3: &str = "PIPIT-PLUGIN-V3";
pub const MAGIC_HEADER_V4: &str = "PIPIT-PLUGIN-V4";
pub const MAGIC_HEADER_V5: &str = "PIPIT-PLUGIN-V5";
pub const MAX_PACKAGE_BYTES: usize = 256 * 1024;
pub const MAX_INSTALLED_PLUGINS: usize = 64;
pub const MAX_COMMANDS_PER_PLUGIN: usize = 64;
pub const MAX_SECONDARY_ACTIONS_PER_COMMAND: usize = 6;
pub const MAX_SCOPES_PER_PLUGIN: usize = 16;
pub const MAX_KEYWORDS_PER_COMMAND: usize = 16;
pub const MAX_SETTINGS_PER_PLUGIN: usize = 16;
pub const MAX_SELECT_OPTIONS: usize = 12;
pub const MAX_NETWORK_DOMAINS: usize = 16;
pub const MAX_FILESYSTEM_READ_ROOTS: usize = 24;
pub const MAX_PAGES_PER_PLUGIN: usize = 8;
pub const MAX_PAGE_ITEMS: usize = 64;
pub const MAX_PAGE_ACTIONS: usize = 6;
pub const MAX_PAGE_BODY_BYTES: usize = 16 * 1024;
pub const MAX_TRAY_ITEMS_PER_PLUGIN: usize = 8;
pub const MAX_CONTEXT_ACTIONS_PER_PLUGIN: usize = 16;

static UUID_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginRuntime {
    Declarative,
    Wasm,
    Native,
}

impl PluginRuntime {
    pub fn label(self) -> &'static str {
        match self {
            Self::Declarative => "declarative",
            Self::Wasm => "wasm",
            Self::Native => "native",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Declarative => "声明式",
            Self::Wasm => "沙箱模块",
            Self::Native => "本地程序",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginKind {
    Command,
    Theme,
    Hybrid,
}

impl PluginKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Theme => "theme",
            Self::Hybrid => "hybrid",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Command => "命令插件",
            Self::Theme => "主题插件",
            Self::Hybrid => "复合插件",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginSurface {
    Suggest,
    Scoped,
}

impl PluginSurface {
    pub fn label(self) -> &'static str {
        match self {
            Self::Suggest => "suggest",
            Self::Scoped => "scoped",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginPermissions {
    pub network: Vec<String>,
    pub storage: bool,
    pub secrets: bool,
    pub clipboard_write: bool,
    pub open: bool,
    pub notify: bool,
    pub filesystem_read: Vec<String>,
    pub process_spawn: Vec<String>,
    pub window_control: Vec<String>,
    pub process_control: Vec<String>,
    pub system_actions: Vec<String>,
}

impl PluginPermissions {
    pub fn is_empty(&self) -> bool {
        self.network.is_empty()
            && !self.storage
            && !self.secrets
            && !self.clipboard_write
            && !self.open
            && !self.notify
            && self.filesystem_read.is_empty()
            && self.process_spawn.is_empty()
            && self.window_control.is_empty()
            && self.process_control.is_empty()
            && self.system_actions.is_empty()
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.network.is_empty() {
            parts.push(format!("network: {}", self.network.join(", ")));
        }
        if self.storage {
            parts.push("storage".to_owned());
        }
        if self.secrets {
            parts.push("secrets".to_owned());
        }
        if self.clipboard_write {
            parts.push("clipboard.write".to_owned());
        }
        if self.open {
            parts.push("open".to_owned());
        }
        if self.notify {
            parts.push("notify".to_owned());
        }
        if !self.filesystem_read.is_empty() {
            parts.push(format!(
                "filesystem.read: {}",
                self.filesystem_read.join(", ")
            ));
        }
        if !self.process_spawn.is_empty() {
            parts.push(format!("process.spawn: {}", self.process_spawn.join(", ")));
        }
        if !self.window_control.is_empty() {
            parts.push(format!(
                "window.control: {}",
                self.window_control.join(", ")
            ));
        }
        if !self.process_control.is_empty() {
            parts.push(format!(
                "process.control: {}",
                self.process_control.join(", ")
            ));
        }
        if !self.system_actions.is_empty() {
            parts.push(format!(
                "system.actions: {}",
                self.system_actions.join(", ")
            ));
        }
        if parts.is_empty() {
            "无额外权限".to_owned()
        } else {
            parts.join(" · ")
        }
    }
}

impl PluginPermissions {
    pub fn allows_window_control(&self, operation: &str) -> bool {
        self.window_control.iter().any(|value| value == operation)
    }

    pub fn allows_process_control(&self, operation: &str) -> bool {
        self.process_control.iter().any(|value| value == operation)
    }

    pub fn allows_system_action(&self, action: &str) -> bool {
        self.system_actions.iter().any(|value| value == action)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeBase {
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginThemeSpec {
    pub base: ThemeBase,
    /// Two-tier semantic slots
    pub surface: Option<String>,
    pub text: Option<String>,
    pub danger: Option<String>,
    pub success: Option<String>,
    pub warning: Option<String>,
    pub row_radius: Option<u8>,
    /// Legacy & advanced override slots
    pub accent: Option<String>,
    pub panel_bg: Option<String>,
    pub panel_bg_bottom: Option<String>,
    pub sidebar_bg: Option<String>,
    pub card_bg: Option<String>,
    pub text_primary: Option<String>,
    pub text_secondary: Option<String>,
    pub border_color: Option<String>,
    pub glass_tint: Option<String>,
    pub liquid_glass: Option<bool>,
    pub panel_radius: Option<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PluginSettingType {
    String,
    Secret,
    Bool,
    Select(Vec<String>),
    Number { min: Option<f64>, max: Option<f64> },
    Path,
}

impl PluginSettingType {
    pub fn label(&self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Secret => "secret",
            Self::Bool => "bool",
            Self::Select(_) => "select",
            Self::Number { .. } => "number",
            Self::Path => "path",
        }
    }

    pub fn options(&self) -> Vec<String> {
        match self {
            Self::Select(opts) => opts.clone(),
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PluginSettingSpec {
    pub key: String,
    pub label: String,
    pub description: String,
    pub setting_type: PluginSettingType,
    pub default_value: String,
    pub secret: bool,
    pub placeholder: String,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginActionSpec {
    OpenUrl(String),
    CopyText(String),
    FillQuery(String),
    OpenPage(String),
    Notify(String),
    PluginCommand(String),
}

impl PluginActionSpec {
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::OpenUrl(_) => "open_url",
            Self::CopyText(_) => "copy_text",
            Self::FillQuery(_) => "fill_query",
            Self::OpenPage(_) => "open_page",
            Self::Notify(_) => "notify",
            Self::PluginCommand(_) => "plugin_command",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginTraySpec {
    pub id: String,
    pub title: String,
    pub action: PluginActionSpec,
    pub default_enabled: bool,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextActionPlatform {
    Windows,
    Macos,
}

impl ContextActionPlatform {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Macos => "macos",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "windows" => Some(Self::Windows),
            "macos" => Some(Self::Macos),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginContextActionSpec {
    pub id: String,
    pub label: String,
    pub command: String,
    pub targets: Vec<ContextActionTargetKind>,
    pub platforms: Vec<ContextActionPlatform>,
    pub priority: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginSecondaryActionSpec {
    pub id: String,
    pub label: String,
    pub action: PluginActionSpec,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginCommandSpec {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub keywords: Vec<String>,
    pub prefix: Option<String>,
    pub surfaces: Vec<PluginSurface>,
    pub action: PluginActionSpec,
    pub secondary_actions: Vec<PluginSecondaryActionSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginScopeSpec {
    pub id: String,
    pub label: String,
    pub parent: Option<String>,
    pub keywords: Vec<String>,
    pub placeholder: String,
    pub pinned: bool,
    pub action: Option<PluginActionSpec>,
    pub surfaces: Vec<PluginSurface>,
    pub suggest_label: Option<String>,
    pub suggest_priority: u8,
    /// V5 opt-in: allow trusted bundled first-party plugins to answer
    /// unscoped (`all`) global queries asynchronously. Untrusted plugins may
    /// set the flag but the kernel never routes global queries to them.
    pub inline: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginPageKind {
    List,
    Detail,
}

impl PluginPageKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Detail => "detail",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPageItemSpec {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon: Option<String>,
    pub action: PluginActionSpec,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPageActionSpec {
    pub id: String,
    pub label: String,
    pub primary: bool,
    pub danger: bool,
    pub action: PluginActionSpec,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPageSpec {
    pub id: String,
    pub kind: PluginPageKind,
    pub title: String,
    pub subtitle: String,
    pub placeholder: String,
    pub body: String,
    pub items: Vec<PluginPageItemSpec>,
    pub actions: Vec<PluginPageActionSpec>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PluginPackage {
    pub manifest_version: u16,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub icon: Option<String>,
    pub host_api: Option<String>,
    pub kind: PluginKind,
    pub runtime: PluginRuntime,
    pub query_timeout_ms: u32,
    pub permissions: PluginPermissions,
    pub theme: Option<PluginThemeSpec>,
    pub settings: Vec<PluginSettingSpec>,
    pub commands: Vec<PluginCommandSpec>,
    pub scopes: Vec<PluginScopeSpec>,
    pub pages: Vec<PluginPageSpec>,
    pub tray_items: Vec<PluginTraySpec>,
    pub context_actions: Vec<PluginContextActionSpec>,
    pub icon_png: Option<Vec<u8>>,
    pub wasm_bytes: Option<Vec<u8>>,
    pub native_bytes: Option<Vec<u8>>,
    pub native_target: Option<NativeTarget>,
    pub available_native_targets: Vec<NativeTarget>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedPluginBundle {
    pub package: PluginPackage,
    pub raw_manifest: String,
    pub icon_png: Option<Vec<u8>>,
    pub is_archive: bool,
    pub has_wasm_module: bool,
    pub native_targets: Vec<NativeTarget>,
    pub has_native_executable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeywordConflict {
    pub keyword: String,
    pub owners: Vec<String>,
}

/// Detects duplicate trigger keywords shared by two or more distinct scopes/owners.
pub fn detect_keyword_conflicts<'a>(
    entries: impl IntoIterator<Item = (&'a str, &'a [String])>,
) -> Vec<KeywordConflict> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for (owner, keywords) in entries {
        let mut seen_for_owner = HashSet::new();
        for kw in keywords {
            let norm = kw.trim().to_lowercase();
            if norm.is_empty() || !seen_for_owner.insert(norm.clone()) {
                continue;
            }
            map.entry(norm).or_default().push(owner.to_owned());
        }
    }
    let mut conflicts: Vec<KeywordConflict> = map
        .into_iter()
        .filter_map(|(keyword, mut owners)| {
            if owners.len() < 2 {
                return None;
            }
            owners.sort();
            owners.dedup();
            (owners.len() >= 2).then_some(KeywordConflict { keyword, owners })
        })
        .collect();
    conflicts.sort_by(|a, b| a.keyword.cmp(&b.keyword));
    conflicts
}

pub fn is_valid_plugin_id(id: &str) -> bool {
    let len = id.len();
    if !(3..=64).contains(&len) {
        return false;
    }
    if id.starts_with("builtin.") || id.contains("..") {
        return false;
    }
    let bytes = id.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(*b, b'.' | b'-' | b'_'))
}

pub fn is_valid_command_id(id: &str) -> bool {
    let len = id.len();
    if !(1..=48).contains(&len) {
        return false;
    }
    id.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
}

pub fn host_parent_scope_id(parent: &str) -> Option<&str> {
    let id = parent.strip_prefix("host:")?;
    matches!(
        id,
        "apps" | "files" | "tools" | "clipboard" | "system" | "web"
    )
    .then_some(id)
}

pub fn is_valid_setting_key(key: &str) -> bool {
    let len = key.len();
    if !(1..=32).contains(&len) {
        return false;
    }
    key.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

pub fn is_valid_hex_color(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn is_valid_icon_token(value: &str) -> bool {
    (1..=24).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

pub fn is_safe_http_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && url.len() <= 2048
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

pub fn is_valid_network_domain(domain: &str) -> bool {
    let d = domain.trim();
    if d.is_empty()
        || d.len() > 253
        || d == "*"
        || d.contains("://")
        || d.contains('/')
        || d.contains('\\')
        || d.contains('?')
        || d.contains('#')
        || d.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let host = d.strip_prefix("*.").unwrap_or(d);
    if host.is_empty() || host.contains('*') || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

pub fn is_valid_read_root(path: &str) -> bool {
    let path = path.trim();
    if path.is_empty()
        || path.len() > 1024
        || path.contains('\0')
        || path.contains('*')
        || path.contains('?')
        || path.split(['/', '\\']).any(|part| part == "..")
    {
        return false;
    }
    if let Some(rest) = path.strip_prefix('~') {
        return rest.starts_with('/') || rest.starts_with('\\');
    }
    let bytes = path.as_bytes();
    path.starts_with('/')
        || path.starts_with("\\\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\'))
}

pub fn is_valid_program_name(program: &str) -> bool {
    let program = program.trim();
    !program.is_empty()
        && program.len() <= 128
        && !program.contains(['/', '\\', '*', '?', ':'])
        && !program.contains("..")
        && program
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

pub fn parse_bool_strict(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub fn unescape_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn validate_setting_value(spec: &PluginSettingSpec, value: &str) -> Result<String, String> {
    if value.len() > 2048 {
        return Err("配置值超过 2048 字节".to_owned());
    }
    if value
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(format!("配置项 `{}` 含有非法控制字符", spec.key));
    }
    match &spec.setting_type {
        PluginSettingType::Bool => {
            let b = parse_bool_strict(value)
                .ok_or_else(|| format!("配置项 `{}` 需为 true 或 false", spec.key))?;
            Ok(if b { "true" } else { "false" }.to_owned())
        }
        PluginSettingType::Select(options) => {
            if !options.iter().any(|opt| opt == value) {
                return Err(format!(
                    "配置项 `{}` 必须是预设选项之一：{}",
                    spec.key,
                    options.join(" / ")
                ));
            }
            Ok(value.to_owned())
        }
        PluginSettingType::Number { min, max } => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(String::new());
            }
            let n = trimmed
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("配置项 `{}` 需为有效数字", spec.key))?;
            if let Some(min) = min
                && n < *min
            {
                return Err(format!("配置项 `{}` 不能小于 {min}", spec.key));
            }
            if let Some(max) = max
                && n > *max
            {
                return Err(format!("配置项 `{}` 不能大于 {max}", spec.key));
            }
            Ok(trimmed.to_owned())
        }
        PluginSettingType::String | PluginSettingType::Secret | PluginSettingType::Path => {
            Ok(value.to_owned())
        }
    }
}

pub fn parse_package_bytes(bytes: &[u8]) -> Result<ParsedPluginBundle, String> {
    if is_zip_archive(bytes) {
        let mut extracted = read_package_archive(bytes)?;
        let mut package = parse_package(&extracted.manifest_text)?;
        if package.runtime == PluginRuntime::Wasm && extracted.wasm_bytes.is_none() {
            return Err("`runtime = wasm` 插件归档包必须包含有效的 `plugin.wasm`".to_owned());
        }
        if package.runtime == PluginRuntime::Native && !extracted.has_native_executable {
            return Err(
                "`runtime = native` requires `native/<target-triple>/plugin[.exe]` (or legacy `plugin.exe`)"
                    .to_owned(),
            );
        }
        let native_targets = extracted
            .native_executables
            .iter()
            .map(|native| native.target)
            .collect::<Vec<_>>();
        let selected = NativeTarget::current().and_then(|host| {
            extracted
                .native_executables
                .iter()
                .position(|native| native.target == host)
                .or_else(|| {
                    extracted
                        .native_executables
                        .iter()
                        .position(|native| native.target.matches_host(host))
                })
                .map(|index| extracted.native_executables.swap_remove(index))
        });
        package.icon_png = extracted.icon_png.clone();
        package.wasm_bytes = extracted.wasm_bytes;
        package.native_target = selected.as_ref().map(|native| native.target);
        package.native_bytes = selected.map(|native| native.bytes);
        package.available_native_targets = native_targets.clone();
        Ok(ParsedPluginBundle {
            package,
            raw_manifest: extracted.manifest_text,
            icon_png: extracted.icon_png,
            is_archive: true,
            has_wasm_module: extracted.has_wasm_module,
            native_targets,
            has_native_executable: extracted.has_native_executable,
        })
    } else {
        if bytes.len() > MAX_PACKAGE_BYTES {
            return Err(format!(
                "插件包体积超过上限 ({} > {} 字节)",
                bytes.len(),
                MAX_PACKAGE_BYTES
            ));
        }
        let content = std::str::from_utf8(bytes)
            .map_err(|_| "插件包必须为 UTF-8 文本或 ZIP 归档".to_owned())?;
        let package = parse_package(content)?;
        Ok(ParsedPluginBundle {
            package,
            raw_manifest: content.to_owned(),
            icon_png: None,
            is_archive: false,
            has_wasm_module: false,
            native_targets: Vec::new(),
            has_native_executable: false,
        })
    }
}

fn parse_action_kind(line_no: usize, raw: &str) -> Result<String, String> {
    let kind = raw.to_ascii_lowercase();
    match kind.as_str() {
        "open_url" | "copy_text" | "fill_query" | "open_page" | "notify" | "plugin_command" => {
            Ok(kind)
        }
        other => Err(format!(
            "第 {line_no} 行: 不安全的 action 类型 `{other}`（仅允许 open_url / copy_text / fill_query / open_page / notify / plugin_command）"
        )),
    }
}

fn validate_action(
    item_id: &str,
    item_kind: &str,
    action_kind: &str,
    action_value: String,
    known_pages: &HashSet<String>,
    runtime: PluginRuntime,
    permissions: &PluginPermissions,
) -> Result<PluginActionSpec, String> {
    match action_kind {
        "open_url" => {
            if !is_safe_http_url(&action_value) {
                return Err(format!(
                    "{item_kind} `{item_id}` 的 `open_url` 仅允许 http:// 或 https:// 链接"
                ));
            }
            Ok(PluginActionSpec::OpenUrl(action_value))
        }
        "copy_text" => {
            if action_value.len() > 4096 {
                return Err(format!(
                    "{item_kind} `{item_id}` 的 `copy_text` 超过 4096 字节"
                ));
            }
            Ok(PluginActionSpec::CopyText(action_value))
        }
        "fill_query" => {
            if action_value.len() > 128 {
                return Err(format!(
                    "{item_kind} `{item_id}` 的 `fill_query` 超过 128 字节"
                ));
            }
            Ok(PluginActionSpec::FillQuery(action_value))
        }
        "open_page" => {
            let page_id = action_value.trim();
            if !known_pages.contains(page_id) {
                return Err(format!(
                    "{item_kind} `{item_id}` 的 `open_page` 引用了不存在的页面 `{page_id}`"
                ));
            }
            Ok(PluginActionSpec::OpenPage(page_id.to_owned()))
        }
        "notify" => {
            if !permissions.notify {
                return Err(format!(
                    "{item_kind} `{item_id}` 使用了 `notify`，需在 `[permissions]` 中声明 `notify = true`"
                ));
            }
            if action_value.len() > 512 {
                return Err(format!("{item_kind} `{item_id}` 的 `notify` 超过 512 字节"));
            }
            Ok(PluginActionSpec::Notify(action_value))
        }
        "plugin_command" => {
            if !matches!(runtime, PluginRuntime::Wasm | PluginRuntime::Native) {
                return Err(format!(
                    "{item_kind} `{item_id}` 使用了 `plugin_command`，仅允许 `runtime = wasm` 或 `runtime = native` 插件"
                ));
            }
            let cmd = action_value.trim();
            if cmd.is_empty() || cmd.len() > 64 || !is_valid_command_id(cmd) {
                return Err(format!(
                    "{item_kind} `{item_id}` 的 `plugin_command` 命令 ID `{cmd}` 非法"
                ));
            }
            Ok(PluginActionSpec::PluginCommand(cmd.to_owned()))
        }
        _ => unreachable!(),
    }
}

fn parse_context_targets(
    line_no: usize,
    action_id: &str,
    raw: &str,
) -> Result<Vec<ContextActionTargetKind>, String> {
    if raw.trim().is_empty() {
        return Err(format!(
            "第 {line_no} 行: context_action `{action_id}` 的 `targets` 不能为空（需为 file / folder 的非空子集）"
        ));
    }
    let mut targets = Vec::new();
    for value in raw.split(',') {
        let value = value.trim();
        if value.is_empty() {
            return Err(format!(
                "第 {line_no} 行: context_action `{action_id}` 的 `targets` 包含空项"
            ));
        }
        let Some(target) = ContextActionTargetKind::parse(value) else {
            return Err(format!(
                "第 {line_no} 行: context_action `{action_id}` 的 `targets` 不支持 `{value}`（仅支持 file / folder）"
            ));
        };
        if targets.contains(&target) {
            return Err(format!(
                "第 {line_no} 行: context_action `{action_id}` 的 `targets` 包含重复目标 `{value}`"
            ));
        }
        targets.push(target);
    }
    Ok(targets)
}

fn parse_context_platforms(
    line_no: usize,
    action_id: &str,
    raw: &str,
) -> Result<Vec<ContextActionPlatform>, String> {
    if raw.trim().is_empty() {
        return Err(format!(
            "第 {line_no} 行: context_action `{action_id}` 的 `platforms` 不能为空（需为 windows / macos 的非空子集）"
        ));
    }
    let mut platforms = Vec::new();
    for value in raw.split(',') {
        let value = value.trim();
        if value.is_empty() {
            return Err(format!(
                "第 {line_no} 行: context_action `{action_id}` 的 `platforms` 包含空项"
            ));
        }
        let Some(platform) = ContextActionPlatform::parse(value) else {
            return Err(format!(
                "第 {line_no} 行: context_action `{action_id}` 的 `platforms` 不支持 `{value}`（仅支持 windows / macos）"
            ));
        };
        if platforms.contains(&platform) {
            return Err(format!(
                "第 {line_no} 行: context_action `{action_id}` 的 `platforms` 包含重复平台 `{value}`"
            ));
        }
        platforms.push(platform);
    }
    Ok(platforms)
}

fn parse_context_priority(line_no: usize, action_id: &str, raw: &str) -> Result<u8, String> {
    let invalid =
        || format!("第 {line_no} 行: context_action `{action_id}` 的 `priority` 需为 0-100 的整数");
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid());
    }
    let priority = raw.parse::<u16>().map_err(|_| invalid())?;
    if priority > 100 {
        return Err(invalid());
    }
    Ok(priority as u8)
}

fn parse_suggest_label(line_no: usize, raw: &str) -> Result<String, String> {
    let unescaped = unescape_value(raw);
    let label = unescaped.trim();
    if label.is_empty() {
        return Err(format!("第 {line_no} 行: 作用域 `suggest_label` 不能为空"));
    }
    if label.chars().count() > 64 {
        return Err(format!(
            "第 {line_no} 行: 作用域 `suggest_label` 不能超过 64 个字符"
        ));
    }
    if label.chars().any(char::is_control) {
        return Err(format!(
            "第 {line_no} 行: 作用域 `suggest_label` 不能包含控制字符"
        ));
    }
    let mut occurrences = 0usize;
    let mut chars = label.char_indices();
    while let Some((idx, ch)) = chars.next() {
        match ch {
            '{' => {
                if !label[idx..].starts_with("{query}") {
                    return Err(format!(
                        "第 {line_no} 行: 作用域 `suggest_label` 仅允许占位符 `{{query}}`（不支持其它 `{{...}}` 或未闭合的 `{{`）"
                    ));
                }
                occurrences += 1;
                if occurrences > 1 {
                    return Err(format!(
                        "第 {line_no} 行: 作用域 `suggest_label` 最多包含一个 `{{query}}` 占位符"
                    ));
                }
                for _ in 0..6 {
                    chars.next();
                }
            }
            '}' => {
                return Err(format!(
                    "第 {line_no} 行: 作用域 `suggest_label` 存在多余的 `}}`"
                ));
            }
            _ => {}
        }
    }
    Ok(label.to_owned())
}

fn parse_suggest_priority(line_no: usize, raw: &str) -> Result<u8, String> {
    let invalid = || format!("第 {line_no} 行: 作用域 `suggest_priority` 需为 0-100 的整数");
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid());
    }
    let priority = raw.parse::<u16>().map_err(|_| invalid())?;
    if priority > 100 {
        return Err(invalid());
    }
    Ok(priority as u8)
}

fn parse_permission_values(
    line_no: usize,
    field: &str,
    raw: &str,
    allowed: &[&str],
) -> Result<Vec<String>, String> {
    let mut values = Vec::new();
    for value in raw
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let normalized = value.to_ascii_lowercase();
        if !allowed.contains(&normalized.as_str()) {
            return Err(format!("第 {line_no} 行: `{field}` 不支持权限项 `{value}`"));
        }
        if !values.contains(&normalized) {
            values.push(normalized);
        }
    }
    Ok(values)
}

pub fn expand_plugin_template(
    template: &str,
    query: &str,
    settings: &HashMap<String, String>,
    url_encode_query: bool,
) -> String {
    let mut out = if url_encode_query {
        if template.contains("{query}") {
            template.replace("{query}", &percent_encode(query))
        } else {
            template.to_owned()
        }
    } else {
        template.replace("{query}", query)
    };
    if out.contains("{uuid}") {
        out = out.replace("{uuid}", &generate_uuid_v4());
    }
    if out.contains("{date}") || out.contains("{time}") {
        let (date, time) = current_utc_date_time();
        out = out.replace("{date}", &date).replace("{time}", &time);
    }
    if out.contains("{setting.") {
        for (k, v) in settings {
            let token = format!("{{setting.{k}}}");
            if !out.contains(&token) {
                continue;
            }
            if url_encode_query {
                let no_ctrl: String = v.chars().filter(|c| !c.is_control()).collect();
                let mut rebuilt = String::with_capacity(out.len() + no_ctrl.len());
                let mut rest = out.as_str();
                while let Some(pos) = rest.find(&token) {
                    let prefix = &rest[..pos];
                    let in_query_or_frag = rebuilt.contains('?')
                        || rebuilt.contains('#')
                        || prefix.contains('?')
                        || prefix.contains('#');
                    rebuilt.push_str(prefix);
                    if in_query_or_frag {
                        rebuilt.push_str(&percent_encode(&no_ctrl));
                    } else {
                        for ch in no_ctrl.chars().filter(|c| !c.is_whitespace()) {
                            rebuilt.push(ch);
                        }
                    }
                    rest = &rest[pos + token.len()..];
                }
                rebuilt.push_str(rest);
                out = rebuilt;
            } else {
                out = out.replace(&token, v);
            }
        }
    }
    if url_encode_query && !is_safe_http_url(&out) {
        return template.to_owned();
    }
    out
}

pub fn percent_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(*byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    encoded
}

fn mix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn generate_uuid_v4() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let pid = u64::from(std::process::id());
    let seq = UUID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let a = mix64(nanos ^ pid.rotate_left(17) ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let b = mix64(a.wrapping_add(nanos.rotate_right(13)) ^ seq.rotate_left(29));
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&a.to_le_bytes());
    bytes[8..].copy_from_slice(&b.to_le_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn current_utc_date_time() -> (String, String) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let hour = sod / 3_600;
    let minute = (sod % 3_600) / 60;
    let second = sod % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (
        format!("{year:04}-{m:02}-{d:02}"),
        format!("{hour:02}:{minute:02}:{second:02}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::create_stored_zip;
    use crate::native::NativeTarget;

    #[test]
    fn package_selects_the_current_native_target() {
        let manifest = b"PIPIT-PLUGIN-V3\n[plugin]\nid = com.test.native\n\
name = Native\nversion = 1.0.0\nruntime = native\n";
        let zip = create_stored_zip(&[
            ("manifest.pipit", manifest),
            ("native/x86_64-pc-windows-gnu/plugin.exe", b"MZ\0\0"),
            (
                "native/aarch64-apple-darwin/plugin",
                b"\xcf\xfa\xed\xfe\0\0\0\0",
            ),
            ("native/x86_64-unknown-linux-gnu/plugin", b"\x7fELF\0\0\0\0"),
        ]);
        let parsed = parse_package_bytes(&zip).expect("native package");
        let host = NativeTarget::current().expect("test host must be supported");
        assert_eq!(parsed.package.native_target, Some(host));
        assert!(parsed.package.native_bytes.is_some());
        assert_eq!(parsed.package.available_native_targets.len(), 3);
        assert_eq!(parsed.native_targets.len(), 3);
    }

    #[test]
    fn legacy_plugin_exe_selects_only_on_windows() {
        let manifest = b"PIPIT-PLUGIN-V3\n[plugin]\nid = com.test.legacy\n\
name = Legacy\nversion = 1.0.0\nruntime = native\n";
        let zip = create_stored_zip(&[("manifest.pipit", manifest), ("plugin.exe", b"MZ\0\0")]);
        let parsed = parse_package_bytes(&zip).expect("legacy package");
        let expected = NativeTarget::current()
            .filter(|host| NativeTarget::WindowsX86_64Legacy.matches_host(*host))
            .map(|_| NativeTarget::WindowsX86_64Legacy);
        assert_eq!(parsed.package.native_target, expected);
    }
    #[test]
    fn parses_v3_manifest_with_permissions_typed_settings_actions_and_pages() {
        let manifest = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.example.v3
name = V3 Workbench
version = 1.0.0
host_api = ^1
runtime = declarative

[permissions]
network = api.github.com, *.example.com
storage = true
secrets = true

[setting.env]
label = 环境
type = select
options = dev, staging, prod
default = prod

[setting.token]
label = API Token
type = secret
placeholder = ghp_...

[setting.auto_copy]
label = 自动复制
type = bool
default = true

[setting.retries]
label = 重试次数
type = number
min = 1
max = 5
default = 3

[command.open-wb]
title = 打开工作台
keywords = wb
surfaces = suggest, scoped
action = open_page
value = home

[command.open-wb.action.copy-env]
label = 复制当前环境
action = copy_text
value = env={setting.env}

[page.home]
kind = list
title = 工作台清单
subtitle = 快速条目
placeholder = 筛选…

[page.home.item.docs]
title = 查看说明页
subtitle = 进入详情页
action = open_page
value = about

[page.about]
kind = detail
title = 说明
body = 第一行\\n第二行

[page.about.action.copy]
label = 复制环境
primary = true
action = copy_text
value = {setting.env}
";
        let pkg = parse_package(manifest).expect("valid v3 manifest");
        assert_eq!(pkg.host_api.as_deref(), Some("^1"));
        assert!(pkg.permissions.storage && pkg.permissions.secrets);
        assert_eq!(
            pkg.permissions.network,
            vec!["api.github.com", "*.example.com"]
        );
        assert_eq!(pkg.settings.len(), 4);
        assert_eq!(pkg.commands[0].secondary_actions.len(), 1);
        assert_eq!(pkg.pages.len(), 2);
        assert_eq!(pkg.pages[1].body, "第一行\n第二行");

        let zip = create_stored_zip(&[("manifest.pipit", manifest.as_bytes())]);
        let bundle = parse_package_bytes(&zip).expect("valid zip v3 bundle");
        assert!(bundle.is_archive);
        assert_eq!(bundle.package.id, "com.example.v3");
    }

    #[test]
    fn rejects_scope_cycles_and_depth_over_two() {
        let cycle = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.cycle
name = Cycle
version = 1.0.0
[scope.a]
label = A
parent = b
[scope.b]
label = B
parent = a
";
        assert!(parse_package(cycle).is_err());

        let deep = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.deep
name = Deep
version = 1.0.0
[scope.a]
label = A
[scope.b]
label = B
parent = a
[scope.c]
label = C
parent = b
";
        assert!(parse_package(deep).is_err());
    }

    #[test]
    fn accepts_plugin_children_under_a_host_scope() {
        let manifest = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.host-child
name = Host Child
version = 1.0.0
[scope.encode]
label = Encode
parent = host:tools
";
        let pkg = parse_package(manifest).expect("host parent is valid");
        assert_eq!(pkg.scopes[0].parent.as_deref(), Some("host:tools"));

        let invalid = manifest.replace("host:tools", "host:missing");
        assert!(parse_package(&invalid).is_err());
    }

    #[test]
    fn rejects_inline_surface_and_invalid_permissions_and_bad_open_page() {
        let inline = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.inline
name = Inline
version = 1.0.0
[command.a]
title = A
surfaces = inline
action = copy_text
value = hi
";
        assert!(parse_package(inline).is_err());

        let wildcard = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.net
name = Net
version = 1.0.0
[permissions]
network = *
[command.a]
title = A
action = copy_text
value = hi
";
        assert!(parse_package(wildcard).is_err());

        let missing_page = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.page
name = Page
version = 1.0.0
[command.a]
title = A
action = open_page
value = nonexistent
";
        assert!(parse_package(missing_page).is_err());
    }

    #[test]
    fn url_template_encodes_query_and_setting_values_safely() {
        let mut settings = HashMap::new();
        settings.insert("host".to_owned(), "example.com\r\n".to_owned());
        settings.insert("token".to_owned(), "a b&c=d".to_owned());
        let expanded = expand_plugin_template(
            "https://{setting.host}/search?q={query}&t={setting.token}",
            "rust lang",
            &settings,
            true,
        );
        assert_eq!(
            expanded,
            "https://example.com/search?q=rust%20lang&t=a%20b%26c%3Dd"
        );
        assert!(is_safe_http_url(&expanded));
    }

    #[test]
    fn detects_keyword_conflicts_across_owners() {
        let a = vec!["gh".to_owned(), "GitHub".to_owned()];
        let b = vec!["gh".to_owned(), "oc".to_owned()];
        let conflicts =
            detect_keyword_conflicts([("scope.a", a.as_slice()), ("scope.b", b.as_slice())]);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].keyword, "gh");
        assert_eq!(conflicts[0].owners, vec!["scope.a", "scope.b"]);
    }

    #[test]
    fn accepts_wasm_runtime_manifest_during_parse() {
        let manifest = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.wasm
name = Future Wasm
version = 0.1.0
runtime = wasm
host_api = ^1
[permissions]
network = api.example.com
";
        let pkg = parse_package(manifest).expect("wasm manifest should parse");
        assert_eq!(pkg.runtime, PluginRuntime::Wasm);
    }

    #[test]
    fn validates_typed_setting_values() {
        let bool_spec = PluginSettingSpec {
            key: "flag".into(),
            label: "Flag".into(),
            description: String::new(),
            setting_type: PluginSettingType::Bool,
            default_value: "false".into(),
            secret: false,
            placeholder: String::new(),
            required: false,
        };
        assert_eq!(validate_setting_value(&bool_spec, "yes").unwrap(), "true");
        assert!(validate_setting_value(&bool_spec, "maybe").is_err());

        let num_spec = PluginSettingSpec {
            key: "count".into(),
            label: "Count".into(),
            description: String::new(),
            setting_type: PluginSettingType::Number {
                min: Some(1.0),
                max: Some(10.0),
            },
            default_value: "5".into(),
            secret: false,
            placeholder: String::new(),
            required: false,
        };
        assert_eq!(validate_setting_value(&num_spec, "7").unwrap(), "7");
        assert!(validate_setting_value(&num_spec, "11").is_err());
    }

    #[test]
    fn parses_tray_items_and_enforces_notify_and_plugin_command_rules() {
        let valid = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.tray
name = Tray Demo
version = 1.0.0
runtime = wasm
[permissions]
notify = true
[command.ping]
title = Ping
action = plugin_command
value = ping
[tray.open_ping]
title = 运行 Ping
action = notify
value = hello
default_enabled = false
";
        let pkg = parse_package(valid).expect("valid tray + notify + plugin_command");
        assert_eq!(pkg.tray_items.len(), 1);
        assert_eq!(pkg.tray_items[0].id, "open_ping");
        assert!(!pkg.tray_items[0].default_enabled);

        let no_notify_perm = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.nonotify
name = No Notify
version = 1.0.0
[command.say]
title = Say
action = notify
value = hi
";
        assert!(parse_package(no_notify_perm).is_err());

        let decl_wasm_cmd = "\
PIPIT-PLUGIN-V3
[plugin]
id = com.test.declwasm
name = Bad
version = 1.0.0
[command.run]
title = Run
action = plugin_command
value = run
";
        assert!(parse_package(decl_wasm_cmd).is_err());
    }

    fn v4_context_manifest(runtime: &str, sections: &str) -> String {
        format!(
            "PIPIT-PLUGIN-V4\n[plugin]\nid = com.example.context\nname = Context Workbench\nversion = 1.0.0\nruntime = {runtime}\n\n{sections}\n"
        )
    }

    fn assert_context_error(manifest: &str, fragments: &[&str]) {
        let error = parse_package(manifest).expect_err("context manifest should be rejected");
        for fragment in fragments {
            assert!(
                error.contains(fragment),
                "expected {fragment:?} in error {error:?}"
            );
        }
    }

    #[test]
    fn parses_v4_context_actions_and_retains_v3_capabilities() {
        let manifest = "\
PIPIT-PLUGIN-V4
[plugin]
id = com.example.v4
name = V4 Context
version = 1.0.0
host_api = ^1
runtime = native

[permissions]
storage = true

[setting.mode]
label = Mode
type = select
options = one, two
default = two

[command.ping]
title = Ping
keywords = ping
action = copy_text
value = pong

[page.home]
title = Home
body = Hello

[tray.quick]
title = Quick
action = copy_text
value = copied
default_enabled = false

[context_action.open_editor]
label = Open in \"Editor\"
command = open
targets = file, folder
platforms = windows, macos
priority = 80

[context_action.copy_path]
label = Copy Path
command = copy_path
targets = folder

[context_action.reveal_mac]
label = Reveal in Finder
command = reveal
targets = file
platforms = macos
priority = 0

[context_action.max_priority]
label = Max
command = max_handler
targets = file, folder
platforms = macos, windows
priority = 100
";
        let pkg = parse_package(manifest).expect("valid v4 manifest");
        assert_eq!(pkg.runtime, PluginRuntime::Native);
        assert_eq!(pkg.settings.len(), 1);
        assert_eq!(pkg.commands.len(), 1);
        assert_eq!(pkg.pages.len(), 1);
        assert_eq!(pkg.tray_items.len(), 1);
        assert!(pkg.permissions.storage);
        assert!(!pkg.permissions.notify);
        assert_eq!(pkg.context_actions.len(), 4);

        let open = &pkg.context_actions[0];
        assert_eq!(open.id, "open_editor");
        assert_eq!(open.label, "Open in \"Editor\"");
        assert_eq!(open.command, "open");
        assert_eq!(
            open.targets,
            [
                ContextActionTargetKind::File,
                ContextActionTargetKind::Folder
            ]
        );
        assert_eq!(
            open.platforms,
            [ContextActionPlatform::Windows, ContextActionPlatform::Macos]
        );
        assert_eq!(open.priority, 80);

        let copy = &pkg.context_actions[1];
        assert_eq!(copy.label, "Copy Path");
        assert_eq!(copy.targets, [ContextActionTargetKind::Folder]);
        assert_eq!(
            copy.platforms,
            [ContextActionPlatform::Windows, ContextActionPlatform::Macos]
        );
        assert_eq!(copy.priority, 50);

        let mac = &pkg.context_actions[2];
        assert_eq!(mac.platforms, [ContextActionPlatform::Macos]);
        assert_eq!(mac.priority, 0);

        let max = &pkg.context_actions[3];
        assert_eq!(
            max.platforms,
            [ContextActionPlatform::Macos, ContextActionPlatform::Windows]
        );
        assert_eq!(max.priority, 100);
        assert_eq!(ContextActionPlatform::Windows.as_str(), "windows");
        assert_eq!(ContextActionPlatform::Macos.as_str(), "macos");
    }

    #[test]
    fn older_and_v4_manifests_without_context_actions_report_empty_list() {
        for header in [
            MAGIC_HEADER_V1,
            MAGIC_HEADER_V2,
            MAGIC_HEADER_V3,
            MAGIC_HEADER_V4,
        ] {
            let manifest = format!(
                "{header}\n[plugin]\nid = com.example.empty\nname = Empty\nversion = 1.0.0\nruntime = native\n"
            );
            let pkg = parse_package(&manifest).expect("header should parse");
            assert!(pkg.context_actions.is_empty(), "{header}");
        }
    }

    #[test]
    fn older_manifests_reject_context_action_sections() {
        for header in [MAGIC_HEADER_V1, MAGIC_HEADER_V2, MAGIC_HEADER_V3] {
            let manifest = format!(
                "{header}\n[plugin]\nid = com.example.old\nname = Old\nversion = 1.0.0\nruntime = native\n\n[context_action.open]\nlabel = Open\ncommand = open\ntargets = file\n"
            );
            let error = parse_package(&manifest).expect_err("v1-v3 must reject context actions");
            assert!(error.contains("第 8 行"), "{error}");
            assert!(error.contains("context_action"), "{error}");
            assert!(error.contains(MAGIC_HEADER_V4), "{error}");
        }
    }

    #[test]
    fn v4_context_actions_require_native_or_wasm_runtime() {
        let section = "[context_action.open]\nlabel = Open\ncommand = open\ntargets = file";
        for runtime in ["native", "wasm"] {
            let pkg = parse_package(&v4_context_manifest(runtime, section))
                .expect("native and wasm may declare context actions");
            assert_eq!(pkg.context_actions.len(), 1);
            assert!(pkg.permissions.is_empty());
        }
        for runtime in ["declarative", "unknown"] {
            let manifest = v4_context_manifest(runtime, section);
            if runtime == "unknown" {
                assert!(parse_package(&manifest).is_err());
                continue;
            }
            assert_context_error(
                &manifest,
                &["第 8 行", "context_action", "open", "runtime = native"],
            );
        }
    }

    #[test]
    fn v4_context_action_reports_missing_and_invalid_fields_with_line() {
        let missing_label = "[context_action.open]\ncommand = open\ntargets = file";
        assert_context_error(
            &v4_context_manifest("native", missing_label),
            &["第 8 行", "context_action", "open", "缺少 `label`"],
        );
        let missing_command = "[context_action.open]\nlabel = Open\ntargets = file";
        assert_context_error(
            &v4_context_manifest("native", missing_command),
            &["第 8 行", "context_action", "open", "缺少 `command`"],
        );
        let missing_targets = "[context_action.open]\nlabel = Open\ncommand = open";
        assert_context_error(
            &v4_context_manifest("native", missing_targets),
            &["第 8 行", "context_action", "open", "缺少 `targets`"],
        );

        let empty_label = "[context_action.open]\nlabel =\ncommand = open\ntargets = file";
        assert_context_error(
            &v4_context_manifest("native", empty_label),
            &["第 9 行", "open", "`label`", "不能为空"],
        );
        let spaced_label = "[context_action.open]\nlabel =    \ncommand = open\ntargets = file";
        assert_context_error(
            &v4_context_manifest("native", spaced_label),
            &["第 9 行", "open", "`label`", "不能为空"],
        );
        let long_label = format!(
            "[context_action.open]\nlabel = {}\ncommand = open\ntargets = file",
            "a".repeat(65)
        );
        assert_context_error(
            &v4_context_manifest("native", &long_label),
            &["第 9 行", "open", "`label`", "64"],
        );
        let control_label =
            "[context_action.open]\nlabel = bad\\nlabel\ncommand = open\ntargets = file";
        assert_context_error(
            &v4_context_manifest("native", control_label),
            &["第 9 行", "open", "`label`", "控制字符"],
        );

        let bad_command =
            "[context_action.open]\nlabel = Open\ncommand = Bad Command\ntargets = file";
        assert_context_error(
            &v4_context_manifest("native", bad_command),
            &["第 10 行", "open", "`command`", "非法"],
        );
        let empty_command = "[context_action.open]\nlabel = Open\ncommand =\ntargets = file";
        assert_context_error(
            &v4_context_manifest("native", empty_command),
            &["第 10 行", "open", "`command`", "非法"],
        );

        let unknown =
            "[context_action.open]\nlabel = Open\ncommand = open\ntargets = file\ncolor = blue";
        assert_context_error(
            &v4_context_manifest("native", unknown),
            &["第 12 行", "未知 `context_action` 字段", "color"],
        );
        let duplicate =
            "[context_action.open]\nlabel = One\nlabel = Two\ncommand = open\ntargets = file";
        assert_context_error(
            &v4_context_manifest("native", duplicate),
            &["第 10 行", "open", "重复字段 `label`"],
        );
        let duplicate_priority = "[context_action.open]\nlabel = One\ncommand = open\ntargets = file\npriority = 1\npriority = 2";
        assert_context_error(
            &v4_context_manifest("native", duplicate_priority),
            &["第 13 行", "open", "重复字段 `priority`"],
        );
    }

    #[test]
    fn v4_context_action_validates_targets_platforms_priority_and_ids() {
        let base = "[context_action.open]\nlabel = Open\ncommand = open\n";
        for targets in [
            "targets =",
            "targets = file,",
            "targets = file, dir",
            "targets = file, FILE",
        ] {
            let section = format!("{base}{targets}");
            assert_context_error(
                &v4_context_manifest("native", &section),
                &["第 11 行", "open", "`targets`"],
            );
        }
        for platforms in [
            "targets = file\nplatforms =",
            "targets = file\nplatforms = linux",
            "targets = file\nplatforms = windows, WINDOWS",
        ] {
            let section = format!("{base}{platforms}");
            assert_context_error(
                &v4_context_manifest("native", &section),
                &["第 12 行", "open", "`platforms`"],
            );
        }
        for priority in [
            "priority = 101",
            "priority = -1",
            "priority = high",
            "priority = 5.5",
        ] {
            let section = format!("{base}targets = file\n{priority}");
            assert_context_error(
                &v4_context_manifest("native", &section),
                &["第 12 行", "open", "`priority`", "0-100"],
            );
        }

        for id in ["Bad", "bad id", "bad/id"] {
            let section =
                format!("[context_action.{id}]\nlabel = Open\ncommand = open\ntargets = file");
            assert_context_error(
                &v4_context_manifest("native", &section),
                &["第 8 行", "`context_action` ID", "非法"],
            );
        }
        let duplicate_section = "[context_action.open]\nlabel = One\ncommand = open\ntargets = file\n\n[context_action.open]\nlabel = Two\ncommand = open\ntargets = file";
        assert_context_error(
            &v4_context_manifest("native", duplicate_section),
            &["第 13 行", "重复的 `context_action` ID", "open"],
        );
    }

    #[test]
    fn v4_context_action_limit_is_sixteen() {
        let sections = |count: usize| {
            (0..count)
                .map(|index| {
                    format!(
                        "[context_action.a{index}]\nlabel = Action {index}\ncommand = run\ntargets = file"
                    )
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        };
        let manifest = v4_context_manifest("native", &sections(16));
        let pkg = parse_package(&manifest).expect("16 context actions are allowed");
        assert_eq!(pkg.context_actions.len(), 16);

        let manifest = v4_context_manifest("native", &sections(17));
        assert_context_error(&manifest, &["第 88 行", "context_action", "超过上限 (16)"]);
    }

    #[test]
    fn v4_context_action_parses_from_text_and_zip_bytes() {
        let manifest = v4_context_manifest(
            "native",
            "[context_action.open]\nlabel = Open\ncommand = open\ntargets = file, folder",
        );
        let text = parse_package_bytes(manifest.as_bytes()).expect("v4 text package");
        assert!(!text.is_archive);
        assert_eq!(text.package.context_actions.len(), 1);
        assert_eq!(text.package.context_actions[0].command, "open");

        let zip = create_stored_zip(&[
            ("manifest.pipit", manifest.as_bytes()),
            ("native/x86_64-pc-windows-gnu/plugin.exe", b"MZ\0\0"),
            (
                "native/aarch64-apple-darwin/plugin",
                b"\xcf\xfa\xed\xfe\0\0\0\0",
            ),
            ("native/x86_64-unknown-linux-gnu/plugin", b"\x7fELF\0\0\0\0"),
        ]);
        let bundle = parse_package_bytes(&zip).expect("v4 zip package");
        assert!(bundle.is_archive);
        assert_eq!(bundle.package.context_actions.len(), 1);
        assert_eq!(bundle.package.context_actions[0].id, "open");
        assert_eq!(bundle.raw_manifest, manifest);
    }

    #[test]
    fn filesystem_read_accepts_up_to_24_roots_and_keeps_other_permission_limits() {
        let manifest_with = |permissions: String| {
            format!(
                "PIPIT-PLUGIN-V4\n[plugin]\nid = com.test.read-limit\nname = Read Limit\nversion = 1.0.0\nruntime = wasm\n[permissions]\n{permissions}\n"
            )
        };
        let read_roots = |count: usize| {
            (0..count)
                .map(|index| format!("~/root-{index}.json"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        for (count, accepted) in [(16, true), (17, true), (24, true), (25, false)] {
            let manifest = manifest_with(format!("filesystem_read = {}", read_roots(count)));
            match parse_package(&manifest) {
                Ok(package) => {
                    assert!(accepted, "{count} roots must be rejected");
                    assert_eq!(package.permissions.filesystem_read.len(), count);
                }
                Err(error) => {
                    assert!(!accepted, "{count} roots must be accepted: {error}");
                    assert!(error.contains("at most 24"), "{error}");
                }
            }
        }
        assert!(
            parse_package(&manifest_with(
                "filesystem_read = ~/ok.json, relative/path.json".to_owned()
            ))
            .is_err()
        );

        let domains = |count: usize| {
            (0..count)
                .map(|index| format!("api{index}.example.com"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        assert_eq!(
            parse_package(&manifest_with(format!("network = {}", domains(16))))
                .unwrap()
                .permissions
                .network
                .len(),
            16
        );
        assert!(parse_package(&manifest_with(format!("network = {}", domains(17)))).is_err());

        let programs = |count: usize| {
            (0..count)
                .map(|index| format!("prog{index}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        assert_eq!(
            parse_package(&manifest_with(format!("process_spawn = {}", programs(32))))
                .unwrap()
                .permissions
                .process_spawn
                .len(),
            32
        );
        assert!(
            parse_package(&manifest_with(format!("process_spawn = {}", programs(33)))).is_err()
        );
    }

    fn v5_manifest(plugin_extra: &str, sections: &str) -> String {
        format!(
            "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.v5\nname = V5 Demo\nversion = 1.0.0\nruntime = wasm\n{plugin_extra}\n{sections}\n"
        )
    }

    fn assert_v5_error(manifest: &str, fragments: &[&str]) {
        let error = parse_package(manifest).expect_err("v5 manifest should be rejected");
        for fragment in fragments {
            assert!(
                error.contains(fragment),
                "expected {fragment:?} in error {error:?}"
            );
        }
    }

    #[test]
    fn parses_v5_manifest_with_timeout_required_settings_and_suggest_scope() {
        let manifest = "\
PIPIT-PLUGIN-V5
[plugin]
id = com.example.v5
name = V5 Workbench
version = 1.0.0
host_api = ^2
runtime = native
query_timeout_ms = 5000

[permissions]
network = api.example.com
storage = true

[setting.api_key]
label = API Key
type = secret
secret = true
required = true

[setting.endpoint]
label = Endpoint
type = string
required = false

[setting.mode]
label = Mode
type = select
options = fast, full

[setting.retries]
label = Retries
type = number

[scope.recent]
label = Recent
keywords = recent, 最近
surfaces = suggest
suggest_label = 最近记录 {query}
suggest_priority = 75

[scope.plain]
label = Plain

[command.open]
title = Open
action = copy_text
value = pong

[context_action.open_editor]
label = Open in Editor
command = open
targets = file, folder
";
        let pkg = parse_package(manifest).expect("valid v5 manifest");
        assert_eq!(pkg.manifest_version, 5);
        assert_eq!(pkg.query_timeout_ms, 5000);
        assert_eq!(pkg.permissions.network, vec!["api.example.com"]);
        assert!(pkg.permissions.storage);
        assert_eq!(pkg.context_actions.len(), 1);
        assert_eq!(pkg.context_actions[0].id, "open_editor");

        assert_eq!(pkg.settings.len(), 4);
        assert!(pkg.settings[0].required);
        assert_eq!(pkg.settings[0].setting_type, PluginSettingType::Secret);
        assert!(!pkg.settings[1].required);
        assert_eq!(pkg.settings[1].setting_type, PluginSettingType::String);
        assert!(!pkg.settings[2].required);
        assert!(matches!(
            pkg.settings[2].setting_type,
            PluginSettingType::Select(_)
        ));
        assert!(!pkg.settings[3].required);

        assert_eq!(pkg.scopes.len(), 2);
        let recent = &pkg.scopes[0];
        assert_eq!(recent.surfaces, vec![PluginSurface::Suggest]);
        assert_eq!(recent.suggest_label.as_deref(), Some("最近记录 {query}"));
        assert_eq!(recent.suggest_priority, 75);
        let plain = &pkg.scopes[1];
        assert!(plain.surfaces.is_empty());
        assert_eq!(plain.suggest_label, None);
        assert_eq!(plain.suggest_priority, 50);

        let bytes = parse_package_bytes(manifest.as_bytes()).expect("v5 text bytes");
        assert_eq!(bytes.package.manifest_version, 5);

        let defaults = v5_manifest("", "[scope.find]\nlabel = Find\nsurfaces = suggest\n");
        let pkg = parse_package(&defaults).expect("v5 defaults");
        assert_eq!(pkg.query_timeout_ms, 2000);
        assert_eq!(pkg.scopes[0].suggest_priority, 50);
        assert_eq!(pkg.scopes[0].suggest_label, None);
        assert_eq!(pkg.scopes[0].surfaces, vec![PluginSurface::Suggest]);

        for (header, version) in [
            (MAGIC_HEADER_V1, 1u16),
            (MAGIC_HEADER_V2, 2),
            (MAGIC_HEADER_V3, 3),
            (MAGIC_HEADER_V4, 4),
        ] {
            let legacy = format!(
                "{header}\n[plugin]\nid = com.example.legacy\nname = Legacy\nversion = 1.0.0\n[scope.find]\nlabel = Find\n"
            );
            let pkg = parse_package(&legacy).expect("legacy manifest");
            assert_eq!(pkg.manifest_version, version);
            assert_eq!(pkg.query_timeout_ms, 2000);
            assert!(pkg.scopes[0].surfaces.is_empty());
            assert_eq!(pkg.scopes[0].suggest_priority, 50);
            assert!(!pkg.settings.iter().any(|setting| setting.required));
        }
    }

    #[test]
    fn v5_header_error_message_lists_v5() {
        let error = parse_package("PIPIT-PLUGIN-V9\n[plugin]\nid = com.example.bad\nname = Bad\n")
            .expect_err("unknown header");
        assert!(error.contains(MAGIC_HEADER_V5), "{error}");
    }

    #[test]
    fn v5_query_timeout_ms_bounds_and_network_requirement() {
        let manifest = |timeout: Option<&str>, network: bool| {
            let timeout_line = timeout
                .map(|value| format!("query_timeout_ms = {value}\n"))
                .unwrap_or_default();
            let network_line = if network {
                "network = api.example.com\n"
            } else {
                ""
            };
            format!(
                "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.timeout\nname = Timeout\nversion = 1.0.0\nruntime = wasm\n{timeout_line}[permissions]\n{network_line}"
            )
        };

        let pkg = parse_package(&manifest(None, false)).expect("default timeout");
        assert_eq!(pkg.query_timeout_ms, 2000);
        for timeout in [1000u32, 2000] {
            let pkg = parse_package(&manifest(Some(&timeout.to_string()), false))
                .expect("<= 2000 needs no network");
            assert_eq!(pkg.query_timeout_ms, timeout);
        }
        for timeout in [2001u32, 8000] {
            let pkg = parse_package(&manifest(Some(&timeout.to_string()), true))
                .expect("> 2000 allowed with network");
            assert_eq!(pkg.query_timeout_ms, timeout);
            let error = parse_package(&manifest(Some(&timeout.to_string()), false))
                .expect_err("> 2000 requires network");
            assert!(error.contains("query_timeout_ms"), "{error}");
            assert!(error.contains("network"), "{error}");
        }
        for invalid in ["999", "0", "-1", "8001", "abc", "2000.5", ""] {
            let error = parse_package(&manifest(Some(invalid), true))
                .expect_err("invalid timeout must be rejected");
            assert!(error.contains("query_timeout_ms"), "{error}");
            assert!(error.contains("1000-8000"), "{error}");
        }
        for header in [
            MAGIC_HEADER_V1,
            MAGIC_HEADER_V2,
            MAGIC_HEADER_V3,
            MAGIC_HEADER_V4,
        ] {
            let old = format!(
                "{header}\n[plugin]\nid = com.example.old\nname = Old\nversion = 1.0.0\nruntime = wasm\nquery_timeout_ms = 2000\n"
            );
            let error = parse_package(&old).expect_err("v1-v4 reject query_timeout_ms");
            assert!(error.contains("query_timeout_ms"), "{error}");
            assert!(error.contains(MAGIC_HEADER_V5), "{error}");
            assert!(error.contains("需要"), "{error}");
        }
    }

    #[test]
    fn v5_required_setting_rules_and_strict_bool() {
        let manifest = |setting: &str| {
            format!(
                "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.settings\nname = Settings\nversion = 1.0.0\nruntime = wasm\n[setting.key]\n{setting}\n"
            )
        };

        let pkg =
            parse_package(&manifest("type = string\nrequired = true")).expect("string required");
        assert!(pkg.settings[0].required);
        let pkg =
            parse_package(&manifest("type = secret\nrequired = true")).expect("secret required");
        assert!(pkg.settings[0].required);
        let pkg = parse_package(&manifest("secret = true\nrequired = true")).expect("secret flag");
        assert!(pkg.settings[0].required);
        let pkg = parse_package(&manifest("type = string")).expect("default false");
        assert!(!pkg.settings[0].required);
        let pkg =
            parse_package(&manifest("type = string\nrequired = false")).expect("explicit false");
        assert!(!pkg.settings[0].required);

        for (setting, kind) in [
            ("type = bool\nrequired = true", "bool"),
            ("type = number\nrequired = true", "number"),
            ("type = path\nrequired = true", "path"),
            ("type = select\noptions = a, b\nrequired = true", "select"),
        ] {
            let error = parse_package(&manifest(setting)).expect_err("non-string required");
            assert!(error.contains("required"), "{error}");
            assert!(
                error.contains(kind) || error.contains("string 或 secret"),
                "{error}"
            );
        }

        for invalid in ["yes", "1", "on", "TRUE", ""] {
            let setting = format!("type = string\nrequired = {invalid}");
            let error = parse_package(&manifest(&setting)).expect_err("strict bool");
            assert!(error.contains("required"), "{error}");
        }

        for header in [
            MAGIC_HEADER_V1,
            MAGIC_HEADER_V2,
            MAGIC_HEADER_V3,
            MAGIC_HEADER_V4,
        ] {
            let old = format!(
                "{header}\n[plugin]\nid = com.example.old\nname = Old\nversion = 1.0.0\nruntime = wasm\n[setting.key]\ntype = string\nrequired = true\n"
            );
            let error = parse_package(&old).expect_err("v1-v4 reject required");
            assert!(error.contains("required"), "{error}");
            assert!(error.contains(MAGIC_HEADER_V5), "{error}");
            assert!(error.contains("需要"), "{error}");
        }
    }

    #[test]
    fn v5_command_surfaces_key_is_rejected_with_scope_hint() {
        let manifest = "\
PIPIT-PLUGIN-V5
[plugin]
id = com.example.cmd-send
name = Cmd Send
version = 1.0.0
runtime = wasm
[command.send]
title = Send
surfaces = suggest
action = copy_text
value = hi
";
        let error = parse_package(manifest).expect_err("v5 command surfaces rejected");
        assert!(error.contains("surfaces = suggest"), "{error}");
        assert!(error.contains("scope"), "{error}");

        for header in [
            MAGIC_HEADER_V1,
            MAGIC_HEADER_V2,
            MAGIC_HEADER_V3,
            MAGIC_HEADER_V4,
        ] {
            let legacy = format!(
                "{header}\n[plugin]\nid = com.example.legacy-surfaces\nname = Legacy\nversion = 1.0.0\n[command.send]\ntitle = Send\nsurfaces = suggest, scoped\naction = copy_text\nvalue = hi\n"
            );
            let pkg = parse_package(&legacy).expect("v1-v4 command surfaces still parse");
            assert_eq!(
                pkg.commands[0].surfaces,
                vec![PluginSurface::Suggest, PluginSurface::Scoped]
            );
            let inline = legacy.replace("surfaces = suggest, scoped", "surfaces = inline");
            assert!(parse_package(&inline).is_err());
        }
    }

    #[test]
    fn v5_scope_surfaces_accepts_only_suggest() {
        let manifest = |surfaces: &str| {
            format!(
                "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.surfaces\nname = Surfaces\nversion = 1.0.0\nruntime = wasm\n[scope.find]\nlabel = Find\nsurfaces = {surfaces}\n"
            )
        };
        let pkg = parse_package(&manifest("suggest")).expect("suggest allowed");
        assert_eq!(pkg.scopes[0].surfaces, vec![PluginSurface::Suggest]);
        let pkg = parse_package(&manifest("suggest, SUGGEST")).expect("deduped suggest");
        assert_eq!(pkg.scopes[0].surfaces, vec![PluginSurface::Suggest]);

        for invalid in [
            "scoped",
            "inline",
            "other",
            "suggest, scoped",
            "",
            "suggest,",
        ] {
            let error = parse_package(&manifest(invalid)).expect_err("invalid scope surfaces");
            assert!(error.contains("surfaces"), "invalid {invalid:?}: {error}");
            assert!(error.contains("suggest"), "invalid {invalid:?}: {error}");
        }

        for header in [
            MAGIC_HEADER_V1,
            MAGIC_HEADER_V2,
            MAGIC_HEADER_V3,
            MAGIC_HEADER_V4,
        ] {
            let old = format!(
                "{header}\n[plugin]\nid = com.example.old-scope\nname = Old\nversion = 1.0.0\nruntime = wasm\n[scope.find]\nlabel = Find\nsurfaces = suggest\n"
            );
            let error = parse_package(&old).expect_err("v1-v4 reject scope surfaces");
            assert!(error.contains("surfaces"), "{error}");
            assert!(error.contains(MAGIC_HEADER_V5), "{error}");
            assert!(error.contains("需要"), "{error}");
        }
    }

    #[test]
    fn v5_suggest_label_placeholder_and_length_rules() {
        let manifest = |scope_extra: &str| {
            format!(
                "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.label\nname = Label\nversion = 1.0.0\nruntime = wasm\n[scope.find]\nlabel = Find\n{scope_extra}\n"
            )
        };
        let with_surfaces =
            |label: &str| manifest(&format!("surfaces = suggest\nsuggest_label = {label}"));

        for valid in [
            "搜索 {query}",
            "无占位符",
            "{query}",
            "前缀{query}后缀",
            "a",
        ] {
            let pkg = parse_package(&with_surfaces(valid)).expect("valid suggest_label");
            assert_eq!(pkg.scopes[0].suggest_label.as_deref(), Some(valid));
        }
        let exact_64 = "a".repeat(64);
        assert!(parse_package(&with_surfaces(&exact_64)).is_ok());

        let long = "a".repeat(65);
        assert_v5_error(&with_surfaces(&long), &["suggest_label", "64"]);
        assert_v5_error(&with_surfaces("   "), &["suggest_label", "不能为空"]);
        assert_v5_error(
            &with_surfaces("bad\\nlabel"),
            &["suggest_label", "控制字符"],
        );
        for bad in [
            "{foo}",
            "{query",
            "query}",
            "{query} {query}",
            "{{query}}",
            "{query}{",
            "{Query}",
        ] {
            assert_v5_error(&with_surfaces(bad), &["suggest_label"]);
        }

        let no_surfaces = manifest("suggest_label = 搜索 {query}");
        assert_v5_error(&no_surfaces, &["surfaces = suggest", "suggest_label"]);

        for header in [
            MAGIC_HEADER_V1,
            MAGIC_HEADER_V2,
            MAGIC_HEADER_V3,
            MAGIC_HEADER_V4,
        ] {
            let old = format!(
                "{header}\n[plugin]\nid = com.example.old-label\nname = Old\nversion = 1.0.0\nruntime = wasm\n[scope.find]\nlabel = Find\nsuggest_label = 搜索 {{query}}\n"
            );
            let error = parse_package(&old).expect_err("v1-v4 reject suggest_label");
            assert!(error.contains("suggest_label"), "{error}");
            assert!(error.contains(MAGIC_HEADER_V5), "{error}");
            assert!(error.contains("需要"), "{error}");
        }
    }

    #[test]
    fn v5_suggest_priority_rules_and_default() {
        let manifest = |scope_extra: &str| {
            format!(
                "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.priority\nname = Priority\nversion = 1.0.0\nruntime = wasm\n[scope.find]\nlabel = Find\n{scope_extra}\n"
            )
        };
        for priority in ["0", "50", "100"] {
            let pkg = parse_package(&manifest(&format!(
                "surfaces = suggest\nsuggest_priority = {priority}"
            )))
            .expect("valid priority");
            assert_eq!(
                pkg.scopes[0].suggest_priority,
                priority.parse::<u8>().unwrap()
            );
        }
        let pkg = parse_package(&manifest("surfaces = suggest")).expect("default priority");
        assert_eq!(pkg.scopes[0].suggest_priority, 50);

        for invalid in ["101", "-1", "high", "5.5", ""] {
            let error = parse_package(&manifest(&format!(
                "surfaces = suggest\nsuggest_priority = {invalid}"
            )))
            .expect_err("invalid priority");
            assert!(error.contains("suggest_priority"), "{error}");
            assert!(error.contains("0-100"), "{error}");
        }

        let no_surfaces = manifest("suggest_priority = 80");
        assert_v5_error(&no_surfaces, &["surfaces = suggest", "suggest_priority"]);

        for header in [
            MAGIC_HEADER_V1,
            MAGIC_HEADER_V2,
            MAGIC_HEADER_V3,
            MAGIC_HEADER_V4,
        ] {
            let old = format!(
                "{header}\n[plugin]\nid = com.example.old-priority\nname = Old\nversion = 1.0.0\nruntime = wasm\n[scope.find]\nlabel = Find\nsuggest_priority = 80\n"
            );
            let error = parse_package(&old).expect_err("v1-v4 reject suggest_priority");
            assert!(error.contains("suggest_priority"), "{error}");
            assert!(error.contains(MAGIC_HEADER_V5), "{error}");
            assert!(error.contains("需要"), "{error}");
        }
    }

    #[test]
    fn v5_scope_inline_flag_defaults_false_and_rejects_legacy_headers() {
        let manifest = |header: &str, inline: &str| {
            format!(
                "{header}\n[plugin]\nid = com.example.inline\nname = Inline\nversion = 1.0.0\nruntime = native\n[scope.find]\nlabel = Find\n{inline}\n"
            )
        };
        let default = parse_package(&manifest(MAGIC_HEADER_V5, "")).expect("default inline");
        assert!(!default.scopes[0].inline);
        let enabled =
            parse_package(&manifest(MAGIC_HEADER_V5, "inline = true")).expect("v5 inline true");
        assert!(enabled.scopes[0].inline);
        let disabled =
            parse_package(&manifest(MAGIC_HEADER_V5, "inline = false")).expect("v5 inline false");
        assert!(!disabled.scopes[0].inline);

        let error = parse_package(&manifest(MAGIC_HEADER_V5, "inline = maybe"))
            .expect_err("invalid inline bool");
        assert!(error.contains("inline"), "{error}");
        assert!(error.contains("true"), "{error}");

        for header in [
            MAGIC_HEADER_V1,
            MAGIC_HEADER_V2,
            MAGIC_HEADER_V3,
            MAGIC_HEADER_V4,
        ] {
            let error =
                parse_package(&manifest(header, "inline = true")).expect_err("v1-v4 reject inline");
            assert!(error.contains("inline"), "{error}");
            assert!(error.contains(MAGIC_HEADER_V5), "{error}");
            assert!(error.contains("需要"), "{error}");
        }
    }
}
