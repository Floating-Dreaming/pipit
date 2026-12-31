use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
};

use pipit_protocol::hotkey::{HotkeyPlatform, HotkeySpec};

use crate::plugins::BuiltinPluginId;
use crate::theme::ColorMode;

pub fn current_hotkey_platform() -> HotkeyPlatform {
    HotkeyPlatform::current().unwrap_or(HotkeyPlatform::Windows)
}

const MAX_SETTINGS_BYTES: usize = 64 * 1024;
/// Current on-disk settings schema version, written as `schema_version=N`.
/// Files without the key are the legacy (version 0) `key=value` format.
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;
pub const MIN_SUGGESTION_LIMIT: usize = 3;
pub const MAX_SUGGESTION_LIMIT: usize = 20;
pub const MIN_RESULT_LIMIT: usize = 10;
pub const MAX_RESULT_LIMIT: usize = 50;
pub const MIN_SECTION_LIMIT: usize = 3;
pub const MAX_SECTION_LIMIT: usize = 10;
/// K2‴：tab 条显示门槛——总命中数低于该值不显示 tab 条（可配置，默认 10）。
pub const DEFAULT_SCOPE_TABS_MIN_RESULTS: usize = 10;
pub const MIN_SCOPE_TABS_MIN_RESULTS: usize = 1;
pub const MAX_SCOPE_TABS_MIN_RESULTS: usize = 100;
pub const MAX_PINNED_SCOPE_OVERRIDES: usize = 64;
pub const MAX_SCOPE_ORDER: usize = 64;
pub const MAX_SCOPE_HOTKEYS: usize = 16;
pub const MAX_SCOPE_KEYWORD_OVERRIDES: usize = 32;
pub const MAX_TRAY_ITEM_OVERRIDES: usize = 64;
pub const MAX_DEFAULT_SEARCH_OVERRIDES: usize = 32;

pub const DEFAULT_SEARCH_SOURCE_APPS: &str = "apps";
pub const DEFAULT_SEARCH_SOURCE_DEVELOPER_TOOLS: &str = "developer_tools";
pub const DEFAULT_SEARCH_SOURCE_SYSTEM_SETTINGS: &str = "system_settings";
pub const DEFAULT_SEARCH_SOURCE_WEB: &str = "web";
pub const DEFAULT_SEARCH_SOURCE_FILES: &str = "files";
pub const DEFAULT_SEARCH_SOURCE_CONTENT: &str = "content";
pub const DEFAULT_SEARCH_SOURCE_WINDOWS: &str = "windows";
pub const DEFAULT_SEARCH_SOURCE_PROCESSES: &str = "processes";
pub const DEFAULT_SEARCH_SOURCE_AGENT_SESSIONS: &str = "agent_sessions";
pub const DEFAULT_SEARCH_SOURCE_IDE_PROJECTS: &str = "ide_projects";
pub const DEFAULT_SEARCH_SOURCE_BROWSER_HISTORY: &str = "browser_history";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefaultSearchSourceSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub default_enabled: bool,
}

/// Sources that can be included in the global "全部" search. Deep sources
/// (files, content, windows, processes, plugin scans) default to tab-only so
/// ordinary keystrokes never enumerate them.
pub const DEFAULT_SEARCH_SOURCES: &[DefaultSearchSourceSpec] = &[
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_APPS,
        label: "应用",
        description: "开始菜单、桌面快捷方式与 Store / UWP 应用",
        default_enabled: true,
    },
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_DEVELOPER_TOOLS,
        label: "开发者工具",
        description: "计算、换算、编解码、生成、JSON / Diff",
        default_enabled: true,
    },
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_SYSTEM_SETTINGS,
        label: "系统设置",
        description: "Windows / macOS 系统设置页面",
        default_enabled: true,
    },
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_WEB,
        label: "网页与快捷链接",
        description: "快捷链接与网页搜索入口",
        default_enabled: true,
    },
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_FILES,
        label: "文件与文件夹",
        description: "常用目录与自定义目录的文件 / 文件夹名称",
        default_enabled: false,
    },
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_CONTENT,
        label: "文件内容",
        description: "在文本与代码中检索（也可用 in: / find: 显式触发）",
        default_enabled: false,
    },
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_WINDOWS,
        label: "运行中窗口",
        description: "已打开窗口列表（进入系统工具时按需枚举）",
        default_enabled: false,
    },
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_PROCESSES,
        label: "运行中进程",
        description: "进程名与 PID（进入系统工具时按需枚举）",
        default_enabled: false,
    },
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_AGENT_SESSIONS,
        label: "Agent 会话",
        description: "Codex、Claude Code、OpenCode 本地会话",
        default_enabled: false,
    },
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_IDE_PROJECTS,
        label: "IDE 项目",
        description: "VS Code、JetBrains、Zed、Sublime 最近项目",
        default_enabled: false,
    },
    DefaultSearchSourceSpec {
        key: DEFAULT_SEARCH_SOURCE_BROWSER_HISTORY,
        label: "浏览器历史",
        description: "Chrome、Edge、Firefox 等浏览器历史",
        default_enabled: false,
    },
];

pub fn default_search_source_spec(key: &str) -> Option<&'static DefaultSearchSourceSpec> {
    DEFAULT_SEARCH_SOURCES.iter().find(|spec| spec.key == key)
}

pub fn default_search_source_for_plugin_scope(
    plugin_id: &str,
    raw_scope_id: &str,
) -> Option<&'static str> {
    match (plugin_id, raw_scope_id) {
        ("com.pipit.developer-tools", _) => Some(DEFAULT_SEARCH_SOURCE_DEVELOPER_TOOLS),
        ("com.pipit.system-tools", "settings") => Some(DEFAULT_SEARCH_SOURCE_SYSTEM_SETTINGS),
        ("com.pipit.agent-sessions", "agent-sessions") => {
            Some(DEFAULT_SEARCH_SOURCE_AGENT_SESSIONS)
        }
        ("com.pipit.ide-projects", "ide-projects") => Some(DEFAULT_SEARCH_SOURCE_IDE_PROJECTS),
        ("com.pipit.web-search", "history") => Some(DEFAULT_SEARCH_SOURCE_BROWSER_HISTORY),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MatchPriorityRule {
    Exact,
    KeywordExact,
    PinyinFull,
    PinyinInitials,
    Prefix,
    WordInitials,
    Substring,
    Keyword,
    Context,
}

pub const MATCH_PRIORITY_RULES: [MatchPriorityRule; 9] = [
    MatchPriorityRule::Exact,
    MatchPriorityRule::KeywordExact,
    MatchPriorityRule::PinyinFull,
    MatchPriorityRule::PinyinInitials,
    MatchPriorityRule::Prefix,
    MatchPriorityRule::WordInitials,
    MatchPriorityRule::Substring,
    MatchPriorityRule::Keyword,
    MatchPriorityRule::Context,
];

impl MatchPriorityRule {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::KeywordExact => "keyword_exact",
            Self::PinyinFull => "pinyin_full",
            Self::PinyinInitials => "pinyin_initials",
            Self::Prefix => "prefix",
            Self::WordInitials => "word_initials",
            Self::Substring => "substring",
            Self::Keyword => "keyword",
            Self::Context => "context",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if value.eq_ignore_ascii_case("exact_keyword") {
            return Some(Self::KeywordExact);
        }
        MATCH_PRIORITY_RULES
            .into_iter()
            .find(|rule| rule.as_str().eq_ignore_ascii_case(value))
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Exact => "完全匹配",
            Self::KeywordExact => "精确关键词",
            Self::PinyinFull => "完整拼音",
            Self::PinyinInitials => "拼音首字母",
            Self::Prefix => "名称前缀",
            Self::WordInitials => "分词首字母",
            Self::Substring => "名称包含",
            Self::Keyword => "关键词",
            Self::Context => "分类与说明",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Exact => "名称与查询完全一致",
            Self::KeywordExact => "别名、扩展名与查询完全一致",
            Self::PinyinFull => "中文名称按完整拼音匹配，如 weixin",
            Self::PinyinInitials => "中文名称按拼音首字母匹配，如 wx",
            Self::Prefix => "名称从查询开头开始，名称越短越靠前",
            Self::WordInitials => "英文多词首字母，如 Clash Verge → cv",
            Self::Substring => "名称任意位置包含查询片段",
            Self::Keyword => "别名、扩展名和命令关键词",
            Self::Context => "副标题和结果分类等辅助信息",
        }
    }
}

pub fn default_match_priority() -> Vec<MatchPriorityRule> {
    MATCH_PRIORITY_RULES.to_vec()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayMode {
    Expanded,
    Compact,
}

impl DisplayMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Expanded => "expanded",
            Self::Compact => "compact",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "expanded" | "list" | "full" => Some(Self::Expanded),
            "compact" | "bar" | "single" => Some(Self::Compact),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchBehavior {
    FocusExisting,
    OpenNew,
}

impl LaunchBehavior {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FocusExisting => "focus",
            Self::OpenNew => "new",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "focus" | "existing" | "window" => Some(Self::FocusExisting),
            "new" | "relaunch" | "open" => Some(Self::OpenNew),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuggestionSettings {
    pub installed_apps: bool,
    pub builtin_tools: bool,
    pub system_commands: bool,
    pub folders: bool,
    pub pipit_commands: bool,
    pub recent_files: bool,
    pub clipboard: bool,
    pub limit: usize,
}

impl Default for SuggestionSettings {
    fn default() -> Self {
        Self {
            installed_apps: true,
            builtin_tools: true,
            system_commands: true,
            folders: true,
            pipit_commands: true,
            recent_files: false,
            clipboard: false,
            limit: 10,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResultSettings {
    pub limit: usize,
    pub section_limit: usize,
}

impl Default for SearchResultSettings {
    fn default() -> Self {
        Self {
            limit: 50,
            section_limit: 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginSettings {
    pub apps: bool,
    pub files: bool,
    pub calculator: bool,
    pub units: bool,
    pub transforms: bool,
    pub web_search: bool,
    pub clipboard: bool,
    pub clipboard_persist: bool,
    pub clipboard_page: bool,
    pub windows: bool,
    pub processes: bool,
    pub system: bool,
    pub system_settings: bool,
}

impl Default for PluginSettings {
    fn default() -> Self {
        Self {
            apps: true,
            files: true,
            calculator: true,
            units: true,
            transforms: true,
            web_search: true,
            clipboard: false,
            clipboard_persist: false,
            clipboard_page: true,
            windows: true,
            processes: true,
            system: true,
            system_settings: true,
        }
    }
}

impl PluginSettings {
    pub fn is_enabled(&self, id: BuiltinPluginId) -> bool {
        match id {
            BuiltinPluginId::Apps => self.apps,
            BuiltinPluginId::Files => self.files,
            BuiltinPluginId::Calculator => self.calculator,
            BuiltinPluginId::Units => self.units,
            BuiltinPluginId::Transforms => self.transforms,
            BuiltinPluginId::WebSearch => self.web_search,
            BuiltinPluginId::Clipboard => self.clipboard,
            BuiltinPluginId::Windows => self.windows,
            BuiltinPluginId::Processes => self.processes,
            BuiltinPluginId::System => self.system,
            BuiltinPluginId::SystemSettingsWindows | BuiltinPluginId::SystemSettingsMacos => {
                self.system_settings
            }
        }
    }

    pub fn set_enabled(&mut self, id: BuiltinPluginId, enabled: bool) {
        match id {
            BuiltinPluginId::Apps => self.apps = enabled,
            BuiltinPluginId::Files => self.files = enabled,
            BuiltinPluginId::Calculator => self.calculator = enabled,
            BuiltinPluginId::Units => self.units = enabled,
            BuiltinPluginId::Transforms => self.transforms = enabled,
            BuiltinPluginId::WebSearch => self.web_search = enabled,
            BuiltinPluginId::Clipboard => self.clipboard = enabled,
            BuiltinPluginId::Windows => self.windows = enabled,
            BuiltinPluginId::Processes => self.processes = enabled,
            BuiltinPluginId::System => self.system = enabled,
            BuiltinPluginId::SystemSettingsWindows | BuiltinPluginId::SystemSettingsMacos => {
                self.system_settings = enabled;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebSearchSettings {
    pub show_in_results: bool,
    pub edge_bing: bool,
    pub google: bool,
    pub baidu: bool,
    pub github: bool,
    pub wiki: bool,
}

impl Default for WebSearchSettings {
    fn default() -> Self {
        Self {
            show_in_results: true,
            edge_bing: true,
            google: true,
            baidu: false,
            github: false,
            wiki: false,
        }
    }
}

fn legacy_system_settings_plugin_id() -> Option<&'static str> {
    #[cfg(target_os = "windows")]
    {
        Some("builtin.system_settings.windows")
    }
    #[cfg(target_os = "macos")]
    {
        Some("builtin.system_settings.macos")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSettings {
    schema_version: u32,
    pub hotkey: HotkeySpec,
    pub display_mode: DisplayMode,
    pub color_mode: ColorMode,
    pub liquid_glass: bool,
    pub frosted: bool,
    pub shadow: bool,
    pub active_theme: String,
    pub single_click_open: bool,
    pub hide_on_focus_lost: bool,
    pub preserve_session: bool,
    pub search_history_enabled: bool,
    pub hide_empty_tabs: bool,
    /// K2‴: tab bar hidden while total hits are below this threshold.
    pub scope_tabs_min_results: usize,
    pub source_hints: bool,
    /// Check GitHub Releases in the background shortly after startup.
    pub update_auto_check: bool,
    pub default_launch_behavior: LaunchBehavior,
    pub wechat_launch_behavior: LaunchBehavior,
    pub qq_launch_behavior: LaunchBehavior,
    pub suggestions: SuggestionSettings,
    pub results: SearchResultSettings,
    pub match_priority: Vec<MatchPriorityRule>,
    pub web_search: WebSearchSettings,
    pub plugins: PluginSettings,
    /// Per-source overrides for whether a source participates in the global
    /// "全部" search. Missing keys use [`DEFAULT_SEARCH_SOURCES`] defaults.
    pub default_search_sources: HashMap<String, bool>,
    pub pinned_scopes: HashMap<String, bool>,
    pub scope_order: Vec<String>,
    pub scope_hotkeys: HashMap<String, HotkeySpec>,
    pub scope_keyword_overrides: HashMap<String, Vec<String>>,
    pub tray_item_overrides: HashMap<String, bool>,
    hotkey_persisted: bool,
    hotkey_legacy: Option<String>,
    scope_hotkeys_persisted: HashSet<String>,
    scope_hotkeys_legacy: HashMap<String, String>,
    /// Set when the on-disk file declares a schema newer than this build
    /// understands. Such settings load as defaults in memory and are never
    /// written back, so the newer file survives untouched.
    future_schema_version: Option<u32>,
    /// Set when the on-disk file exceeds [`MAX_SETTINGS_BYTES`]. It loads as
    /// defaults in memory and is treated as read-only so saving never
    /// silently replaces a file this build refused to parse.
    oversized_on_disk: bool,
    path: Option<PathBuf>,
}

impl Default for AppSettings {
    fn default() -> Self {
        let platform = current_hotkey_platform();
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            hotkey: HotkeySpec::default_for(platform),
            display_mode: DisplayMode::Expanded,
            color_mode: ColorMode::Dark,
            liquid_glass: true,
            frosted: true,
            shadow: true,
            active_theme: "builtin.default".to_owned(),
            single_click_open: true,
            // AppKit can report a transient loss of focus during initial activation.
            // Keep the launcher visible by default on Mac until Esc or an action.
            hide_on_focus_lost: !cfg!(target_os = "macos"),
            preserve_session: true,
            search_history_enabled: true,
            hide_empty_tabs: true,
            scope_tabs_min_results: DEFAULT_SCOPE_TABS_MIN_RESULTS,
            source_hints: true,
            update_auto_check: true,
            default_launch_behavior: LaunchBehavior::FocusExisting,
            wechat_launch_behavior: LaunchBehavior::FocusExisting,
            qq_launch_behavior: LaunchBehavior::FocusExisting,
            suggestions: SuggestionSettings::default(),
            results: SearchResultSettings::default(),
            match_priority: default_match_priority(),
            web_search: WebSearchSettings::default(),
            plugins: PluginSettings::default(),
            default_search_sources: HashMap::new(),
            pinned_scopes: HashMap::new(),
            scope_order: Vec::new(),
            scope_hotkeys: HashMap::new(),
            scope_keyword_overrides: HashMap::new(),
            tray_item_overrides: HashMap::new(),
            hotkey_persisted: true,
            hotkey_legacy: None,
            scope_hotkeys_persisted: HashSet::new(),
            scope_hotkeys_legacy: HashMap::new(),
            future_schema_version: None,
            oversized_on_disk: false,
            path: None,
        }
    }
}

impl AppSettings {
    /// Whether `key` participates in the global "全部" search by default.
    pub fn default_search_enabled(&self, key: &str) -> bool {
        self.default_search_sources
            .get(key)
            .copied()
            .unwrap_or_else(|| {
                default_search_source_spec(key).is_some_and(|spec| spec.default_enabled)
            })
    }

    pub fn default_search_enabled_for_plugin_scope(
        &self,
        plugin_id: &str,
        raw_scope_id: &str,
    ) -> bool {
        default_search_source_for_plugin_scope(plugin_id, raw_scope_id)
            .is_some_and(|key| self.default_search_enabled(key))
    }

    pub fn set_default_search_source(&mut self, key: &str, enabled: bool) -> bool {
        if default_search_source_spec(key).is_none() {
            return false;
        }
        if !self.default_search_sources.contains_key(key)
            && self.default_search_sources.len() >= MAX_DEFAULT_SEARCH_OVERRIDES
        {
            return false;
        }
        self.default_search_sources.insert(key.to_owned(), enabled);
        true
    }

    pub fn set_hotkey(&mut self, spec: HotkeySpec) {
        self.hotkey = spec;
        self.hotkey_persisted = true;
    }

    pub fn set_scope_hotkey(&mut self, scope_id: impl Into<String>, spec: HotkeySpec) {
        let scope_id = scope_id.into();
        self.scope_hotkeys.insert(scope_id.clone(), spec);
        self.scope_hotkeys_persisted.insert(scope_id);
    }

    pub fn clear_scope_hotkey(&mut self, scope_id: &str) {
        self.scope_hotkeys.remove(scope_id);
        self.scope_hotkeys_persisted.remove(scope_id);
        self.scope_hotkeys_legacy.remove(scope_id);
    }

    pub fn hotkey_needs_migration(&self) -> bool {
        !self.hotkey_persisted
    }

    pub fn mark_hotkey_migrated(&mut self) -> bool {
        if self.hotkey_persisted {
            false
        } else {
            self.hotkey_persisted = true;
            true
        }
    }

    pub fn scope_hotkey_needs_migration(&self, scope_id: &str) -> bool {
        self.scope_hotkeys.contains_key(scope_id)
            && !self.scope_hotkeys_persisted.contains(scope_id)
    }

    pub fn mark_scope_hotkey_migrated(&mut self, scope_id: &str) -> bool {
        if self.scope_hotkeys.contains_key(scope_id)
            && !self.scope_hotkeys_persisted.contains(scope_id)
        {
            self.scope_hotkeys_persisted.insert(scope_id.to_owned());
            true
        } else {
            false
        }
    }

    pub fn load() -> Self {
        Self::load_from(state_path())
    }

    fn load_from(path: Option<PathBuf>) -> Self {
        let mut settings = path
            .as_deref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| parse(&text))
            .unwrap_or_default();
        settings.path = path;
        settings
    }

    /// Schema version declared by the on-disk file when it is newer than
    /// [`SETTINGS_SCHEMA_VERSION`]; `None` for files this build can write.
    pub fn future_schema_version(&self) -> Option<u32> {
        self.future_schema_version
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(version) = self.future_schema_version {
            // The file belongs to a newer Pipit; overwriting it with the
            // current schema would silently drop settings we cannot read.
            return Err(format!(
                "设置文件由更新版本的 Pipit 创建（schema_version={version}），已保留原文件未覆盖"
            ));
        }
        if self.oversized_on_disk {
            return Err(format!(
                "设置文件超过 {MAX_SETTINGS_BYTES} 字节上限，已保留原文件未覆盖"
            ));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("无法创建设置目录：{error}"))?;
        }
        let temp = path.with_extension("tmp");
        let text = serialize(self);
        fs::write(&temp, text).map_err(|error| format!("无法写入设置文件：{error}"))?;
        if fs::rename(&temp, path).is_err() {
            let _ = fs::remove_file(path);
            fs::rename(&temp, path).map_err(|error| format!("无法保存设置文件：{error}"))?;
        }
        Ok(())
    }
}

pub fn parse(text: &str) -> AppSettings {
    parse_for(current_hotkey_platform(), text)
}

/// Scans the whole text (not only the bounded parse window) for a numeric
/// `schema_version=` line. Schema detection must happen before size limits or
/// line caps so a newer or oversized file is still protected from overwrite.
fn scan_declared_schema_version(text: &str) -> Option<u32> {
    let mut declared = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "schema_version"
            && let Ok(version) = value.trim().parse::<u32>()
        {
            declared = Some(version);
        }
    }
    declared
}

pub fn parse_for(platform: HotkeyPlatform, text: &str) -> AppSettings {
    let declared_version = scan_declared_schema_version(text);
    if let Some(version) = declared_version
        && version > SETTINGS_SCHEMA_VERSION
    {
        // Detect newer schemas before any size/line limits so an oversized or
        // long newer file is still marked read-only instead of being replaced
        // by defaults on the next save.
        return AppSettings {
            hotkey: HotkeySpec::default_for(platform),
            future_schema_version: Some(version),
            ..AppSettings::default()
        };
    }
    if text.len() > MAX_SETTINGS_BYTES {
        return AppSettings {
            hotkey: HotkeySpec::default_for(platform),
            oversized_on_disk: true,
            ..AppSettings::default()
        };
    }
    let mut settings = AppSettings {
        hotkey: HotkeySpec::default_for(platform),
        ..AppSettings::default()
    };
    let mut platform_hotkey = None;
    let mut legacy_hotkey: Option<String> = None;
    let mut legacy_hotkey_spec = None;
    let mut platform_scopes: HashMap<String, HotkeySpec> = HashMap::new();
    let mut legacy_scopes: HashMap<String, (String, HotkeySpec)> = HashMap::new();
    for line in text.lines().take(256) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if key == "hotkey" {
            if let Ok(spec) = HotkeySpec::parse_legacy(platform, value)
                && spec.is_valid()
            {
                legacy_hotkey = Some(value.to_owned());
                legacy_hotkey_spec = Some(spec);
            }
            continue;
        }
        if let Some(storage_key) = key.strip_prefix("hotkey.") {
            if storage_key == platform.storage_key()
                && let Ok(spec) = HotkeySpec::parse(platform, value)
                && spec.is_valid()
            {
                platform_hotkey = Some(spec);
            }
            continue;
        }
        if let Some(rest) = key.strip_prefix("scope_hotkey.") {
            if let Some((scope_id, storage_key)) = rest.rsplit_once('.')
                && matches!(storage_key, "windows" | "macos")
            {
                if storage_key == platform.storage_key()
                    && is_valid_scope_key(scope_id)
                    && let Ok(spec) = HotkeySpec::parse(platform, value)
                    && spec.is_valid()
                {
                    platform_scopes.insert(scope_id.to_owned(), spec);
                }
                continue;
            }
            if is_valid_scope_key(rest)
                && let Ok(spec) = HotkeySpec::parse_legacy(platform, value)
                && spec.is_valid()
            {
                legacy_scopes.insert(rest.to_owned(), (value.to_owned(), spec));
            }
            continue;
        }
        match key {
            "schema_version" => {}
            "ui.display_mode" => {
                if let Some(mode) = DisplayMode::parse(value) {
                    settings.display_mode = mode;
                }
            }
            "appearance.color_mode" => {
                if let Some(mode) = ColorMode::parse(value) {
                    settings.color_mode = mode;
                }
            }
            "appearance.liquid_glass" => {
                if let Some(flag) = parse_bool(value) {
                    settings.liquid_glass = flag;
                }
            }
            "appearance.frosted" => {
                if let Some(flag) = parse_bool(value) {
                    settings.frosted = flag;
                }
            }
            "appearance.shadow" => {
                if let Some(flag) = parse_bool(value) {
                    settings.shadow = flag;
                }
            }
            "appearance.theme" => {
                if !value.is_empty() && value.len() <= 64 {
                    settings.active_theme = value.to_owned();
                }
            }
            "apps.default_launch" => {
                if let Some(behavior) = LaunchBehavior::parse(value) {
                    settings.default_launch_behavior = behavior;
                }
            }
            "apps.wechat_launch" => {
                if let Some(behavior) = LaunchBehavior::parse(value) {
                    settings.wechat_launch_behavior = behavior;
                }
            }
            "apps.qq_launch" => {
                if let Some(behavior) = LaunchBehavior::parse(value) {
                    settings.qq_launch_behavior = behavior;
                }
            }
            "behavior.single_click_open" => {
                if let Some(flag) = parse_bool(value) {
                    settings.single_click_open = flag;
                }
            }
            "behavior.hide_on_focus_lost" => {
                if let Some(flag) = parse_bool(value) {
                    settings.hide_on_focus_lost = flag;
                }
            }
            "behavior.preserve_session" => {
                if let Some(flag) = parse_bool(value) {
                    settings.preserve_session = flag;
                }
            }
            "behavior.search_history" => {
                if let Some(flag) = parse_bool(value) {
                    settings.search_history_enabled = flag;
                }
            }
            "search.hide_empty_tabs" => {
                if let Some(flag) = parse_bool(value) {
                    settings.hide_empty_tabs = flag;
                }
            }
            "search.scope_tabs_min_results" => {
                if let Ok(limit) = value.parse::<usize>() {
                    settings.scope_tabs_min_results =
                        limit.clamp(MIN_SCOPE_TABS_MIN_RESULTS, MAX_SCOPE_TABS_MIN_RESULTS);
                }
            }
            "search.source_hints" => {
                if let Some(flag) = parse_bool(value) {
                    settings.source_hints = flag;
                }
            }
            _ if key.starts_with("search.default_source.") => {
                if let Some(source_key) = key.strip_prefix("search.default_source.")
                    && default_search_source_spec(source_key).is_some()
                    && let Some(flag) = parse_bool(value)
                    && (settings.default_search_sources.contains_key(source_key)
                        || settings.default_search_sources.len() < MAX_DEFAULT_SEARCH_OVERRIDES)
                {
                    settings
                        .default_search_sources
                        .insert(source_key.to_owned(), flag);
                }
            }
            "update.auto_check" | "update_auto_check" => {
                if let Some(flag) = parse_bool(value) {
                    settings.update_auto_check = flag;
                }
            }
            "search.priority" => {
                let mut priority = Vec::new();
                for rule in value.split(',').filter_map(MatchPriorityRule::parse) {
                    if !priority.contains(&rule) {
                        priority.push(rule);
                    }
                }
                for rule in MATCH_PRIORITY_RULES {
                    if !priority.contains(&rule) {
                        priority.push(rule);
                    }
                }
                settings.match_priority = priority;
            }
            "scope.order" => {
                let mut order = Vec::new();
                for item in value.split(',').map(str::trim) {
                    if is_valid_scope_key(item)
                        && item != "all"
                        && !order.iter().any(|existing: &String| existing == item)
                    {
                        order.push(item.to_owned());
                        if order.len() >= MAX_SCOPE_ORDER {
                            break;
                        }
                    }
                }
                settings.scope_order = order;
            }
            "suggestions.installed_apps" => {
                if let Some(flag) = parse_bool(value) {
                    settings.suggestions.installed_apps = flag;
                }
            }
            "suggestions.builtin_tools" => {
                if let Some(flag) = parse_bool(value) {
                    settings.suggestions.builtin_tools = flag;
                }
            }
            "suggestions.system_commands" => {
                if let Some(flag) = parse_bool(value) {
                    settings.suggestions.system_commands = flag;
                }
            }
            "suggestions.folders" => {
                if let Some(flag) = parse_bool(value) {
                    settings.suggestions.folders = flag;
                }
            }
            "suggestions.pipit_commands" => {
                if let Some(flag) = parse_bool(value) {
                    settings.suggestions.pipit_commands = flag;
                }
            }
            "suggestions.recent_files" => {
                if let Some(flag) = parse_bool(value) {
                    settings.suggestions.recent_files = flag;
                }
            }
            "suggestions.clipboard" => {
                if let Some(flag) = parse_bool(value) {
                    settings.suggestions.clipboard = flag;
                }
            }
            "suggestions.limit" => {
                if let Ok(limit) = value.parse::<usize>() {
                    settings.suggestions.limit =
                        limit.clamp(MIN_SUGGESTION_LIMIT, MAX_SUGGESTION_LIMIT);
                }
            }
            "results.limit" => {
                if let Ok(limit) = value.parse::<usize>() {
                    settings.results.limit = limit.clamp(MIN_RESULT_LIMIT, MAX_RESULT_LIMIT);
                }
            }
            "results.section_limit" => {
                if let Ok(limit) = value.parse::<usize>() {
                    settings.results.section_limit =
                        limit.clamp(MIN_SECTION_LIMIT, MAX_SECTION_LIMIT);
                }
            }
            "web.show_in_results" => {
                if let Some(flag) = parse_bool(value) {
                    settings.web_search.show_in_results = flag;
                }
            }
            "web.edge_bing" => {
                if let Some(flag) = parse_bool(value) {
                    settings.web_search.edge_bing = flag;
                }
            }
            "web.google" => {
                if let Some(flag) = parse_bool(value) {
                    settings.web_search.google = flag;
                }
            }
            "web.baidu" => {
                if let Some(flag) = parse_bool(value) {
                    settings.web_search.baidu = flag;
                }
            }
            "web.github" => {
                if let Some(flag) = parse_bool(value) {
                    settings.web_search.github = flag;
                }
            }
            "web.wiki" => {
                if let Some(flag) = parse_bool(value) {
                    settings.web_search.wiki = flag;
                }
            }
            "plugin.clipboard_persist" => {
                if let Some(flag) = parse_bool(value) {
                    settings.plugins.clipboard_persist = flag;
                }
            }
            "plugin.clipboard_page" => {
                if let Some(flag) = parse_bool(value) {
                    settings.plugins.clipboard_page = flag;
                }
            }
            _ => {
                if let Some(plugin_id) = key.strip_prefix("plugin.")
                    && let Some(id) = BuiltinPluginId::parse(plugin_id)
                    && let Some(flag) = parse_bool(value)
                {
                    settings.plugins.set_enabled(id, flag);
                } else if let Some(scope_id) = key.strip_prefix("scope.pinned.")
                    && is_valid_scope_key(scope_id)
                    && settings.pinned_scopes.len() < MAX_PINNED_SCOPE_OVERRIDES
                    && let Some(flag) = parse_bool(value)
                {
                    settings.pinned_scopes.insert(scope_id.to_owned(), flag);
                } else if let Some(scope_id) = key.strip_prefix("scope.keywords.")
                    && is_valid_scope_key(scope_id)
                    && settings.scope_keyword_overrides.len() < MAX_SCOPE_KEYWORD_OVERRIDES
                {
                    let list: Vec<String> = value
                        .split(',')
                        .map(|s| s.trim().to_lowercase())
                        .filter(|s| !s.is_empty())
                        .take(16)
                        .collect();
                    settings
                        .scope_keyword_overrides
                        .insert(scope_id.to_owned(), list);
                } else if let Some(tray_id) = key.strip_prefix("tray.item.")
                    && !tray_id.is_empty()
                    && tray_id.len() <= 128
                    && settings.tray_item_overrides.len() < MAX_TRAY_ITEM_OVERRIDES
                    && let Some(flag) = parse_bool(value)
                {
                    settings
                        .tray_item_overrides
                        .insert(tray_id.to_owned(), flag);
                }
            }
        }
    }
    if let Some(spec) = platform_hotkey {
        settings.hotkey = spec;
        settings.hotkey_persisted = true;
        settings.hotkey_legacy = legacy_hotkey;
    } else if let Some(spec) = legacy_hotkey_spec {
        settings.hotkey = spec;
        settings.hotkey_persisted = false;
        settings.hotkey_legacy = legacy_hotkey;
    }
    for (scope_id, spec) in platform_scopes {
        if settings.scope_hotkeys.len() >= MAX_SCOPE_HOTKEYS
            && !settings.scope_hotkeys.contains_key(&scope_id)
        {
            continue;
        }
        settings.scope_hotkeys.insert(scope_id.clone(), spec);
        settings.scope_hotkeys_persisted.insert(scope_id);
    }
    for (scope_id, (raw, spec)) in legacy_scopes {
        settings.scope_hotkeys_legacy.insert(scope_id.clone(), raw);
        if !settings.scope_hotkeys.contains_key(&scope_id)
            && settings.scope_hotkeys.len() < MAX_SCOPE_HOTKEYS
        {
            settings.scope_hotkeys.insert(scope_id, spec);
        }
    }
    migrate_settings(&mut settings, declared_version.unwrap_or(0));
    settings
}

/// Upgrades settings loaded from an older on-disk schema in memory. Version 0
/// is the legacy `key=value` format without a `schema_version` key; its keys
/// parse identically, so migration only stamps the current version, which is
/// written on the next save.
fn migrate_settings(settings: &mut AppSettings, from_version: u32) {
    if from_version < SETTINGS_SCHEMA_VERSION {
        settings.schema_version = SETTINGS_SCHEMA_VERSION;
    }
}

pub fn serialize(settings: &AppSettings) -> String {
    serialize_for(current_hotkey_platform(), settings)
}

pub fn serialize_for(platform: HotkeyPlatform, settings: &AppSettings) -> String {
    let mut lines = vec![
        "# Pipit settings (key=value)".to_owned(),
        format!("schema_version={SETTINGS_SCHEMA_VERSION}"),
    ];
    if let Some(raw) = &settings.hotkey_legacy {
        lines.push(format!("hotkey={raw}"));
    }
    if settings.hotkey_persisted {
        lines.push(format!(
            "hotkey.{}={}",
            platform.storage_key(),
            settings.hotkey.canonical()
        ));
    }
    lines.extend([
        format!("ui.display_mode={}", settings.display_mode.as_str()),
        format!("appearance.color_mode={}", settings.color_mode.as_str()),
        format!("appearance.liquid_glass={}", settings.liquid_glass),
        format!("appearance.frosted={}", settings.frosted),
        format!("appearance.shadow={}", settings.shadow),
        format!("appearance.theme={}", settings.active_theme),
        format!(
            "apps.default_launch={}",
            settings.default_launch_behavior.as_str()
        ),
        format!(
            "apps.wechat_launch={}",
            settings.wechat_launch_behavior.as_str()
        ),
        format!("apps.qq_launch={}", settings.qq_launch_behavior.as_str()),
        format!("behavior.single_click_open={}", settings.single_click_open),
        format!(
            "behavior.hide_on_focus_lost={}",
            settings.hide_on_focus_lost
        ),
        format!("behavior.preserve_session={}", settings.preserve_session),
        format!(
            "behavior.search_history={}",
            settings.search_history_enabled
        ),
        format!("search.hide_empty_tabs={}", settings.hide_empty_tabs),
        format!(
            "search.scope_tabs_min_results={}",
            settings.scope_tabs_min_results
        ),
        format!("search.source_hints={}", settings.source_hints),
        format!("update.auto_check={}", settings.update_auto_check),
        format!(
            "search.priority={}",
            settings
                .match_priority
                .iter()
                .map(|rule| rule.as_str())
                .collect::<Vec<_>>()
                .join(",")
        ),
        format!(
            "suggestions.installed_apps={}",
            settings.suggestions.installed_apps
        ),
        format!(
            "suggestions.builtin_tools={}",
            settings.suggestions.builtin_tools
        ),
        format!(
            "suggestions.system_commands={}",
            settings.suggestions.system_commands
        ),
        format!("suggestions.folders={}", settings.suggestions.folders),
        format!(
            "suggestions.pipit_commands={}",
            settings.suggestions.pipit_commands
        ),
        format!(
            "suggestions.recent_files={}",
            settings.suggestions.recent_files
        ),
        format!("suggestions.clipboard={}", settings.suggestions.clipboard),
        format!(
            "suggestions.limit={}",
            settings
                .suggestions
                .limit
                .clamp(MIN_SUGGESTION_LIMIT, MAX_SUGGESTION_LIMIT)
        ),
        format!(
            "results.limit={}",
            settings
                .results
                .limit
                .clamp(MIN_RESULT_LIMIT, MAX_RESULT_LIMIT)
        ),
        format!(
            "results.section_limit={}",
            settings
                .results
                .section_limit
                .clamp(MIN_SECTION_LIMIT, MAX_SECTION_LIMIT)
        ),
        format!(
            "web.show_in_results={}",
            settings.web_search.show_in_results
        ),
        format!("web.edge_bing={}", settings.web_search.edge_bing),
        format!("web.google={}", settings.web_search.google),
        format!("web.baidu={}", settings.web_search.baidu),
        format!("web.github={}", settings.web_search.github),
        format!("web.wiki={}", settings.web_search.wiki),
        format!(
            "plugin.builtin.apps={}",
            settings.plugins.is_enabled(BuiltinPluginId::Apps)
        ),
        format!(
            "plugin.builtin.files={}",
            settings.plugins.is_enabled(BuiltinPluginId::Files)
        ),
        format!(
            "plugin.builtin.calculator={}",
            settings.plugins.is_enabled(BuiltinPluginId::Calculator)
        ),
        format!(
            "plugin.builtin.units={}",
            settings.plugins.is_enabled(BuiltinPluginId::Units)
        ),
        format!(
            "plugin.builtin.transforms={}",
            settings.plugins.is_enabled(BuiltinPluginId::Transforms)
        ),
        format!(
            "plugin.builtin.web={}",
            settings.plugins.is_enabled(BuiltinPluginId::WebSearch)
        ),
        format!(
            "plugin.builtin.clipboard={}",
            settings.plugins.is_enabled(BuiltinPluginId::Clipboard)
        ),
        format!(
            "plugin.clipboard_persist={}",
            settings.plugins.clipboard_persist
        ),
        format!("plugin.clipboard_page={}", settings.plugins.clipboard_page),
        format!(
            "plugin.builtin.windows={}",
            settings.plugins.is_enabled(BuiltinPluginId::Windows)
        ),
        format!(
            "plugin.builtin.processes={}",
            settings.plugins.is_enabled(BuiltinPluginId::Processes)
        ),
        format!(
            "plugin.builtin.system={}",
            settings.plugins.is_enabled(BuiltinPluginId::System)
        ),
    ]);
    if let Some(id) = legacy_system_settings_plugin_id() {
        lines.push(format!("plugin.{id}={}", settings.plugins.system_settings));
    }
    let mut default_search_keys: Vec<&String> = settings.default_search_sources.keys().collect();
    default_search_keys.sort();
    for key in default_search_keys
        .into_iter()
        .take(MAX_DEFAULT_SEARCH_OVERRIDES)
    {
        if default_search_source_spec(key).is_some() {
            lines.push(format!(
                "search.default_source.{key}={}",
                settings.default_search_sources[key]
            ));
        }
    }
    let mut pinned_keys: Vec<&String> = settings.pinned_scopes.keys().collect();
    pinned_keys.sort();
    for key in pinned_keys.into_iter().take(MAX_PINNED_SCOPE_OVERRIDES) {
        lines.push(format!(
            "scope.pinned.{key}={}",
            settings.pinned_scopes[key]
        ));
    }
    if !settings.scope_order.is_empty() {
        let joined = settings
            .scope_order
            .iter()
            .take(MAX_SCOPE_ORDER)
            .cloned()
            .collect::<Vec<_>>()
            .join(",");
        lines.push(format!("scope.order={joined}"));
    }
    let mut hotkey_keys: Vec<&String> = settings.scope_hotkeys.keys().collect();
    hotkey_keys.sort();
    for key in hotkey_keys.into_iter().take(MAX_SCOPE_HOTKEYS) {
        if let Some(raw) = settings.scope_hotkeys_legacy.get(key) {
            lines.push(format!("scope_hotkey.{key}={raw}"));
        }
        if settings.scope_hotkeys_persisted.contains(key) {
            lines.push(format!(
                "scope_hotkey.{key}.{}={}",
                platform.storage_key(),
                settings.scope_hotkeys[key].canonical()
            ));
        }
    }
    let mut kw_keys: Vec<&String> = settings.scope_keyword_overrides.keys().collect();
    kw_keys.sort();
    for key in kw_keys.into_iter().take(MAX_SCOPE_KEYWORD_OVERRIDES) {
        let joined = settings.scope_keyword_overrides[key].join(",");
        lines.push(format!("scope.keywords.{key}={joined}"));
    }
    let mut tray_keys: Vec<&String> = settings.tray_item_overrides.keys().collect();
    tray_keys.sort();
    for key in tray_keys.into_iter().take(MAX_TRAY_ITEM_OVERRIDES) {
        lines.push(format!(
            "tray.item.{key}={}",
            settings.tray_item_overrides[key]
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

fn is_valid_scope_key(key: &str) -> bool {
    let len = key.len();
    (1..=96).contains(&len)
        && key.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b':' | b'.' | b'-' | b'_')
        })
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn state_path() -> Option<PathBuf> {
    crate::host::host().settings_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipit_protocol::HotkeyKey;

    fn native(windows: &str, macos: &str) -> HotkeySpec {
        let platform = current_hotkey_platform();
        HotkeySpec::parse(
            platform,
            if platform == HotkeyPlatform::Windows {
                windows
            } else {
                macos
            },
        )
        .unwrap()
    }

    #[test]
    fn scope_tabs_min_results_defaults_clamps_and_round_trips() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.scope_tabs_min_results, 10);

        let parsed = parse("search.scope_tabs_min_results=0\n");
        assert_eq!(parsed.scope_tabs_min_results, MIN_SCOPE_TABS_MIN_RESULTS);
        let parsed = parse("search.scope_tabs_min_results=999\n");
        assert_eq!(parsed.scope_tabs_min_results, MAX_SCOPE_TABS_MIN_RESULTS);
        let parsed = parse("search.scope_tabs_min_results=not-a-number\n");
        assert_eq!(parsed.scope_tabs_min_results, 10);
        let parsed = parse("search.scope_tabs_min_results=15\n");
        assert_eq!(parsed.scope_tabs_min_results, 15);
        let text = serialize(&parsed);
        assert!(text.contains("search.scope_tabs_min_results=15"));
        assert_eq!(parse(&text).scope_tabs_min_results, 15);
    }

    #[test]
    fn default_search_sources_default_to_hot_sources_and_round_trip() {
        let mut settings = AppSettings::default();
        for hot in [
            DEFAULT_SEARCH_SOURCE_APPS,
            DEFAULT_SEARCH_SOURCE_DEVELOPER_TOOLS,
            DEFAULT_SEARCH_SOURCE_SYSTEM_SETTINGS,
            DEFAULT_SEARCH_SOURCE_WEB,
        ] {
            assert!(settings.default_search_enabled(hot), "{hot}");
        }
        for deep in [
            DEFAULT_SEARCH_SOURCE_FILES,
            DEFAULT_SEARCH_SOURCE_CONTENT,
            DEFAULT_SEARCH_SOURCE_WINDOWS,
            DEFAULT_SEARCH_SOURCE_PROCESSES,
            DEFAULT_SEARCH_SOURCE_AGENT_SESSIONS,
            DEFAULT_SEARCH_SOURCE_IDE_PROJECTS,
            DEFAULT_SEARCH_SOURCE_BROWSER_HISTORY,
        ] {
            assert!(!settings.default_search_enabled(deep), "{deep}");
        }
        assert!(!settings.default_search_enabled("unknown"));
        assert!(!settings.set_default_search_source("unknown", true));

        assert!(
            settings
                .default_search_enabled_for_plugin_scope("com.pipit.developer-tools", "calculate")
        );
        assert!(
            settings.default_search_enabled_for_plugin_scope("com.pipit.system-tools", "settings")
        );
        assert!(
            !settings.default_search_enabled_for_plugin_scope(
                "com.pipit.agent-sessions",
                "agent-sessions"
            )
        );
        assert!(!settings.default_search_enabled_for_plugin_scope("com.example.unknown", "scan"));

        assert!(settings.set_default_search_source(DEFAULT_SEARCH_SOURCE_FILES, true));
        assert!(settings.set_default_search_source(DEFAULT_SEARCH_SOURCE_CONTENT, true));
        assert!(settings.set_default_search_source(DEFAULT_SEARCH_SOURCE_AGENT_SESSIONS, true));
        let text = serialize(&settings);
        assert!(text.contains("search.default_source.files=true\n"));
        assert!(text.contains("search.default_source.content=true\n"));
        assert!(text.contains("search.default_source.agent_sessions=true\n"));
        let decoded = parse(&text);
        assert!(decoded.default_search_enabled(DEFAULT_SEARCH_SOURCE_FILES));
        assert!(decoded.default_search_enabled(DEFAULT_SEARCH_SOURCE_CONTENT));
        assert!(decoded.default_search_enabled(DEFAULT_SEARCH_SOURCE_AGENT_SESSIONS));
        assert!(
            decoded.default_search_enabled_for_plugin_scope(
                "com.pipit.agent-sessions",
                "agent-sessions"
            )
        );
        assert!(!decoded.default_search_enabled(DEFAULT_SEARCH_SOURCE_PROCESSES));

        let ignored =
            parse("search.default_source.unknown=true\nsearch.default_source.files=not-bool\n");
        assert!(!ignored.default_search_enabled("unknown"));
        assert!(!ignored.default_search_enabled(DEFAULT_SEARCH_SOURCE_FILES));
    }

    #[test]
    fn round_trips_settings_and_preserves_defaults_for_missing_keys() {
        let mut settings = AppSettings {
            hotkey: native("Ctrl+Shift+K", "Control+Shift+K"),
            display_mode: DisplayMode::Compact,
            color_mode: ColorMode::System,
            liquid_glass: false,
            frosted: false,
            shadow: false,
            active_theme: "builtin.liquid-ice".to_owned(),
            single_click_open: false,
            hide_on_focus_lost: false,
            preserve_session: false,
            default_launch_behavior: LaunchBehavior::OpenNew,
            wechat_launch_behavior: LaunchBehavior::FocusExisting,
            qq_launch_behavior: LaunchBehavior::OpenNew,
            suggestions: SuggestionSettings {
                recent_files: true,
                system_commands: false,
                limit: 15,
                ..Default::default()
            },
            results: SearchResultSettings {
                limit: 20,
                section_limit: 8,
            },
            web_search: WebSearchSettings {
                show_in_results: false,
                edge_bing: true,
                google: false,
                baidu: true,
                github: true,
                wiki: false,
            },
            plugins: PluginSettings {
                calculator: false,
                clipboard: true,
                clipboard_persist: true,
                clipboard_page: false,
                ..Default::default()
            },
            hide_empty_tabs: false,
            pinned_scopes: HashMap::from([
                ("processes".to_owned(), true),
                ("com.example.agent:opencode".to_owned(), true),
            ]),
            scope_order: vec!["files".to_owned(), "apps".to_owned(), "system".to_owned()],
            scope_hotkeys: HashMap::new(),
            ..Default::default()
        };
        settings.set_scope_hotkey("files", native("Alt+F", "Option+F"));
        settings.set_scope_hotkey("content", native("Ctrl+Shift+F", "Control+Shift+F"));

        let encoded = serialize(&settings);
        let decoded = parse(&encoded);
        assert_eq!(decoded, settings);
    }

    #[test]
    fn hotkey_settings_use_platform_keys_and_never_read_the_other_platform() {
        let text = "hotkey.windows=Ctrl+Alt+Shift+Win+Space\nhotkey.macos=Control+Option+Shift+Command+Space\nscope_hotkey.files.windows=Alt+F\nscope_hotkey.files.macos=Option+F\n";
        let windows = parse_for(HotkeyPlatform::Windows, text);
        assert_eq!(
            windows.hotkey,
            HotkeySpec::windows(true, true, true, true, HotkeyKey::Space)
        );
        assert_eq!(
            windows.scope_hotkeys["files"],
            HotkeySpec::windows(false, true, false, false, HotkeyKey::Letter('F'))
        );
        let encoded = serialize_for(HotkeyPlatform::Windows, &windows);
        assert!(encoded.contains("hotkey.windows=Ctrl+Alt+Shift+Win+Space\n"));
        assert!(encoded.contains("scope_hotkey.files.windows=Alt+F\n"));
        assert!(!encoded.contains("hotkey.macos="));
        assert!(!encoded.contains("scope_hotkey.files.macos="));

        let macos = parse_for(HotkeyPlatform::MacOs, text);
        assert_eq!(
            macos.hotkey,
            HotkeySpec::macos(true, true, true, true, HotkeyKey::Space)
        );
        assert_eq!(
            macos.scope_hotkeys["files"],
            HotkeySpec::macos(false, true, false, false, HotkeyKey::Letter('F'))
        );
        let encoded = serialize_for(HotkeyPlatform::MacOs, &macos);
        assert!(encoded.contains("hotkey.macos=Control+Option+Shift+Command+Space\n"));
        assert!(encoded.contains("scope_hotkey.files.macos=Option+F\n"));
        assert!(!encoded.contains("hotkey.windows="));
        assert!(!encoded.contains("scope_hotkey.files.windows="));

        let mismatched = parse_for(HotkeyPlatform::Windows, "hotkey.windows=Command+Space\n");
        assert_eq!(
            mismatched.hotkey,
            HotkeySpec::default_for(HotkeyPlatform::Windows)
        );
        assert!(!mismatched.hotkey_needs_migration());

        let mac_default = parse_for(HotkeyPlatform::MacOs, "");
        assert_eq!(
            mac_default.hotkey,
            HotkeySpec::default_for(HotkeyPlatform::MacOs)
        );
        assert_eq!(mac_default.hotkey.canonical(), "Option+Space");
        let encoded = serialize_for(HotkeyPlatform::MacOs, &mac_default);
        assert!(encoded.contains("hotkey.macos=Option+Space\n"));
        assert!(!encoded.contains("hotkey.windows="));
    }

    #[test]
    fn legacy_hotkeys_migrate_only_on_the_current_platform_after_success() {
        let text = "hotkey=Alt+Space\nhotkey.windows=Ctrl+Space\nscope_hotkey.files=Meta+F\n";
        let mac = parse_for(HotkeyPlatform::MacOs, text);
        assert_eq!(
            mac.hotkey,
            HotkeySpec::macos(false, true, false, false, HotkeyKey::Space)
        );
        assert_eq!(mac.hotkey.canonical(), "Option+Space");
        assert!(mac.hotkey_needs_migration());
        assert_eq!(
            mac.scope_hotkeys["files"],
            HotkeySpec::macos(false, false, false, true, HotkeyKey::Letter('F'))
        );
        assert_eq!(mac.scope_hotkeys["files"].canonical(), "Command+F");
        assert!(mac.scope_hotkey_needs_migration("files"));

        let pending = serialize_for(HotkeyPlatform::MacOs, &mac);
        assert!(pending.contains("hotkey=Alt+Space\n"));
        assert!(pending.contains("scope_hotkey.files=Meta+F\n"));
        assert!(!pending.contains("hotkey.macos="));
        assert!(!pending.contains("scope_hotkey.files.macos="));

        let mut migrated = mac.clone();
        assert!(migrated.mark_hotkey_migrated());
        assert!(!migrated.mark_hotkey_migrated());
        assert!(migrated.mark_scope_hotkey_migrated("files"));
        assert!(!migrated.mark_scope_hotkey_migrated("files"));
        let saved = serialize_for(HotkeyPlatform::MacOs, &migrated);
        assert!(saved.contains("hotkey=Alt+Space\n"));
        assert!(saved.contains("hotkey.macos=Option+Space\n"));
        assert!(saved.contains("scope_hotkey.files=Meta+F\n"));
        assert!(saved.contains("scope_hotkey.files.macos=Command+F\n"));
        let reloaded = parse_for(HotkeyPlatform::MacOs, &saved);
        assert_eq!(reloaded.hotkey, mac.hotkey);
        assert_eq!(reloaded.scope_hotkeys["files"], mac.scope_hotkeys["files"]);
        assert!(!reloaded.hotkey_needs_migration());
        assert!(!reloaded.scope_hotkey_needs_migration("files"));

        let windows = parse_for(HotkeyPlatform::Windows, text);
        assert_eq!(
            windows.hotkey,
            HotkeySpec::windows(true, false, false, false, HotkeyKey::Space)
        );
        assert!(!windows.hotkey_needs_migration());
        assert_eq!(
            windows.scope_hotkeys["files"],
            HotkeySpec::windows(false, false, false, true, HotkeyKey::Letter('F'))
        );
        assert!(windows.scope_hotkey_needs_migration("files"));
        assert_ne!(windows.hotkey, mac.hotkey);
    }

    #[test]
    fn ignores_malformed_lines_and_clamps_result_limits() {
        let parsed = parse(
            "# comment\ninvalid line\nhotkey=Space\nsuggestions.limit=999\nresults.limit=999\nresults.section_limit=1\nplugin.unknown=false\nplugin.builtin.units=false\nsuggestions.folders=off\n",
        );
        assert_eq!(
            parsed.hotkey,
            HotkeySpec::default_for(current_hotkey_platform())
        );
        assert_eq!(parsed.suggestions.limit, MAX_SUGGESTION_LIMIT);
        assert_eq!(parsed.results.limit, MAX_RESULT_LIMIT);
        assert_eq!(parsed.results.section_limit, MIN_SECTION_LIMIT);
        assert!(!parsed.plugins.units);
        assert!(!parsed.suggestions.folders);
        assert!(parsed.single_click_open);
    }

    #[test]
    fn persists_legacy_system_settings_plugin_switch() {
        let Some(id) = legacy_system_settings_plugin_id() else {
            return;
        };
        let mut settings = AppSettings::default();
        settings.plugins.system_settings = false;
        let encoded = serialize(&settings);
        assert!(
            encoded
                .lines()
                .any(|line| line == format!("plugin.{id}=false")),
            "serialized settings must keep the legacy plugin key: {encoded}"
        );
        let decoded = parse(&encoded);
        assert!(!decoded.plugins.system_settings);
    }

    #[test]
    fn source_hints_setting_parses_serializes_and_defaults_on() {
        assert!(AppSettings::default().source_hints);

        let disabled = parse("search.source_hints=false\n");
        assert!(!disabled.source_hints);
        let enabled = parse("search.source_hints=true\n");
        assert!(enabled.source_hints);
        let malformed = parse("search.source_hints=maybe\n");
        assert!(malformed.source_hints);
        let missing = parse("search.hide_empty_tabs=false\n");
        assert!(missing.source_hints);

        let encoded = serialize(&disabled);
        assert!(
            encoded
                .lines()
                .any(|line| line == "search.source_hints=false"),
            "serialized settings must persist search.source_hints: {encoded}"
        );
        assert!(!parse(&encoded).source_hints);
        assert!(serialize(&enabled).contains("search.source_hints=true\n"));
    }

    #[test]
    fn update_auto_check_setting_round_trips_and_old_files_default_on() {
        assert!(AppSettings::default().update_auto_check);

        let disabled = parse("update.auto_check=false\n");
        assert!(!disabled.update_auto_check);
        let enabled = parse("update.auto_check=true\n");
        assert!(enabled.update_auto_check);
        let legacy_alias = parse("update_auto_check=false\n");
        assert!(!legacy_alias.update_auto_check);
        let malformed = parse("update.auto_check=maybe\n");
        assert!(malformed.update_auto_check);
        // Older settings files never wrote this key and must keep checking.
        let legacy_file =
            "# Pipit settings (key=value)\nui.display_mode=compact\nsearch.source_hints=false\n";
        assert!(parse_for(HotkeyPlatform::Windows, legacy_file).update_auto_check);

        let encoded = serialize(&disabled);
        assert!(
            encoded
                .lines()
                .any(|line| line == "update.auto_check=false"),
            "serialized settings must persist update.auto_check: {encoded}"
        );
        assert!(!parse(&encoded).update_auto_check);
        assert!(serialize(&enabled).contains("update.auto_check=true\n"));
        assert_eq!(
            parse(&serialize(&AppSettings::default())),
            AppSettings::default()
        );
    }

    #[test]
    fn search_priority_order_round_trips_and_fills_missing_rules() {
        let parsed = parse("search.priority=word_initials, prefix,word_initials,unknown,exact\n");
        assert_eq!(parsed.match_priority[0], MatchPriorityRule::WordInitials);
        assert_eq!(parsed.match_priority[1], MatchPriorityRule::Prefix);
        assert_eq!(parsed.match_priority[2], MatchPriorityRule::Exact);
        assert_eq!(parsed.match_priority.len(), MATCH_PRIORITY_RULES.len());
        assert!(
            parsed
                .match_priority
                .contains(&MatchPriorityRule::KeywordExact)
        );

        let encoded = serialize(&parsed);
        assert!(encoded.contains(
            "search.priority=word_initials,prefix,exact,keyword_exact,pinyin_full,pinyin_initials,substring,keyword,context"
        ));
        assert_eq!(parse(&encoded).match_priority, parsed.match_priority);
    }

    #[test]
    fn legacy_settings_without_schema_version_load_and_save_current_version() {
        let legacy = "# Pipit settings (key=value)\nui.display_mode=compact\nsearch.source_hints=false\nsuggestions.limit=15\n";
        let parsed = parse_for(HotkeyPlatform::Windows, legacy);
        assert_eq!(parsed.schema_version, SETTINGS_SCHEMA_VERSION);
        assert_eq!(parsed.display_mode, DisplayMode::Compact);
        assert!(!parsed.source_hints);
        assert_eq!(parsed.suggestions.limit, 15);

        let encoded = serialize_for(HotkeyPlatform::Windows, &parsed);
        assert!(
            encoded
                .lines()
                .any(|line| line == format!("schema_version={SETTINGS_SCHEMA_VERSION}")),
            "saving must write the schema version: {encoded}"
        );
        let reloaded = parse_for(HotkeyPlatform::Windows, &encoded);
        assert_eq!(reloaded, parsed);
        assert_eq!(reloaded.display_mode, DisplayMode::Compact);
        assert!(!reloaded.source_hints);
    }

    #[test]
    fn schema_version_round_trips_and_future_versions_fall_back_to_defaults() {
        let default = AppSettings::default();
        let current = serialize(&default);
        assert!(current.contains(&format!("schema_version={SETTINGS_SCHEMA_VERSION}\n")));
        assert_eq!(parse(&current), default);
        assert_eq!(parse(&current).future_schema_version(), None);

        let malformed = parse_for(
            HotkeyPlatform::Windows,
            "schema_version=abc\nui.display_mode=compact\n",
        );
        assert_eq!(malformed.display_mode, DisplayMode::Compact);
        assert_eq!(malformed.schema_version, SETTINGS_SCHEMA_VERSION);
        assert_eq!(malformed.future_schema_version(), None);

        let future = parse("schema_version=2\nui.display_mode=compact\n");
        assert_eq!(future.future_schema_version(), Some(2));
        assert_eq!(
            future.hotkey,
            HotkeySpec::default_for(current_hotkey_platform())
        );
        assert_ne!(future.display_mode, DisplayMode::Compact);
        assert_eq!(future.display_mode, DisplayMode::Expanded);
    }

    #[test]
    fn future_schema_version_settings_file_is_not_overwritten_by_save() {
        let path =
            std::env::temp_dir().join(format!("pipit-settings-future-{}.conf", std::process::id()));
        let original = "schema_version=2\nui.display_mode=compact\nfuture_only_key=keep-me\n";
        fs::write(&path, original).unwrap();

        let mut settings = AppSettings::load_from(Some(path.clone()));
        assert_eq!(settings.future_schema_version(), Some(2));
        assert_eq!(settings.display_mode, DisplayMode::Expanded);

        settings.display_mode = DisplayMode::Compact;
        let error = settings.save().unwrap_err();
        assert!(error.contains("schema_version=2"), "{error}");
        assert!(error.contains("未覆盖"), "{error}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original,
            "saving from an older build must leave the newer settings file untouched"
        );
        assert!(!path.with_extension("tmp").exists());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn future_schema_version_beyond_parse_window_stays_read_only() {
        let mut text = String::new();
        for index in 0..300 {
            text.push_str(&format!("# padding line {index}\n"));
        }
        text.push_str("schema_version=2\nui.display_mode=compact\n");
        assert!(text.len() <= MAX_SETTINGS_BYTES);
        let settings = parse_for(HotkeyPlatform::Windows, &text);
        assert_eq!(settings.future_schema_version(), Some(2));
        assert_eq!(settings.display_mode, DisplayMode::Expanded);

        let path = std::env::temp_dir().join(format!(
            "pipit-settings-future-window-{}.conf",
            std::process::id()
        ));
        fs::write(&path, &text).unwrap();
        let mut loaded = AppSettings::load_from(Some(path.clone()));
        loaded.display_mode = DisplayMode::Compact;
        let error = loaded.save().unwrap_err();
        assert!(error.contains("schema_version=2"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn oversized_settings_and_future_files_are_not_overwritten() {
        let mut future = String::from("schema_version=2\nfuture_only_key=keep-me\n");
        while future.len() <= MAX_SETTINGS_BYTES {
            future.push_str("# padding line to exceed the settings size limit\n");
        }
        let parsed_future = parse_for(HotkeyPlatform::Windows, &future);
        assert_eq!(parsed_future.future_schema_version(), Some(2));

        let mut oversized = String::from("schema_version=1\nui.display_mode=compact\n");
        while oversized.len() <= MAX_SETTINGS_BYTES {
            oversized.push_str("# padding line to exceed the settings size limit\n");
        }
        let parsed = parse_for(HotkeyPlatform::Windows, &oversized);
        assert_eq!(parsed.future_schema_version(), None);
        assert_eq!(
            parsed.display_mode,
            DisplayMode::Expanded,
            "oversized files fall back to defaults in memory"
        );

        let path = std::env::temp_dir().join(format!(
            "pipit-settings-oversized-{}.conf",
            std::process::id()
        ));
        fs::write(&path, &oversized).unwrap();
        let mut loaded = AppSettings::load_from(Some(path.clone()));
        loaded.display_mode = DisplayMode::Compact;
        let error = loaded.save().unwrap_err();
        assert!(error.contains("超过"), "{error}");
        assert!(error.contains("未覆盖"), "{error}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            oversized,
            "an oversized settings file must survive untouched"
        );
        let _ = fs::remove_file(&path);
    }
}
