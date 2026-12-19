use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PACKAGE_EXTENSION: &str = "pipitpkg";
pub const MAGIC_HEADER_V1: &str = "PIPIT-PLUGIN-V1";
pub const MAGIC_HEADER_V2: &str = "PIPIT-PLUGIN-V2";
pub const MAX_PACKAGE_BYTES: usize = 256 * 1024;
pub const MAX_INSTALLED_PLUGINS: usize = 64;
pub const MAX_COMMANDS_PER_PLUGIN: usize = 64;
pub const MAX_SCOPES_PER_PLUGIN: usize = 16;
pub const MAX_KEYWORDS_PER_COMMAND: usize = 16;
pub const MAX_SETTINGS_PER_PLUGIN: usize = 16;

const INSTALLED_DIR_NAME: &str = "installed-plugins";
const PLUGIN_DATA_DIR_NAME: &str = "plugin-data";
const STATE_FILE_NAME: &str = "state.conf";
const MAX_STATE_BYTES: usize = 64 * 1024;
const MAX_PLUGIN_SETTINGS_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginRuntime {
    Declarative,
}

impl PluginRuntime {
    pub fn label(self) -> &'static str {
        match self {
            Self::Declarative => "declarative",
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
pub enum ThemeBase {
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginThemeSpec {
    pub base: ThemeBase,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginSettingSpec {
    pub key: String,
    pub label: String,
    pub default_value: String,
    pub secret: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginActionSpec {
    OpenUrl(String),
    CopyText(String),
    FillQuery(String),
}

impl PluginActionSpec {
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::OpenUrl(_) => "open_url",
            Self::CopyText(_) => "copy_text",
            Self::FillQuery(_) => "fill_query",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginCommandSpec {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub keywords: Vec<String>,
    pub prefix: Option<String>,
    pub action: PluginActionSpec,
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPackage {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub icon: Option<String>,
    pub kind: PluginKind,
    pub runtime: PluginRuntime,
    pub theme: Option<PluginThemeSpec>,
    pub settings: Vec<PluginSettingSpec>,
    pub commands: Vec<PluginCommandSpec>,
    pub scopes: Vec<PluginScopeSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPlugin {
    pub package: PluginPackage,
    pub enabled: bool,
}

pub fn installed_plugins_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Pipit").join(INSTALLED_DIR_NAME))
}

fn plugin_data_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Pipit").join(PLUGIN_DATA_DIR_NAME))
}

pub fn package_file_path(id: &str) -> Option<PathBuf> {
    if !is_valid_plugin_id(id) {
        return None;
    }
    Some(installed_plugins_dir()?.join(format!("{id}.{PACKAGE_EXTENSION}")))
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

fn is_valid_command_id(id: &str) -> bool {
    let len = id.len();
    if !(1..=48).contains(&len) {
        return false;
    }
    id.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
}

fn is_valid_setting_key(key: &str) -> bool {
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

fn is_safe_http_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && url.len() <= 2048
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn has_valid_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(PACKAGE_EXTENSION))
}

fn parse_bool_strict(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn unescape_value(raw: &str) -> String {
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
    if header != MAGIC_HEADER_V1 && header != MAGIC_HEADER_V2 {
        return Err(format!(
            "插件包格式头无效，期望 `{MAGIC_HEADER_V2}` 或 `{MAGIC_HEADER_V1}`，实际 `{header}`"
        ));
    }

    let mut id = None;
    let mut name = None;
    let mut version = None;
    let mut author = String::new();
    let mut description = String::new();
    let mut icon: Option<String> = None;
    let mut explicit_kind: Option<PluginKind> = None;
    let mut runtime = PluginRuntime::Declarative;

    #[derive(Default)]
    struct RawTheme {
        base: Option<ThemeBase>,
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

    struct RawCommand {
        id: String,
        title: Option<String>,
        subtitle: String,
        keywords: Vec<String>,
        prefix: Option<String>,
        action_kind: Option<String>,
        action_value: Option<String>,
    }

    struct RawSetting {
        key: String,
        label: Option<String>,
        default_value: String,
        secret: bool,
    }

    struct RawScope {
        id: String,
        label: Option<String>,
        parent: Option<String>,
        keywords: Vec<String>,
        placeholder: String,
        pinned: bool,
        action_kind: Option<String>,
        action_value: Option<String>,
    }

    enum Section {
        Plugin,
        Theme,
        Command(RawCommand),
        Setting(RawSetting),
        Scope(RawScope),
    }

    let mut raw_theme: Option<RawTheme> = None;
    let mut raw_commands: Vec<RawCommand> = Vec::new();
    let mut raw_settings: Vec<RawSetting> = Vec::new();
    let mut raw_scopes: Vec<RawScope> = Vec::new();
    let mut section = Section::Plugin;

    let flush_section = |sec: Section,
                         cmds: &mut Vec<RawCommand>,
                         sets: &mut Vec<RawSetting>,
                         scopes: &mut Vec<RawScope>| match sec {
        Section::Command(cmd) => cmds.push(cmd),
        Section::Setting(s) => sets.push(s),
        Section::Scope(sc) => scopes.push(sc),
        Section::Plugin | Section::Theme => {}
    };

    for (idx, raw_line) in lines.enumerate() {
        let line_no = idx + 2;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[plugin]" {
            flush_section(
                section,
                &mut raw_commands,
                &mut raw_settings,
                &mut raw_scopes,
            );
            section = Section::Plugin;
            continue;
        }
        if line == "[theme]" {
            flush_section(
                section,
                &mut raw_commands,
                &mut raw_settings,
                &mut raw_scopes,
            );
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
            flush_section(
                section,
                &mut raw_commands,
                &mut raw_settings,
                &mut raw_scopes,
            );
            let cmd_id = rest.trim();
            if !is_valid_command_id(cmd_id) {
                return Err(format!("第 {line_no} 行: 命令 ID `{cmd_id}` 非法"));
            }
            if raw_commands.len() >= MAX_COMMANDS_PER_PLUGIN {
                return Err(format!("插件命令数量超过上限 ({MAX_COMMANDS_PER_PLUGIN})"));
            }
            section = Section::Command(RawCommand {
                id: cmd_id.to_string(),
                title: None,
                subtitle: String::new(),
                keywords: Vec::new(),
                prefix: None,
                action_kind: None,
                action_value: None,
            });
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("[scope.")
            .and_then(|s| s.strip_suffix(']'))
        {
            flush_section(
                section,
                &mut raw_commands,
                &mut raw_settings,
                &mut raw_scopes,
            );
            let scope_id = rest.trim();
            if !is_valid_command_id(scope_id) {
                return Err(format!("第 {line_no} 行: 作用域 ID `{scope_id}` 非法"));
            }
            if raw_scopes.len() >= MAX_SCOPES_PER_PLUGIN {
                return Err(format!("插件作用域数量超过上限 ({MAX_SCOPES_PER_PLUGIN})"));
            }
            section = Section::Scope(RawScope {
                id: scope_id.to_string(),
                label: None,
                parent: None,
                keywords: Vec::new(),
                placeholder: String::new(),
                pinned: false,
                action_kind: None,
                action_value: None,
            });
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("[setting.")
            .and_then(|s| s.strip_suffix(']'))
        {
            flush_section(
                section,
                &mut raw_commands,
                &mut raw_settings,
                &mut raw_scopes,
            );
            let key = rest.trim();
            if !is_valid_setting_key(key) {
                return Err(format!("第 {line_no} 行: 配置键 `{key}` 非法"));
            }
            if raw_settings.len() >= MAX_SETTINGS_PER_PLUGIN {
                return Err(format!(
                    "插件配置项数量超过上限 ({MAX_SETTINGS_PER_PLUGIN})"
                ));
            }
            section = Section::Setting(RawSetting {
                key: key.to_string(),
                label: None,
                default_value: String::new(),
                secret: false,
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
                "id" => id = Some(val.to_string()),
                "name" => name = Some(unescape_value(val)),
                "version" => version = Some(val.to_string()),
                "author" => author = unescape_value(val),
                "description" => description = unescape_value(val),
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
                    "wasm" => {
                        return Err(
                            "暂不支持 `runtime = wasm`（待独立 plugin-host Wasmtime 工作进程上线后启用）；当前请使用 `runtime = declarative`".to_string()
                        );
                    }
                    other => {
                        return Err(format!(
                            "第 {line_no} 行: 不支持的 runtime `{other}`（仅支持 declarative）"
                        ));
                    }
                },
                other => {
                    return Err(format!("第 {line_no} 行: 未知插件字段 `{other}`"));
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
                    Ok(v.to_string())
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
                        .map(|s| s.trim().to_string())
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
                "action" => {
                    let kind = val.to_ascii_lowercase();
                    match kind.as_str() {
                        "open_url" | "copy_text" | "fill_query" => cmd.action_kind = Some(kind),
                        other => {
                            return Err(format!(
                                "第 {line_no} 行: 不安全的 action 类型 `{other}`（仅允许 open_url / copy_text / fill_query）"
                            ));
                        }
                    }
                }
                "value" => cmd.action_value = Some(unescape_value(val)),
                other => {
                    return Err(format!("第 {line_no} 行: 未知命令字段 `{other}`"));
                }
            },
            Section::Setting(s) => match key {
                "label" => s.label = Some(unescape_value(val)),
                "default" => s.default_value = unescape_value(val),
                "secret" => {
                    s.secret = parse_bool_strict(val)
                        .ok_or_else(|| format!("第 {line_no} 行: `secret` 需为 true 或 false"))?;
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
                        if !is_valid_command_id(parent) {
                            return Err(format!(
                                "第 {line_no} 行: scope `parent` ID `{parent}` 非法"
                            ));
                        }
                        sc.parent = Some(parent.to_string());
                    }
                }
                "keywords" => {
                    let list: Vec<String> = val
                        .split(',')
                        .map(|s| s.trim().to_string())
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
                "action" => {
                    let kind = val.to_ascii_lowercase();
                    match kind.as_str() {
                        "open_url" | "copy_text" | "fill_query" => sc.action_kind = Some(kind),
                        other => {
                            return Err(format!(
                                "第 {line_no} 行: 不安全的 action 类型 `{other}`（仅允许 open_url / copy_text / fill_query）"
                            ));
                        }
                    }
                }
                "value" => sc.action_value = Some(unescape_value(val)),
                other => {
                    return Err(format!("第 {line_no} 行: 未知作用域字段 `{other}`"));
                }
            },
        }
    }

    flush_section(
        section,
        &mut raw_commands,
        &mut raw_settings,
        &mut raw_scopes,
    );

    let id = id.ok_or_else(|| "缺少必填字段 `id`".to_string())?;
    if !is_valid_plugin_id(&id) {
        return Err(format!(
            "插件 ID `{id}` 非法（需 3-64 位小写字母/数字/`.`/`-`/`_`，不能以 `builtin.` 开头或包含 `..`）"
        ));
    }

    let name = name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少必填字段 `name`".to_string())?;
    if name.chars().count() > 64 {
        return Err("插件 `name` 长度不能超过 64 个字符".to_string());
    }

    let version = version
        .map(|s| s.trim().to_string())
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

    let has_features = !raw_commands.is_empty() || !raw_scopes.is_empty();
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
            if !has_features {
                return Err("插件包至少需要定义一个 `[command.<id>]` 或 `[scope.<id>]`".to_string());
            }
        }
        PluginKind::Hybrid => {
            if theme.is_none() || !has_features {
                return Err(
                    "`kind = hybrid` 插件包必须同时定义 `[theme]` 和至少一个 `[command.<id>]` / `[scope.<id>]`"
                        .to_string(),
                );
            }
        }
    }

    let mut seen_setting_keys = HashSet::new();
    let mut settings = Vec::with_capacity(raw_settings.len());
    for raw in raw_settings {
        if !seen_setting_keys.insert(raw.key.clone()) {
            return Err(format!("存在重复的配置键 `{}`", raw.key));
        }
        let label = raw
            .label
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| raw.key.clone());
        settings.push(PluginSettingSpec {
            key: raw.key,
            label,
            default_value: raw.default_value,
            secret: raw.secret,
        });
    }

    let mut seen_cmd_ids = HashSet::new();
    let mut commands = Vec::with_capacity(raw_commands.len());
    for raw in raw_commands {
        if !seen_cmd_ids.insert(raw.id.clone()) {
            return Err(format!("存在重复的命令 ID `{}`", raw.id));
        }
        let title = raw
            .title
            .map(|s| s.trim().to_string())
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

        let action = validate_action(&raw.id, "命令", &action_kind, action_value)?;

        commands.push(PluginCommandSpec {
            id: raw.id,
            title,
            subtitle: raw.subtitle,
            keywords: raw.keywords,
            prefix: raw.prefix,
            action,
        });
    }

    let mut seen_scope_ids = HashSet::new();
    let mut scopes = Vec::with_capacity(raw_scopes.len());
    for raw in &raw_scopes {
        if !seen_scope_ids.insert(raw.id.clone()) {
            return Err(format!("存在重复的作用域 ID `{}`", raw.id));
        }
    }
    for raw in raw_scopes {
        let label = raw
            .label
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("作用域 `{}` 缺少 `label`", raw.id))?;
        if label.chars().count() > 32 {
            return Err(format!("作用域 `{}` 的 `label` 不能超过 32 个字符", raw.id));
        }
        if let Some(ref parent) = raw.parent {
            if parent == &raw.id {
                return Err(format!("作用域 `{}` 的 `parent` 不能指向自身", raw.id));
            }
            if !seen_scope_ids.contains(parent) {
                return Err(format!(
                    "作用域 `{}` 引用了不存在的父作用域 `{parent}`",
                    raw.id
                ));
            }
        }
        let action = match (raw.action_kind, raw.action_value) {
            (None, None) => None,
            (Some(kind), Some(value)) => {
                if value.trim().is_empty() {
                    return Err(format!("作用域 `{}` 的 `value` 不能为空", raw.id));
                }
                Some(validate_action(&raw.id, "作用域", &kind, value)?)
            }
            _ => {
                return Err(format!(
                    "作用域 `{}` 的 `action` 和 `value` 必须同时提供",
                    raw.id
                ));
            }
        };
        scopes.push(PluginScopeSpec {
            id: raw.id,
            label,
            parent: raw.parent,
            keywords: raw.keywords,
            placeholder: raw.placeholder,
            pinned: raw.pinned,
            action,
        });
    }

    Ok(PluginPackage {
        id,
        name,
        version,
        author,
        description,
        icon,
        kind,
        runtime,
        theme,
        settings,
        commands,
        scopes,
    })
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

fn is_valid_icon_token(value: &str) -> bool {
    (1..=24).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn validate_action(
    item_id: &str,
    item_kind: &str,
    action_kind: &str,
    action_value: String,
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
        _ => unreachable!(),
    }
}

pub fn expand_plugin_template(
    template: &str,
    query: &str,
    settings: &HashMap<String, String>,
    url_encode_query: bool,
) -> String {
    let mut out = if url_encode_query {
        crate::quicklinks::expand_template(template, query)
    } else {
        template.replace("{query}", query)
    };
    if out.contains("{uuid}") {
        out = out.replace("{uuid}", &crate::transform_tools::generate_uuid_v4());
    }
    if out.contains("{date}") || out.contains("{time}") {
        let (date, time) = current_utc_date_time();
        out = out.replace("{date}", &date).replace("{time}", &time);
    }
    if out.contains("{setting.") {
        for (k, v) in settings {
            let token = format!("{{setting.{k}}}");
            if out.contains(&token) {
                out = out.replace(&token, v);
            }
        }
    }
    out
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

/// 插件包声明的设置默认值。
pub fn plugin_setting_defaults(package: &PluginPackage) -> HashMap<String, String> {
    package
        .settings
        .iter()
        .map(|spec| (spec.key.clone(), spec.default_value.clone()))
        .collect()
}

/// 已保存配置覆盖插件声明的默认值，缺失键回落到默认值。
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
    let path = dir.join(format!("{id}.conf"));
    let Ok(meta) = fs::metadata(&path) else {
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

pub fn save_plugin_setting(id: &str, key: &str, value: &str) -> Result<(), String> {
    if !is_valid_plugin_id(id) {
        return Err(format!("插件 ID `{id}` 非法"));
    }
    if !is_valid_setting_key(key) {
        return Err(format!("配置键 `{key}` 非法"));
    }
    if value.len() > 2048 {
        return Err("配置值超过 2048 字节".to_string());
    }
    let dir = plugin_data_dir().ok_or_else(|| "找不到 LOCALAPPDATA 目录".to_string())?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件配置目录失败: {e}"))?;
    let mut map = load_plugin_settings(id);
    map.insert(key.to_owned(), value.to_owned());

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
    let target = dir.join(format!("{id}.conf"));
    let tmp = dir.join(format!("{id}.conf.tmp"));
    fs::write(&tmp, out).map_err(|e| format!("写入插件配置失败: {e}"))?;
    if fs::rename(&tmp, &target).is_err() {
        let _ = fs::remove_file(&target);
        fs::rename(&tmp, &target).map_err(|e| format!("提交插件配置失败: {e}"))?;
    }
    Ok(())
}

pub fn validate_package_file(path: &Path) -> Result<(PluginPackage, String), String> {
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
    if meta.len() > MAX_PACKAGE_BYTES as u64 {
        return Err(format!(
            "插件包体积超过上限 ({} > {} 字节)",
            meta.len(),
            MAX_PACKAGE_BYTES
        ));
    }
    let content = fs::read_to_string(path).map_err(|e| format!("插件包必须为 UTF-8 文本: {e}"))?;
    let package = parse_package(&content)?;
    Ok((package, content))
}

fn load_disabled_set() -> HashSet<String> {
    let Some(dir) = installed_plugins_dir() else {
        return HashSet::new();
    };
    let path = dir.join(STATE_FILE_NAME);
    let Ok(meta) = fs::metadata(&path) else {
        return HashSet::new();
    };
    if meta.len() > MAX_STATE_BYTES as u64 {
        return HashSet::new();
    }
    let Ok(text) = fs::read_to_string(path) else {
        return HashSet::new();
    };
    let mut disabled = HashSet::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some((id, state)) = trimmed.split_once('=')
            && state.trim() == "disabled"
        {
            disabled.insert(id.trim().to_string());
        }
    }
    disabled
}

fn save_disabled_set(disabled: &HashSet<String>) -> Result<(), String> {
    let dir = installed_plugins_dir().ok_or_else(|| "找不到 LOCALAPPDATA 目录".to_string())?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件存储目录失败: {e}"))?;
    let mut ids: Vec<&String> = disabled.iter().collect();
    ids.sort();
    let mut out = String::new();
    for id in ids {
        out.push_str(id);
        out.push_str("=disabled\n");
    }
    let target = dir.join(STATE_FILE_NAME);
    let tmp = dir.join(format!("{STATE_FILE_NAME}.tmp"));
    fs::write(&tmp, out).map_err(|e| format!("写入插件状态失败: {e}"))?;
    if fs::rename(&tmp, &target).is_err() {
        let _ = fs::remove_file(&target);
        fs::rename(&tmp, &target).map_err(|e| format!("提交插件状态失败: {e}"))?;
    }
    Ok(())
}

pub fn load_installed() -> Vec<InstalledPlugin> {
    let Some(dir) = installed_plugins_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let disabled = load_disabled_set();
    let mut plugins = Vec::new();

    for entry in entries.flatten() {
        if plugins.len() >= MAX_INSTALLED_PLUGINS {
            break;
        }
        let path = entry.path();
        if !has_valid_extension(&path) {
            continue;
        }
        let Ok((pkg, _)) = validate_package_file(&path) else {
            continue;
        };
        let enabled = !disabled.contains(&pkg.id);
        plugins.push(InstalledPlugin {
            package: pkg,
            enabled,
        });
    }

    plugins.sort_by(|a, b| a.package.name.cmp(&b.package.name));
    plugins
}

pub fn install_package_file(path: &Path) -> Result<PluginPackage, String> {
    let (pkg, raw) = validate_package_file(path)?;
    let dir = installed_plugins_dir().ok_or_else(|| "找不到 LOCALAPPDATA 目录".to_string())?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件存储目录失败: {e}"))?;

    let target = dir.join(format!("{}.{PACKAGE_EXTENSION}", pkg.id));
    if !target.exists() {
        let count = fs::read_dir(&dir)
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

    let tmp = dir.join(format!("{}.{PACKAGE_EXTENSION}.tmp", pkg.id));
    fs::write(&tmp, raw.as_bytes()).map_err(|e| format!("写入插件包失败: {e}"))?;
    if target.exists() {
        let _ = fs::remove_file(&target);
    }
    fs::rename(&tmp, &target).map_err(|e| format!("保存插件包失败: {e}"))?;

    let mut disabled = load_disabled_set();
    if disabled.remove(&pkg.id) {
        let _ = save_disabled_set(&disabled);
    }

    Ok(pkg)
}

pub fn uninstall_package(id: &str) -> Result<(), String> {
    let path = package_file_path(id).ok_or_else(|| format!("插件 ID `{id}` 非法"))?;
    if !path.exists() {
        return Err(format!("未找到已安装的插件 `{id}`"));
    }
    fs::remove_file(&path).map_err(|e| format!("卸载插件失败: {e}"))?;
    let mut disabled = load_disabled_set();
    if disabled.remove(id) {
        let _ = save_disabled_set(&disabled);
    }
    if let Some(dir) = plugin_data_dir() {
        let _ = fs::remove_file(dir.join(format!("{id}.conf")));
    }
    Ok(())
}

pub fn set_plugin_enabled(id: &str, enabled: bool) -> Result<(), String> {
    let path = package_file_path(id).ok_or_else(|| format!("插件 ID `{id}` 非法"))?;
    if !path.exists() {
        return Err(format!("未找到已安装的插件 `{id}`"));
    }
    let mut disabled = load_disabled_set();
    if enabled {
        disabled.remove(id);
    } else {
        disabled.insert(id.to_string());
    }
    save_disabled_set(&disabled)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(err.contains(MAGIC_HEADER_V2));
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
    fn rejects_wasm_runtime_until_host_ready() {
        let pkg = "\
PIPIT-PLUGIN-V1
id = com.example.wasm
name = FutureWasm
version = 0.1.0
runtime = wasm
[command.a]
title = A
action = copy_text
value = hi
";
        let err = parse_package(pkg).unwrap_err();
        assert!(err.contains("wasm"));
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
}
