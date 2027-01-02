//! Settings snapshot building.
//!
//! Builds the plain `SettingsSnapshot` view-model from kernel state. Host
//! facts that require shell/platform queries (clipboard watcher presence,
//! auto-start registration, hotkey guard/recording status) are passed in by
//! the shell as [`SettingsHostFacts`].
//! Hotkey label/preset helpers are pure presentation functions.

use pipit_protocol::hotkey::HotkeySpec;
use pipit_protocol::hotkey_presentation::{HotkeyPlatform, hotkey_label_for, hotkey_presets_for};
use pipit_protocol::view::SettingsSnapshot as BaseSettingsSnapshot;
use pipit_protocol::view::{
    SettingsDefaultSourceItem, SettingsHotkeyPreset, SettingsHotkeySnapshot,
    SettingsInstalledPluginItem, SettingsPluginItem, SettingsPluginSettingItem,
    SettingsPriorityItem, SettingsQuickLinkItem, SettingsRestorableBundledPlugin,
    SettingsScopeItem, SettingsSuggestionsState, SettingsThemeItem,
    SettingsUiSnapshot as SettingsSnapshot, SettingsWebSearchState, UpdateUiSnapshot,
};

use crate::bundled_plugins;
use crate::file_index;
use crate::plugin_packages;
use crate::plugins::builtin_plugins;
use crate::settings::{DisplayMode, LaunchBehavior};
use crate::theme;
use crate::tray_menu;

use super::state::{KernelState, SearchBackend};

/// Host facts gathered by the shell that the kernel cannot query itself.
pub struct SettingsHostFacts {
    pub clipboard_enabled: bool,
    pub auto_start_enabled: bool,
    pub hotkey_registered: bool,
    pub hotkey_recording: bool,
    /// Runtime updater phase owned by the shell, rendered on the About page.
    pub update: UpdateUiSnapshot,
}

pub fn hotkey_snapshot_for(
    platform: HotkeyPlatform,
    spec: HotkeySpec,
    registered: bool,
    warning: Option<&str>,
    recording: bool,
) -> SettingsHotkeySnapshot {
    let warning_text = warning.unwrap_or_default().to_owned();
    let status_text = if registered {
        "当前已注册".to_owned()
    } else if warning_text.is_empty() {
        "当前未注册".to_owned()
    } else {
        "当前未注册 · 热键不可用".to_owned()
    };
    let presets = hotkey_presets_for(platform)
        .into_iter()
        .map(|preset| SettingsHotkeyPreset {
            spec: preset.spec.canonical(),
            label: preset.label,
        })
        .collect();
    SettingsHotkeySnapshot {
        canonical: spec.canonical(),
        registered,
        status_text,
        warning: warning_text,
        presets,
        recording,
    }
}

pub fn build_settings_snapshot_for(
    state: &KernelState,
    host: &SettingsHostFacts,
) -> SettingsSnapshot {
    let quicklinks = match &state.backend {
        SearchBackend::Commands(catalog) => catalog
            .quicklinks()
            .entries()
            .iter()
            .map(|link| SettingsQuickLinkItem {
                keyword: link.keyword.clone(),
                title: link.title.clone(),
                url_template: link.url_template.clone(),
            })
            .collect(),
        SearchBackend::Demo(_) => Vec::new(),
    };
    let plugins = builtin_plugins()
        .iter()
        .map(|descriptor| SettingsPluginItem {
            id: descriptor.id.as_str().to_owned(),
            name: descriptor.name.to_owned(),
            description: descriptor.description.to_owned(),
            runtime: descriptor.runtime_label.to_owned(),
            keywords: descriptor.keywords_label.to_owned(),
            enabled: state.settings.plugins.is_enabled(descriptor.id),
            icon_kind: descriptor.icon_kind.to_owned(),
            icon_text: descriptor.icon_text.to_owned(),
            accent: descriptor.accent,
        })
        .collect();
    let raw_installed = state.installed_plugins.clone();
    // Retired host built-ins are owned solely by the bundled first-party
    // plugins; when a package is absent it is disabled everywhere (settings,
    // tray, catalog), never re-enabled through legacy settings flags.
    let developer_tools_enabled = state
        .installed_plugins
        .iter()
        .find(|plugin| plugin.package.id == "com.pipit.developer-tools")
        .is_some_and(|plugin| plugin.enabled);
    let system_tools_installed = state
        .installed_plugins
        .iter()
        .any(|plugin| plugin.package.id == "com.pipit.system-tools");
    let system_tools_enabled = state
        .installed_plugins
        .iter()
        .find(|plugin| plugin.package.id == "com.pipit.system-tools")
        .is_some_and(|plugin| plugin.enabled);
    let system_tools_plugin_id = if system_tools_installed {
        "com.pipit.system-tools".to_owned()
    } else {
        String::new()
    };
    let mut themes: Vec<SettingsThemeItem> = theme::builtin_themes()
        .iter()
        .map(|t| SettingsThemeItem {
            id: t.id.to_owned(),
            name: t.name.to_owned(),
            description: t.description.to_owned(),
            source: "内置".to_owned(),
            accent: t.accent,
            preview_bg: t.preview_bg,
            is_light: t.base == plugin_packages::ThemeBase::Light,
            active: state.settings.active_theme == t.id,
            icon_kind: t.icon_kind.to_owned(),
            icon_text: t.icon_text.to_owned(),
        })
        .collect();
    for p in &raw_installed {
        if let Some(t) = &p.package.theme {
            let (icon_kind, icon_text, _) = plugin_packages::plugin_visual(&p.package);
            let is_light = t.base == plugin_packages::ThemeBase::Light;
            let accent = t
                .accent
                .as_deref()
                .and_then(theme::parse_hex_argb)
                .unwrap_or(0xFF4C8DFF);
            let preview_bg = t
                .panel_bg
                .as_deref()
                .and_then(theme::parse_hex_argb)
                .unwrap_or(if is_light { 0xFFF8FAFC } else { 0xFF1B1B1F });
            themes.push(SettingsThemeItem {
                id: p.package.id.clone(),
                name: p.package.name.clone(),
                description: p.package.description.clone(),
                source: "插件".to_owned(),
                accent,
                preview_bg,
                is_light,
                active: state.settings.active_theme == p.package.id,
                icon_kind,
                icon_text,
            });
        }
    }
    let mut plugin_settings = Vec::new();
    let installed_plugins: Vec<_> = raw_installed
        .into_iter()
        .map(|installed| {
            let (icon_kind, icon_text, accent) = plugin_packages::plugin_visual(&installed.package);
            let bundled = installed.bundled;
            let bundled_optional =
                installed.bundled_policy == Some(bundled_plugins::BundledPolicy::Optional);
            let pkg = installed.package;
            let saved = state
                .plugin_settings_cache
                .get(&pkg.id)
                .cloned()
                .unwrap_or_else(|| plugin_packages::load_plugin_settings(&pkg.id));
            let secret_keys = state
                .plugin_runtime
                .secret_keys
                .get(&pkg.id)
                .cloned()
                .unwrap_or_else(|| plugin_packages::load_plugin_secret_keys(&pkg.id));
            let icon = state.plugin_runtime.icon_for(&pkg.id);
            for spec in &pkg.settings {
                let has_secret = spec.secret && secret_keys.contains(&spec.key);
                // Never echo decrypted secret values back into the Settings UI model.
                let value = if spec.secret {
                    String::new()
                } else {
                    saved
                        .get(&spec.key)
                        .cloned()
                        .unwrap_or_else(|| spec.default_value.clone())
                };
                plugin_settings.push(SettingsPluginSettingItem {
                    plugin_id: pkg.id.clone(),
                    key: spec.key.clone(),
                    label: spec.label.clone(),
                    description: spec.description.clone(),
                    setting_type: spec.setting_type.label().to_owned(),
                    value,
                    options: spec.setting_type.options(),
                    option_labels: spec
                        .setting_type
                        .options()
                        .into_iter()
                        .map(|option| plugin_setting_option_label(&option))
                        .collect(),
                    placeholder: spec.placeholder.clone(),
                    secret: spec.secret,
                    has_secret,
                });
            }
            let commands_summary = pkg
                .commands
                .iter()
                .map(|c| {
                    let sec_note = if c.secondary_actions.is_empty() {
                        String::new()
                    } else {
                        format!(" +{} 动作", c.secondary_actions.len())
                    };
                    if let Some(p) = &c.prefix {
                        format!("{p} · {} ({}){sec_note}", c.title, c.action.kind_label())
                    } else {
                        format!("{} ({}){sec_note}", c.title, c.action.kind_label())
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            let scopes_summary = pkg
                .scopes
                .iter()
                .map(|s| s.label.clone())
                .collect::<Vec<_>>()
                .join(" · ");
            let pages_summary = pkg
                .pages
                .iter()
                .map(|p| format!("{} ({})", p.title, p.kind.label()))
                .collect::<Vec<_>>()
                .join(" · ");
            let host_api = pkg.host_api.unwrap_or_default();
            let permissions_summary = pkg.permissions.summary();
            let permission_issue = crate::host::host()
                .plugin_permission_issues(&pkg.permissions)
                .join("；");
            let (display_name, display_description) =
                plugin_center_display_copy(&pkg.id, &pkg.name, &pkg.description);
            SettingsInstalledPluginItem {
                id: pkg.id,
                name: display_name,
                version: pkg.version,
                author: pkg.author,
                description: display_description,
                kind: pkg.kind.label().to_owned(),
                kind_label: pkg.kind.display_label().to_owned(),
                runtime: pkg.runtime.display_label().to_owned(),
                host_api,
                permissions_summary,
                permission_issue,
                commands_summary,
                scopes_summary,
                pages_summary,
                has_theme: pkg.theme.is_some(),
                enabled: installed.enabled,
                bundled,
                bundled_optional,
                icon_kind,
                icon_text,
                accent,
                icon,
            }
        })
        .collect();
    let restorable_bundled_plugins: Vec<SettingsRestorableBundledPlugin> =
        bundled_plugins::restorable_optional_packages()
            .into_iter()
            .map(|package| SettingsRestorableBundledPlugin {
                id: package.id,
                name: package.name,
                version: package.version,
            })
            .collect();
    let optional_bundled_count = installed_plugins
        .iter()
        .filter(|plugin| plugin.kind != "theme" && plugin.bundled)
        .filter(|plugin| {
            plugin.id != "com.pipit.developer-tools" && plugin.id != "com.pipit.system-tools"
        })
        .count();
    let functional_plugins_count = installed_plugins
        .iter()
        .filter(|plugin| plugin.kind != "theme" && !plugin.bundled)
        .count();
    let hotkey = state.settings.hotkey;
    let platform = HotkeyPlatform::current();
    SettingsSnapshot {
        base: BaseSettingsSnapshot {
            compact_mode: state.settings.display_mode == DisplayMode::Compact,
            color_mode: state.settings.color_mode.as_str().to_owned(),
            liquid_glass: state.settings.liquid_glass,
            frosted: state.settings.frosted,
            shadow: state.settings.shadow,
            active_theme: state.settings.active_theme.clone(),
            themes,
            suggestions: SettingsSuggestionsState {
                installed_apps: state.settings.suggestions.installed_apps,
                builtin_tools: state.settings.suggestions.builtin_tools,
                system_commands: state.settings.suggestions.system_commands,
                folders: state.settings.suggestions.folders,
                pipit_commands: state.settings.suggestions.pipit_commands,
                recent_files: state.settings.suggestions.recent_files,
                clipboard: state.settings.suggestions.clipboard,
                limit: state.settings.suggestions.limit,
            },
            result_limit: state.settings.results.limit,
            section_limit: state.settings.results.section_limit,
            scope_tabs_min_results: state.settings.scope_tabs_min_results,
            match_priority: state
                .settings
                .match_priority
                .iter()
                .map(|rule| SettingsPriorityItem {
                    id: rule.as_str().to_owned(),
                    label: rule.label().to_owned(),
                    description: rule.description().to_owned(),
                })
                .collect(),
            single_click_open: state.settings.single_click_open,
            hide_on_focus_lost: state.settings.hide_on_focus_lost,
            preserve_session: state.settings.preserve_session,
            auto_start: host.auto_start_enabled,
            tray_items: tray_menu::build_tray_quick_items(
                &state.settings,
                &state.installed_plugins,
            ),
            search_history_enabled: state.settings.search_history_enabled,
            search_history_count: state.search_history.len(),
            builtin_extensions_count: 6 + optional_bundled_count,
            functional_plugins_count,
            wechat_focus_existing: state.settings.wechat_launch_behavior
                == LaunchBehavior::FocusExisting,
            qq_focus_existing: state.settings.qq_launch_behavior == LaunchBehavior::FocusExisting,
            default_focus_existing: state.settings.default_launch_behavior
                == LaunchBehavior::FocusExisting,
            apps_enabled: state.settings.plugins.apps,
            files_enabled: state.settings.plugins.files,
            web_search: SettingsWebSearchState {
                enabled: state.settings.plugins.web_search,
                show_in_results: state.settings.web_search.show_in_results,
                edge_bing: state.settings.web_search.edge_bing,
                google: state.settings.web_search.google,
                baidu: state.settings.web_search.baidu,
                github: state.settings.web_search.github,
                wiki: state.settings.web_search.wiki,
            },
            current_hotkey: hotkey_label_for(platform, hotkey),
            plugins,
            installed_plugins,
            restorable_bundled_plugins,
            plugin_settings,
            clipboard_enabled: host.clipboard_enabled,
            clipboard_persist: state.clipboard_persist,
            clipboard_page: state.settings.plugins.clipboard_page,
            transforms_enabled: developer_tools_enabled,
            calculator_enabled: developer_tools_enabled,
            units_enabled: developer_tools_enabled,
            windows_enabled: state.settings.plugins.windows,
            processes_enabled: state.settings.plugins.processes,
            system_enabled: state.settings.plugins.system,
            system_settings_enabled: system_tools_enabled,
            system_settings_plugin_id: system_tools_plugin_id,
            folders: file_index::list_custom_folders(),
            hide_empty_tabs: state.settings.hide_empty_tabs,
            source_hints: state.settings.source_hints,
            update_auto_check: state.settings.update_auto_check,
            scopes: state
                .scope_registry
                .configurable_primary_scopes()
                .into_iter()
                .map(|sc| SettingsScopeItem {
                    id: sc.id.clone(),
                    label: sc.label.clone(),
                    source_label: sc.source.display_label().to_owned(),
                    keywords: sc.keywords.join(" / "),
                    icon_kind: sc.icon_kind.clone(),
                    icon_accent: sc.icon_accent,
                    pinned: sc.pinned,
                    hotkey: state
                        .settings
                        .scope_hotkeys
                        .get(&sc.id)
                        .map_or_else(String::new, |spec| hotkey_label_for(platform, *spec)),
                })
                .collect(),
            default_search_sources: crate::settings::DEFAULT_SEARCH_SOURCES
                .iter()
                .map(|spec| SettingsDefaultSourceItem {
                    key: spec.key.to_owned(),
                    label: spec.label.to_owned(),
                    description: spec.description.to_owned(),
                    enabled: state.settings.default_search_enabled(spec.key),
                })
                .collect(),
            quicklinks,
            keyword_conflicts_summary: state.scope_registry.keyword_conflicts_summary(),
        },
        hotkey: hotkey_snapshot_for(
            platform,
            hotkey,
            host.hotkey_registered,
            state.hotkey_warning.as_deref(),
            host.hotkey_recording,
        ),
        bundled_warning: state.bundled_warning.clone().unwrap_or_default(),
        update: host.update.clone(),
    }
}

fn plugin_center_display_copy(id: &str, name: &str, description: &str) -> (String, String) {
    match id {
        "com.pipit.web-search" => (
            "浏览器历史".to_owned(),
            "搜索本机浏览器历史记录；也可在对应分类中用 Google、Bing、百度等打开网页。".to_owned(),
        ),
        "com.pipit.developer-tools" => (
            "开发者工具".to_owned(),
            "计算、换算、编解码、生成，以及 JSON 格式化与文本对比。".to_owned(),
        ),
        "com.pipit.system-tools" => (
            "系统设置搜索".to_owned(),
            "搜索并打开当前系统的设置页。窗口、进程与电源动作在「系统工具」中管理。".to_owned(),
        ),
        "com.pipit.agent-sessions" => (
            name.to_owned(),
            "搜索 Codex、Claude Code 与 OpenCode 的本地会话，并按你的偏好打开。".to_owned(),
        ),
        "com.pipit.ide-projects" => (
            name.to_owned(),
            "搜索 VS Code、JetBrains、Zed 与 Sublime Text 的最近项目，并快速打开。".to_owned(),
        ),
        "com.pipit.translate" => (
            name.to_owned(),
            "在应用内翻译文本；需要填写你自己的有道智云密钥。".to_owned(),
        ),
        _ => (name.to_owned(), description.to_owned()),
    }
}

fn plugin_setting_option_label(value: &str) -> String {
    match value {
        "terminal" => "终端",
        "ide" => "IDE",
        "desktop" => "桌面端",
        "smart" => "智能选择",
        "zh-CHS" => "简体中文",
        "zh-CHT" => "繁体中文",
        "en" => "英语",
        "ja" => "日语",
        "ko" => "韩语",
        "fr" => "法语",
        "es" => "西班牙语",
        "auto" => "自动",
        "code" => "VS Code",
        "code-insiders" => "VS Code Insiders",
        "codium" => "VSCodium",
        "cursor" => "Cursor",
        "idea" => "IDEA",
        "idea64" => "IDEA 64 位",
        other => other,
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::test_support::test_kernel_state;
    use crate::update::UpdatePhase;
    use pipit_protocol::view::UpdateCheckSummary;

    fn host_facts(update: UpdateUiSnapshot) -> SettingsHostFacts {
        SettingsHostFacts {
            clipboard_enabled: false,
            auto_start_enabled: false,
            hotkey_registered: false,
            hotkey_recording: false,
            update,
        }
    }

    #[test]
    fn settings_snapshot_carries_update_auto_check_and_runtime_update_state() {
        let mut state = test_kernel_state();
        state.settings.update_auto_check = false;
        let phase = UpdatePhase::Available(UpdateCheckSummary {
            current_version: "0.10.0".to_owned(),
            latest_version: "0.11.0".to_owned(),
            tag: "v0.11.0".to_owned(),
            available: true,
            file_count: 2,
            total_bytes: 1024,
        });
        let snapshot = build_settings_snapshot_for(&state, &host_facts(phase.ui_snapshot()));
        assert!(!snapshot.base.update_auto_check);
        assert_eq!(snapshot.update, phase.ui_snapshot());
        assert!(snapshot.update.available);
        assert!(!snapshot.update.busy);
        assert!(
            snapshot
                .update
                .status
                .starts_with("发现新版本 v0.11.0（当前 v0.10.0）"),
            "{}",
            snapshot.update.status
        );

        state.settings.update_auto_check = true;
        let snapshot =
            build_settings_snapshot_for(&state, &host_facts(UpdatePhase::Idle.ui_snapshot()));
        assert!(snapshot.base.update_auto_check);
        assert_eq!(snapshot.update.status, "尚未检查更新");
        assert!(!snapshot.update.available && !snapshot.update.error);
    }

    #[test]
    fn plugin_setting_option_labels_are_human_readable() {
        assert_eq!(plugin_setting_option_label("terminal"), "终端");
        assert_eq!(plugin_setting_option_label("ide"), "IDE");
        assert_eq!(plugin_setting_option_label("desktop"), "桌面端");
        assert_eq!(plugin_setting_option_label("smart"), "智能选择");
        assert_eq!(plugin_setting_option_label("zh-CHS"), "简体中文");
        assert_eq!(plugin_setting_option_label("auto"), "自动");
        assert_eq!(plugin_setting_option_label("stable"), "stable");
    }
}
