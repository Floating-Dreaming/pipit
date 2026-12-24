use std::{collections::HashMap, fs, path::PathBuf};

use pipit_protocol::HotkeySpec;

use crate::plugins::BuiltinPluginId;
use crate::theme::ColorMode;

const MAX_SETTINGS_BYTES: usize = 64 * 1024;
pub const MIN_SUGGESTION_LIMIT: usize = 3;
pub const MAX_SUGGESTION_LIMIT: usize = 20;
pub const MIN_RESULT_LIMIT: usize = 10;
pub const MAX_RESULT_LIMIT: usize = 50;
pub const MIN_SECTION_LIMIT: usize = 3;
pub const MAX_SECTION_LIMIT: usize = 10;
pub const MAX_PINNED_SCOPE_OVERRIDES: usize = 64;
pub const MAX_SCOPE_ORDER: usize = 64;
pub const MAX_SCOPE_HOTKEYS: usize = 16;
pub const MAX_SCOPE_KEYWORD_OVERRIDES: usize = 32;
pub const MAX_TRAY_ITEM_OVERRIDES: usize = 64;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSettings {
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
    pub default_launch_behavior: LaunchBehavior,
    pub wechat_launch_behavior: LaunchBehavior,
    pub qq_launch_behavior: LaunchBehavior,
    pub suggestions: SuggestionSettings,
    pub results: SearchResultSettings,
    pub match_priority: Vec<MatchPriorityRule>,
    pub web_search: WebSearchSettings,
    pub plugins: PluginSettings,
    pub pinned_scopes: HashMap<String, bool>,
    pub scope_order: Vec<String>,
    pub scope_hotkeys: HashMap<String, HotkeySpec>,
    pub scope_keyword_overrides: HashMap<String, Vec<String>>,
    pub tray_item_overrides: HashMap<String, bool>,
    path: Option<PathBuf>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hotkey: HotkeySpec::default_alt_space(),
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
            default_launch_behavior: LaunchBehavior::FocusExisting,
            wechat_launch_behavior: LaunchBehavior::FocusExisting,
            qq_launch_behavior: LaunchBehavior::FocusExisting,
            suggestions: SuggestionSettings::default(),
            results: SearchResultSettings::default(),
            match_priority: default_match_priority(),
            web_search: WebSearchSettings::default(),
            plugins: PluginSettings::default(),
            pinned_scopes: HashMap::new(),
            scope_order: Vec::new(),
            scope_hotkeys: HashMap::new(),
            scope_keyword_overrides: HashMap::new(),
            tray_item_overrides: HashMap::new(),
            path: None,
        }
    }
}

impl AppSettings {
    pub fn load() -> Self {
        let path = state_path();
        let mut settings = path
            .as_deref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| parse(&text))
            .unwrap_or_default();
        settings.path = path;
        settings
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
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
    if text.len() > MAX_SETTINGS_BYTES {
        return AppSettings::default();
    }
    let mut settings = AppSettings::default();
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
        match key {
            "hotkey" => {
                if let Ok(spec) = HotkeySpec::parse(value) {
                    settings.hotkey = spec;
                }
            }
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
                } else if let Some(scope_id) = key.strip_prefix("scope_hotkey.")
                    && is_valid_scope_key(scope_id)
                    && settings.scope_hotkeys.len() < MAX_SCOPE_HOTKEYS
                    && let Ok(spec) = HotkeySpec::parse(value)
                    && spec.is_valid()
                {
                    settings.scope_hotkeys.insert(scope_id.to_owned(), spec);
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
    settings
}

pub fn serialize(settings: &AppSettings) -> String {
    let mut lines = vec![
        "# Pipit settings (key=value)".to_owned(),
        format!("hotkey={}", settings.hotkey.canonical()),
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
    ];
    if let Some(spec) = pipit_system_settings::active() {
        lines.push(format!(
            "plugin.{}={}",
            spec.id, settings.plugins.system_settings
        ));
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
        lines.push(format!(
            "scope_hotkey.{key}={}",
            settings.scope_hotkeys[key].canonical()
        ));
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
    pipit_platform_windows::paths::current().map(|paths| paths.settings_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_settings_and_preserves_defaults_for_missing_keys() {
        let settings = AppSettings {
            hotkey: HotkeySpec::parse("Ctrl+Shift+K").unwrap(),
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
            scope_hotkeys: HashMap::from([
                ("files".to_owned(), HotkeySpec::parse("Alt+F").unwrap()),
                (
                    "content".to_owned(),
                    HotkeySpec::parse("Ctrl+Shift+F").unwrap(),
                ),
            ]),
            ..Default::default()
        };

        let encoded = serialize(&settings);
        let decoded = parse(&encoded);
        assert_eq!(decoded, settings);
    }

    #[test]
    fn hotkey_settings_read_platform_aliases_and_persist_canonical_tokens() {
        let parsed = parse(
            "hotkey=Option+Space\nscope_hotkey.files=Control+Shift+P\nscope_hotkey.apps=Win+Q\nscope_hotkey.content=Command+Shift+F\n",
        );
        assert_eq!(parsed.hotkey, HotkeySpec::parse("Alt+Space").unwrap());
        assert_eq!(
            parsed.scope_hotkeys["files"],
            HotkeySpec::parse("Ctrl+Shift+P").unwrap()
        );
        assert_eq!(
            parsed.scope_hotkeys["apps"],
            HotkeySpec::parse("Meta+Q").unwrap()
        );
        assert_eq!(
            parsed.scope_hotkeys["content"],
            HotkeySpec::parse("Meta+Shift+F").unwrap()
        );

        let encoded = serialize(&parsed);
        assert!(encoded.contains("hotkey=Alt+Space\n"));
        assert!(encoded.contains("scope_hotkey.content=Shift+Meta+F\n"));
        assert!(encoded.contains("scope_hotkey.files=Ctrl+Shift+P\n"));
        assert!(encoded.contains("scope_hotkey.apps=Meta+Q\n"));
        assert!(
            !encoded.contains("Command+")
                && !encoded.contains("Option+")
                && !encoded.contains("Win+")
        );
        assert_eq!(parse(&encoded), parsed);
    }

    #[test]
    fn ignores_malformed_lines_and_clamps_result_limits() {
        let parsed = parse(
            "# comment\ninvalid line\nhotkey=Space\nsuggestions.limit=999\nresults.limit=999\nresults.section_limit=1\nplugin.unknown=false\nplugin.builtin.units=false\nsuggestions.folders=off\n",
        );
        assert_eq!(parsed.hotkey, HotkeySpec::default_alt_space());
        assert_eq!(parsed.suggestions.limit, MAX_SUGGESTION_LIMIT);
        assert_eq!(parsed.results.limit, MAX_RESULT_LIMIT);
        assert_eq!(parsed.results.section_limit, MIN_SECTION_LIMIT);
        assert!(!parsed.plugins.units);
        assert!(!parsed.suggestions.folders);
        assert!(parsed.single_click_open);
    }

    #[test]
    fn persists_the_injected_system_settings_plugin_switch() {
        let Some(spec) = pipit_system_settings::active() else {
            return;
        };
        let mut settings = AppSettings::default();
        settings.plugins.system_settings = false;
        let encoded = serialize(&settings);
        assert!(
            encoded
                .lines()
                .any(|line| line == format!("plugin.{}=false", spec.id)),
            "serialized settings must contain the injected plugin key: {encoded}"
        );
        let decoded = parse(&encoded);
        assert!(!decoded.plugins.system_settings);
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
}
