//! Line-oriented manifest parser for `PIPIT-PLUGIN-V1`..`V5` packages.
//!
//! `parse_package` is a small orchestrator: it validates the size and header,
//! drives a section state machine, and hands the collected raw sections to the
//! build/validate helpers below. Each section kind has its own field parser so
//! error messages and validation order stay local to the section they belong
//! to.

use std::collections::{HashMap, HashSet};

use super::{
    ContextActionPlatform, ContextActionTargetKind, MAGIC_HEADER_V1, MAGIC_HEADER_V2,
    MAGIC_HEADER_V3, MAGIC_HEADER_V4, MAGIC_HEADER_V5, MAX_COMMANDS_PER_PLUGIN,
    MAX_CONTEXT_ACTIONS_PER_PLUGIN, MAX_FILESYSTEM_READ_ROOTS, MAX_KEYWORDS_PER_COMMAND,
    MAX_NETWORK_DOMAINS, MAX_PACKAGE_BYTES, MAX_PAGE_ACTIONS, MAX_PAGE_BODY_BYTES, MAX_PAGE_ITEMS,
    MAX_PAGES_PER_PLUGIN, MAX_SCOPES_PER_PLUGIN, MAX_SECONDARY_ACTIONS_PER_COMMAND,
    MAX_SELECT_OPTIONS, MAX_SETTINGS_PER_PLUGIN, MAX_TRAY_ITEMS_PER_PLUGIN, PluginCommandSpec,
    PluginContextActionSpec, PluginKind, PluginPackage, PluginPageActionSpec, PluginPageItemSpec,
    PluginPageKind, PluginPageSpec, PluginPermissions, PluginRuntime, PluginScopeSpec,
    PluginSecondaryActionSpec, PluginSettingSpec, PluginSettingType, PluginSurface,
    PluginThemeSpec, PluginTraySpec, ThemeBase, host_parent_scope_id, is_valid_command_id,
    is_valid_context_action_id, is_valid_hex_color, is_valid_icon_token, is_valid_network_domain,
    is_valid_plugin_id, is_valid_program_name, is_valid_read_root, is_valid_setting_key,
    parse_action_kind, parse_bool_strict, parse_context_platforms, parse_context_priority,
    parse_context_targets, parse_permission_values, parse_suggest_label, parse_suggest_priority,
    unescape_value, validate_action, validate_setting_value,
};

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
    let header = first_non_empty_line(&mut lines)?;
    let manifest_version = parse_manifest_header(header)?;

    let mut state = ManifestState::new(manifest_version, header);
    parse_manifest_lines(&mut state, lines)?;
    state.flush_current();
    build_package(state)
}

fn first_non_empty_line<'a>(lines: &mut std::str::Lines<'a>) -> Result<&'a str, String> {
    lines
        .find(|line| !line.trim().is_empty())
        .map(str::trim)
        .ok_or_else(|| "插件包内容为空".to_string())
}

fn parse_manifest_header(header: &str) -> Result<u16, String> {
    if header == MAGIC_HEADER_V5 {
        Ok(5)
    } else if header == MAGIC_HEADER_V4 {
        Ok(4)
    } else if header == MAGIC_HEADER_V3 {
        Ok(3)
    } else if header == MAGIC_HEADER_V2 {
        Ok(2)
    } else if header == MAGIC_HEADER_V1 {
        Ok(1)
    } else {
        Err(format!(
            "插件包格式头无效，期望 `{MAGIC_HEADER_V5}`、`{MAGIC_HEADER_V4}`、`{MAGIC_HEADER_V3}`、`{MAGIC_HEADER_V2}` 或 `{MAGIC_HEADER_V1}`，实际 `{header}`"
        ))
    }
}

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
    inline: bool,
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
    fn new() -> Self {
        Self {
            commands: Vec::new(),
            command_actions: Vec::new(),
            settings: Vec::new(),
            scopes: Vec::new(),
            pages: Vec::new(),
            page_items: Vec::new(),
            page_actions: Vec::new(),
            tray_items: Vec::new(),
            context_actions: Vec::new(),
        }
    }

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

struct PluginFields {
    id: Option<String>,
    name: Option<String>,
    version: Option<String>,
    author: String,
    description: String,
    icon: Option<String>,
    host_api: Option<String>,
    explicit_kind: Option<PluginKind>,
    runtime: PluginRuntime,
    query_timeout_ms: u32,
    permissions: PluginPermissions,
}

impl PluginFields {
    fn new() -> Self {
        Self {
            id: None,
            name: None,
            version: None,
            author: String::new(),
            description: String::new(),
            icon: None,
            host_api: None,
            explicit_kind: None,
            runtime: PluginRuntime::Declarative,
            query_timeout_ms: 2000,
            permissions: PluginPermissions::default(),
        }
    }
}

struct ManifestState<'a> {
    manifest_version: u16,
    header: &'a str,
    plugin: PluginFields,
    theme: Option<RawTheme>,
    section: Section,
    collector: Collector,
}

impl<'a> ManifestState<'a> {
    fn new(manifest_version: u16, header: &'a str) -> Self {
        Self {
            manifest_version,
            header,
            plugin: PluginFields::new(),
            theme: None,
            section: Section::Plugin,
            collector: Collector::new(),
        }
    }

    /// Closes the active section into the collector and resets to `[plugin]`.
    fn flush_current(&mut self) {
        let previous = std::mem::replace(&mut self.section, Section::Plugin);
        self.collector.flush(previous);
    }

    /// Recognizes a section header line. Returns `Ok(true)` when the line was
    /// a section header (state updated), `Ok(false)` for a key/value line, and
    /// an error for an unsupported bracketed section.
    fn enter_section(&mut self, line: &str, line_no: usize) -> Result<bool, String> {
        if line == "[plugin]" {
            self.flush_current();
            return Ok(true);
        }
        if line == "[permissions]" {
            self.flush_current();
            self.section = Section::Permissions;
            return Ok(true);
        }
        if line == "[theme]" {
            self.flush_current();
            if self.theme.is_none() {
                self.theme = Some(RawTheme::default());
            }
            self.section = Section::Theme;
            return Ok(true);
        }
        if let Some(rest) = line
            .strip_prefix("[command.")
            .and_then(|s| s.strip_suffix(']'))
        {
            self.enter_command_section(rest, line, line_no)?;
            return Ok(true);
        }
        if let Some(rest) = line
            .strip_prefix("[page.")
            .and_then(|s| s.strip_suffix(']'))
        {
            self.enter_page_section(rest, line, line_no)?;
            return Ok(true);
        }
        if let Some(rest) = line
            .strip_prefix("[scope.")
            .and_then(|s| s.strip_suffix(']'))
        {
            self.enter_scope_section(rest, line_no)?;
            return Ok(true);
        }
        if let Some(rest) = line
            .strip_prefix("[setting.")
            .and_then(|s| s.strip_suffix(']'))
        {
            self.enter_setting_section(rest, line_no)?;
            return Ok(true);
        }
        if let Some(rest) = line
            .strip_prefix("[tray.")
            .and_then(|s| s.strip_suffix(']'))
        {
            self.enter_tray_section(rest, line_no)?;
            return Ok(true);
        }
        if let Some(rest) = line
            .strip_prefix("[context_action.")
            .and_then(|s| s.strip_suffix(']'))
        {
            self.enter_context_action_section(rest, line_no)?;
            return Ok(true);
        }
        if line.starts_with('[') && line.ends_with(']') {
            return Err(format!("第 {line_no} 行: 不支持的节 `{line}`"));
        }
        Ok(false)
    }

    fn enter_command_section(
        &mut self,
        rest: &str,
        line: &str,
        line_no: usize,
    ) -> Result<(), String> {
        self.flush_current();
        let inner = rest.trim();
        if let Some((cmd_id, act_id)) = inner.split_once(".action.") {
            let cmd_id = cmd_id.trim();
            let act_id = act_id.trim();
            if !is_valid_command_id(cmd_id) || !is_valid_command_id(act_id) {
                return Err(format!("第 {line_no} 行: 辅助动作节 `{line}` 非法"));
            }
            self.section = Section::CommandAction(RawCommandAction {
                cmd_id: cmd_id.to_owned(),
                action_id: act_id.to_owned(),
                label: None,
                action_kind: None,
                action_value: None,
            });
            return Ok(());
        }
        if !is_valid_command_id(inner) {
            return Err(format!("第 {line_no} 行: 命令 ID `{inner}` 非法"));
        }
        if self.collector.commands.len() >= MAX_COMMANDS_PER_PLUGIN {
            return Err(format!("插件命令数量超过上限 ({MAX_COMMANDS_PER_PLUGIN})"));
        }
        self.section = Section::Command(RawCommand {
            id: inner.to_owned(),
            title: None,
            subtitle: String::new(),
            keywords: Vec::new(),
            prefix: None,
            surfaces: Vec::new(),
            action_kind: None,
            action_value: None,
        });
        Ok(())
    }

    fn enter_page_section(&mut self, rest: &str, line: &str, line_no: usize) -> Result<(), String> {
        self.flush_current();
        let inner = rest.trim();
        if let Some((page_id, item_id)) = inner.split_once(".item.") {
            let page_id = page_id.trim();
            let item_id = item_id.trim();
            if !is_valid_command_id(page_id) || !is_valid_command_id(item_id) {
                return Err(format!("第 {line_no} 行: 页面条目节 `{line}` 非法"));
            }
            self.section = Section::PageItem(RawPageItem {
                page_id: page_id.to_owned(),
                item_id: item_id.to_owned(),
                title: None,
                subtitle: String::new(),
                icon: None,
                action_kind: None,
                action_value: None,
            });
            return Ok(());
        }
        if let Some((page_id, act_id)) = inner.split_once(".action.") {
            let page_id = page_id.trim();
            let act_id = act_id.trim();
            if !is_valid_command_id(page_id) || !is_valid_command_id(act_id) {
                return Err(format!("第 {line_no} 行: 页面动作节 `{line}` 非法"));
            }
            self.section = Section::PageAction(RawPageAction {
                page_id: page_id.to_owned(),
                action_id: act_id.to_owned(),
                label: None,
                primary: false,
                danger: false,
                action_kind: None,
                action_value: None,
            });
            return Ok(());
        }
        if !is_valid_command_id(inner) {
            return Err(format!("第 {line_no} 行: 页面 ID `{inner}` 非法"));
        }
        if self.collector.pages.len() >= MAX_PAGES_PER_PLUGIN {
            return Err(format!("插件页面数量超过上限 ({MAX_PAGES_PER_PLUGIN})"));
        }
        self.section = Section::Page(RawPage {
            id: inner.to_owned(),
            kind: None,
            title: None,
            subtitle: String::new(),
            placeholder: String::new(),
            body: String::new(),
        });
        Ok(())
    }

    fn enter_scope_section(&mut self, rest: &str, line_no: usize) -> Result<(), String> {
        self.flush_current();
        let scope_id = rest.trim();
        if !is_valid_command_id(scope_id) {
            return Err(format!("第 {line_no} 行: 作用域 ID `{scope_id}` 非法"));
        }
        if self.collector.scopes.len() >= MAX_SCOPES_PER_PLUGIN {
            return Err(format!("插件作用域数量超过上限 ({MAX_SCOPES_PER_PLUGIN})"));
        }
        self.section = Section::Scope(RawScope {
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
            inline: false,
        });
        Ok(())
    }

    fn enter_setting_section(&mut self, rest: &str, line_no: usize) -> Result<(), String> {
        self.flush_current();
        let key = rest.trim();
        if !is_valid_setting_key(key) {
            return Err(format!("第 {line_no} 行: 配置键 `{key}` 非法"));
        }
        if self.collector.settings.len() >= MAX_SETTINGS_PER_PLUGIN {
            return Err(format!(
                "插件配置项数量超过上限 ({MAX_SETTINGS_PER_PLUGIN})"
            ));
        }
        self.section = Section::Setting(RawSetting {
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
        Ok(())
    }

    fn enter_tray_section(&mut self, rest: &str, line_no: usize) -> Result<(), String> {
        self.flush_current();
        let tray_id = rest.trim();
        if !is_valid_command_id(tray_id) {
            return Err(format!("第 {line_no} 行: 托盘项 ID `{tray_id}` 非法"));
        }
        if self.collector.tray_items.len() >= MAX_TRAY_ITEMS_PER_PLUGIN {
            return Err(format!(
                "插件托盘快捷项数量超过上限 ({MAX_TRAY_ITEMS_PER_PLUGIN})"
            ));
        }
        self.section = Section::Tray(RawTrayItem {
            id: tray_id.to_owned(),
            title: None,
            action_kind: None,
            action_value: None,
            default_enabled: true,
            icon: None,
        });
        Ok(())
    }

    fn enter_context_action_section(&mut self, rest: &str, line_no: usize) -> Result<(), String> {
        self.flush_current();
        if self.manifest_version < 4 {
            return Err(format!(
                "第 {line_no} 行: `context_action` 节 `[context_action.{rest}]` 需要 `{MAGIC_HEADER_V4}` 清单头（实际 `{}`）",
                self.header
            ));
        }
        let action_id = rest.trim();
        if !is_valid_context_action_id(action_id) {
            return Err(format!(
                "第 {line_no} 行: `context_action` ID `{action_id}` 非法（需为 1-48 位小写字母/数字/`.`/`-`/`_`）"
            ));
        }
        if self
            .collector
            .context_actions
            .iter()
            .any(|existing| existing.id == action_id)
        {
            return Err(format!(
                "第 {line_no} 行: 重复的 `context_action` ID `{action_id}`"
            ));
        }
        if self.collector.context_actions.len() >= MAX_CONTEXT_ACTIONS_PER_PLUGIN {
            return Err(format!(
                "第 {line_no} 行: `context_action` 数量超过上限 ({MAX_CONTEXT_ACTIONS_PER_PLUGIN})"
            ));
        }
        self.section = Section::ContextAction(RawContextAction {
            line_no,
            id: action_id.to_owned(),
            label: None,
            command: None,
            targets: None,
            platforms: None,
            priority: None,
        });
        Ok(())
    }

    fn apply_field(&mut self, line_no: usize, key: &str, val: &str) -> Result<(), String> {
        match &mut self.section {
            Section::Plugin => {
                apply_plugin_field(&mut self.plugin, line_no, key, val, self.manifest_version)
            }
            Section::Permissions => {
                apply_permission_field(&mut self.plugin.permissions, line_no, key, val)
            }
            Section::Theme => {
                let theme = self.theme.as_mut().expect("theme section initialized");
                apply_theme_field(theme, line_no, key, val)
            }
            Section::Command(cmd) => {
                apply_command_field(cmd, line_no, key, val, self.manifest_version)
            }
            Section::CommandAction(act) => apply_command_action_field(act, line_no, key, val),
            Section::Setting(setting) => {
                apply_setting_field(setting, line_no, key, val, self.manifest_version)
            }
            Section::Scope(scope) => {
                apply_scope_field(scope, line_no, key, val, self.manifest_version)
            }
            Section::Page(page) => apply_page_field(page, line_no, key, val),
            Section::PageItem(item) => apply_page_item_field(item, line_no, key, val),
            Section::PageAction(action) => apply_page_action_field(action, line_no, key, val),
            Section::Tray(tray) => apply_tray_field(tray, line_no, key, val),
            Section::ContextAction(action) => apply_context_action_field(action, line_no, key, val),
        }
    }
}

fn parse_manifest_lines<'a>(
    state: &mut ManifestState<'a>,
    lines: std::str::Lines<'a>,
) -> Result<(), String> {
    for (idx, raw_line) in lines.enumerate() {
        let line_no = idx + 2;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if state.enter_section(line, line_no)? {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            return Err(format!("第 {line_no} 行: 缺少 `=` 分隔符"));
        };
        state.apply_field(line_no, key.trim(), val.trim())?;
    }
    Ok(())
}

fn apply_plugin_field(
    plugin: &mut PluginFields,
    line_no: usize,
    key: &str,
    val: &str,
    manifest_version: u16,
) -> Result<(), String> {
    match key {
        "id" => plugin.id = Some(val.to_owned()),
        "name" => plugin.name = Some(unescape_value(val)),
        "version" => plugin.version = Some(val.to_owned()),
        "author" => plugin.author = unescape_value(val),
        "description" => plugin.description = unescape_value(val),
        "host_api" => {
            if val.len() > 24
                || !val
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'^' | b'~' | b'-'))
            {
                return Err(format!("第 {line_no} 行: `host_api` 版本 `{val}` 非法"));
            }
            plugin.host_api = Some(val.to_owned());
        }
        "icon" => {
            if !is_valid_icon_token(val) {
                return Err(format!(
                    "第 {line_no} 行: `icon` 仅允许 1-24 位小写字母、数字或连字符"
                ));
            }
            plugin.icon = Some(val.to_ascii_lowercase());
        }
        "kind" => match val.to_ascii_lowercase().as_str() {
            "command" => plugin.explicit_kind = Some(PluginKind::Command),
            "theme" => plugin.explicit_kind = Some(PluginKind::Theme),
            "hybrid" => plugin.explicit_kind = Some(PluginKind::Hybrid),
            other => {
                return Err(format!(
                    "第 {line_no} 行: 不支持的 kind `{other}`（仅允许 command / theme / hybrid）"
                ));
            }
        },
        "runtime" => match val.to_ascii_lowercase().as_str() {
            "declarative" => plugin.runtime = PluginRuntime::Declarative,
            "wasm" => plugin.runtime = PluginRuntime::Wasm,
            "native" => plugin.runtime = PluginRuntime::Native,
            other => {
                return Err(format!(
                    "第 {line_no} 行: 不支持的 runtime `{other}`（仅支持 declarative / wasm）"
                ));
            }
        },
        "query_timeout_ms" if manifest_version >= 5 => {
            let invalid = || format!("第 {line_no} 行: `query_timeout_ms` 需为 1000-8000 的整数");
            if val.is_empty() || !val.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(invalid());
            }
            let parsed = val.parse::<u32>().map_err(|_| invalid())?;
            if !(1000..=8000).contains(&parsed) {
                return Err(invalid());
            }
            plugin.query_timeout_ms = parsed;
        }
        "query_timeout_ms" => {
            return Err(format!(
                "第 {line_no} 行: `query_timeout_ms` 需要 `{MAGIC_HEADER_V5}` 清单头"
            ));
        }
        other => {
            return Err(format!("第 {line_no} 行: 未知插件字段 `{other}`"));
        }
    }
    Ok(())
}

fn apply_permission_field(
    permissions: &mut PluginPermissions,
    line_no: usize,
    key: &str,
    val: &str,
) -> Result<(), String> {
    match key {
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
            if list.len() > 32 || list.iter().any(|program| !is_valid_program_name(program)) {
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
            permissions.process_control =
                parse_permission_values(line_no, "process_control", val, &["list", "terminate"])?;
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
            permissions.clipboard_write = parse_bool_strict(val)
                .ok_or_else(|| format!("第 {line_no} 行: `clipboard_write` 需为 true 或 false"))?;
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
    }
    Ok(())
}

fn apply_theme_field(
    theme: &mut RawTheme,
    line_no: usize,
    key: &str,
    val: &str,
) -> Result<(), String> {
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
            let r = val
                .parse::<u8>()
                .map_err(|_| format!("第 {line_no} 行: `row_radius` 需为 4-14 的整数"))?;
            theme.row_radius = Some(r.clamp(4, 14));
        }
        "accent" => theme.accent = Some(parse_hex("accent", val)?),
        "panel_bg" => theme.panel_bg = Some(parse_hex("panel_bg", val)?),
        "panel_bg_bottom" => theme.panel_bg_bottom = Some(parse_hex("panel_bg_bottom", val)?),
        "sidebar_bg" => theme.sidebar_bg = Some(parse_hex("sidebar_bg", val)?),
        "card_bg" => theme.card_bg = Some(parse_hex("card_bg", val)?),
        "text_primary" => theme.text_primary = Some(parse_hex("text_primary", val)?),
        "text_secondary" => theme.text_secondary = Some(parse_hex("text_secondary", val)?),
        "border_color" => theme.border_color = Some(parse_hex("border_color", val)?),
        "glass_tint" => theme.glass_tint = Some(parse_hex("glass_tint", val)?),
        "liquid_glass" => {
            theme.liquid_glass =
                Some(parse_bool_strict(val).ok_or_else(|| {
                    format!("第 {line_no} 行: `liquid_glass` 需为 true 或 false")
                })?);
        }
        "panel_radius" => {
            let r = val
                .parse::<u8>()
                .map_err(|_| format!("第 {line_no} 行: `panel_radius` 需为 10-24 的整数"))?;
            theme.panel_radius = Some(r.clamp(10, 24));
        }
        other => {
            return Err(format!("第 {line_no} 行: 未知主题字段 `{other}`"));
        }
    }
    Ok(())
}

fn apply_command_field(
    cmd: &mut RawCommand,
    line_no: usize,
    key: &str,
    val: &str,
    manifest_version: u16,
) -> Result<(), String> {
    match key {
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
    }
    Ok(())
}

fn apply_command_action_field(
    act: &mut RawCommandAction,
    line_no: usize,
    key: &str,
    val: &str,
) -> Result<(), String> {
    match key {
        "label" => act.label = Some(unescape_value(val)),
        "action" => act.action_kind = Some(parse_action_kind(line_no, val)?),
        "value" => act.action_value = Some(unescape_value(val)),
        other => {
            return Err(format!("第 {line_no} 行: 未知辅助动作字段 `{other}`"));
        }
    }
    Ok(())
}

fn apply_setting_field(
    s: &mut RawSetting,
    line_no: usize,
    key: &str,
    val: &str,
    manifest_version: u16,
) -> Result<(), String> {
    match key {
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
    }
    Ok(())
}

fn apply_scope_field(
    sc: &mut RawScope,
    line_no: usize,
    key: &str,
    val: &str,
    manifest_version: u16,
) -> Result<(), String> {
    match key {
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
        "inline" if manifest_version >= 5 => {
            sc.inline = parse_bool_strict(val)
                .ok_or_else(|| format!("第 {line_no} 行: `inline` 需为 true 或 false"))?;
        }
        "inline" => {
            return Err(format!(
                "第 {line_no} 行: `inline` 需要 `{MAGIC_HEADER_V5}` 清单头"
            ));
        }
        other => {
            return Err(format!("第 {line_no} 行: 未知作用域字段 `{other}`"));
        }
    }
    Ok(())
}

fn apply_page_field(p: &mut RawPage, line_no: usize, key: &str, val: &str) -> Result<(), String> {
    match key {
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
    }
    Ok(())
}

fn apply_page_item_field(
    item: &mut RawPageItem,
    line_no: usize,
    key: &str,
    val: &str,
) -> Result<(), String> {
    match key {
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
    }
    Ok(())
}

fn apply_page_action_field(
    act: &mut RawPageAction,
    line_no: usize,
    key: &str,
    val: &str,
) -> Result<(), String> {
    match key {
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
    }
    Ok(())
}

fn apply_tray_field(
    t: &mut RawTrayItem,
    line_no: usize,
    key: &str,
    val: &str,
) -> Result<(), String> {
    match key {
        "title" => t.title = Some(unescape_value(val)),
        "action" => t.action_kind = Some(parse_action_kind(line_no, val)?),
        "value" => t.action_value = Some(unescape_value(val)),
        "default_enabled" => {
            t.default_enabled = parse_bool_strict(val)
                .ok_or_else(|| format!("第 {line_no} 行: `default_enabled` 需为 true 或 false"))?;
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
    }
    Ok(())
}

fn apply_context_action_field(
    act: &mut RawContextAction,
    line_no: usize,
    key: &str,
    val: &str,
) -> Result<(), String> {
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
    Ok(())
}

// ---------------------------------------------------------------------------
// Build and validation pass: turns collected raw sections into the finalized
// `PluginPackage`, preserving the original validation order.
// ---------------------------------------------------------------------------

fn build_package(state: ManifestState<'_>) -> Result<PluginPackage, String> {
    let ManifestState {
        manifest_version,
        plugin,
        theme: raw_theme,
        collector: col,
        ..
    } = state;
    let PluginFields {
        id,
        name,
        version,
        author,
        description,
        icon,
        host_api,
        explicit_kind,
        runtime,
        query_timeout_ms,
        permissions,
    } = plugin;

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

    let theme = raw_theme.map(build_theme);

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

    validate_kind(kind, theme.is_some(), has_features, runtime)?;

    let settings = build_settings(col.settings)?;

    // Collect valid page IDs before validating actions that target `open_page`.
    let mut seen_page_ids = HashSet::new();
    for p in &col.pages {
        if !seen_page_ids.insert(p.id.clone()) {
            return Err(format!("存在重复的页面 ID `{}`", p.id));
        }
    }

    let secondary_by_cmd =
        build_command_actions(col.command_actions, &seen_page_ids, runtime, &permissions)?;
    let commands = build_commands(
        col.commands,
        secondary_by_cmd,
        &seen_page_ids,
        runtime,
        &permissions,
    )?;

    validate_scope_parents(&col.scopes)?;
    let scopes = build_scopes(col.scopes, &seen_page_ids, runtime, &permissions)?;

    let pages = build_pages(
        col.pages,
        col.page_items,
        col.page_actions,
        &seen_page_ids,
        runtime,
        &permissions,
    )?;

    let tray_items = build_tray_items(col.tray_items, &seen_page_ids, runtime, &permissions)?;

    let context_actions = build_context_actions(col.context_actions, runtime)?;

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

fn build_theme(t: RawTheme) -> PluginThemeSpec {
    PluginThemeSpec {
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
    }
}

fn validate_kind(
    kind: PluginKind,
    has_theme: bool,
    has_features: bool,
    runtime: PluginRuntime,
) -> Result<(), String> {
    match kind {
        PluginKind::Theme => {
            if !has_theme {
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
            if !has_theme || !has_features {
                return Err(
                    "`kind = hybrid` 插件包必须同时定义 `[theme]` 和至少一个功能节".to_string(),
                );
            }
        }
    }
    Ok(())
}

fn build_settings(raw_settings: Vec<RawSetting>) -> Result<Vec<PluginSettingSpec>, String> {
    let mut seen_setting_keys = HashSet::new();
    let mut settings = Vec::with_capacity(raw_settings.len());
    for raw in raw_settings {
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
    Ok(settings)
}

fn build_command_actions(
    raw_actions: Vec<RawCommandAction>,
    seen_page_ids: &HashSet<String>,
    runtime: PluginRuntime,
    permissions: &PluginPermissions,
) -> Result<HashMap<String, Vec<PluginSecondaryActionSpec>>, String> {
    let mut secondary_by_cmd: HashMap<String, Vec<PluginSecondaryActionSpec>> = HashMap::new();
    for raw_act in raw_actions {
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
            seen_page_ids,
            runtime,
            permissions,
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
    Ok(secondary_by_cmd)
}

fn build_commands(
    raw_commands: Vec<RawCommand>,
    mut secondary_by_cmd: HashMap<String, Vec<PluginSecondaryActionSpec>>,
    seen_page_ids: &HashSet<String>,
    runtime: PluginRuntime,
    permissions: &PluginPermissions,
) -> Result<Vec<PluginCommandSpec>, String> {
    let mut seen_cmd_ids = HashSet::new();
    let mut commands = Vec::with_capacity(raw_commands.len());
    for raw in raw_commands {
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
            seen_page_ids,
            runtime,
            permissions,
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
    Ok(commands)
}

fn validate_scope_parents(raw_scopes: &[RawScope]) -> Result<(), String> {
    let mut parent_by_scope: HashMap<String, Option<String>> = HashMap::new();
    for raw in raw_scopes {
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
    Ok(())
}

fn build_scopes(
    raw_scopes: Vec<RawScope>,
    seen_page_ids: &HashSet<String>,
    runtime: PluginRuntime,
    permissions: &PluginPermissions,
) -> Result<Vec<PluginScopeSpec>, String> {
    let mut scopes = Vec::with_capacity(raw_scopes.len());
    for raw in raw_scopes {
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
                    seen_page_ids,
                    runtime,
                    permissions,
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
            inline: raw.inline,
        });
    }
    Ok(scopes)
}

fn build_pages(
    raw_pages: Vec<RawPage>,
    raw_items: Vec<RawPageItem>,
    raw_actions: Vec<RawPageAction>,
    seen_page_ids: &HashSet<String>,
    runtime: PluginRuntime,
    permissions: &PluginPermissions,
) -> Result<Vec<PluginPageSpec>, String> {
    let mut items_by_page: HashMap<String, Vec<PluginPageItemSpec>> = HashMap::new();
    for raw_item in raw_items {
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
            seen_page_ids,
            runtime,
            permissions,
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
    for raw_act in raw_actions {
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
            seen_page_ids,
            runtime,
            permissions,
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

    let mut pages = Vec::with_capacity(raw_pages.len());
    for raw_p in raw_pages {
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
    Ok(pages)
}

fn build_tray_items(
    raw_items: Vec<RawTrayItem>,
    seen_page_ids: &HashSet<String>,
    runtime: PluginRuntime,
    permissions: &PluginPermissions,
) -> Result<Vec<PluginTraySpec>, String> {
    let mut seen_tray_ids = HashSet::new();
    let mut tray_items = Vec::with_capacity(raw_items.len());
    for raw_t in raw_items {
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
            seen_page_ids,
            runtime,
            permissions,
        )?;
        tray_items.push(PluginTraySpec {
            id: raw_t.id,
            title,
            action,
            default_enabled: raw_t.default_enabled,
            icon: raw_t.icon,
        });
    }
    Ok(tray_items)
}

fn build_context_actions(
    raw_actions: Vec<RawContextAction>,
    runtime: PluginRuntime,
) -> Result<Vec<PluginContextActionSpec>, String> {
    let mut context_actions = Vec::with_capacity(raw_actions.len());
    for raw in raw_actions {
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
    Ok(context_actions)
}
