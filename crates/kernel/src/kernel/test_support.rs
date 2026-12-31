//! Shared fixtures for kernel unit tests.

use crate::commands::{Action, SearchResult};
use crate::settings::AppSettings;
use pipit_protocol::LauncherItem;
use pipit_protocol::detail::{
    DetailBlock, DynamicActionSpec, DynamicDetail, DynamicDetailAction, NoticeTone,
};
use pipit_protocol::hotkey::HotkeyPlatform as HotkeySpecPlatform;
use pipit_protocol::hotkey::HotkeySpec;

pub fn windows_spec(text: &str) -> HotkeySpec {
    HotkeySpec::parse(HotkeySpecPlatform::Windows, text).unwrap()
}

pub fn macos_spec(text: &str) -> HotkeySpec {
    HotkeySpec::parse(HotkeySpecPlatform::MacOs, text).unwrap()
}

pub fn test_kernel_state() -> crate::kernel::state::KernelState {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64},
    };

    use crate::kernel::state::{KernelState, SearchBackend};

    KernelState {
        backend: SearchBackend::Demo(Vec::new()),
        current_results: Vec::new(),
        full_results: Vec::new(),
        scope_registry: crate::scopes::ScopeRegistry::default(),
        active_scope_id: "all".into(),
        visible_primary_scope_ids: Vec::new(),
        visible_sub_scope_ids: Vec::new(),
        more_scopes: Default::default(),
        source_hints: Default::default(),
        action_options: Vec::new(),
        action_panel: None,
        query: String::new(),
        active_tool: None,
        selected_key: None,
        status_hint: String::new(),
        frecency: crate::frecency::Frecency::default(),
        search_history: crate::search_history::SearchHistory::default(),
        settings: AppSettings::default(),
        perf: crate::perf_monitor::PerfMonitor::new(),
        hotkey_warning: None,
        content_generation: Arc::new(AtomicU64::new(0)),
        content_cancel: Arc::new(AtomicBool::new(false)),
        clipboard_entries: Vec::new(),
        clipboard_sequence: 0,
        clipboard_persist: false,
        runtime_error: None,
        active_page: None,
        installed_plugins: Vec::new(),
        bundled_warning: None,
        plugin_settings_cache: Default::default(),
        plugin_runtime: crate::plugin_runtime::PluginRuntimeManager::new(),
        plugin_service: crate::plugin_runtime::PluginServiceHandle::stopped_for_test(),
        dynamic_plugin_owner: None,
        dynamic_plugin_scope_id: String::new(),
        dynamic_plugin_query: String::new(),
        dynamic_plugin_items: Vec::new(),
        dynamic_plugin_error: None,
        plugin_query_generation: 0,
        dynamic_query_debounce: Default::default(),
        dynamic_query_cache: crate::dynamic_query::DynamicQueryCache::new(),
        inline_query: Default::default(),
        full_results_query: String::new(),
        full_results_scope: String::new(),
        content_hit_count: 0,
        content_hits: Vec::new(),
        last_file_refresh: None,
        file_refresh_in_flight: Arc::new(AtomicBool::new(false)),
        last_app_refresh: None,
        app_refresh_in_flight: Arc::new(AtomicBool::new(false)),
        volatile_refresh_in_flight: Arc::new(AtomicBool::new(false)),
    }
}

pub fn result(action: Action, title: &str) -> SearchResult {
    SearchResult {
        item: LauncherItem {
            id: 1,
            title: title.into(),
            subtitle: String::new(),
            description: String::new(),
            group: String::new(),
            icon_text: "T".into(),
            icon_kind: "file".into(),
            accent: 0,
            shortcut: String::new(),
            icon: None,
            is_header: false,
        },
        action,
        plugin_id: None,
        telemetry_id: None,
        secondary_actions: Vec::new(),
    }
}

pub fn dynamic_item(id: &str, title: &str) -> pipit_protocol::rpc::DynamicPluginItem {
    pipit_protocol::rpc::DynamicPluginItem {
        id: id.into(),
        title: title.into(),
        subtitle: String::new(),
        icon_kind: "text".into(),
        action_kind: "copy_text".into(),
        action_value: title.into(),
        action_argument: String::new(),
        secondary_actions: Vec::new(),
        detail: None,
    }
}

pub fn v5_detail_package() -> crate::plugin_packages::PluginPackage {
    crate::plugin_packages::parse_package(
        "\
PIPIT-PLUGIN-V5
[plugin]
id = com.pipit.translate
name = 翻译
version = 0.1.0
runtime = native
host_api = ^3
query_timeout_ms = 3000
[permissions]
network = openapi.youdao.com
secrets = true
[setting.appkey]
label = AppKey
type = string
required = true
[setting.appsecret]
label = AppSecret
type = secret
required = true
[scope.translate]
label = 翻译
keywords = fy
surfaces = suggest
[scope.to-zh]
label = 译为中文
[command.ping]
title = Ping
action = copy_text
value = pong
",
    )
    .expect("valid v5 dynamic detail package")
}

pub fn v5_detail_plugin(enabled: bool) -> crate::plugin_packages::InstalledPlugin {
    crate::plugin_packages::InstalledPlugin {
        package: v5_detail_package(),
        enabled,
        bundled: false,
        bundled_policy: None,
    }
}

pub fn detail_spec(label: &str, kind: &str, value: &str, argument: &str) -> DynamicActionSpec {
    DynamicActionSpec {
        label: label.into(),
        action_kind: kind.into(),
        action_value: value.into(),
        action_argument: argument.into(),
    }
}

pub fn sample_dynamic_detail() -> DynamicDetail {
    DynamicDetail {
        title: "你好 → Hello".into(),
        subtitle: "有道翻译".into(),
        blocks: vec![
            DetailBlock::Heading {
                text: "译文".into(),
            },
            DetailBlock::Paragraph {
                text: "Hello\nworld".into(),
            },
            DetailBlock::KeyValue {
                key: "源语言".into(),
                value: "中文".into(),
                copyable: false,
            },
            DetailBlock::List {
                title: Some("语种".into()),
                items: vec!["英语".into(), "日语".into()],
            },
            DetailBlock::Copyable {
                label: "译文".into(),
                text: "Hello".into(),
            },
            DetailBlock::Notice {
                tone: NoticeTone::Warning,
                text: "提示".into(),
            },
        ],
        actions: vec![
            DynamicDetailAction {
                spec: detail_spec("复制译文", "copy_text", "Hello", ""),
                primary: true,
            },
            DynamicDetailAction {
                spec: detail_spec("译为中文", "enter_scope", "to-zh", ""),
                primary: false,
            },
            DynamicDetailAction {
                spec: detail_spec("重试", "retry_query", "", ""),
                primary: false,
            },
        ],
    }
}

pub fn local_results(count: u64) -> Vec<SearchResult> {
    (0..count)
        .map(|index| {
            let mut item = result(Action::CopyText("x".into()), &format!("本地结果 {index}"));
            item.item.id = 100 + index;
            item.item.group = "应用".into();
            item
        })
        .collect()
}

pub fn all_resolved(query: &str) -> crate::scopes::ResolvedQuery {
    crate::scopes::ResolvedQuery {
        scope_id: "all".into(),
        effective_query: query.trim().to_owned(),
        inline_triggered: false,
    }
}

pub fn v5_translate_registry(enabled: bool) -> crate::scopes::ScopeRegistry {
    let pkg = crate::plugin_packages::parse_package(
        "\
PIPIT-PLUGIN-V5
[plugin]
id = com.pipit.translate
name = 翻译
version = 0.1.0
runtime = native
[scope.translate]
label = 翻译
keywords = fy, translate
surfaces = suggest
suggest_label = 翻译 “{query}”
suggest_priority = 80
",
    )
    .expect("valid v5 translate package");
    crate::scopes::ScopeRegistry::build(
        &[crate::plugin_packages::InstalledPlugin {
            package: pkg,
            enabled,
            bundled: false,
            bundled_policy: None,
        }],
        &AppSettings::default(),
    )
}
