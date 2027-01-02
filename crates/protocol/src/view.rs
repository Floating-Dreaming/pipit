//! UI-agnostic view models exchanged between core/catalog/launcher and UI shells.

use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

/// One clipboard image entry. The PNG is staged on disk under the bounded
/// session image directory; the kernel never reads the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardImageInfo {
    pub file: PathBuf,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub fingerprint: u64,
    pub thumbnail: Option<IconImage>,
}

/// Payload of one clipboard history entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardPayload {
    Text { text: String },
    Image(ClipboardImageInfo),
}

/// Why a captured clipboard image was not recorded. Closed set carrying no
/// pixels or paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardSkipReason {
    TooLarge,
    Unsupported,
}

impl ClipboardSkipReason {
    /// Status-bar text shown when an image capture is skipped.
    pub fn message(self) -> &'static str {
        match self {
            Self::TooLarge => "图片过大，未记录",
            Self::Unsupported => "图片格式不支持，未记录",
        }
    }
}

/// One committed clipboard text update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardText {
    pub sequence: u64,
    pub text: String,
}

/// One committed clipboard capture handed to the application.
///
/// Images are staged under the bounded session image directory; `Skipped`
/// reports a rejected image without carrying pixels or paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardCapture {
    Text(ClipboardText),
    Image(ClipboardImageInfo),
    Skipped(ClipboardSkipReason),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LauncherItem {
    pub id: u64,
    pub title: String,
    pub subtitle: String,
    pub description: String,
    pub group: String,
    pub icon_text: String,
    pub icon_kind: String,
    pub accent: u8,
    pub shortcut: String,
    pub icon: Option<IconImage>,
    pub is_header: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiAction {
    pub title: String,
    pub subtitle: String,
    pub icon_text: String,
    pub icon_kind: String,
    pub accent: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageActionItem {
    pub key: String,
    pub label: String,
    pub primary: bool,
    pub danger: bool,
    pub align_right: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRowItem {
    pub id: u64,
    pub title: String,
    pub subtitle: String,
    pub icon_kind: String,
    pub icon_text: String,
    pub accent: u8,
    pub selected: bool,
    pub pinned: bool,
    /// True when the row's content cannot be shown inline (long text, image)
    /// and activating it opens the clipboard preview dialog.
    pub previewable: bool,
    pub icon: Option<IconImage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageDiffLineItem {
    pub old_line: String,
    pub new_line: String,
    pub marker: String,
    pub text: String,
    pub tone: String,
}

/// Read-only text block rendered inside a host-owned page (for example the
/// dynamic detail page). `kind` is one of `heading`, `paragraph`,
/// `key_value`, `list`, `copyable`, `notice`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LauncherPageBlock {
    pub kind: String,
    pub label: String,
    pub title: String,
    pub text: String,
    pub tone: String,
    pub copyable: bool,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LauncherPage {
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    pub input_a: String,
    pub input_b: String,
    pub output: String,
    pub filter: String,
    pub placeholder_a: String,
    pub placeholder_b: String,
    pub placeholder_filter: String,
    pub status: String,
    pub note: String,
    pub primary_key: String,
    pub output_is_error: bool,
    pub actions: Vec<PageActionItem>,
    pub rows: Vec<PageRowItem>,
    pub diff_lines: Vec<PageDiffLineItem>,
    pub blocks: Vec<LauncherPageBlock>,
    pub preview_image: Option<IconImage>,
    pub persist_enabled: bool,
    pub diff_added: usize,
    pub diff_removed: usize,
    pub selected_row: i32,
}

/// Page kind used for the host-rendered V5 dynamic detail page.
pub const PLUGIN_DYNAMIC_DETAIL_PAGE_KIND: &str = "plugin_dynamic_detail";

impl Default for LauncherPage {
    fn default() -> Self {
        Self {
            kind: String::new(),
            title: String::new(),
            subtitle: String::new(),
            input_a: String::new(),
            input_b: String::new(),
            output: String::new(),
            filter: String::new(),
            placeholder_a: String::new(),
            placeholder_b: String::new(),
            placeholder_filter: String::new(),
            status: String::new(),
            note: String::new(),
            primary_key: String::new(),
            output_is_error: false,
            actions: Vec::new(),
            rows: Vec::new(),
            diff_lines: Vec::new(),
            blocks: Vec::new(),
            preview_image: None,
            persist_enabled: false,
            diff_added: 0,
            diff_removed: 0,
            selected_row: -1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentHit {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub line_number: usize,
    pub snippet: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub group: String,
    pub is_directory: bool,
    pub is_app: bool,
    pub icon: Option<IconImage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowHit {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessHit {
    pub pid: u32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsSuggestionsState {
    pub installed_apps: bool,
    pub builtin_tools: bool,
    pub system_commands: bool,
    pub folders: bool,
    pub pipit_commands: bool,
    pub recent_files: bool,
    pub clipboard: bool,
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsPluginItem {
    pub id: String,
    pub name: String,
    pub description: String,
    pub runtime: String,
    pub keywords: String,
    pub enabled: bool,
    pub icon_kind: String,
    pub icon_text: String,
    pub accent: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsScopeItem {
    pub id: String,
    pub label: String,
    pub source_label: String,
    pub keywords: String,
    pub icon_kind: String,
    pub icon_accent: u8,
    pub pinned: bool,
    pub hotkey: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsPriorityItem {
    pub id: String,
    pub label: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsDefaultSourceItem {
    pub key: String,
    pub label: String,
    pub description: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsQuickLinkItem {
    pub keyword: String,
    pub title: String,
    pub url_template: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiThemePalette {
    pub is_light: bool,
    pub liquid_glass: bool,
    pub frosted: bool,
    pub shadow: bool,
    pub panel_bg: u32,
    pub panel_bg_bottom: u32,
    pub sidebar_bg: u32,
    pub header_bg: u32,
    pub footer_bg: u32,
    pub card_bg: u32,
    pub card_hover: u32,
    pub card_border: u32,
    pub input_bg: u32,
    pub input_border: u32,
    pub row_selected: u32,
    pub row_hover: u32,
    pub pill_bg: u32,
    pub pill_active_bg: u32,
    pub pill_active_border: u32,
    pub popup_bg: u32,
    pub panel_border: u32,
    pub divider: u32,
    pub glass_rim_top: u32,
    pub glass_rim_bottom: u32,
    pub glass_sheen: u32,
    pub shadow_color: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
    pub text_muted: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_text: u32,
    pub accent_soft: u32,
    pub danger_bg: u32,
    pub danger_hover: u32,
    pub danger_border: u32,
    pub danger_text: u32,
    pub success_text: u32,
    pub warning_text: u32,
    pub scrollbar_thumb: u32,
    pub scrollbar_thumb_hover: u32,
    pub panel_radius: f32,
    pub row_radius: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchScopeChipItem {
    pub key: String,
    pub label: String,
    pub count: usize,
    pub active: bool,
    pub empty: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsThemeItem {
    pub id: String,
    pub name: String,
    pub description: String,
    pub source: String,
    pub accent: u32,
    pub preview_bg: u32,
    pub is_light: bool,
    pub active: bool,
    pub icon_kind: String,
    pub icon_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsPluginSettingItem {
    pub plugin_id: String,
    pub key: String,
    pub label: String,
    pub description: String,
    pub setting_type: String,
    pub value: String,
    pub options: Vec<String>,
    pub option_labels: Vec<String>,
    pub placeholder: String,
    pub secret: bool,
    pub has_secret: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PerfMonitorSnapshot {
    pub private_ws_mb: f32,
    pub working_set_mb: f32,
    pub private_commit_mb: f32,
    pub tree_ws_mb: f32,
    pub cpu_percent: f32,
    pub handles: u32,
    pub uptime_text: String,
    pub query_last_ms: f32,
    pub query_avg_ms: f32,
    pub query_p95_ms: f32,
    pub total_queries: u64,
    pub apps_count: usize,
    pub files_count: usize,
    pub folders_count: usize,
    pub commands_count: usize,
    pub plugin_commands_count: usize,
    pub clipboard_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayQuickItem {
    pub id: String,
    pub title: String,
    pub source: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsInstalledPluginItem {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub kind: String,
    pub kind_label: String,
    pub runtime: String,
    pub host_api: String,
    pub permissions_summary: String,
    /// OS-level permission problems (for example missing macOS Full Disk
    /// Access) that prevent this plugin's declared capabilities from working.
    /// Non-empty plugins are auto-disabled and show a warning in 插件中心.
    pub permission_issue: String,
    pub commands_summary: String,
    pub scopes_summary: String,
    pub pages_summary: String,
    pub has_theme: bool,
    pub enabled: bool,
    pub bundled: bool,
    pub bundled_optional: bool,
    pub icon_kind: String,
    pub icon_text: String,
    pub accent: u8,
    pub icon: Option<IconImage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsRestorableBundledPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsWebSearchState {
    pub enabled: bool,
    pub show_in_results: bool,
    pub edge_bing: bool,
    pub google: bool,
    pub baidu: bool,
    pub github: bool,
    pub wiki: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsSnapshot {
    pub compact_mode: bool,
    pub color_mode: String,
    pub liquid_glass: bool,
    pub frosted: bool,
    pub shadow: bool,
    pub active_theme: String,
    pub themes: Vec<SettingsThemeItem>,
    pub suggestions: SettingsSuggestionsState,
    pub result_limit: usize,
    pub section_limit: usize,
    pub scope_tabs_min_results: usize,
    pub match_priority: Vec<SettingsPriorityItem>,
    pub single_click_open: bool,
    pub hide_on_focus_lost: bool,
    pub preserve_session: bool,
    pub auto_start: bool,
    pub tray_items: Vec<TrayQuickItem>,
    pub search_history_enabled: bool,
    pub search_history_count: usize,
    pub builtin_extensions_count: usize,
    pub functional_plugins_count: usize,
    pub wechat_focus_existing: bool,
    pub qq_focus_existing: bool,
    pub default_focus_existing: bool,
    pub apps_enabled: bool,
    pub files_enabled: bool,
    pub web_search: SettingsWebSearchState,
    pub current_hotkey: String,
    pub plugins: Vec<SettingsPluginItem>,
    pub installed_plugins: Vec<SettingsInstalledPluginItem>,
    pub restorable_bundled_plugins: Vec<SettingsRestorableBundledPlugin>,
    pub plugin_settings: Vec<SettingsPluginSettingItem>,
    pub clipboard_enabled: bool,
    pub clipboard_persist: bool,
    pub clipboard_page: bool,
    pub transforms_enabled: bool,
    pub calculator_enabled: bool,
    pub units_enabled: bool,
    pub windows_enabled: bool,
    pub processes_enabled: bool,
    pub system_enabled: bool,
    pub system_settings_enabled: bool,
    pub system_settings_plugin_id: String,
    pub folders: Vec<String>,
    pub hide_empty_tabs: bool,
    pub source_hints: bool,
    pub update_auto_check: bool,
    pub scopes: Vec<SettingsScopeItem>,
    pub default_search_sources: Vec<SettingsDefaultSourceItem>,
    pub quicklinks: Vec<SettingsQuickLinkItem>,
    pub keyword_conflicts_summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsHotkeyPreset {
    /// Physical platform-native token sent back when the preset is clicked.
    pub spec: String,
    /// Platform-specific display label for the preset button.
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsHotkeySnapshot {
    pub canonical: String,
    pub registered: bool,
    pub status_text: String,
    pub warning: String,
    pub presets: Vec<SettingsHotkeyPreset>,
    pub recording: bool,
}

/// Plain summary of an update check, safe to carry through UI events (no
/// install paths, hashes, or asset URLs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateCheckSummary {
    pub current_version: String,
    pub latest_version: String,
    pub tag: String,
    pub available: bool,
    /// Number of installed files that would be staged from the update bundle.
    pub file_count: usize,
    /// Size in bytes of the bundle archive to download (0 when nothing to do).
    pub total_bytes: u64,
}

/// Summary of a successfully staged update, safe to carry through UI events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInstallSummary {
    pub version: String,
    pub files: usize,
}

/// UI-facing state of the in-app updater controls on the About page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateUiSnapshot {
    /// Status/progress/error line shown above the update buttons.
    pub status: String,
    /// True when this platform can check for updates and controls are usable.
    pub supported: bool,
    /// True when this platform can download and apply updates in-app; when
    /// false, an available update opens the GitHub Releases download page.
    pub in_app_install: bool,
    /// True while a check or download runs on a background thread.
    pub busy: bool,
    /// True when a newer version was found and can be downloaded.
    pub available: bool,
    /// True while the update bundle is downloading and planned files are staging.
    pub downloading: bool,
    /// True when the update is staged and only needs a restart to apply.
    pub staged: bool,
    /// True when `status` describes a failure.
    pub error: bool,
}

/// UI-facing settings snapshot with hotkey registration state, presets and
/// the runtime update state shown on the About page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsUiSnapshot {
    pub base: SettingsSnapshot,
    pub hotkey: SettingsHotkeySnapshot,
    pub bundled_warning: String,
    pub update: UpdateUiSnapshot,
}
