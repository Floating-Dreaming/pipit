//! Unit tests for `shell::adapters`.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64},
};

use crate::dynamic_query::{DynamicQueryCache, DynamicQueryDebounce};
use crate::frecency::Frecency;
use crate::kernel::state::{ActivePage, KernelState, SearchBackend};
use crate::perf_monitor::PerfMonitor;
use crate::plugin_runtime::{PluginRuntimeManager, PluginServiceHandle};
use crate::scopes::ScopeRegistry;
use crate::search_history::SearchHistory;
use crate::settings::AppSettings;
use pipit_protocol::detail::DynamicDetail;

fn test_kernel_state() -> KernelState {
    crate::shell::host::install();
    KernelState {
        backend: SearchBackend::Demo(Vec::new()),
        current_results: Vec::new(),
        full_results: Vec::new(),
        scope_registry: ScopeRegistry::default(),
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
        frecency: Frecency::default(),
        search_history: SearchHistory::default(),
        settings: AppSettings::default(),
        perf: PerfMonitor::new(),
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
        plugin_runtime: PluginRuntimeManager::new(),
        plugin_service: PluginServiceHandle::start(|_| {}),
        dynamic_plugin_owner: None,
        dynamic_plugin_scope_id: String::new(),
        dynamic_plugin_query: String::new(),
        dynamic_plugin_items: Vec::new(),
        dynamic_plugin_error: None,
        plugin_query_generation: 0,
        dynamic_query_debounce: DynamicQueryDebounce::default(),
        dynamic_query_cache: DynamicQueryCache::new(),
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

fn compute_view_via_kernel(
    state: &mut KernelState,
    query: &str,
    mode: crate::dynamic_query::DynamicQueryMode,
) -> (
    Vec<pipit_protocol::LauncherItem>,
    Vec<crate::commands::SearchResult>,
    Vec<pipit_protocol::view::SearchScopeChipItem>,
    Vec<pipit_protocol::view::SearchScopeChipItem>,
    String,
    String,
) {
    let resolved = super::resolved_query_for_state(state, query);
    let show_home = query.trim().is_empty() && state.active_scope_id == "all";
    super::compute_scoped_view(state, query, &resolved, show_home, false, mode)
}

#[test]
fn content_scan_needle_is_gated_to_files_scopes_or_explicit_opt_in() {
    let mut state = test_kernel_state();
    // Global 全部: content is deep/tab-only by default -> no implicit scan.
    assert_eq!(super::content_scan_needle(&state, "code"), None);
    // Files / content tabs schedule the debounced content scan.
    for scope in ["files", "files:content"] {
        state.active_scope_id = scope.to_owned();
        assert_eq!(
            super::content_scan_needle(&state, "  code  "),
            Some("code".to_owned()),
            "active scope {scope} must trigger content scan"
        );
    }
    for scope in ["all", "apps", "clipboard", "files:folders"] {
        state.active_scope_id = scope.to_owned();
        assert_eq!(
            super::content_scan_needle(&state, "code"),
            None,
            "active scope {scope} must not scan content"
        );
    }
    // Opting 文件内容 into default search enables the scan in 全部.
    state
        .settings
        .set_default_search_source(crate::settings::DEFAULT_SEARCH_SOURCE_CONTENT, true);
    state.active_scope_id = "all".into();
    assert_eq!(
        super::content_scan_needle(&state, "code"),
        Some("code".to_owned())
    );
    state.settings.default_search_sources.clear();
    // An unscoped files keyword routes into the files branch and scans.
    assert_eq!(
        super::content_scan_needle(&state, "文件 报告"),
        Some("报告".to_owned())
    );
    // Too short, blank, explicit content queries and disabled files plugin
    // never schedule a query-level scan.
    state.active_scope_id = "files".into();
    assert_eq!(super::content_scan_needle(&state, "c"), None);
    assert_eq!(super::content_scan_needle(&state, "   "), None);
    assert_eq!(super::content_scan_needle(&state, "内容: code"), None);
    state.settings.plugins.files = false;
    assert_eq!(super::content_scan_needle(&state, "code"), None);
    state.settings.plugins.files = true;
    state.active_tool = Some(crate::kernel::state::ToolQueryContext {
        prefix: "base64 ".into(),
        label: "base64".into(),
        previous_query: String::new(),
        previous_scope_id: "all".into(),
    });
    assert_eq!(super::content_scan_needle(&state, "code"), None);
}

#[test]
fn clipboard_capture_clears_stale_more_scopes_and_source_hints() {
    let mut state = test_kernel_state();
    state.more_scopes.insert(901, "apps".to_owned());
    state.source_hints.insert(902, "files".to_owned());

    let (rows, selected) = crate::shell::events::clipboard::apply_clipboard_capture(
        &mut state,
        "captured text".to_owned(),
    );

    assert!(state.more_scopes.is_empty(), "more_scopes must be cleared");
    assert!(
        state.source_hints.is_empty(),
        "source_hints must be cleared"
    );
    assert_eq!(state.clipboard_entries.len(), 1);
    assert_eq!(state.clipboard_entries[0].text(), Some("captured text"));
    assert_eq!(state.clipboard_sequence, 1);
    assert_eq!(state.selected_key, selected);
    assert_eq!(rows.is_empty(), state.current_results.is_empty());
}

#[test]
fn dynamic_detail_result_key_uses_opening_result_not_zero() {
    let detail = DynamicDetail {
        title: String::new(),
        subtitle: String::new(),
        blocks: Vec::new(),
        actions: Vec::new(),
    };
    let page = Some(ActivePage::DynamicDetail {
        plugin_id: "com.example.plugin".to_owned(),
        plugin_name: "Example".to_owned(),
        result_key: 42,
        resolved_scope_id: "com.example.plugin:search".to_owned(),
        raw_scope_id: "search".to_owned(),
        query: "abc".to_owned(),
        detail,
        actions: Vec::new(),
        status: String::new(),
    });
    assert_eq!(super::dynamic_detail_result_key(&page), 42);
    assert_eq!(super::dynamic_detail_result_key(&None), 0);
}

#[test]
fn dynamic_detail_refresh_keeps_scope_label_title_fallback() {
    let registry = ScopeRegistry::default();
    let scope_label = super::dynamic_detail_scope_label(&registry, "files");
    assert_eq!(scope_label, "文件");
    assert_eq!(super::dynamic_detail_scope_label(&registry, "missing"), "");

    // A detail with an empty title falls back to the scope label, matching
    // the initial page build in `open_dynamic_detail`.
    let detail = DynamicDetail {
        title: "   ".to_owned(),
        subtitle: String::new(),
        blocks: Vec::new(),
        actions: Vec::new(),
    };
    let page = crate::kernel::plugins::dynamic_detail_page(
        "示例插件",
        &scope_label,
        &detail,
        &[],
        "示例插件 · Esc 返回",
    );
    assert_eq!(page.title, scope_label);
    assert_eq!(page.subtitle, "示例插件");
}

#[test]
fn missing_shortcut_target_requires_shortcut_extension_and_missing_error() {
    let shortcut = std::path::Path::new(r"C:\Users\Yang\Desktop\Ghost.lnk");
    assert!(super::missing_shortcut_target(
        shortcut,
        true,
        "ShellExecuteW failed to run path (code 2)"
    ));
    assert!(super::missing_shortcut_target(
        shortcut,
        true,
        "shortcut target does not exist"
    ));
    assert!(!super::missing_shortcut_target(
        shortcut,
        false,
        "shortcut target does not exist"
    ));
    assert!(!super::missing_shortcut_target(
        std::path::Path::new(r"C:\docs\report.pdf"),
        true,
        "path does not exist"
    ));
    assert!(!super::missing_shortcut_target(
        shortcut,
        true,
        "access denied (code 5)"
    ));
}

#[cfg(windows)]
#[test]
fn secrets_file_encrypts_with_dpapi_and_never_stores_plaintext() {
    crate::shell::host::install();
    let path = std::env::temp_dir().join(format!(
        "pipit-plugin-secret-test-{}.secrets.dat",
        std::process::id()
    ));
    let mut map = std::collections::HashMap::new();
    map.insert("token".to_owned(), "top-secret-token-xyz".to_owned());
    pipit_kernel::plugin_packages::save_secrets_file(&path, &map).expect("save encrypted secrets");
    let raw = std::fs::read(&path).expect("read encrypted secrets");
    assert!(raw.starts_with(pipit_kernel::plugin_packages::SECRETS_MAGIC));
    assert!(!raw.windows(20).any(|w| w == b"top-secret-token-xyz"));
    assert_eq!(pipit_kernel::plugin_packages::load_secrets_file(&path), map);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn deferred_hide_runs_after_state_borrow_is_released() {
    let state = std::cell::RefCell::new(0u32);
    let hidden = std::cell::Cell::new(false);
    let handled = super::defer_hide_after_borrow(
        &state,
        |value| {
            *value += 1;
            (true, true)
        },
        || {
            // hide() 会同步 emit SettingsCancelHotkeyRecording，其处理器再次借用 AppState。
            *state.borrow_mut() += 10;
            hidden.set(true);
        },
    );
    assert!(handled);
    assert!(hidden.get());
    assert_eq!(*state.borrow(), 11);
}

#[test]
fn deferred_hide_is_skipped_when_unhandled_or_not_requested() {
    let state = std::cell::RefCell::new(0u32);
    let hidden = std::cell::Cell::new(false);
    assert!(super::defer_hide_after_borrow(
        &state,
        |_| (true, false),
        || hidden.set(true)
    ));
    assert!(!hidden.get());
    assert!(!super::defer_hide_after_borrow(
        &state,
        |_| (false, true),
        || hidden.set(true)
    ));
    assert!(!hidden.get());
}

#[test]
fn fill_query_colon_token_becomes_tool_prefix() {
    assert_eq!(
        crate::shell::adapters::fill_query_tool_token("g:"),
        Some(("g:".to_owned(), "Google".to_owned()))
    );
    assert_eq!(
        crate::shell::adapters::fill_query_tool_token("b: "),
        Some(("b:".to_owned(), "Bing".to_owned()))
    );
    assert_eq!(
        crate::shell::adapters::fill_query_tool_token("bd:"),
        Some(("bd:".to_owned(), "百度".to_owned()))
    );
    assert_eq!(
        crate::shell::adapters::fill_query_tool_token("gh:"),
        Some(("gh:".to_owned(), "GitHub".to_owned()))
    );
    assert_eq!(
        crate::shell::adapters::fill_query_tool_token("wiki:"),
        Some(("wiki:".to_owned(), "维基百科".to_owned()))
    );
    assert_eq!(
        crate::shell::adapters::fill_query_tool_token("g："),
        Some(("g:".to_owned(), "Google".to_owned()))
    );
    assert_eq!(
        crate::shell::adapters::fill_query_tool_token("base64 "),
        Some(("base64 ".to_owned(), "base64".to_owned()))
    );
    assert_eq!(crate::shell::adapters::fill_query_tool_token("uuid"), None);
    assert_eq!(crate::shell::adapters::fill_query_tool_token(":"), None);
    assert_eq!(crate::shell::adapters::fill_query_tool_token("   "), None);
}

#[test]
fn zero_hit_active_scope_stays_active_and_unavailable_scope_falls_back() {
    let mut state = test_kernel_state();
    let mut catalog = crate::commands::Catalog::new();
    catalog.set_files(
        (1..=8)
            .map(|index| crate::commands::FileEntry {
                id: 1000 + index,
                name: format!("src_file_{index}.rs"),
                path: std::path::PathBuf::from(format!(r"C:\src\src_file_{index}.rs")),
                group: "src".into(),
                is_directory: false,
                icon: None,
            })
            .collect(),
    );
    catalog.set_windows(vec![crate::commands::WindowEntry {
        hwnd: 77,
        title: "src window".into(),
        process_name: "code.exe".into(),
    }]);
    state.backend = SearchBackend::Commands(Box::new(catalog));

    // 0 命中不回落，active 保留；顶栏始终作为入口展示，active scope 显示为空 chip。
    state.active_scope_id = "apps".into();
    let (rows, results, primary_chips, _sub_chips, active_label, _placeholder) =
        compute_view_via_kernel(
            &mut state,
            "src",
            crate::dynamic_query::DynamicQueryMode::Immediate,
        );
    assert_eq!(state.active_scope_id, "apps");
    assert_eq!(active_label, "应用");
    assert!(results.is_empty());
    assert!(
        primary_chips
            .iter()
            .any(|chip| chip.key == "apps" && chip.active && chip.empty),
        "zero-hit active scope keeps an empty active chip: {:?}",
        primary_chips
            .iter()
            .map(|chip| chip.key.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        rows.iter()
            .all(|row| !row.title.to_lowercase().contains("src_file"))
    );

    // 不可用 scope（clipboard 默认关闭）→ 回写 all 并同步 label。
    state.active_scope_id = "clipboard".into();
    let (rows, results, primary_chips, _sub_chips, active_label, _placeholder) =
        compute_view_via_kernel(
            &mut state,
            "src",
            crate::dynamic_query::DynamicQueryMode::Immediate,
        );
    assert_eq!(state.active_scope_id, "all");
    assert!(
        primary_chips
            .iter()
            .any(|chip| chip.key == "all" && chip.active)
    );
    assert!(primary_chips.iter().all(|chip| chip.key != "clipboard"));
    // 文件/窗口默认不参与 全部 搜索，只有进入对应 Tab 才枚举。
    assert!(
        results.is_empty(),
        "deep sources stay out of 全部 by default"
    );
    assert!(
        rows.iter()
            .all(|row| !row.title.to_lowercase().contains("src_file"))
    );
    assert_eq!(active_label, "");
    assert!(
        primary_chips
            .iter()
            .any(|chip| chip.key == "files" && chip.empty)
    );
}

fn dynamic_scope_state(scope_id: &str) -> KernelState {
    let package = crate::plugin_packages::parse_package(include_str!(
        "../../../../../plugins/first-party/agent-sessions/manifest.pipit"
    ))
    .expect("valid agent-sessions manifest");
    let installed = vec![crate::plugin_packages::InstalledPlugin {
        package,
        enabled: true,
        bundled: true,
        bundled_policy: None,
    }];
    let mut state = test_kernel_state();
    let mut catalog = crate::commands::Catalog::new();
    catalog.set_files(
        (1..=8)
            .map(|index| crate::commands::FileEntry {
                id: 1000 + index,
                name: format!("src_file_{index}.rs"),
                path: std::path::PathBuf::from(format!("C:\\src\\src_file_{index}.rs")),
                group: "src".into(),
                is_directory: false,
                icon: None,
            })
            .collect(),
    );
    catalog.set_windows(vec![crate::commands::WindowEntry {
        hwnd: 77,
        title: "src window".into(),
        process_name: "code.exe".into(),
    }]);
    state.backend = SearchBackend::Commands(Box::new(catalog));
    let registry = ScopeRegistry::build(&installed, &state.settings);
    state.scope_registry = registry;
    state.installed_plugins = installed;
    state.active_scope_id = scope_id.to_owned();
    state
}

#[test]
fn deep_scope_tab_submits_scoped_dynamic_query_and_keeps_active_tab() {
    let scope_id = "com.pipit.agent-sessions:agent-sessions";

    // Entering the Agent Sessions tab activates the plugin scoped lane; it no
    // longer relies on the global inline lane, and the tab stays active while
    // the query is in flight.
    let mut state = dynamic_scope_state(scope_id);
    let (rows, results, primary_chips, _sub_chips, active_label, _placeholder) =
        compute_view_via_kernel(
            &mut state,
            "src",
            crate::dynamic_query::DynamicQueryMode::Immediate,
        );
    assert!(
        results.is_empty(),
        "scoped query has no rows yet: {:?}",
        rows.iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        state.active_scope_id, scope_id,
        "scope must stay active while its scoped query is in flight"
    );
    assert_eq!(state.dynamic_plugin_scope_id, scope_id);
    assert_eq!(state.dynamic_plugin_query, "src");
    assert!(
        state.inline_query.slots.is_empty(),
        "deep tab must not create a global inline slot"
    );
    assert_eq!(active_label, "Agent 会话");
    assert!(
        primary_chips
            .iter()
            .any(|chip| chip.key == scope_id && chip.active),
        "active deep tab chip must remain visible: {:?}",
        primary_chips
            .iter()
            .map(|chip| chip.key.as_str())
            .collect::<Vec<_>>()
    );

    // Debounced mode schedules the scoped dynamic query; the active tab holds.
    let mut state = dynamic_scope_state(scope_id);
    let (_rows, results, _primary_chips, _sub_chips, active_label, _placeholder) =
        compute_view_via_kernel(
            &mut state,
            "src",
            crate::dynamic_query::DynamicQueryMode::Debounced,
        );
    assert!(results.is_empty());
    assert_eq!(state.active_scope_id, scope_id);
    assert_eq!(state.dynamic_plugin_scope_id, scope_id);
    assert!(state.inline_query.slots.is_empty());
    assert!(
        state
            .dynamic_query_debounce
            .pending()
            .is_some_and(|pending| pending.request.resolved_scope_id == scope_id)
    );
    assert_eq!(active_label, "Agent 会话");

    // Static scopes with zero hits keep the active tab instead of falling back.
    let mut state = dynamic_scope_state(scope_id);
    state.active_scope_id = "apps".into();
    let (_rows, results, primary_chips, _sub_chips, active_label, _placeholder) =
        compute_view_via_kernel(
            &mut state,
            "src",
            crate::dynamic_query::DynamicQueryMode::Immediate,
        );
    assert_eq!(state.active_scope_id, "apps");
    assert_eq!(active_label, "应用");
    assert!(results.is_empty());
    assert!(
        primary_chips
            .iter()
            .any(|chip| chip.key == "apps" && chip.active && chip.empty),
        "zero-hit active scope keeps an empty active chip"
    );
}

#[test]
fn clipboard_keyword_zero_hits_does_not_lock_query() {
    let mut state = test_kernel_state();
    state.settings.plugins.clipboard = true;

    // 「剪贴板 zzz」关键词触发 clipboard 且 0 命中：active 保留（empty），
    // state.active_scope_id 不被写回 clipboard（否则下一轮会被 locked 分支锁死）。
    let (rows, results, primary_chips, _sub_chips, active_label, _placeholder) =
        compute_view_via_kernel(
            &mut state,
            "剪贴板 zzz",
            crate::dynamic_query::DynamicQueryMode::Immediate,
        );
    assert!(results.is_empty());
    assert!(rows.iter().all(|row| !row.title.contains("zzz")));
    assert_eq!(state.active_scope_id, "all");
    assert_eq!(active_label, "剪贴板");
    assert!(
        primary_chips
            .iter()
            .any(|chip| chip.key == "clipboard" && chip.active && chip.empty),
        "zero-hit clipboard scope keeps an empty active chip: {:?}",
        primary_chips
            .iter()
            .map(|chip| chip.key.as_str())
            .collect::<Vec<_>>()
    );

    // 继续输入：关键词仍被剥离，effective_query 只剩 "zzz2"。
    let resolved = state
        .scope_registry
        .parse_scoped_query("剪贴板 zzz2", &state.active_scope_id);
    assert_eq!(resolved.scope_id, "clipboard");
    assert_eq!(resolved.effective_query, "zzz2");
    assert!(resolved.inline_triggered);

    let (_rows, results, _primary_chips, _sub_chips, active_label, _placeholder) =
        compute_view_via_kernel(
            &mut state,
            "剪贴板 zzz2",
            crate::dynamic_query::DynamicQueryMode::Immediate,
        );
    assert!(results.is_empty());
    assert_eq!(state.active_scope_id, "all");
    assert_eq!(active_label, "剪贴板");

    // 用户主动切到 clipboard tab 后 0 命中：active 保持 clipboard，chip 仍可见（空计数）。
    state.active_scope_id = "clipboard".into();
    let (_rows, results, primary_chips, _sub_chips, active_label, _placeholder) =
        compute_view_via_kernel(
            &mut state,
            "zzz",
            crate::dynamic_query::DynamicQueryMode::Immediate,
        );
    assert!(results.is_empty());
    assert_eq!(state.active_scope_id, "clipboard");
    assert_eq!(active_label, "剪贴板");
    assert!(
        primary_chips
            .iter()
            .any(|chip| chip.key == "clipboard" && chip.active && chip.empty),
        "zero-hit locked clipboard keeps an empty active chip: {:?}",
        primary_chips
            .iter()
            .map(|chip| chip.key.as_str())
            .collect::<Vec<_>>()
    );
}

#[test]
fn cycling_onto_clipboard_clears_a_bare_keyword_only() {
    assert!(super::cycle_clears_clipboard_keyword("clipboard", "剪贴板"));
    assert!(super::cycle_clears_clipboard_keyword("clipboard", " clip "));
    assert!(super::cycle_clears_clipboard_keyword("clipboard", "JQB"));
    assert!(!super::cycle_clears_clipboard_keyword("files", "剪贴板"));
    assert!(!super::cycle_clears_clipboard_keyword(
        "clipboard",
        "剪贴板 发票"
    ));
    assert!(!super::cycle_clears_clipboard_keyword("clipboard", "发票"));
    assert!(!super::cycle_clears_clipboard_keyword(
        "clipboard",
        "clipper"
    ));
}

#[test]
fn sub_scope_cycle_without_sub_ring_never_switches_primary_tab() {
    let mut state = test_kernel_state();
    state.active_scope_id = "all".into();
    state.visible_primary_scope_ids = vec!["all".into(), "apps".into(), "files".into()];
    state.visible_sub_scope_ids.clear();

    // 输入框光标两端 ←/→ 走 cycle-scope（primary_only=false）：二级环为空即 no-op。
    assert_eq!(super::cycle_scope_target(&state, false, 1), "all");
    assert_eq!(super::cycle_scope_target(&state, false, -1), "all");

    // Tab / Shift+Tab / Alt+←→ 才走一级环。
    assert_eq!(super::cycle_scope_target(&state, true, 1), "apps");
    assert_eq!(super::cycle_scope_target(&state, true, -1), "files");

    // 二级环只有一个可见项也是 no-op，不回落一级环。
    state.active_scope_id = "files".into();
    state.visible_primary_scope_ids = vec!["all".into(), "files".into()];
    state.visible_sub_scope_ids = vec!["files:folders".into()];
    assert_eq!(super::cycle_scope_target(&state, false, 1), "files");

    // 二级环有多个可见项时只在二级内循环；primary_only 从子 scope 回一级环。
    state.active_scope_id = "files:folders".into();
    state.visible_sub_scope_ids = vec!["files:folders".into(), "files:content".into()];
    assert_eq!(super::cycle_scope_target(&state, false, 1), "files:content");
    assert_eq!(
        super::cycle_scope_target(&state, false, -1),
        "files:content"
    );
    assert_eq!(super::cycle_scope_target(&state, true, 1), "all");
}
