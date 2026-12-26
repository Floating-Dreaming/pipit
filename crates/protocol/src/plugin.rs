//! Canonical `.pipitpkg` v1 / v2 / v3 / v4 / v5 manifest schema, parser,
//! validator, template expander, and keyword conflict detector.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::archive::{is_zip_archive, read_package_archive};
pub use crate::context_action::{ContextActionTargetKind, is_valid_context_action_id};
use crate::native::NativeTarget;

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

pub fn parse_package(content: &str) -> Result<PluginPackage, String> {
    if content.len() > MAX_PACKAGE_BYTES {
        return Err(format!(
            "插件包体积超过上限 ({} > {} 字节)",
            content.len(),
            MAX_PACKAGE_BYTES
        ));
    }

    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut lines = content.lines();
    let first_non_empty = lines
        .find(|line| !line.trim().is_empty())
        .ok_or_else(|| "插件包内容为空".to_string())?;
    let header = first_non_empty.trim();
    let manifest_version: u16 = if header == MAGIC_HEADER_V5 {
        5
    } else if header == MAGIC_HEADER_V4 {
        4
    } else if header == MAGIC_HEADER_V3 {
        3
    } else if header == MAGIC_HEADER_V2 {
        2
    } else if header == MAGIC_HEADER_V1 {
        1
    } else {
        return Err(format!(
            "插件包格式头无效，期望 `{MAGIC_HEADER_V5}`、`{MAGIC_HEADER_V4}`、`{MAGIC_HEADER_V3}`、`{MAGIC_HEADER_V2}` 或 `{MAGIC_HEADER_V1}`，实际 `{header}`"
        ));
    };

    let mut id = None;
    let mut name = None;
    let mut version = None;
    let mut author = String::new();
    let mut description = String::new();
    let mut icon: Option<String> = None;
    let mut host_api: Option<String> = None;
    let mut explicit_kind: Option<PluginKind> = None;
    let mut runtime = PluginRuntime::Declarative;
    let mut query_timeout_ms: u32 = 2000;
    let mut permissions = PluginPermissions::default();

    #[derive(Default)]
    struct RawTheme {
        base: Option<ThemeBase>,
        surface: Option<String>,
        text: Option<String>,
        danger: Option<String>,
        success: Option<String>,
        warning: Option<String>,
        row_radius: Option<u8>,
        accent: Option<String>,
        panel_bg: Option<String>,
        panel_bg_bottom: Option<String>,
        sidebar_bg: Option<String>,
        card_bg: Option<String>,
        text_primary: Option<String>,
        text_secondary: Option<String>,
        border_color: Option<String>,
        glass_tint: Option<String>,
        liquid_glass: Option<bool>,
        panel_radius: Option<u8>,
    }

    struct RawCommandAction {
        cmd_id: String,
        action_id: String,
        label: Option<String>,
        action_kind: Option<String>,
        action_value: Option<String>,
    }

    struct RawCommand {
        id: String,
        title: Option<String>,
        subtitle: String,
        keywords: Vec<String>,
        prefix: Option<String>,
        surfaces: Vec<PluginSurface>,
        action_kind: Option<String>,
        action_value: Option<String>,
    }

    struct RawSetting {
        key: String,
        label: Option<String>,
        description: String,
        raw_type: Option<String>,
        options: Vec<String>,
        min: Option<f64>,
        max: Option<f64>,
        default_value: String,
        secret: bool,
        placeholder: String,
        required: bool,
    }

    struct RawScope {
        line_no: usize,
        id: String,
        label: Option<String>,
        parent: Option<String>,
        keywords: Vec<String>,
        placeholder: String,
        pinned: bool,
        action_kind: Option<String>,
        action_value: Option<String>,
        surfaces: Vec<PluginSurface>,
        suggest_label: Option<String>,
        suggest_priority: Option<u8>,
    }

    struct RawPage {
        id: String,
        kind: Option<PluginPageKind>,
        title: Option<String>,
        subtitle: String,
        placeholder: String,
        body: String,
    }

    struct RawPageItem {
        page_id: String,
        item_id: String,
        title: Option<String>,
        subtitle: String,
        icon: Option<String>,
        action_kind: Option<String>,
        action_value: Option<String>,
    }

    struct RawPageAction {
        page_id: String,
        action_id: String,
        label: Option<String>,
        primary: bool,
        danger: bool,
        action_kind: Option<String>,
        action_value: Option<String>,
    }

    struct RawTrayItem {
        id: String,
        title: Option<String>,
        action_kind: Option<String>,
        action_value: Option<String>,
        default_enabled: bool,
        icon: Option<String>,
    }

    struct RawContextAction {
        line_no: usize,
        id: String,
        label: Option<String>,
        command: Option<String>,
        targets: Option<Vec<ContextActionTargetKind>>,
        platforms: Option<Vec<ContextActionPlatform>>,
        priority: Option<u8>,
    }

    enum Section {
        Plugin,
        Permissions,
        Theme,
        Command(RawCommand),
        CommandAction(RawCommandAction),
        Setting(RawSetting),
        Scope(RawScope),
        Page(RawPage),
        PageItem(RawPageItem),
        PageAction(RawPageAction),
        Tray(RawTrayItem),
        ContextAction(RawContextAction),
    }

    struct Collector {
        commands: Vec<RawCommand>,
        command_actions: Vec<RawCommandAction>,
        settings: Vec<RawSetting>,
        scopes: Vec<RawScope>,
        pages: Vec<RawPage>,
        page_items: Vec<RawPageItem>,
        page_actions: Vec<RawPageAction>,
        tray_items: Vec<RawTrayItem>,
        context_actions: Vec<RawContextAction>,
    }

    impl Collector {
        fn flush(&mut self, sec: Section) {
            match sec {
                Section::Command(c) => self.commands.push(c),
                Section::CommandAction(a) => self.command_actions.push(a),
                Section::Setting(s) => self.settings.push(s),
                Section::Scope(sc) => self.scopes.push(sc),
                Section::Page(p) => self.pages.push(p),
                Section::PageItem(i) => self.page_items.push(i),
                Section::PageAction(a) => self.page_actions.push(a),
                Section::Tray(t) => self.tray_items.push(t),
                Section::ContextAction(a) => self.context_actions.push(a),
                Section::Plugin | Section::Permissions | Section::Theme => {}
            }
        }
    }

    let mut raw_theme: Option<RawTheme> = None;
    let mut col = Collector {
        commands: Vec::new(),
        command_actions: Vec::new(),
        settings: Vec::new(),
        scopes: Vec::new(),
        pages: Vec::new(),
        page_items: Vec::new(),
        page_actions: Vec::new(),
        tray_items: Vec::new(),
        context_actions: Vec::new(),
    };
    let mut section = Section::Plugin;

    for (idx, raw_line) in lines.enumerate() {
        let line_no = idx + 2;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[plugin]" {
            col.flush(section);
            section = Section::Plugin;
            continue;
        }
        if line == "[permissions]" {
            col.flush(section);
            section = Section::Permissions;
            continue;
        }
        if line == "[theme]" {
            col.flush(section);
            if raw_theme.is_none() {
                raw_theme = Some(RawTheme::default());
            }
            section = Section::Theme;
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("[command.")
            .and_then(|s| s.strip_suffix(']'))
        {
            col.flush(section);
            let inner = rest.trim();
            if let Some((cmd_id, act_id)) = inner.split_once(".action.") {
                let cmd_id = cmd_id.trim();
                let act_id = act_id.trim();
                if !is_valid_command_id(cmd_id) || !is_valid_command_id(act_id) {
                    return Err(format!("第 {line_no} 行: 辅助动作节 `{line}` 非法"));
                }
                section = Section::CommandAction(RawCommandAction {
                    cmd_id: cmd_id.to_owned(),
                    action_id: act_id.to_owned(),
                    label: None,
                    action_kind: None,
                    action_value: None,
                });
                continue;
            }
            if !is_valid_command_id(inner) {
                return Err(format!("第 {line_no} 行: 命令 ID `{inner}` 非法"));
            }
            if col.commands.len() >= MAX_COMMANDS_PER_PLUGIN {
                return Err(format!("插件命令数量超过上限 ({MAX_COMMANDS_PER_PLUGIN})"));
            }
            section = Section::Command(RawCommand {
                id: inner.to_owned(),
                title: None,
                subtitle: String::new(),
                keywords: Vec::new(),
                prefix: None,
                surfaces: Vec::new(),
                action_kind: None,
                action_value: None,
            });
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("[page.")
            .and_then(|s| s.strip_suffix(']'))
        {
            col.flush(section);
            let inner = rest.trim();
            if let Some((page_id, item_id)) = inner.split_once(".item.") {
                let page_id = page_id.trim();
                let item_id = item_id.trim();
                if !is_valid_command_id(page_id) || !is_valid_command_id(item_id) {
                    return Err(format!("第 {line_no} 行: 页面条目节 `{line}` 非法"));
                }
                section = Section::PageItem(RawPageItem {
                    page_id: page_id.to_owned(),
                    item_id: item_id.to_owned(),
                    title: None,
                    subtitle: String::new(),
                    icon: None,
                    action_kind: None,
                    action_value: None,
                });
                continue;
            }
            if let Some((page_id, act_id)) = inner.split_once(".action.") {
                let page_id = page_id.trim();
                let act_id = act_id.trim();
                if !is_valid_command_id(page_id) || !is_valid_command_id(act_id) {
                    return Err(format!("第 {line_no} 行: 页面动作节 `{line}` 非法"));
                }
                section = Section::PageAction(RawPageAction {
                    page_id: page_id.to_owned(),
                    action_id: act_id.to_owned(),
                    label: None,
                    primary: false,
                    danger: false,
                    action_kind: None,
                    action_value: None,
                });
                continue;
            }
            if !is_valid_command_id(inner) {
                return Err(format!("第 {line_no} 行: 页面 ID `{inner}` 非法"));
            }
            if col.pages.len() >= MAX_PAGES_PER_PLUGIN {
                return Err(format!("插件页面数量超过上限 ({MAX_PAGES_PER_PLUGIN})"));
            }
            section = Section::Page(RawPage {
                id: inner.to_owned(),
                kind: None,
                title: None,
                subtitle: String::new(),
                placeholder: String::new(),
                body: String::new(),
            });
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("[scope.")
            .and_then(|s| s.strip_suffix(']'))
        {
            col.flush(section);
            let scope_id = rest.trim();
            if !is_valid_command_id(scope_id) {
                return Err(format!("第 {line_no} 行: 作用域 ID `{scope_id}` 非法"));
            }
            if col.scopes.len() >= MAX_SCOPES_PER_PLUGIN {
                return Err(format!("插件作用域数量超过上限 ({MAX_SCOPES_PER_PLUGIN})"));
            }
            section = Section::Scope(RawScope {
                line_no,
                id: scope_id.to_owned(),
                label: None,
                parent: None,
                keywords: Vec::new(),
                placeholder: String::new(),
                pinned: false,
                action_kind: None,
                action_value: None,
                surfaces: Vec::new(),
                suggest_label: None,
                suggest_priority: None,
            });
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("[setting.")
            .and_then(|s| s.strip_suffix(']'))
        {
            col.flush(section);
            let key = rest.trim();
            if !is_valid_setting_key(key) {
                return Err(format!("第 {line_no} 行: 配置键 `{key}` 非法"));
            }
            if col.settings.len() >= MAX_SETTINGS_PER_PLUGIN {
                return Err(format!(
                    "插件配置项数量超过上限 ({MAX_SETTINGS_PER_PLUGIN})"
                ));
            }
            section = Section::Setting(RawSetting {
                key: key.to_owned(),
                label: None,
                description: String::new(),
                raw_type: None,
                options: Vec::new(),
                min: None,
                max: None,
                default_value: String::new(),
                secret: false,
                placeholder: String::new(),
                required: false,
            });
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("[tray.")
            .and_then(|s| s.strip_suffix(']'))
        {
            col.flush(section);
            let tray_id = rest.trim();
            if !is_valid_command_id(tray_id) {
                return Err(format!("第 {line_no} 行: 托盘项 ID `{tray_id}` 非法"));
            }
            if col.tray_items.len() >= MAX_TRAY_ITEMS_PER_PLUGIN {
                return Err(format!(
                    "插件托盘快捷项数量超过上限 ({MAX_TRAY_ITEMS_PER_PLUGIN})"
                ));
            }
            section = Section::Tray(RawTrayItem {
                id: tray_id.to_owned(),
                title: None,
                action_kind: None,
                action_value: None,
                default_enabled: true,
                icon: None,
            });
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("[context_action.")
            .and_then(|s| s.strip_suffix(']'))
        {
            col.flush(section);
            if manifest_version < 4 {
                return Err(format!(
                    "第 {line_no} 行: `context_action` 节 `[context_action.{rest}]` 需要 `{MAGIC_HEADER_V4}` 清单头（实际 `{header}`）"
                ));
            }
            let action_id = rest.trim();
            if !is_valid_context_action_id(action_id) {
                return Err(format!(
                    "第 {line_no} 行: `context_action` ID `{action_id}` 非法（需为 1-48 位小写字母/数字/`.`/`-`/`_`）"
                ));
            }
            if col
                .context_actions
                .iter()
                .any(|existing| existing.id == action_id)
            {
                return Err(format!(
                    "第 {line_no} 行: 重复的 `context_action` ID `{action_id}`"
                ));
            }
            if col.context_actions.len() >= MAX_CONTEXT_ACTIONS_PER_PLUGIN {
                return Err(format!(
                    "第 {line_no} 行: `context_action` 数量超过上限 ({MAX_CONTEXT_ACTIONS_PER_PLUGIN})"
                ));
            }
            section = Section::ContextAction(RawContextAction {
                line_no,
                id: action_id.to_owned(),
                label: None,
                command: None,
                targets: None,
                platforms: None,
                priority: None,
            });
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            return Err(format!("第 {line_no} 行: 不支持的节 `{line}`"));
        }

        let Some((key, val)) = line.split_once('=') else {
            return Err(format!("第 {line_no} 行: 缺少 `=` 分隔符"));
        };
        let key = key.trim();
        let val = val.trim();

        match &mut section {
            Section::Plugin => match key {
                "id" => id = Some(val.to_owned()),
                "name" => name = Some(unescape_value(val)),
                "version" => version = Some(val.to_owned()),
                "author" => author = unescape_value(val),
                "description" => description = unescape_value(val),
                "host_api" => {
                    if val.len() > 24
                        || !val.bytes().all(|b| {
                            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'^' | b'~' | b'-')
                        })
                    {
                        return Err(format!("第 {line_no} 行: `host_api` 版本 `{val}` 非法"));
                    }
                    host_api = Some(val.to_owned());
                }
                "icon" => {
                    if !is_valid_icon_token(val) {
                        return Err(format!(
                            "第 {line_no} 行: `icon` 仅允许 1-24 位小写字母、数字或连字符"
                        ));
                    }
                    icon = Some(val.to_ascii_lowercase());
                }
                "kind" => match val.to_ascii_lowercase().as_str() {
                    "command" => explicit_kind = Some(PluginKind::Command),
                    "theme" => explicit_kind = Some(PluginKind::Theme),
                    "hybrid" => explicit_kind = Some(PluginKind::Hybrid),
                    other => {
                        return Err(format!(
                            "第 {line_no} 行: 不支持的 kind `{other}`（仅允许 command / theme / hybrid）"
                        ));
                    }
                },
                "runtime" => match val.to_ascii_lowercase().as_str() {
                    "declarative" => runtime = PluginRuntime::Declarative,
                    "wasm" => runtime = PluginRuntime::Wasm,
                    "native" => runtime = PluginRuntime::Native,
                    other => {
                        return Err(format!(
                            "第 {line_no} 行: 不支持的 runtime `{other}`（仅支持 declarative / wasm）"
                        ));
                    }
                },
                "query_timeout_ms" if manifest_version >= 5 => {
                    let invalid =
                        || format!("第 {line_no} 行: `query_timeout_ms` 需为 1000-8000 的整数");
                    if val.is_empty() || !val.bytes().all(|byte| byte.is_ascii_digit()) {
                        return Err(invalid());
                    }
                    let parsed = val.parse::<u32>().map_err(|_| invalid())?;
                    if !(1000..=8000).contains(&parsed) {
                        return Err(invalid());
                    }
                    query_timeout_ms = parsed;
                }
                "query_timeout_ms" => {
                    return Err(format!(
                        "第 {line_no} 行: `query_timeout_ms` 需要 `{MAGIC_HEADER_V5}` 清单头"
                    ));
                }
                other => {
                    return Err(format!("第 {line_no} 行: 未知插件字段 `{other}`"));
                }
            },
            Section::Permissions => match key {
                "network" => {
                    let list: Vec<String> = val
                        .split(',')
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if list.len() > MAX_NETWORK_DOMAINS {
                        return Err(format!(
                            "第 {line_no} 行: network 域名白名单超过上限 ({MAX_NETWORK_DOMAINS})"
                        ));
                    }
                    for d in &list {
                        if !is_valid_network_domain(d) {
                            return Err(format!(
                                "第 {line_no} 行: network 域名 `{d}` 非法（禁止协议头、路径或通配 `*`）"
                            ));
                        }
                    }
                    permissions.network = list;
                }
                "filesystem_read" => {
                    let list: Vec<String> = val
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    if list.len() > MAX_FILESYSTEM_READ_ROOTS
                        || list.iter().any(|path| !is_valid_read_root(path))
                    {
                        return Err(format!(
                            "line {line_no}: `filesystem_read` must list at most {MAX_FILESYSTEM_READ_ROOTS} absolute paths or ~ paths"
                        ));
                    }
                    permissions.filesystem_read = list;
                }
                "process_spawn" => {
                    let list: Vec<String> = val
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    if list.len() > 32 || list.iter().any(|program| !is_valid_program_name(program))
                    {
                        return Err(format!(
                            "line {line_no}: `process_spawn` must list at most 32 executable names"
                        ));
                    }
                    permissions.process_spawn = list;
                }
                "window_control" => {
                    permissions.window_control = parse_permission_values(
                        line_no,
                        "window_control",
                        val,
                        &["list", "focus", "layout"],
                    )?;
                }
                "process_control" => {
                    permissions.process_control = parse_permission_values(
                        line_no,
                        "process_control",
                        val,
                        &["list", "terminate"],
                    )?;
                }
                "system_actions" => {
                    permissions.system_actions = parse_permission_values(
                        line_no,
                        "system_actions",
                        val,
                        &[
                            "lock",
                            "recycle_bin",
                            "empty_recycle_bin",
                            "sleep",
                            "restart",
                            "shutdown",
                            "logoff",
                            "settings",
                        ],
                    )?;
                }
                "storage" => {
                    permissions.storage = parse_bool_strict(val)
                        .ok_or_else(|| format!("第 {line_no} 行: `storage` 需为 true 或 false"))?;
                }
                "secrets" => {
                    permissions.secrets = parse_bool_strict(val)
                        .ok_or_else(|| format!("第 {line_no} 行: `secrets` 需为 true 或 false"))?;
                }
                "clipboard_write" => {
                    permissions.clipboard_write = parse_bool_strict(val).ok_or_else(|| {
                        format!("第 {line_no} 行: `clipboard_write` 需为 true 或 false")
                    })?;
                }
                "open" => {
                    permissions.open = parse_bool_strict(val)
                        .ok_or_else(|| format!("第 {line_no} 行: `open` 需为 true 或 false"))?;
                }
                "notify" => {
                    permissions.notify = parse_bool_strict(val)
                        .ok_or_else(|| format!("第 {line_no} 行: `notify` 需为 true 或 false"))?;
                }
                other => {
                    return Err(format!("第 {line_no} 行: 未知权限字段 `{other}`"));
                }
            },
            Section::Theme => {
                let theme = raw_theme.as_mut().expect("theme section initialized");
                let parse_hex = |field: &str, v: &str| -> Result<String, String> {
                    if !is_valid_hex_color(v) {
                        return Err(format!(
                            "第 {line_no} 行: `{field}` 颜色 `{v}` 非法（需 #RRGGBB 或 #RRGGBBAA）"
                        ));
                    }
                    Ok(v.to_owned())
                };
                match key {
                    "base" => match val.to_ascii_lowercase().as_str() {
                        "dark" => theme.base = Some(ThemeBase::Dark),
                        "light" => theme.base = Some(ThemeBase::Light),
                        other => {
                            return Err(format!(
                                "第 {line_no} 行: `base` 仅允许 dark 或 light，实际 `{other}`"
                            ));
                        }
                    },
                    "surface" => theme.surface = Some(parse_hex("surface", val)?),
                    "text" => theme.text = Some(parse_hex("text", val)?),
                    "danger" => theme.danger = Some(parse_hex("danger", val)?),
                    "success" => theme.success = Some(parse_hex("success", val)?),
                    "warning" => theme.warning = Some(parse_hex("warning", val)?),
                    "row_radius" => {
                        let r = val.parse::<u8>().map_err(|_| {
                            format!("第 {line_no} 行: `row_radius` 需为 4-14 的整数")
                        })?;
                        theme.row_radius = Some(r.clamp(4, 14));
                    }
                    "accent" => theme.accent = Some(parse_hex("accent", val)?),
                    "panel_bg" => theme.panel_bg = Some(parse_hex("panel_bg", val)?),
                    "panel_bg_bottom" => {
                        theme.panel_bg_bottom = Some(parse_hex("panel_bg_bottom", val)?)
                    }
                    "sidebar_bg" => theme.sidebar_bg = Some(parse_hex("sidebar_bg", val)?),
                    "card_bg" => theme.card_bg = Some(parse_hex("card_bg", val)?),
                    "text_primary" => theme.text_primary = Some(parse_hex("text_primary", val)?),
                    "text_secondary" => {
                        theme.text_secondary = Some(parse_hex("text_secondary", val)?)
                    }
                    "border_color" => theme.border_color = Some(parse_hex("border_color", val)?),
                    "glass_tint" => theme.glass_tint = Some(parse_hex("glass_tint", val)?),
                    "liquid_glass" => {
                        theme.liquid_glass = Some(parse_bool_strict(val).ok_or_else(|| {
                            format!("第 {line_no} 行: `liquid_glass` 需为 true 或 false")
                        })?);
                    }
                    "panel_radius" => {
                        let r = val.parse::<u8>().map_err(|_| {
                            format!("第 {line_no} 行: `panel_radius` 需为 10-24 的整数")
                        })?;
                        theme.panel_radius = Some(r.clamp(10, 24));
                    }
                    other => {
                        return Err(format!("第 {line_no} 行: 未知主题字段 `{other}`"));
                    }
                }
            }
            Section::Command(cmd) => match key {
                "title" => cmd.title = Some(unescape_value(val)),
                "subtitle" => cmd.subtitle = unescape_value(val),
                "keywords" => {
                    let list: Vec<String> = val
                        .split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if list.len() > MAX_KEYWORDS_PER_COMMAND {
                        return Err(format!(
                            "第 {line_no} 行: keywords 数量超过上限 ({MAX_KEYWORDS_PER_COMMAND})"
                        ));
                    }
                    cmd.keywords = list;
                }
                "prefix" => {
                    let p = val.trim().to_ascii_lowercase();
                    if !p.is_empty() {
                        if p.len() > 16
                            || !p
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                        {
                            return Err(format!(
                                "第 {line_no} 行: prefix `{p}` 仅允许 1-16 位小写字母或数字"
                            ));
                        }
                        cmd.prefix = Some(p);
                    }
                }
                "surfaces" if manifest_version >= 5 => {
                    return Err(format!(
                        "第 {line_no} 行: V5 清单不支持命令级 `surfaces`，请在 `[scope.<id>]` 中使用 `surfaces = suggest`"
                    ));
                }
                "surfaces" => {
                    let mut parsed = Vec::new();
                    for s in val.split(',').map(|s| s.trim().to_ascii_lowercase()) {
                        if s.is_empty() {
                            continue;
                        }
                        match s.as_str() {
                            "suggest" => parsed.push(PluginSurface::Suggest),
                            "scoped" => parsed.push(PluginSurface::Scoped),
                            "inline" => {
                                return Err(format!(
                                    "第 {line_no} 行: 第三方插件不允许声明 `inline` surface"
                                ));
                            }
                            other => {
                                return Err(format!(
                                    "第 {line_no} 行: 未知 surface `{other}`（仅支持 suggest / scoped）"
                                ));
                            }
                        }
                    }
                    cmd.surfaces = parsed;
                }
                "action" => {
                    cmd.action_kind = Some(parse_action_kind(line_no, val)?);
                }
                "value" => cmd.action_value = Some(unescape_value(val)),
                other => {
                    return Err(format!("第 {line_no} 行: 未知命令字段 `{other}`"));
                }
            },
            Section::CommandAction(act) => match key {
                "label" => act.label = Some(unescape_value(val)),
                "action" => act.action_kind = Some(parse_action_kind(line_no, val)?),
                "value" => act.action_value = Some(unescape_value(val)),
                other => {
                    return Err(format!("第 {line_no} 行: 未知辅助动作字段 `{other}`"));
                }
            },
            Section::Setting(s) => match key {
                "label" => s.label = Some(unescape_value(val)),
                "description" => s.description = unescape_value(val),
                "placeholder" => s.placeholder = unescape_value(val),
                "type" => s.raw_type = Some(val.to_ascii_lowercase()),
                "options" => {
                    let list: Vec<String> = val
                        .split(',')
                        .map(|o| unescape_value(o.trim()))
                        .filter(|o| !o.is_empty())
                        .collect();
                    if list.len() > MAX_SELECT_OPTIONS {
                        return Err(format!(
                            "第 {line_no} 行: select options 数量超过上限 ({MAX_SELECT_OPTIONS})"
                        ));
                    }
                    s.options = list;
                }
                "min" => {
                    s.min = Some(
                        val.parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite())
                            .ok_or_else(|| format!("第 {line_no} 行: `min` 需为有效数字"))?,
                    );
                }
                "max" => {
                    s.max = Some(
                        val.parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite())
                            .ok_or_else(|| format!("第 {line_no} 行: `max` 需为有效数字"))?,
                    );
                }
                "default" => s.default_value = unescape_value(val),
                "secret" => {
                    s.secret = parse_bool_strict(val)
                        .ok_or_else(|| format!("第 {line_no} 行: `secret` 需为 true 或 false"))?;
                }
                "required" if manifest_version >= 5 => {
                    s.required = match val {
                        "true" => true,
                        "false" => false,
                        _ => {
                            return Err(format!("第 {line_no} 行: `required` 需为 true 或 false"));
                        }
                    };
                }
                "required" => {
                    return Err(format!(
                        "第 {line_no} 行: `required` 需要 `{MAGIC_HEADER_V5}` 清单头"
                    ));
                }
                other => {
                    return Err(format!("第 {line_no} 行: 未知配置字段 `{other}`"));
                }
            },
            Section::Scope(sc) => match key {
                "label" => sc.label = Some(unescape_value(val)),
                "parent" => {
                    let parent = val.trim();
                    if !parent.is_empty() {
                        if !is_valid_command_id(parent) && host_parent_scope_id(parent).is_none() {
                            return Err(format!(
                                "第 {line_no} 行: scope `parent` 必须是本包 ID，或受支持的 `host:<scope>`"
                            ));
                        }
                        sc.parent = Some(parent.to_owned());
                    }
                }
                "keywords" => {
                    let list: Vec<String> = val
                        .split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if list.len() > MAX_KEYWORDS_PER_COMMAND {
                        return Err(format!(
                            "第 {line_no} 行: keywords 数量超过上限 ({MAX_KEYWORDS_PER_COMMAND})"
                        ));
                    }
                    sc.keywords = list;
                }
                "placeholder" => {
                    let p = unescape_value(val);
                    if p.chars().count() > 80 {
                        return Err(format!(
                            "第 {line_no} 行: scope `placeholder` 不能超过 80 字符"
                        ));
                    }
                    sc.placeholder = p;
                }
                "pinned" => {
                    sc.pinned = parse_bool_strict(val)
                        .ok_or_else(|| format!("第 {line_no} 行: `pinned` 需为 true 或 false"))?;
                }
                "action" => sc.action_kind = Some(parse_action_kind(line_no, val)?),
                "value" => sc.action_value = Some(unescape_value(val)),
                "surfaces" if manifest_version >= 5 => {
                    if val.is_empty() {
                        return Err(format!(
                            "第 {line_no} 行: 作用域 `surfaces` 不能为空（仅允许 `suggest`）"
                        ));
                    }
                    let mut parsed = Vec::new();
                    for s in val.split(',').map(|s| s.trim().to_ascii_lowercase()) {
                        if s.is_empty() {
                            return Err(format!(
                                "第 {line_no} 行: 作用域 `surfaces` 包含空项（仅允许 `suggest`）"
                            ));
                        }
                        match s.as_str() {
                            "suggest" => {
                                if !parsed.contains(&PluginSurface::Suggest) {
                                    parsed.push(PluginSurface::Suggest);
                                }
                            }
                            other => {
                                return Err(format!(
                                    "第 {line_no} 行: 作用域 `surfaces` 不支持 `{other}`（仅允许 `suggest`；scope 本身即 scoped，第三方插件禁止 `inline`）"
                                ));
                            }
                        }
                    }
                    sc.surfaces = parsed;
                }
                "surfaces" => {
                    return Err(format!(
                        "第 {line_no} 行: `surfaces` 需要 `{MAGIC_HEADER_V5}` 清单头"
                    ));
                }
                "suggest_label" if manifest_version >= 5 => {
                    sc.suggest_label = Some(parse_suggest_label(line_no, val)?);
                }
                "suggest_label" => {
                    return Err(format!(
                        "第 {line_no} 行: `suggest_label` 需要 `{MAGIC_HEADER_V5}` 清单头"
                    ));
                }
                "suggest_priority" if manifest_version >= 5 => {
                    sc.suggest_priority = Some(parse_suggest_priority(line_no, val)?);
                }
                "suggest_priority" => {
                    return Err(format!(
                        "第 {line_no} 行: `suggest_priority` 需要 `{MAGIC_HEADER_V5}` 清单头"
                    ));
                }
                other => {
                    return Err(format!("第 {line_no} 行: 未知作用域字段 `{other}`"));
                }
            },
            Section::Page(p) => match key {
                "kind" => match val.to_ascii_lowercase().as_str() {
                    "list" => p.kind = Some(PluginPageKind::List),
                    "detail" => p.kind = Some(PluginPageKind::Detail),
                    other => {
                        return Err(format!(
                            "第 {line_no} 行: 不支持的页面 kind `{other}`（仅允许 list / detail）"
                        ));
                    }
                },
                "title" => p.title = Some(unescape_value(val)),
                "subtitle" => p.subtitle = unescape_value(val),
                "placeholder" => p.placeholder = unescape_value(val),
                "body" => {
                    let body = unescape_value(val);
                    if body.len() > MAX_PAGE_BODY_BYTES {
                        return Err(format!(
                            "第 {line_no} 行: 页面 `body` 超过上限 ({MAX_PAGE_BODY_BYTES} 字节)"
                        ));
                    }
                    p.body = body;
                }
                other => {
                    return Err(format!("第 {line_no} 行: 未知页面字段 `{other}`"));
                }
            },
            Section::PageItem(item) => match key {
                "title" => item.title = Some(unescape_value(val)),
                "subtitle" => item.subtitle = unescape_value(val),
                "icon" => {
                    if !val.is_empty() && !is_valid_icon_token(val) {
                        return Err(format!("第 {line_no} 行: 页面条目 `icon` 非法"));
                    }
                    item.icon = (!val.is_empty()).then(|| val.to_ascii_lowercase());
                }
                "action" => item.action_kind = Some(parse_action_kind(line_no, val)?),
                "value" => item.action_value = Some(unescape_value(val)),
                other => {
                    return Err(format!("第 {line_no} 行: 未知页面条目字段 `{other}`"));
                }
            },
            Section::PageAction(act) => match key {
                "label" => act.label = Some(unescape_value(val)),
                "primary" => {
                    act.primary = parse_bool_strict(val)
                        .ok_or_else(|| format!("第 {line_no} 行: `primary` 需为 true 或 false"))?;
                }
                "danger" => {
                    act.danger = parse_bool_strict(val)
                        .ok_or_else(|| format!("第 {line_no} 行: `danger` 需为 true 或 false"))?;
                }
                "action" => act.action_kind = Some(parse_action_kind(line_no, val)?),
                "value" => act.action_value = Some(unescape_value(val)),
                other => {
                    return Err(format!("第 {line_no} 行: 未知页面动作字段 `{other}`"));
                }
            },
            Section::Tray(t) => match key {
                "title" => t.title = Some(unescape_value(val)),
                "action" => t.action_kind = Some(parse_action_kind(line_no, val)?),
                "value" => t.action_value = Some(unescape_value(val)),
                "default_enabled" => {
                    t.default_enabled = parse_bool_strict(val).ok_or_else(|| {
                        format!("第 {line_no} 行: `default_enabled` 需为 true 或 false")
                    })?;
                }
                "icon" => {
                    if !val.is_empty() && !is_valid_icon_token(val) {
                        return Err(format!("第 {line_no} 行: 托盘项 `icon` 非法"));
                    }
                    t.icon = (!val.is_empty()).then(|| val.to_ascii_lowercase());
                }
                other => {
                    return Err(format!("第 {line_no} 行: 未知托盘项字段 `{other}`"));
                }
            },
            Section::ContextAction(act) => {
                let duplicate = |field: &str| {
                    format!(
                        "第 {line_no} 行: context_action `{}` 重复字段 `{field}`",
                        act.id
                    )
                };
                match key {
                    "label" => {
                        if act.label.is_some() {
                            return Err(duplicate("label"));
                        }
                        let raw_label = unescape_value(val);
                        if raw_label.chars().any(char::is_control) {
                            return Err(format!(
                                "第 {line_no} 行: context_action `{}` 的 `label` 不能包含控制字符",
                                act.id
                            ));
                        }
                        let label = raw_label.trim();
                        if label.is_empty() {
                            return Err(format!(
                                "第 {line_no} 行: context_action `{}` 的 `label` 不能为空",
                                act.id
                            ));
                        }
                        if label.chars().count() > 64 {
                            return Err(format!(
                                "第 {line_no} 行: context_action `{}` 的 `label` 不能超过 64 个字符",
                                act.id
                            ));
                        }
                        act.label = Some(label.to_owned());
                    }
                    "command" => {
                        if act.command.is_some() {
                            return Err(duplicate("command"));
                        }
                        let command = val.trim();
                        if !is_valid_command_id(command) {
                            return Err(format!(
                                "第 {line_no} 行: context_action `{}` 的 `command` `{command}` 非法（需为合法 command ID）",
                                act.id
                            ));
                        }
                        act.command = Some(command.to_owned());
                    }
                    "targets" => {
                        if act.targets.is_some() {
                            return Err(duplicate("targets"));
                        }
                        let targets = parse_context_targets(line_no, &act.id, val)?;
                        act.targets = Some(targets);
                    }
                    "platforms" => {
                        if act.platforms.is_some() {
                            return Err(duplicate("platforms"));
                        }
                        let platforms = parse_context_platforms(line_no, &act.id, val)?;
                        act.platforms = Some(platforms);
                    }
                    "priority" => {
                        if act.priority.is_some() {
                            return Err(duplicate("priority"));
                        }
                        act.priority = Some(parse_context_priority(line_no, &act.id, val)?);
                    }
                    other => {
                        return Err(format!(
                            "第 {line_no} 行: 未知 `context_action` 字段 `{other}`"
                        ));
                    }
                }
            }
        }
    }

    col.flush(section);

    let id = id.ok_or_else(|| "缺少必填字段 `id`".to_string())?;
    if !is_valid_plugin_id(&id) {
        return Err(format!(
            "插件 ID `{id}` 非法（需 3-64 位小写字母/数字/`.`/`-`/`_`，不能以 `builtin.` 开头或包含 `..`）"
        ));
    }

    let name = name
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少必填字段 `name`".to_string())?;
    if name.chars().count() > 64 {
        return Err("插件 `name` 长度不能超过 64 个字符".to_string());
    }

    let version = version
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少必填字段 `version`".to_string())?;
    if version.len() > 32
        || !version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
    {
        return Err(format!("插件版本 `{version}` 格式非法"));
    }

    let theme = raw_theme.map(|t| PluginThemeSpec {
        base: t.base.unwrap_or(ThemeBase::Dark),
        surface: t.surface,
        text: t.text,
        danger: t.danger,
        success: t.success,
        warning: t.warning,
        row_radius: t.row_radius,
        accent: t.accent,
        panel_bg: t.panel_bg,
        panel_bg_bottom: t.panel_bg_bottom,
        sidebar_bg: t.sidebar_bg,
        card_bg: t.card_bg,
        text_primary: t.text_primary,
        text_secondary: t.text_secondary,
        border_color: t.border_color,
        glass_tint: t.glass_tint,
        liquid_glass: t.liquid_glass,
        panel_radius: t.panel_radius,
    });

    let has_features = !col.commands.is_empty()
        || !col.scopes.is_empty()
        || !col.pages.is_empty()
        || !col.tray_items.is_empty()
        || !col.context_actions.is_empty();
    let inferred_kind = match (theme.is_some(), has_features) {
        (true, true) => PluginKind::Hybrid,
        (true, false) => PluginKind::Theme,
        (false, _) => PluginKind::Command,
    };
    let kind = explicit_kind.unwrap_or(inferred_kind);

    match kind {
        PluginKind::Theme => {
            if theme.is_none() {
                return Err("`kind = theme` 插件包必须定义 `[theme]` 节".to_string());
            }
        }
        PluginKind::Command => {
            if !has_features && runtime == PluginRuntime::Declarative {
                return Err(
                    "插件包至少需要定义一个 `[command.<id>]`、`[scope.<id>]` 或 `[page.<id>]`"
                        .to_string(),
                );
            }
        }
        PluginKind::Hybrid => {
            if theme.is_none() || !has_features {
                return Err(
                    "`kind = hybrid` 插件包必须同时定义 `[theme]` 和至少一个功能节".to_string(),
                );
            }
        }
    }

    // Build and validate settings
    let mut seen_setting_keys = HashSet::new();
    let mut settings = Vec::with_capacity(col.settings.len());
    for raw in col.settings {
        if !seen_setting_keys.insert(raw.key.clone()) {
            return Err(format!("存在重复的配置键 `{}`", raw.key));
        }
        let setting_type = match raw.raw_type.as_deref() {
            None | Some("string") if raw.secret => PluginSettingType::Secret,
            None | Some("string") => PluginSettingType::String,
            Some("secret") => PluginSettingType::Secret,
            Some("bool") => PluginSettingType::Bool,
            Some("select") => {
                if raw.options.is_empty() {
                    return Err(format!(
                        "配置项 `{}` 为 `select` 类型，必须提供 `options`",
                        raw.key
                    ));
                }
                PluginSettingType::Select(raw.options)
            }
            Some("number") => {
                if let (Some(min), Some(max)) = (raw.min, raw.max)
                    && min > max
                {
                    return Err(format!(
                        "配置项 `{}` 的 `min` ({min}) 不能大于 `max` ({max})",
                        raw.key
                    ));
                }
                PluginSettingType::Number {
                    min: raw.min,
                    max: raw.max,
                }
            }
            Some("path") => PluginSettingType::Path,
            Some(other) => {
                return Err(format!(
                    "配置项 `{}` 的 `type = {other}` 不支持（支持 string / secret / bool / select / number / path）",
                    raw.key
                ));
            }
        };
        let is_secret = raw.secret || matches!(setting_type, PluginSettingType::Secret);
        if raw.required
            && !matches!(
                setting_type,
                PluginSettingType::String | PluginSettingType::Secret
            )
        {
            return Err(format!(
                "配置项 `{}` 的 `required = true` 仅支持 string 或 secret 类型",
                raw.key
            ));
        }
        let label = raw
            .label
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| raw.key.clone());
        let spec = PluginSettingSpec {
            key: raw.key,
            label,
            description: raw.description,
            setting_type,
            default_value: raw.default_value,
            secret: is_secret,
            placeholder: raw.placeholder,
            required: raw.required,
        };
        let default_value = if spec.default_value.is_empty() {
            match &spec.setting_type {
                PluginSettingType::Bool => "false".to_owned(),
                PluginSettingType::Select(opts) => opts.first().cloned().unwrap_or_default(),
                _ => String::new(),
            }
        } else {
            validate_setting_value(&spec, &spec.default_value)?
        };
        settings.push(PluginSettingSpec {
            default_value,
            ..spec
        });
    }

    // Collect valid page IDs before validating actions that target `open_page`.
    let mut seen_page_ids = HashSet::new();
    for p in &col.pages {
        if !seen_page_ids.insert(p.id.clone()) {
            return Err(format!("存在重复的页面 ID `{}`", p.id));
        }
    }

    // Build and validate commands + secondary actions
    let mut secondary_by_cmd: HashMap<String, Vec<PluginSecondaryActionSpec>> = HashMap::new();
    for raw_act in col.command_actions {
        let label = raw_act
            .label
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                format!(
                    "辅助动作 `{}.{}` 缺少 `label`",
                    raw_act.cmd_id, raw_act.action_id
                )
            })?;
        let action_kind = raw_act.action_kind.ok_or_else(|| {
            format!(
                "辅助动作 `{}.{}` 缺少 `action`",
                raw_act.cmd_id, raw_act.action_id
            )
        })?;
        let action_value = raw_act.action_value.ok_or_else(|| {
            format!(
                "辅助动作 `{}.{}` 缺少 `value`",
                raw_act.cmd_id, raw_act.action_id
            )
        })?;
        if action_value.trim().is_empty() {
            return Err(format!(
                "辅助动作 `{}.{}` 的 `value` 不能为空",
                raw_act.cmd_id, raw_act.action_id
            ));
        }
        let action = validate_action(
            &format!("{}.{}", raw_act.cmd_id, raw_act.action_id),
            "辅助动作",
            &action_kind,
            action_value,
            &seen_page_ids,
            runtime,
            &permissions,
        )?;
        let list = secondary_by_cmd.entry(raw_act.cmd_id.clone()).or_default();
        if list.len() >= MAX_SECONDARY_ACTIONS_PER_COMMAND {
            return Err(format!(
                "命令 `{}` 的辅助动作超过上限 ({MAX_SECONDARY_ACTIONS_PER_COMMAND})",
                raw_act.cmd_id
            ));
        }
        if list.iter().any(|existing| existing.id == raw_act.action_id) {
            return Err(format!(
                "命令 `{}` 存在重复的辅助动作 ID `{}`",
                raw_act.cmd_id, raw_act.action_id
            ));
        }
        list.push(PluginSecondaryActionSpec {
            id: raw_act.action_id,
            label,
            action,
        });
    }

    let mut seen_cmd_ids = HashSet::new();
    let mut commands = Vec::with_capacity(col.commands.len());
    for raw in col.commands {
        if !seen_cmd_ids.insert(raw.id.clone()) {
            return Err(format!("存在重复的命令 ID `{}`", raw.id));
        }
        let title = raw
            .title
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("命令 `{}` 缺少 `title`", raw.id))?;
        let action_kind = raw
            .action_kind
            .ok_or_else(|| format!("命令 `{}` 缺少 `action`", raw.id))?;
        let action_value = raw
            .action_value
            .ok_or_else(|| format!("命令 `{}` 缺少 `value`", raw.id))?;
        if action_value.trim().is_empty() {
            return Err(format!("命令 `{}` 的 `value` 不能为空", raw.id));
        }
        let action = validate_action(
            &raw.id,
            "命令",
            &action_kind,
            action_value,
            &seen_page_ids,
            runtime,
            &permissions,
        )?;
        let secondary_actions = secondary_by_cmd.remove(&raw.id).unwrap_or_default();
        commands.push(PluginCommandSpec {
            id: raw.id,
            title,
            subtitle: raw.subtitle,
            keywords: raw.keywords,
            prefix: raw.prefix,
            surfaces: raw.surfaces,
            action,
            secondary_actions,
        });
    }
    if let Some((orphan_cmd, _)) = secondary_by_cmd.into_iter().next() {
        return Err(format!("辅助动作引用了不存在的命令 `{orphan_cmd}`"));
    }

    // Build and validate scopes (strictly acyclic, max depth 2)
    let mut parent_by_scope: HashMap<String, Option<String>> = HashMap::new();
    for raw in &col.scopes {
        if parent_by_scope
            .insert(raw.id.clone(), raw.parent.clone())
            .is_some()
        {
            return Err(format!("存在重复的作用域 ID `{}`", raw.id));
        }
    }
    for (scope_id, parent_opt) in &parent_by_scope {
        let Some(parent_id) = parent_opt else {
            continue;
        };
        if host_parent_scope_id(parent_id).is_some() {
            continue;
        }
        if parent_id == scope_id {
            return Err(format!("作用域 `{scope_id}` 的 `parent` 不能指向自身"));
        }
        let Some(grandparent_opt) = parent_by_scope.get(parent_id) else {
            return Err(format!(
                "作用域 `{scope_id}` 引用了不存在的父作用域 `{parent_id}`"
            ));
        };
        if let Some(grandparent_id) = grandparent_opt {
            if grandparent_id == scope_id {
                return Err(format!(
                    "作用域 `{scope_id}` 与 `{parent_id}` 存在循环 parent 引用"
                ));
            }
            return Err(format!(
                "作用域 `{scope_id}` 嵌套超过 2 层（父作用域 `{parent_id}` 已有父级 `{grandparent_id}`）"
            ));
        }
    }

    let mut scopes = Vec::with_capacity(col.scopes.len());
    for raw in col.scopes {
        let label = raw
            .label
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("作用域 `{}` 缺少 `label`", raw.id))?;
        if label.chars().count() > 32 {
            return Err(format!("作用域 `{}` 的 `label` 不能超过 32 个字符", raw.id));
        }
        let action = match (raw.action_kind, raw.action_value) {
            (None, None) => None,
            (Some(kind), Some(value)) => {
                if value.trim().is_empty() {
                    return Err(format!("作用域 `{}` 的 `value` 不能为空", raw.id));
                }
                Some(validate_action(
                    &raw.id,
                    "作用域",
                    &kind,
                    value,
                    &seen_page_ids,
                    runtime,
                    &permissions,
                )?)
            }
            _ => {
                return Err(format!(
                    "作用域 `{}` 的 `action` 和 `value` 必须同时提供",
                    raw.id
                ));
            }
        };
        let has_suggest = raw.surfaces.contains(&PluginSurface::Suggest);
        if !has_suggest && raw.suggest_label.is_some() {
            return Err(format!(
                "第 {} 行: 作用域 `{}` 未声明 `surfaces = suggest`，不能设置 `suggest_label`",
                raw.line_no, raw.id
            ));
        }
        if !has_suggest && raw.suggest_priority.is_some() {
            return Err(format!(
                "第 {} 行: 作用域 `{}` 未声明 `surfaces = suggest`，不能设置 `suggest_priority`",
                raw.line_no, raw.id
            ));
        }
        let suggest_priority = raw.suggest_priority.unwrap_or(50);
        scopes.push(PluginScopeSpec {
            id: raw.id,
            label,
            parent: raw.parent,
            keywords: raw.keywords,
            placeholder: raw.placeholder,
            pinned: raw.pinned,
            action,
            surfaces: raw.surfaces,
            suggest_label: raw.suggest_label,
            suggest_priority,
        });
    }

    // Build and validate declarative pages
    let mut items_by_page: HashMap<String, Vec<PluginPageItemSpec>> = HashMap::new();
    for raw_item in col.page_items {
        if !seen_page_ids.contains(&raw_item.page_id) {
            return Err(format!("页面条目引用了不存在的页面 `{}`", raw_item.page_id));
        }
        let title = raw_item
            .title
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                format!(
                    "页面条目 `{}.{}` 缺少 `title`",
                    raw_item.page_id, raw_item.item_id
                )
            })?;
        let action_kind = raw_item.action_kind.ok_or_else(|| {
            format!(
                "页面条目 `{}.{}` 缺少 `action`",
                raw_item.page_id, raw_item.item_id
            )
        })?;
        let action_value = raw_item.action_value.ok_or_else(|| {
            format!(
                "页面条目 `{}.{}` 缺少 `value`",
                raw_item.page_id, raw_item.item_id
            )
        })?;
        if action_value.trim().is_empty() {
            return Err(format!(
                "页面条目 `{}.{}` 的 `value` 不能为空",
                raw_item.page_id, raw_item.item_id
            ));
        }
        let action = validate_action(
            &format!("{}.{}", raw_item.page_id, raw_item.item_id),
            "页面条目",
            &action_kind,
            action_value,
            &seen_page_ids,
            runtime,
            &permissions,
        )?;
        let list = items_by_page.entry(raw_item.page_id).or_default();
        if list.len() >= MAX_PAGE_ITEMS {
            return Err(format!("页面条目数量超过上限 ({MAX_PAGE_ITEMS})"));
        }
        if list.iter().any(|existing| existing.id == raw_item.item_id) {
            return Err(format!("页面存在重复的条目 ID `{}`", raw_item.item_id));
        }
        list.push(PluginPageItemSpec {
            id: raw_item.item_id,
            title,
            subtitle: raw_item.subtitle,
            icon: raw_item.icon,
            action,
        });
    }

    let mut actions_by_page: HashMap<String, Vec<PluginPageActionSpec>> = HashMap::new();
    for raw_act in col.page_actions {
        if !seen_page_ids.contains(&raw_act.page_id) {
            return Err(format!("页面动作引用了不存在的页面 `{}`", raw_act.page_id));
        }
        let label = raw_act
            .label
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                format!(
                    "页面动作 `{}.{}` 缺少 `label`",
                    raw_act.page_id, raw_act.action_id
                )
            })?;
        let action_kind = raw_act.action_kind.ok_or_else(|| {
            format!(
                "页面动作 `{}.{}` 缺少 `action`",
                raw_act.page_id, raw_act.action_id
            )
        })?;
        let action_value = raw_act.action_value.ok_or_else(|| {
            format!(
                "页面动作 `{}.{}` 缺少 `value`",
                raw_act.page_id, raw_act.action_id
            )
        })?;
        if action_value.trim().is_empty() {
            return Err(format!(
                "页面动作 `{}.{}` 的 `value` 不能为空",
                raw_act.page_id, raw_act.action_id
            ));
        }
        let action = validate_action(
            &format!("{}.{}", raw_act.page_id, raw_act.action_id),
            "页面动作",
            &action_kind,
            action_value,
            &seen_page_ids,
            runtime,
            &permissions,
        )?;
        let list = actions_by_page.entry(raw_act.page_id).or_default();
        if list.len() >= MAX_PAGE_ACTIONS {
            return Err(format!("页面动作数量超过上限 ({MAX_PAGE_ACTIONS})"));
        }
        if list.iter().any(|existing| existing.id == raw_act.action_id) {
            return Err(format!("页面存在重复的动作 ID `{}`", raw_act.action_id));
        }
        list.push(PluginPageActionSpec {
            id: raw_act.action_id,
            label,
            primary: raw_act.primary,
            danger: raw_act.danger,
            action,
        });
    }

    let mut pages = Vec::with_capacity(col.pages.len());
    for raw_p in col.pages {
        let title = raw_p
            .title
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("页面 `{}` 缺少 `title`", raw_p.id))?;
        let kind = raw_p.kind.unwrap_or(PluginPageKind::List);
        let items = items_by_page.remove(&raw_p.id).unwrap_or_default();
        let actions = actions_by_page.remove(&raw_p.id).unwrap_or_default();
        pages.push(PluginPageSpec {
            id: raw_p.id,
            kind,
            title,
            subtitle: raw_p.subtitle,
            placeholder: raw_p.placeholder,
            body: raw_p.body,
            items,
            actions,
        });
    }

    let mut seen_tray_ids = HashSet::new();
    let mut tray_items = Vec::with_capacity(col.tray_items.len());
    for raw_t in col.tray_items {
        if !seen_tray_ids.insert(raw_t.id.clone()) {
            return Err(format!("存在重复的托盘项 ID `{}`", raw_t.id));
        }
        let title = raw_t
            .title
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("托盘项 `{}` 缺少 `title`", raw_t.id))?;
        if title.chars().count() > 40 {
            return Err(format!(
                "托盘项 `{}` 的 `title` 不能超过 40 个字符",
                raw_t.id
            ));
        }
        let action_kind = raw_t
            .action_kind
            .ok_or_else(|| format!("托盘项 `{}` 缺少 `action`", raw_t.id))?;
        let action_value = raw_t
            .action_value
            .ok_or_else(|| format!("托盘项 `{}` 缺少 `value`", raw_t.id))?;
        if action_value.trim().is_empty() {
            return Err(format!("托盘项 `{}` 的 `value` 不能为空", raw_t.id));
        }
        let action = validate_action(
            &raw_t.id,
            "托盘项",
            &action_kind,
            action_value,
            &seen_page_ids,
            runtime,
            &permissions,
        )?;
        tray_items.push(PluginTraySpec {
            id: raw_t.id,
            title,
            action,
            default_enabled: raw_t.default_enabled,
            icon: raw_t.icon,
        });
    }

    let mut context_actions = Vec::with_capacity(col.context_actions.len());
    for raw in col.context_actions {
        if !matches!(runtime, PluginRuntime::Native | PluginRuntime::Wasm) {
            return Err(format!(
                "第 {} 行: context_action `{}` 仅允许 `runtime = native` 或 `runtime = wasm` 插件（当前为 `{}`）",
                raw.line_no,
                raw.id,
                runtime.label()
            ));
        }
        let label = raw.label.ok_or_else(|| {
            format!(
                "第 {} 行: context_action `{}` 缺少 `label`",
                raw.line_no, raw.id
            )
        })?;
        let command = raw.command.ok_or_else(|| {
            format!(
                "第 {} 行: context_action `{}` 缺少 `command`",
                raw.line_no, raw.id
            )
        })?;
        let targets = raw.targets.ok_or_else(|| {
            format!(
                "第 {} 行: context_action `{}` 缺少 `targets`",
                raw.line_no, raw.id
            )
        })?;
        let platforms = raw
            .platforms
            .unwrap_or_else(|| vec![ContextActionPlatform::Windows, ContextActionPlatform::Macos]);
        let priority = raw.priority.unwrap_or(50);
        context_actions.push(PluginContextActionSpec {
            id: raw.id,
            label,
            command,
            targets,
            platforms,
            priority,
        });
    }

    if query_timeout_ms > 2000 && permissions.network.is_empty() {
        return Err(format!(
            "`query_timeout_ms = {query_timeout_ms}` 超过 2000 需要在 `[permissions]` 中声明 `network` 权限"
        ));
    }

    Ok(PluginPackage {
        manifest_version,
        id,
        name,
        version,
        author,
        description,
        icon,
        host_api,
        kind,
        runtime,
        query_timeout_ms,
        permissions,
        theme,
        settings,
        commands,
        scopes,
        pages,
        tray_items,
        context_actions,
        icon_png: None,
        wasm_bytes: None,
        native_bytes: None,
        native_target: None,
        available_native_targets: Vec::new(),
    })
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
}
