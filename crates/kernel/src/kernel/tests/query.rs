//! Unit tests for `kernel::query`.

use super::*;
use crate::commands::Action;
use crate::kernel::actions::action_options_for;
use crate::kernel::state::ActionKind;
use crate::kernel::test_support::*;
use crate::search_history::SearchHistory;
use crate::settings::AppSettings;

#[test]
fn fill_query_prefixes_with_trailing_whitespace_become_tool_tokens() {
    assert_eq!(tool_prefix_label("base64 "), Some("base64"));
    assert_eq!(tool_prefix_label("b64d "), Some("b64d"));
    assert_eq!(
        tool_prefix_label("opencode search "),
        Some("opencode search")
    );
    assert_eq!(tool_prefix_label("uuid"), None);
    assert_eq!(tool_prefix_label("   "), None);
}

#[test]
fn history_rows_have_unique_ids_and_fill_without_trailing_space() {
    let mut history = SearchHistory::default();
    for index in 0..5 {
        let query = format!("z{index}");
        history.record(&query);
        history.record(&query);
    }
    for index in 0..5 {
        history.record(&format!("a{index}"));
    }

    let rows = search_history_rows(&history);
    assert_eq!(rows.len(), 10);
    let mut ids = std::collections::HashSet::new();
    for row in &rows {
        assert!(
            ids.insert(row.item.id),
            "duplicate history id: {}",
            row.item.id
        );
        match &row.action {
            Action::FillSearchQuery(query) => assert_eq!(query, &row.item.title),
            other => panic!("unexpected history action: {other:?}"),
        }
    }
    assert!(rows.iter().any(|row| row.item.group == "建议"));
    assert!(rows.iter().any(|row| row.item.group == "最近"));
}

#[test]
fn history_actions_offer_delete_for_the_selected_record() {
    let history = SearchHistory::default();
    let record = crate::search_history::HistoryRecord {
        query: "pi".into(),
        count: 1,
        last_used: 1,
        meta: None,
    };
    let selected = super::search_history_result(&record, "最近", 42, &history);
    let options = action_options_for(&selected);
    assert!(options.iter().any(|option| matches!(
        &option.kind,
        ActionKind::Primary(Action::DeleteSearchHistory(query)) if query == "pi"
    )));
}

#[test]
fn home_rows_are_compact_and_label_primary_actions() {
    let catalog = crate::commands::Catalog::new();
    let results = catalog.search("");

    let home = super::rows_for_results(&results, "", 10);
    assert_eq!(home.len(), 10);

    let searched = super::rows_for_results(&results, "calc", 10);
    assert!(searched.iter().any(|row| row.is_header));
    assert_eq!(
        searched.iter().filter(|row| !row.is_header).count(),
        results.len()
    );
}

#[test]
fn history_rows_show_kind_label_and_keep_file_icon_metadata() {
    let history = SearchHistory::default();
    let record = crate::search_history::HistoryRecord {
        query: "report".into(),
        count: 3,
        last_used: 10,
        meta: Some(crate::search_history::HistoryMeta {
            kind_label: "文件".into(),
            icon_kind: "file".into(),
            icon_text: "报".into(),
            accent: 3,
            group_label: "文件".into(),
            target_path: Some(r"C:\docs\report.pdf".into()),
        }),
    };
    let row = super::search_history_result(&record, "最近", 42, &history);
    assert_eq!(row.item.title, "report");
    assert_eq!(row.item.subtitle, "最近 · 文件");
    assert_eq!(row.item.icon_kind, "file");
    assert_eq!(row.item.icon_text, "报");
    assert_eq!(row.item.accent, 3);

    let legacy = crate::search_history::HistoryRecord {
        query: "base64".into(),
        count: 1,
        last_used: 10,
        meta: None,
    };
    let legacy_row = super::search_history_result(&legacy, "建议", 43, &history);
    assert_eq!(legacy_row.item.subtitle, "建议 · 搜索记录");
    assert_eq!(legacy_row.item.icon_kind, "history");
}

#[test]
fn history_meta_maps_groups_and_records_local_target_paths() {
    let local_path = if cfg!(windows) {
        r"C:\docs\report.pdf"
    } else {
        "/docs/report.pdf"
    };
    let mut file = result(
        Action::OpenPath(std::path::PathBuf::from(local_path)),
        "report.pdf",
    );
    file.item.group = "文件".into();
    file.item.icon_kind = "file".into();
    file.item.icon_text = "R".into();
    file.item.accent = 3;
    let meta = crate::kernel::history::history_meta_for_result(&file).unwrap();
    assert_eq!(meta.kind_label, "文件");
    assert_eq!(meta.icon_kind, "file");
    assert_eq!(meta.icon_text, "R");
    assert_eq!(meta.accent, 3);
    assert_eq!(meta.group_label, "文件");
    assert_eq!(meta.target_path.as_deref(), Some(local_path));

    let mut settings = result(Action::OpenSettings, "Pipit 设置");
    settings.item.group = "Pipit".into();
    let settings_meta = crate::kernel::history::history_meta_for_result(&settings).unwrap();
    assert_eq!(settings_meta.kind_label, "软件设置");
    assert_eq!(settings_meta.target_path, None);

    let mut converted = result(Action::CopyText("1".into()), "转换结果");
    converted.item.group = "转换".into();
    assert_eq!(
        crate::kernel::history::history_meta_for_result(&converted)
            .unwrap()
            .kind_label,
        "工具"
    );
}

#[test]
fn rows_for_results_places_software_settings_last() {
    let mut app = result(Action::Launch("zed.exe"), "Zed");
    app.item.group = "应用".into();
    let mut command = result(Action::Launch("notepad.exe"), "打开记事本");
    command.item.group = "命令".into();
    let mut pipit = result(Action::OpenSettings, "Pipit 设置");
    pipit.item.group = "Pipit".into();

    let rows = super::rows_for_results(&[app, command, pipit], "设置", 10);
    let header_index = rows
        .iter()
        .rposition(|row| row.is_header)
        .expect("grouped rows include section headers");
    assert_eq!(rows[header_index].title, "软件设置");
    assert_eq!(rows.len() - header_index - 1, 1);
    assert_eq!(rows[header_index + 1].title, "Pipit 设置");
}

#[test]
fn grouped_results_preview_each_file_section_and_add_navigation_rows() {
    let mut results = Vec::new();
    for (id, group, prefix) in [
        (100u64, "文件夹", "folder"),
        (200u64, "文件", "name"),
        (300u64, "应用", "app"),
    ] {
        let count = if group == "应用" { 4 } else { 7 };
        for index in 0..count {
            let mut result = result(Action::Launch("demo.exe"), &format!("{prefix}-{index}"));
            result.item.id = id + index as u64;
            result.item.group = group.to_owned();
            results.push(result);
        }
    }
    let mut settings = crate::settings::AppSettings::default();
    settings.results.section_limit = 3;
    let registry = crate::scopes::ScopeRegistry::default();
    let (rows, more) = super::rows_for_search_results(&results, &settings, &registry, "all", "");

    assert_eq!(more.len(), 3);
    assert!(more.values().any(|scope| scope == "files:folders"));
    assert!(more.values().any(|scope| scope == "files:names"));
    assert!(more.values().any(|scope| scope == "apps"));
    let more_rows: Vec<_> = rows
        .iter()
        .filter(|row| more.contains_key(&row.id))
        .collect();
    assert_eq!(more_rows.len(), 3);
    assert!(
        more_rows
            .iter()
            .all(|row| row.title.starts_with("查看全部"))
    );
    assert!(
        rows.iter()
            .any(|row| row.is_header && row.title == "文件名称")
    );

    let focused: Vec<_> = results
        .iter()
        .filter(|result| result.item.group == "文件")
        .cloned()
        .collect();
    let (rows, more) =
        super::rows_for_search_results(&focused, &settings, &registry, "files:names", "");
    assert!(more.is_empty());
    assert_eq!(rows.iter().filter(|row| !row.is_header).count(), 7);
    assert!(rows.iter().all(|row| !row.is_header));
}

#[test]
fn source_hints_append_after_local_results_without_using_result_limit() {
    let registry = v5_translate_registry(true);
    let mut settings = AppSettings::default();
    settings.results.limit = 2;
    settings.hide_empty_tabs = false;
    let mut filtered = local_results(4);
    filtered.truncate(settings.results.limit);
    let resolved = all_resolved("你好");

    let (rows, more_scopes, hints) =
        super::assemble_scoped_rows(&filtered, &settings, &registry, &resolved, false, "你好");

    assert_eq!(filtered.len(), 2);
    assert_eq!(hints.len(), 1);
    assert!(more_scopes.is_empty());
    let header_index = rows
        .iter()
        .position(|row| row.is_header && row.title == "在其他来源")
        .expect("source hints header");
    let hint_index = rows
        .iter()
        .position(|row| hints.contains_key(&row.id))
        .expect("source hint row");
    assert!(hint_index > header_index);
    assert!(
        rows[..header_index]
            .iter()
            .any(|row| row.id == filtered[0].item.id)
    );
    assert!(
        rows[..header_index]
            .iter()
            .all(|row| !hints.contains_key(&row.id)),
        "hint rows must be appended after local results"
    );
    let hint_row = &rows[hint_index];
    assert_eq!(hint_row.title, "翻译 “你好”");
    assert_eq!(hint_row.subtitle, "Enter 进入「翻译」");
    assert_eq!(hint_row.group, "翻译");
    assert!(!hint_row.is_header);
    assert!(
        filtered
            .iter()
            .all(|result| !hints.contains_key(&result.item.id)),
        "hint rows must not be written into current_results"
    );
    assert_eq!(
        hints.values().next().map(String::as_str),
        Some("com.pipit.translate:translate")
    );
}

#[test]
fn default_selection_prefers_local_results_then_hint_rows() {
    let registry = v5_translate_registry(true);
    let settings = AppSettings::default();
    let resolved = all_resolved("你好");

    let local = local_results(2);
    let (rows, _more, hints) =
        super::assemble_scoped_rows(&local, &settings, &registry, &resolved, false, "你好");
    assert_eq!(local.len(), 2);
    assert_eq!(
        super::default_selection_for_rows(&rows, &hints),
        Some(local[0].item.id)
    );

    let (rows, _more, hints) =
        super::assemble_scoped_rows(&[], &settings, &registry, &resolved, false, "你好");
    assert_eq!(hints.len(), 1);
    let hint_key = *hints.keys().next().unwrap();
    assert_eq!(
        rows.first().map(|row| (row.title.as_str(), row.is_header)),
        Some(("在其他来源", true))
    );
    assert_eq!(
        super::default_selection_for_rows(&rows, &hints),
        Some(hint_key)
    );

    let mut disabled = settings.clone();
    disabled.source_hints = false;
    let local = local_results(1);
    let (rows, _more, hints) =
        super::assemble_scoped_rows(&local, &disabled, &registry, &resolved, false, "你好");
    assert!(hints.is_empty());
    assert!(
        rows.iter()
            .all(|row| !(row.is_header && row.title == "在其他来源"))
    );
    assert_eq!(
        super::default_selection_for_rows(&rows, &hints),
        Some(local[0].item.id)
    );
}

#[test]
fn source_hints_suppressed_by_disabled_setting_inline_scope_and_tool() {
    let registry = v5_translate_registry(true);
    let mut settings = AppSettings::default();
    settings.source_hints = false;
    let resolved = all_resolved("你好");
    let (_rows, _more, hints) =
        super::assemble_scoped_rows(&[], &settings, &registry, &resolved, false, "你好");
    assert!(hints.is_empty());

    let settings = AppSettings::default();
    let inline = registry.parse_scoped_query("fy 你好", "all");
    assert_eq!(inline.scope_id, "com.pipit.translate:translate");
    assert!(inline.inline_triggered);
    let (rows, _more, hints) =
        super::assemble_scoped_rows(&[], &settings, &registry, &inline, false, "fy 你好");
    assert!(hints.is_empty());
    assert!(rows.iter().all(|row| !row.is_header));

    let locked = registry.parse_scoped_query("你好", "com.pipit.translate:translate");
    let (_rows, _more, hints) =
        super::assemble_scoped_rows(&[], &settings, &registry, &locked, false, "你好");
    assert!(hints.is_empty());

    let all = all_resolved("你好");
    let (_rows, _more, hints) =
        super::assemble_scoped_rows(&[], &settings, &registry, &all, true, "你好");
    assert!(hints.is_empty());
    let (_rows, _more, hints) = super::assemble_scoped_rows(
        &[],
        &settings,
        &registry,
        &all_resolved("   "),
        false,
        "   ",
    );
    assert!(hints.is_empty());

    let no_plugin = crate::scopes::ScopeRegistry::default();
    let (_rows, _more, hints) =
        super::assemble_scoped_rows(&[], &settings, &no_plugin, &all, false, "你好");
    assert!(hints.is_empty());
}

#[test]
fn escape_from_plugin_scope_back_to_all_regenerates_source_hints() {
    let registry = v5_translate_registry(true);
    let settings = AppSettings::default();
    let target_scope = "com.pipit.translate:translate";

    let inline = registry.parse_scoped_query("fy 你好", "all");
    let (_rows, _more, hints) =
        super::assemble_scoped_rows(&[], &settings, &registry, &inline, false, "fy 你好");
    assert!(hints.is_empty(), "inline keyword entry shows no hints");

    let plugin_resolved = registry.parse_scoped_query("你好", target_scope);
    assert_eq!(plugin_resolved.scope_id, target_scope);
    assert!(!plugin_resolved.inline_triggered);
    let (_rows, _more, plugin_hints) =
        super::assemble_scoped_rows(&[], &settings, &registry, &plugin_resolved, false, "你好");
    assert!(plugin_hints.is_empty());

    let all_resolved = registry.parse_scoped_query("你好", "all");
    assert_eq!(all_resolved.scope_id, "all");
    assert!(!all_resolved.inline_triggered);
    let (rows, more_scopes, hints) =
        super::assemble_scoped_rows(&[], &settings, &registry, &all_resolved, false, "你好");
    assert_eq!(hints.len(), 1);
    assert_eq!(
        more_scopes.get(&super::SOURCE_HINTS_HEADER_ID),
        None,
        "hint header is not a navigation row"
    );
    let hint_key = *hints.keys().next().unwrap();
    assert_eq!(
        super::default_selection_for_rows(&rows, &hints),
        Some(hint_key)
    );
    assert!(
        rows.iter()
            .any(|row| row.is_header && row.title == "在其他来源")
    );
}

#[test]
fn empty_query_scope_browsing_lists_complete_software_settings_scope() {
    let backend = super::SearchBackend::Commands(Box::default());
    let frecency = crate::frecency::Frecency::default();
    let history = SearchHistory::default();
    let settings = crate::settings::AppSettings::default();
    let (rows, results) =
        super::search_backend_with_home(&backend, &frecency, &history, &settings, "", false);
    let registry = crate::scopes::ScopeRegistry::default();
    let filtered = registry.filter_results(&results, "system");
    let pipit_items: Vec<_> = filtered
        .iter()
        .filter(|result| result.item.group == "Pipit")
        .collect();

    assert!(!pipit_items.is_empty());
    assert!(
        pipit_items
            .iter()
            .any(|result| result.action == Action::OpenSettings)
    );
    assert!(
        rows.iter()
            .any(|row| row.is_header && row.title == "软件设置")
    );
}

#[test]
fn first_party_plugin_manifests_parse_and_only_answer_scoped_queries() {
    use crate::plugin_packages::{InstalledPlugin, parse_package};

    let devtools = parse_package(include_str!(
        "../../../../../plugins/first-party/developer-tools/manifest.pipit"
    ))
    .expect("developer-tools manifest must parse as a plugin package");
    let system = parse_package(include_str!(
        "../../../../../plugins/first-party/system-tools/manifest.pipit"
    ))
    .expect("system-tools manifest must parse as a plugin package");
    assert_eq!(devtools.id, "com.pipit.developer-tools");
    assert_eq!(devtools.manifest_version, 5);
    assert_eq!(system.id, "com.pipit.system-tools");
    assert_eq!(system.manifest_version, 5);
    assert!(
        devtools.scopes.iter().all(|scope| scope.inline),
        "developer-tools scopes opt into trusted global inline search"
    );
    assert_eq!(
        system
            .scopes
            .iter()
            .filter(|scope| scope.inline)
            .map(|scope| scope.id.as_str())
            .collect::<Vec<_>>(),
        ["settings"]
    );

    let installed = vec![
        InstalledPlugin {
            package: devtools,
            enabled: true,
            bundled: true,
            bundled_policy: None,
        },
        InstalledPlugin {
            package: system,
            enabled: true,
            bundled: true,
            bundled_policy: None,
        },
    ];
    let registry = crate::scopes::ScopeRegistry::build(&installed, &AppSettings::default());

    for scope in ["encode", "generate", "calculate", "convert", "json", "diff"] {
        let id = format!("com.pipit.developer-tools:{scope}");
        assert!(registry.get(&id).is_some(), "missing plugin scope {id}");
    }
    for scope in ["windows", "layouts", "processes", "settings", "power"] {
        let id = format!("com.pipit.system-tools:{scope}");
        assert!(registry.get(&id).is_some(), "missing plugin scope {id}");
    }

    // Multi-token keyword routing does reach plugin scopes.
    let routed = registry.parse_scoped_query(r#"json {"a":1}"#, "all");
    assert_eq!(routed.scope_id, "com.pipit.developer-tools:json");
    assert_eq!(routed.effective_query, "{\"a\":1}");
    assert!(routed.inline_triggered);

    // Prefix-form commands must reach the inline lane intact; matching them
    // as scope keywords would strip the prefix before the plugin sees it.
    for query in [
        "base64 hello",
        "color #ff8800",
        "compact { \"a\": 1 }",
        "validate {\"a\":1}",
    ] {
        let intact = registry.parse_scoped_query(query, "all");
        assert_eq!(intact.scope_id, "all", "`{query}` must stay in all");
        assert_eq!(intact.effective_query, query);
        assert!(!intact.inline_triggered);
    }

    // Global single-token queries stay in `all`; the kernel inline lane
    // queries opted-in scopes asynchronously instead of rewriting the route.
    for query in ["1+2*3", "10 km to mi", "uuid", "ts 0", "显示设置"] {
        let resolved = registry.parse_scoped_query(query, "all");
        assert_eq!(
            resolved.scope_id, "all",
            "global query `{query}` must not route to a plugin scope"
        );
        assert_eq!(resolved.effective_query, query);
        assert!(!resolved.inline_triggered);
    }

    // The host `system` scope claims `settings` before the plugin scope, and
    // empty settings browsing is a host scope concern.
    let keyword = registry.parse_scoped_query("settings display", "all");
    assert_eq!(keyword.scope_id, "system");
    assert_eq!(keyword.effective_query, "display");

    // Locked plugin scopes do receive their effective queries.
    let scoped = registry.parse_scoped_query("1+2*3", "com.pipit.developer-tools:calculate");
    assert_eq!(scoped.scope_id, "com.pipit.developer-tools:calculate");
    assert_eq!(scoped.effective_query, "1+2*3");
    let settings = registry.parse_scoped_query("显示", "com.pipit.system-tools:settings");
    assert_eq!(settings.scope_id, "com.pipit.system-tools:settings");
    assert_eq!(settings.effective_query, "显示");
}

fn web_search_state() -> KernelState {
    const MANIFEST: &str =
        include_str!("../../../../../plugins/first-party/web-search/manifest.pipit");
    let plugin = crate::plugin_packages::InstalledPlugin {
        package: crate::plugin_packages::parse_package(MANIFEST).expect("valid web-search package"),
        enabled: true,
        bundled: true,
        bundled_policy: None,
    };
    let mut state = test_kernel_state();
    state.scope_registry =
        crate::scopes::ScopeRegistry::build(std::slice::from_ref(&plugin), &AppSettings::default());
    state.installed_plugins = vec![plugin];
    state.backend = crate::kernel::state::SearchBackend::Commands(Box::default());
    state
}

#[test]
fn first_party_agent_and_ide_inline_scopes_search_globally_and_report_counts() {
    use crate::kernel::plugins::{
        InlinePluginQueryAcceptContext, accept_and_cache_inline_plugin_query,
    };
    const AGENT: &str =
        include_str!("../../../../../plugins/first-party/agent-sessions/manifest.pipit");
    const IDE: &str =
        include_str!("../../../../../plugins/first-party/ide-projects/manifest.pipit");
    const AGENT_ID: &str = "com.pipit.agent-sessions";
    const IDE_ID: &str = "com.pipit.ide-projects";
    let installed = |manifest: &str| crate::plugin_packages::InstalledPlugin {
        package: crate::plugin_packages::parse_package(manifest).expect("valid package"),
        enabled: true,
        bundled: true,
        bundled_policy: None,
    };
    let agent = installed(AGENT);
    let ide = installed(IDE);
    assert!(
        agent
            .package
            .scopes
            .iter()
            .any(|scope| scope.id == "agent-sessions" && scope.inline)
    );
    assert!(
        ide.package
            .scopes
            .iter()
            .any(|scope| scope.id == "ide-projects" && scope.inline)
    );
    assert!(
        !agent
            .package
            .scopes
            .iter()
            .any(|scope| scope.id != "agent-sessions" && scope.inline)
    );
    let mut state = test_kernel_state();
    state.scope_registry =
        crate::scopes::ScopeRegistry::build(&[agent.clone(), ide.clone()], &AppSettings::default());
    state.installed_plugins = vec![agent.clone(), ide.clone()];

    let query = "fix plugin";
    let resolved = state.scope_registry.parse_scoped_query(query, "all");
    let _ = compute_scoped_view(
        &mut state,
        query,
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    let has_slot =
        |state: &KernelState, plugin_id: &str, scope: &str| {
            state.inline_query.slots.iter().any(|slot| {
                slot.request.plugin_id == plugin_id && slot.request.raw_scope_id == scope
            })
        };
    assert!(
        has_slot(&state, AGENT_ID, "agent-sessions"),
        "agent top scope must enter inline"
    );
    assert!(
        has_slot(&state, IDE_ID, "ide-projects"),
        "ide top scope must enter inline"
    );
    assert!(
        !has_slot(&state, AGENT_ID, "codex"),
        "sub scopes stay out of inline"
    );

    let slot_index = state
        .inline_query
        .slots
        .iter()
        .position(|slot| {
            slot.request.plugin_id == AGENT_ID && slot.request.raw_scope_id == "agent-sessions"
        })
        .expect("agent inline slot");
    let request_id = state.inline_query.slots[slot_index]
        .request_id
        .expect("request id");
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id,
            event_plugin_id: AGENT_ID,
            event_raw_scope_id: "agent-sessions",
            event_query: query,
            event_items: vec![dynamic_item("s1", "Fix the inline nav bug")],
            event_error: None,
        },
        std::time::Instant::now(),
    ));

    let ide_request_id = state
        .inline_query
        .slots
        .iter()
        .find(|slot| {
            slot.request.plugin_id == IDE_ID && slot.request.raw_scope_id == "ide-projects"
        })
        .and_then(|slot| slot.request_id)
        .expect("ide request id");
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id: ide_request_id,
            event_plugin_id: IDE_ID,
            event_raw_scope_id: "ide-projects",
            event_query: query,
            event_items: vec![dynamic_item("i1", "Open pipit workspace in VS Code")],
            event_error: None,
        },
        std::time::Instant::now(),
    ));

    let (_rows, results, primary_chips, ..) = compute_scoped_view(
        &mut state,
        query,
        &resolved,
        false,
        true,
        DynamicQueryMode::Immediate,
    );
    let titles: Vec<&str> = results.iter().map(|r| r.item.title.as_str()).collect();
    assert!(
        results
            .iter()
            .any(|result| result.item.title == "Fix the inline nav bug"),
        "global query must surface the agent session: {titles:?}"
    );
    assert!(
        results
            .iter()
            .any(|result| result.item.title == "Open pipit workspace in VS Code"),
        "global query must surface the ide project: {titles:?}"
    );
    for (key, label) in [
        (format!("{AGENT_ID}:agent-sessions"), "agent scope chip"),
        (format!("{IDE_ID}:ide-projects"), "ide scope chip"),
    ] {
        let chip = primary_chips
            .iter()
            .find(|chip| chip.key == key)
            .unwrap_or_else(|| panic!("{label}"));
        assert_eq!(chip.count, 1, "{label} inline hit count");
        assert!(!chip.empty, "{label}");
    }

    // A disabled plugin never enters the inline lane.
    let mut disabled = agent.clone();
    disabled.enabled = false;
    let mut off = test_kernel_state();
    off.scope_registry =
        crate::scopes::ScopeRegistry::build(&[disabled.clone()], &AppSettings::default());
    off.installed_plugins = vec![disabled];
    let resolved = off.scope_registry.parse_scoped_query(query, "all");
    let _ = compute_scoped_view(
        &mut off,
        query,
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert!(!has_slot(&off, AGENT_ID, "agent-sessions"));
}

fn clipboard_state(enabled: bool) -> KernelState {
    use pipit_protocol::view::{ClipboardImageInfo, ClipboardPayload, IconImage};
    let mut state = test_kernel_state();
    state.settings.plugins.clipboard = enabled;
    let entries = vec![
        crate::commands::ClipboardEntry {
            sequence: 2,
            payload: ClipboardPayload::Text {
                text: "发票 2026-01 金额".into(),
            },
        },
        crate::commands::ClipboardEntry {
            sequence: 3,
            payload: ClipboardPayload::Image(ClipboardImageInfo {
                file: std::path::PathBuf::from("clipboard-images/3.png"),
                width: 640,
                height: 360,
                bytes: 2048,
                fingerprint: 7,
                thumbnail: Some(IconImage {
                    width: 2,
                    height: 2,
                    rgba: vec![0u8; 16].into(),
                }),
            }),
        },
        crate::commands::ClipboardEntry {
            sequence: 1,
            payload: ClipboardPayload::Text {
                text: "hello world".into(),
            },
        },
    ];
    state.clipboard_entries = entries.clone();
    let mut catalog = crate::commands::Catalog::new();
    catalog.set_clipboard_enabled(enabled);
    catalog.set_clipboard_entries(entries);
    state.backend = crate::kernel::state::SearchBackend::Commands(Box::new(catalog));
    state
}

#[test]
fn locked_clipboard_scope_lists_history_and_keeps_filters() {
    let mut state = clipboard_state(true);
    // Locked scope with the bare keyword: the keyword names the locked scope,
    // so it must not be treated as a filter term — history still lists.
    let bare = state
        .scope_registry
        .parse_scoped_query("剪贴板", "clipboard");
    assert_eq!(bare.scope_id, "clipboard");
    assert_eq!(bare.effective_query, "");
    let (_rows, results, primary_chips, ..) = compute_scoped_view(
        &mut state,
        "剪贴板",
        &bare,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    let titles: Vec<&str> = results.iter().map(|r| r.item.title.as_str()).collect();
    assert!(
        results.iter().any(|r| r.item.title.contains("hello world")),
        "locked clipboard scope must list history: {titles:?}"
    );
    assert!(
        results
            .iter()
            .any(|r| r.item.title.contains("发票 2026-01"))
    );
    assert!(
        results.iter().any(|r| r.item.title == "图片 640×360"),
        "locked clipboard empty query lists image entries too: {titles:?}"
    );
    assert_eq!(
        results[0].item.title, "打开剪贴板历史",
        "page entry stays first in the direct list"
    );
    assert!(primary_chips.iter().any(|chip| chip.key == "clipboard"));

    // Keyword + filter inside the locked scope: strip the keyword, filter by the rest.
    let filtered = state
        .scope_registry
        .parse_scoped_query("剪贴板 发票", "clipboard");
    assert_eq!(filtered.scope_id, "clipboard");
    assert_eq!(filtered.effective_query, "发票");
    let (_rows, results, ..) = compute_scoped_view(
        &mut state,
        "剪贴板 发票",
        &filtered,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    let titles: Vec<&str> = results.iter().map(|r| r.item.title.as_str()).collect();
    assert!(
        results
            .iter()
            .any(|r| r.item.title.contains("发票 2026-01")),
        "{titles:?}"
    );
    assert!(
        !results.iter().any(|r| r.item.title.contains("hello world")),
        "{titles:?}"
    );
    assert!(
        results.iter().all(|r| r.item.title != "图片 640×360"),
        "clip <filter> stays text-only: {titles:?}"
    );
}

#[test]
fn clipboard_bare_keyword_direct_list_is_not_truncated_and_chip_count_matches_entries() {
    use pipit_protocol::view::ClipboardPayload;
    let mut state = clipboard_state(true);
    let entries: Vec<_> = (1..=25)
        .map(|sequence| crate::commands::ClipboardEntry {
            sequence,
            payload: ClipboardPayload::Text {
                text: format!("历史条目 {sequence}"),
            },
        })
        .collect();
    state.clipboard_entries = entries.clone();
    let mut catalog = crate::commands::Catalog::new();
    catalog.set_clipboard_enabled(true);
    catalog.set_clipboard_entries(entries);
    state.settings.results.section_limit = 5;
    // Only the clipboard scope has hits here, so the tab bar threshold would
    // hide every chip; show gray chips to read the override count directly.
    state.settings.hide_empty_tabs = false;
    state.backend = crate::kernel::state::SearchBackend::Commands(Box::new(catalog));
    let resolved = state.scope_registry.parse_scoped_query("剪贴板", "all");
    assert_eq!(resolved.scope_id, "all");
    let (rows, results, primary_chips, ..) = compute_scoped_view(
        &mut state,
        "剪贴板",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(results.len(), 21, "page entry + newest 20 history entries");
    let data_rows = rows.iter().filter(|row| !row.is_header).count();
    assert_eq!(
        data_rows,
        21,
        "clipboard direct list must bypass the section_limit preview: {:?}",
        rows.iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        rows.iter().all(|row| !row.title.starts_with("查看全部")),
        "clipboard direct list must not collapse into 查看全部"
    );
    let chip = primary_chips
        .iter()
        .find(|chip| chip.key == "clipboard")
        .expect("clipboard chip");
    assert_eq!(chip.count, 25, "bare keyword counts every history entry");
    assert!(!chip.empty);
}

#[test]
fn selecting_clipboard_scope_clears_bare_keyword_then_lists_and_filters() {
    let mut state = clipboard_state(true);
    let plan = plan_scope_selection(&state.scope_registry, "all", "剪贴板", "clipboard");
    assert_eq!(plan.target_scope_id, "clipboard");
    assert!(
        plan.replaced_query,
        "picking 剪贴板 must rewrite a bare keyword query"
    );
    assert_eq!(plan.updated_query, "");
    assert_eq!(plan.needle, "");

    // The select path then lands on an empty box inside the locked scope.
    state.active_scope_id = "clipboard".into();
    state.query = plan.updated_query.clone();
    let empty_query = state.query.clone();
    let resolved = state
        .scope_registry
        .parse_scoped_query(&empty_query, "clipboard");
    let (_rows, results, ..) = compute_scoped_view(
        &mut state,
        &empty_query,
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert!(results.iter().any(|r| r.item.title.contains("hello world")));
    assert!(
        results
            .iter()
            .any(|r| r.item.title.contains("发票 2026-01"))
    );

    // Typing a filter afterwards is a plain filter, never keyword+filter.
    state.query = "发票".into();
    let resolved = state.scope_registry.parse_scoped_query("发票", "clipboard");
    assert_eq!(resolved.effective_query, "发票");
    let (_rows, results, ..) = compute_scoped_view(
        &mut state,
        "发票",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert!(
        results
            .iter()
            .any(|r| r.item.title.contains("发票 2026-01"))
    );
    assert!(!results.iter().any(|r| r.item.title.contains("hello world")));

    // Concatenated keyword typed while locked (e.g. via Tab cycling) still strips.
    let joined = state
        .scope_registry
        .parse_scoped_query("剪贴板发票", "clipboard");
    assert_eq!(joined.effective_query, "发票");
    let ascii_joined = state
        .scope_registry
        .parse_scoped_query("clip发票", "clipboard");
    assert_eq!(ascii_joined.effective_query, "发票");
    let trailing = state
        .scope_registry
        .parse_scoped_query("发票 剪贴板", "clipboard");
    assert_eq!(trailing.effective_query, "发票");
    // ASCII keyword boundary: an ordinary word is not eaten.
    let word = state
        .scope_registry
        .parse_scoped_query("clipper", "clipboard");
    assert_eq!(word.effective_query, "clipper");
}

#[test]
fn locked_non_clipboard_scopes_keep_their_keywords_as_filter_words() {
    let registry = crate::scopes::ScopeRegistry::default();
    for (locked, query) in [
        ("files", "文件"),
        ("files", "文件 报告"),
        ("apps", "应用"),
        ("web", "网页"),
        ("files", "clip"),
        ("files", "剪贴板"),
    ] {
        let resolved = registry.parse_scoped_query(query, locked);
        assert_eq!(
            resolved.effective_query, query,
            "locked {locked} must not strip {query:?}"
        );
    }
}

#[test]
fn disabled_clipboard_has_no_tab_results_or_enable_guidance() {
    let mut state = clipboard_state(false);
    let query = "剪贴板";
    let resolved = state.scope_registry.parse_scoped_query(query, "all");
    let (_rows, results, primary_chips, ..) = compute_scoped_view(
        &mut state,
        query,
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert!(
        results.is_empty(),
        "disabled clipboard yields no rows: {:?}",
        results
            .iter()
            .map(|r| r.item.title.as_str())
            .collect::<Vec<_>>()
    );
    assert!(primary_chips.iter().all(|chip| chip.key != "clipboard"));
    assert!(results.iter().all(|r| !r.item.title.contains("启用")));
}

#[test]
fn web_search_aliases_do_not_hijack_host_prefix_or_global_queries() {
    let state = web_search_state();
    // Short web-search aliases collide with the host's synchronous web-prefix
    // routing (`prefixed_web_search` / `parse_web_tool_query`), so the
    // web-search plugin must not claim them as scope keywords.
    for query in [
        "ls foo",
        "g rust",
        "b 站",
        "gh rust",
        "wiki rust",
        "bd 百度一下",
        "his foo",
    ] {
        let resolved = state.scope_registry.parse_scoped_query(query, "all");
        assert_eq!(
            resolved.scope_id, "all",
            "`{query}` must stay in the host all scope"
        );
        assert_eq!(resolved.effective_query, query);
        assert!(!resolved.inline_triggered);
    }
    // The github scope stays reachable by tab navigation even without keywords.
    let github = state
        .scope_registry
        .get("com.pipit.web-search:github")
        .expect("github scope still registered");
    assert!(github.keywords.is_empty());

    // Host still answers `g rust` / `g:rust` synchronously from the backend.
    for query in ["g rust", "g:rust"] {
        let resolved = state.scope_registry.parse_scoped_query(query, "all");
        assert_eq!(resolved.scope_id, "all", "`{query}` resolves in all");
        let (_, results) = search_backend_with_home(
            &state.backend,
            &state.frecency,
            &state.search_history,
            &state.settings,
            query,
            false,
        );
        assert_eq!(results[0].item.title, "用 Google 搜索：rust");
        assert_eq!(
            results[0].action,
            Action::OpenUri("https://www.google.com/search?q=rust".into())
        );
    }
}

#[test]
fn web_search_remaining_keywords_still_route_to_plugin_scopes() {
    let state = web_search_state();
    for (query, scope, effective) in [
        ("history rust", "com.pipit.web-search:history", "rust"),
        ("历史 xxx", "com.pipit.web-search:history", "xxx"),
        ("维基 rust", "com.pipit.web-search:wiki", "rust"),
        ("gg foo", "com.pipit.web-search:google", "foo"),
        ("必应 foo", "com.pipit.web-search:bing", "foo"),
        ("百度 foo", "com.pipit.web-search:baidu", "foo"),
    ] {
        let resolved = state.scope_registry.parse_scoped_query(query, "all");
        assert_eq!(resolved.scope_id, scope, "`{query}` routes to {scope}");
        assert_eq!(resolved.effective_query, effective);
        assert!(resolved.inline_triggered);
    }
}

#[test]
fn colon_prefix_labels_map_to_friendly_engine_names() {
    assert_eq!(tool_prefix_label("g:"), Some("Google"));
    assert_eq!(tool_prefix_label("google:"), Some("Google"));
    assert_eq!(tool_prefix_label("g："), Some("Google"));
    assert_eq!(tool_prefix_label("b:"), Some("Bing"));
    assert_eq!(tool_prefix_label("bd:"), Some("百度"));
    assert_eq!(tool_prefix_label("gh:"), Some("GitHub"));
    assert_eq!(tool_prefix_label("wiki:"), Some("维基百科"));
}

#[test]
fn colon_web_prefix_without_argument_shows_guide_only() {
    let mut state = web_search_state();
    let resolved = state.scope_registry.parse_scoped_query("g:", "all");
    let (rows, results, primary, sub, label, _) = compute_scoped_view(
        &mut state,
        "g:",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].item.title, "用 Google 搜索");
    assert_eq!(results[0].action, Action::FillQuery("g:".into()));
    assert!(results[0].item.subtitle.contains("回车锁定 g: 前缀"));
    assert!(primary.is_empty(), "tool mode hides the scope tab bar");
    assert!(sub.is_empty());
    assert!(label.is_empty());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "用 Google 搜索");

    let resolved = state.scope_registry.parse_scoped_query("g：ip", "all");
    let (rows, results, ..) = compute_scoped_view(
        &mut state,
        "g：ip",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(results[0].item.title, "用 Google 搜索：ip");
    assert_eq!(rows[0].title, "用 Google 搜索：ip");
}

#[test]
fn colon_web_tool_lists_search_row_first_then_browser_history_without_tabs() {
    use crate::kernel::plugins::{
        InlinePluginQueryAcceptContext, accept_and_cache_inline_plugin_query,
    };
    let mut state = web_search_state();
    state.active_tool = Some(crate::kernel::state::ToolQueryContext {
        prefix: "g:".into(),
        label: "Google".into(),
        previous_query: String::new(),
        previous_scope_id: "all".into(),
    });
    let query = "g:rust";
    let resolved = state.scope_registry.parse_scoped_query(query, "all");
    let (_rows, results, primary, sub, ..) = compute_scoped_view(
        &mut state,
        query,
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(results[0].item.title, "用 Google 搜索：rust");
    assert_eq!(
        results[0].action,
        Action::OpenUri("https://www.google.com/search?q=rust".into())
    );
    assert_eq!(results.len(), 1);
    assert!(primary.is_empty() && sub.is_empty());
    assert_eq!(state.inline_query.slots.len(), 1);
    let slot = &state.inline_query.slots[0];
    assert_eq!(slot.request.plugin_id, WEB_SEARCH_PLUGIN_ID);
    assert_eq!(slot.request.raw_scope_id, "history");
    let request_id = slot.request_id.expect("history query dispatched");
    let mut first = dynamic_item("h1", "Rust 官网");
    first.action_kind = "open_url".into();
    first.action_value = "https://www.rust-lang.org/".into();
    let mut second = dynamic_item("h2", "Rust 教程");
    second.action_kind = "open_url".into();
    second.action_value = "https://doc.rust-lang.org/".into();
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id,
            event_plugin_id: WEB_SEARCH_PLUGIN_ID,
            event_raw_scope_id: "history",
            event_query: "rust",
            event_items: vec![first, second],
            event_error: None,
        },
        std::time::Instant::now(),
    ));
    let (rows, results, primary, sub, ..) = compute_scoped_view(
        &mut state,
        query,
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].item.title, "用 Google 搜索：rust");
    assert!(
        results[1..]
            .iter()
            .all(|result| result.item.group == HISTORY_GROUP)
    );
    assert!(
        results[1..]
            .iter()
            .all(|result| matches!(result.action, Action::OpenUri(_)))
    );
    assert!(primary.is_empty(), "tool mode hides the scope tab bar");
    assert!(sub.is_empty());
    assert_eq!(rows[0].title, "用 Google 搜索：rust");
    assert_eq!(rows[0].id, results[0].item.id);
    assert!(rows[1].is_header);
    assert_eq!(rows[1].title, HISTORY_GROUP);
    assert_eq!(rows[2].title, "Rust 官网");
    assert_eq!(rows[3].title, "Rust 教程");
}

#[test]
fn web_tool_shortcut_only_applies_to_unscoped_global_queries() {
    // Locked web scope: `g:rust` must stay in the normal web-scope query path.
    let mut state = web_search_state();
    let resolved = state.scope_registry.parse_scoped_query("g:rust", "web");
    assert_eq!(resolved.scope_id, "web");
    assert!(!resolved.inline_triggered);
    let (_rows, results, primary, _sub, ..) = compute_scoped_view(
        &mut state,
        "g:rust",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert!(
        results.iter().any(|result| {
            result.item.group == "网页"
                && result.item.title.contains("Bing")
                && result.item.title.contains("g:rust")
        }),
        "locked web scope must run the normal web-scope query path: {:?}",
        results
            .iter()
            .map(|result| result.item.title.as_str())
            .collect::<Vec<_>>()
    );
    assert!(!primary.is_empty(), "normal scope keeps the tab bar");

    // Inline keyword routing (trailing `history`) takes precedence over colon tool.
    let mut state = web_search_state();
    let query = "g:rust history";
    let resolved = state.scope_registry.parse_scoped_query(query, "all");
    assert_eq!(resolved.scope_id, format!("{WEB_SEARCH_PLUGIN_ID}:history"));
    assert!(resolved.inline_triggered);
    let (_rows, results, ..) = compute_scoped_view(
        &mut state,
        query,
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert!(
        results
            .iter()
            .all(|result| !result.item.title.starts_with("用 Google 搜索：")),
        "inline-triggered query must not use colon web tool: {:?}",
        results
            .iter()
            .map(|result| result.item.title.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        state.inline_query.slots.is_empty(),
        "inline-triggered scoped query must not dispatch the colon tool history slot"
    );

    // Another locked scope: `g:rust` is an ordinary query inside apps.
    let mut state = web_search_state();
    let resolved = state.scope_registry.parse_scoped_query("g:rust", "apps");
    assert_eq!(resolved.scope_id, "apps");
    assert!(!resolved.inline_triggered);
    let (_rows, results, ..) = compute_scoped_view(
        &mut state,
        "g:rust",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert!(
        results
            .iter()
            .all(|result| result.item.title != "用 Google 搜索：rust")
    );
    assert!(state.inline_query.slots.is_empty());
}

#[test]
fn global_inline_history_results_use_browser_history_group() {
    use crate::kernel::plugins::{
        InlinePluginQueryAcceptContext, accept_and_cache_inline_plugin_query,
    };
    let mut state = web_search_state();
    let resolved = state.scope_registry.parse_scoped_query("rust", "all");
    let (_rows, _results, ..) = compute_scoped_view(
        &mut state,
        "rust",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    let history_index = state
        .inline_query
        .slots
        .iter()
        .position(|slot| {
            slot.request.plugin_id == WEB_SEARCH_PLUGIN_ID && slot.request.raw_scope_id == "history"
        })
        .expect("history inline slot");
    let request_id = state.inline_query.slots[history_index]
        .request_id
        .expect("history request id");
    let mut item = dynamic_item("history-1", "Rust 官网");
    item.action_kind = "open_url".into();
    item.action_value = "https://www.rust-lang.org/".into();
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id,
            event_plugin_id: WEB_SEARCH_PLUGIN_ID,
            event_raw_scope_id: "history",
            event_query: "rust",
            event_items: vec![item],
            event_error: None,
        },
        std::time::Instant::now(),
    ));
    let (rows, results, ..) = compute_scoped_view(
        &mut state,
        "rust",
        &resolved,
        false,
        true,
        DynamicQueryMode::Immediate,
    );
    let history = results
        .iter()
        .find(|result| result.item.title == "Rust 官网")
        .expect("history result");
    assert_eq!(history.item.group, HISTORY_GROUP);
    assert!(matches!(history.action, Action::OpenUri(_)));
    assert!(results.iter().all(|result| result.item.group != "网页"));
    let header_index = rows
        .iter()
        .position(|row| row.is_header && row.title == HISTORY_GROUP)
        .expect("history section header");
    let item_index = rows
        .iter()
        .position(|row| !row.is_header && row.title == "Rust 官网")
        .expect("history row");
    assert!(header_index < item_index);
}

#[test]
fn web_scope_shows_search_links_while_global_query_does_not() {
    let mut state = web_search_state();
    let global = state.scope_registry.parse_scoped_query("rust", "all");
    assert_eq!(global.scope_id, "all");
    let (_rows, results, ..) = compute_scoped_view(
        &mut state,
        "rust",
        &global,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert!(results.iter().all(|result| result.item.group != "网页"));

    let web = state.scope_registry.parse_scoped_query("web rust", "all");
    assert_eq!(web.scope_id, "web");
    let (_rows, results, ..) = compute_scoped_view(
        &mut state,
        "web rust",
        &web,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert!(
        results
            .iter()
            .any(|result| result.item.group == "网页" && result.item.title.contains("Google"))
    );
    assert!(
        results
            .iter()
            .any(|result| result.item.group == "网页" && result.item.title.contains("Bing"))
    );
}

#[test]
fn scoped_history_lists_only_history_and_is_selectable_as_sub_chip() {
    let mut state = web_search_state();
    let plugin = state.installed_plugins[0].clone();
    let query = "history rust";
    let resolved = state.scope_registry.parse_scoped_query(query, "all");
    let history_scope = format!("{WEB_SEARCH_PLUGIN_ID}:history");
    assert_eq!(resolved.scope_id, history_scope);
    assert_eq!(resolved.effective_query, "rust");
    state.dynamic_plugin_owner = Some(std::sync::Arc::new(plugin));
    state.dynamic_plugin_scope_id = resolved.scope_id.clone();
    state.dynamic_plugin_query = resolved.effective_query.clone();
    let mut item = dynamic_item("h", "Rust 历史");
    item.action_kind = "open_url".into();
    item.action_value = "https://www.rust-lang.org/".into();
    state.dynamic_plugin_items = vec![item];
    let (rows, results, ..) = compute_scoped_view(
        &mut state,
        query,
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert!(
        results
            .iter()
            .any(|result| result.item.title == "Rust 历史" && result.item.group == HISTORY_GROUP)
    );
    assert!(
        results
            .iter()
            .all(|result| result.item.group == HISTORY_GROUP)
    );
    assert!(
        rows.iter()
            .any(|row| row.is_header && row.title == HISTORY_GROUP)
    );

    let google_scope = format!("{WEB_SEARCH_PLUGIN_ID}:google");
    let chips = state.scope_registry.sub_scope_chips_with_overrides(
        &state.settings,
        &[],
        "web",
        &[
            ("all", 10),
            ("web", 10),
            (history_scope.as_str(), 3),
            (google_scope.as_str(), 2),
        ],
        false,
    );
    let keys: Vec<&str> = chips.iter().map(|chip| chip.key.as_str()).collect();
    assert!(keys.contains(&history_scope.as_str()), "chips: {keys:?}");
    assert_eq!(
        state
            .scope_registry
            .get(&history_scope)
            .expect("history scope")
            .label,
        "浏览器历史"
    );
}

#[test]
fn scoped_dynamic_results_keep_plugin_group_outside_web_history() {
    let package = crate::plugin_packages::parse_package(
        "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.dyn\nname = 动态\nversion = 1.0.0\nruntime = native\n[scope.find]\nlabel = 查找\n",
    )
    .expect("valid test package");
    let plugin = crate::plugin_packages::InstalledPlugin {
        package,
        enabled: true,
        bundled: false,
        bundled_policy: None,
    };
    let mut state = test_kernel_state();
    state.scope_registry =
        crate::scopes::ScopeRegistry::build(std::slice::from_ref(&plugin), &AppSettings::default());
    state.installed_plugins = vec![plugin.clone()];
    state.backend = crate::kernel::state::SearchBackend::Commands(Box::default());
    state.dynamic_plugin_owner = Some(std::sync::Arc::new(plugin));
    state.dynamic_plugin_scope_id = "com.example.dyn:find".into();
    state.dynamic_plugin_query = "abc".into();
    state.dynamic_plugin_items = vec![dynamic_item("x", "Found")];

    let resolved = state
        .scope_registry
        .parse_scoped_query("abc", "com.example.dyn:find");
    let (_rows, results, ..) = compute_scoped_view(
        &mut state,
        "abc",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    let found = results
        .iter()
        .find(|result| result.item.title == "Found")
        .expect("scoped dynamic result");
    assert_eq!(found.item.group, "插件");
}

#[test]
fn scope_view_active_migration_writes_back_state_and_label() {
    let mut state = test_kernel_state();
    state.active_scope_id = "clipboard".into();
    let resolved = state.scope_registry.parse_scoped_query("abc", "clipboard");
    assert_eq!(resolved.scope_id, "clipboard");
    let (_rows, _results, primary, sub, label, _placeholder) = compute_scoped_view(
        &mut state,
        "abc",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    // clipboard 未启用（默认）：不在可见集 → 回写 all 并同步 label 与状态栏。
    assert_eq!(state.active_scope_id, "all");
    assert_eq!(label, "");
    assert_eq!(state.status_hint, "已切回 全部");
    assert!(primary.iter().any(|chip| chip.key == "all" && chip.active));
    assert!(!primary.iter().any(|chip| chip.key == "clipboard"));
    assert_eq!(
        state.visible_primary_scope_ids,
        primary
            .iter()
            .map(|chip| chip.key.clone())
            .collect::<Vec<_>>()
    );
    assert!(sub.is_empty());
}

#[test]
fn zero_hit_active_scope_stays_active_with_empty_chip() {
    let mut state = test_kernel_state();
    state.active_scope_id = "system".into();
    let resolved = state.scope_registry.parse_scoped_query("abc", "system");
    let (_rows, _results, primary, _sub, label, _placeholder) = compute_scoped_view(
        &mut state,
        "abc",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(state.active_scope_id, "system");
    assert_eq!(label, "系统工具");
    let active = primary
        .iter()
        .find(|chip| chip.key == "system")
        .expect("active system chip kept");
    assert!(active.active && active.empty && active.count == 0);
    assert_eq!(primary.iter().filter(|chip| chip.active).count(), 1);
    assert!(
        state
            .visible_primary_scope_ids
            .contains(&"system".to_owned())
    );
}
