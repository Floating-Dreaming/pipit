//! Unit tests for `kernel::plugins`.

use super::*;
use crate::commands::Action;
use crate::dynamic_query::{
    DYNAMIC_QUERY_CACHE_MAX_BYTES, DYNAMIC_QUERY_CACHE_TTL, DynamicQueryCache,
    DynamicQueryCacheKey, DynamicQueryDebounce, DynamicQueryDecision, DynamicQueryMode,
    DynamicQueryRequest, decide_dynamic_query,
};
use crate::kernel::navigation::dynamic_result_id;
use crate::kernel::query::plan_scope_selection;
use crate::kernel::test_support::*;
use crate::settings::AppSettings;
use std::collections::HashMap;

/// Minimal native executable payload matching the current host's expected
/// format, with `marker` distinguishing otherwise identical packages.
fn host_executable_bytes(marker: u8) -> Vec<u8> {
    let target = pipit_protocol::native::NativeTarget::current().expect("supported test host");
    if target.is_windows() {
        vec![b'M', b'Z', marker, 0, 0, 0]
    } else if matches!(
        target,
        pipit_protocol::native::NativeTarget::MacosAarch64
            | pipit_protocol::native::NativeTarget::MacosX86_64
    ) {
        vec![0xcf, 0xfa, 0xed, 0xfe, marker, 0, 0, 0]
    } else {
        vec![0x7f, b'E', b'L', b'F', marker, 0, 0, 0]
    }
}

#[test]
fn accepted_plugin_query_keeps_results_for_the_resolved_scope_cache() {
    let resolved_scope_id = "com.pipit.agent-sessions:agent-sessions".to_owned();
    let mut cached_query = "pipit".to_owned();
    let mut cached_items = Vec::new();
    let mut cached_error = None;
    let items = vec![pipit_protocol::rpc::DynamicPluginItem {
        id: "codex:session".into(),
        title: "Pipit".into(),
        subtitle: "Codex".into(),
        icon_kind: "code".into(),
        action_kind: "plugin_command".into(),
        action_value: "open".into(),
        action_argument: "{}".into(),
        secondary_actions: Vec::new(),
        detail: None,
    }];

    let accepted = accept_plugin_query_result(
        7,
        7,
        &mut cached_query,
        &mut cached_items,
        &mut cached_error,
        super::PluginQueryResponse {
            query: "pipit".into(),
            items,
            error: None,
        },
    );

    assert!(accepted);
    assert_eq!(resolved_scope_id, "com.pipit.agent-sessions:agent-sessions");
    assert_eq!(cached_query, "pipit");
    assert_eq!(cached_items.len(), 1);
    assert!(cached_error.is_none());
    assert!(!accept_plugin_query_result(
        8,
        7,
        &mut cached_query,
        &mut cached_items,
        &mut cached_error,
        super::PluginQueryResponse {
            query: "stale".into(),
            items: Vec::new(),
            error: Some("stale".into()),
        },
    ));
    assert_eq!(cached_items.len(), 1);
}

#[test]
fn dynamic_action_specs_map_whitelist_and_reject_invalid_payloads() {
    let package = v5_detail_package();
    let map = |kind: &str, value: &str, argument: &str| {
        map_dynamic_action_spec(&package, &detail_spec("label", kind, value, argument))
    };
    assert_eq!(
        map("copy_text", "Hello", ""),
        Ok(Action::CopyText("Hello".into()))
    );
    assert_eq!(
        map("open_url", "https://example.com/a", ""),
        Ok(Action::OpenUri("https://example.com/a".into()))
    );
    assert!(map("open_url", "file:///C:/secret.txt", "").is_err());
    assert!(map("open_url", "javascript:alert(1)", "").is_err());
    assert_eq!(
        map("notify", "hello", ""),
        Ok(Action::Notify {
            title: "翻译".into(),
            body: "hello".into(),
        })
    );
    assert_eq!(
        map("enter_scope", "to-zh", ""),
        Ok(Action::DynamicEnterScope {
            plugin_id: "com.pipit.translate".into(),
            scope_id: "to-zh".into(),
        })
    );
    assert!(map("enter_scope", "missing", "").is_err());
    assert!(map("enter_scope", "com.other:to-zh", "").is_err());
    assert!(map("enter_scope", "to-zh\nother", "").is_err());
    assert_eq!(
        map("retry_query", "", ""),
        Ok(Action::DynamicRetryQuery {
            plugin_id: "com.pipit.translate".into(),
        })
    );
    assert_eq!(
        map("open_plugin_settings", "", ""),
        Ok(Action::OpenPluginSettings {
            plugin_id: "com.pipit.translate".into(),
        })
    );
    assert_eq!(
        map("plugin_command", "ping", "arg"),
        Ok(Action::PluginCommand {
            plugin_id: "com.pipit.translate".into(),
            command_id: "ping".into(),
            argument: "arg".into(),
        })
    );
    assert!(map("plugin_command", "missing", "").is_err());
    assert!(map("unknown_kind", "x", "").is_err());
    assert!(map("fill_query", "x", "").is_err());

    let mut declarative = package.clone();
    declarative.runtime = crate::plugin_packages::PluginRuntime::Declarative;
    assert!(
        map_dynamic_action_spec(
            &declarative,
            &detail_spec("ping", "plugin_command", "ping", "")
        )
        .is_err()
    );
}

#[test]
fn dynamic_secondary_actions_keep_order_skip_invalid_and_cap_at_six() {
    let package = v5_detail_package();
    let mut item = dynamic_item("r", "title");
    item.secondary_actions = vec![
        detail_spec("Copy", "copy_text", "a", ""),
        detail_spec("Bad URL", "open_url", "javascript:1", ""),
        detail_spec("Scope", "enter_scope", "to-zh", ""),
        detail_spec("Retry", "retry_query", "", ""),
        detail_spec("Settings", "open_plugin_settings", "", ""),
        detail_spec("Ping", "plugin_command", "ping", "arg"),
        detail_spec("Notify", "notify", "hi", ""),
        detail_spec("Unknown", "bogus", "", ""),
    ];
    let mapped = map_dynamic_secondary_actions(&package, &item);
    let labels: Vec<&str> = mapped.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(
        labels,
        ["Copy", "Scope", "Retry", "Settings", "Ping", "Notify"]
    );
    assert!(matches!(mapped[0].1, Action::CopyText(_)));
    assert!(matches!(mapped[1].1, Action::DynamicEnterScope { .. }));
    assert!(matches!(mapped[2].1, Action::DynamicRetryQuery { .. }));
    assert!(matches!(mapped[3].1, Action::OpenPluginSettings { .. }));
    assert!(matches!(mapped[4].1, Action::PluginCommand { .. }));
    assert!(matches!(mapped[5].1, Action::Notify { .. }));

    let mut all_valid = dynamic_item("r", "title");
    all_valid.secondary_actions = (0..7)
        .map(|index| detail_spec(&format!("Action {index}"), "notify", "x", ""))
        .collect();
    let mapped = map_dynamic_secondary_actions(&package, &all_valid);
    assert_eq!(mapped.len(), 6);
    assert_eq!(mapped[5].0, "Action 5");
}

#[test]
fn dynamic_detail_page_maps_blocks_actions_and_title_fallbacks() {
    let detail = sample_dynamic_detail();
    let actions = detail.actions.clone();
    let page = dynamic_detail_page("翻译", "翻译", &detail, &actions, "翻译 · Esc 返回");
    assert_eq!(page.kind, "plugin_dynamic_detail");
    assert_eq!(page.title, "你好 → Hello");
    assert_eq!(page.subtitle, "有道翻译");
    assert_eq!(page.status, "翻译 · Esc 返回");
    assert_eq!(page.blocks.len(), 6);
    assert_eq!(
        (page.blocks[0].kind.as_str(), page.blocks[0].text.as_str()),
        ("heading", "译文")
    );
    assert_eq!(
        (page.blocks[1].kind.as_str(), page.blocks[1].text.as_str()),
        ("paragraph", "Hello\nworld")
    );
    assert_eq!(
        (
            page.blocks[2].kind.as_str(),
            page.blocks[2].label.as_str(),
            page.blocks[2].text.as_str(),
            page.blocks[2].copyable
        ),
        ("key_value", "源语言", "中文", false)
    );
    assert_eq!(
        (
            page.blocks[3].kind.as_str(),
            page.blocks[3].title.as_str(),
            page.blocks[3].items.as_slice()
        ),
        ("list", "语种", &["英语".to_owned(), "日语".to_owned()][..])
    );
    assert_eq!(
        (
            page.blocks[4].kind.as_str(),
            page.blocks[4].label.as_str(),
            page.blocks[4].text.as_str(),
            page.blocks[4].copyable
        ),
        ("copyable", "译文", "Hello", true)
    );
    assert_eq!(
        (
            page.blocks[5].kind.as_str(),
            page.blocks[5].tone.as_str(),
            page.blocks[5].text.as_str()
        ),
        ("notice", "warning", "提示")
    );
    assert_eq!(page.actions.len(), 3);
    assert_eq!(page.actions[0].key, "detail-action-0");
    assert_eq!(page.actions[0].label, "复制译文");
    assert!(page.actions[0].primary);
    assert_eq!(page.actions[1].key, "detail-action-1");
    assert_eq!(page.actions[1].label, "译为中文");
    assert!(!page.actions[1].primary);
    assert_eq!(page.primary_key, "detail-action-0");

    let mut empty = detail.clone();
    empty.title = "   ".into();
    empty.subtitle = String::new();
    let page = dynamic_detail_page("翻译", "翻译", &empty, &[], "");
    assert_eq!(page.title, "翻译");
    assert_eq!(page.subtitle, "翻译");
    assert!(page.primary_key.is_empty());
    let page = dynamic_detail_page("翻译", "", &empty, &[], "");
    assert_eq!(page.title, "翻译");
    let mut subtitle_only = detail.clone();
    subtitle_only.title = String::new();
    subtitle_only.subtitle = "自定副标题".into();
    let page = dynamic_detail_page("翻译", "译为中文", &subtitle_only, &[], "");
    assert_eq!(page.title, "译为中文");
    assert_eq!(page.subtitle, "自定副标题");
}

#[test]
fn copyable_block_lookup_and_detail_action_keys_are_bounded() {
    let detail = sample_dynamic_detail();
    assert_eq!(detail_copyable_block(&detail, 4), Some(("译文", "Hello")));
    assert_eq!(detail_copyable_block(&detail, 0), None);
    assert_eq!(detail_copyable_block(&detail, 99), None);
    assert_eq!(
        format!("已复制{}", detail_copyable_block(&detail, 4).unwrap().0),
        "已复制译文"
    );
    assert_eq!(detail_action_index(&detail_action_key(2)), Some(2));
    assert_eq!(detail_action_index("detail-action-x"), None);
    assert_eq!(detail_action_index("0"), None);
}

#[test]
fn dynamic_enter_scope_and_settings_routes_reject_cross_or_missing_plugin() {
    let plugin = v5_detail_plugin(true);
    let installed = vec![plugin];
    let registry = crate::scopes::ScopeRegistry::build(&installed, &AppSettings::default());
    let current = Some("com.pipit.translate");
    assert_eq!(
        dynamic_enter_scope_target(
            current,
            &installed,
            &registry,
            "com.pipit.translate",
            "to-zh"
        ),
        Ok("com.pipit.translate:to-zh".to_owned())
    );
    assert!(
        dynamic_enter_scope_target(
            current,
            &installed,
            &registry,
            "com.pipit.translate",
            "missing"
        )
        .is_err()
    );
    assert!(
        dynamic_enter_scope_target(
            Some("com.other.plugin"),
            &installed,
            &registry,
            "com.pipit.translate",
            "to-zh"
        )
        .is_err()
    );
    let plan = plan_scope_selection(
        &registry,
        "com.pipit.translate:translate",
        "你好",
        "com.pipit.translate:to-zh",
    );
    assert_eq!(plan.target_scope_id, "com.pipit.translate:to-zh");
    assert!(!plan.replaced_query);
    assert_eq!(plan.updated_query, "你好");
    assert_eq!(plan.needle, "你好");

    assert!(plugin_settings_route_allowed(
        current,
        &installed,
        "com.pipit.translate"
    ));
    assert!(!plugin_settings_route_allowed(
        current,
        &installed,
        "com.other.plugin"
    ));
    assert!(!plugin_settings_route_allowed(
        Some("com.other.plugin"),
        &installed,
        "com.pipit.translate"
    ));
    let disabled = vec![v5_detail_plugin(false)];
    assert!(!plugin_settings_route_allowed(
        current,
        &disabled,
        "com.pipit.translate"
    ));
}

#[test]
fn required_settings_guidance_lists_missing_labels_and_opens_plugin_settings() {
    let package = v5_detail_package();
    let none = missing_required_settings(&package, None);
    assert_eq!(none, ["AppKey".to_owned(), "AppSecret".to_owned()]);
    let empty = HashMap::new();
    assert_eq!(
        missing_required_settings(&package, Some(&empty)),
        ["AppKey".to_owned(), "AppSecret".to_owned()]
    );
    let mut only_key = HashMap::new();
    only_key.insert("appkey".to_owned(), " key-value ".to_owned());
    assert_eq!(
        missing_required_settings(&package, Some(&only_key)),
        ["AppSecret".to_owned()]
    );
    let mut blank_key = HashMap::new();
    blank_key.insert("appkey".to_owned(), "   ".to_owned());
    blank_key.insert("appsecret".to_owned(), "s3cr3t-value".to_owned());
    assert_eq!(
        missing_required_settings(&package, Some(&blank_key)),
        ["AppKey".to_owned()]
    );
    let mut all = HashMap::new();
    all.insert("appkey".to_owned(), "key-value".to_owned());
    all.insert("appsecret".to_owned(), "s3cr3t-value".to_owned());
    assert!(missing_required_settings(&package, Some(&all)).is_empty());

    let plugin = v5_detail_plugin(true);
    let guidance = guidance_result_for(&plugin, &none, None);
    assert_eq!(guidance.item.title, "「翻译」需要配置：AppKey / AppSecret");
    assert_eq!(guidance.item.subtitle, "前往 设置 → 插件 → 翻译 填写");
    assert_eq!(guidance.item.group, "插件");
    assert_eq!(
        guidance.item.id,
        crate::kernel::navigation::GUIDANCE_RESULT_ID
    );
    assert_eq!(
        guidance.action,
        Action::OpenPluginSettings {
            plugin_id: "com.pipit.translate".into(),
        }
    );
    assert_eq!(guidance.plugin_id.as_deref(), Some("com.pipit.translate"));
    assert!(!guidance.item.title.contains("s3cr3t-value"));
    assert!(!guidance.item.subtitle.contains("s3cr3t-value"));
    assert!(!guidance.item.description.contains("s3cr3t-value"));

    // Preflight short-circuits to the guidance outcome when required
    // values are missing, and allows normal queries only when all exist.
    assert_eq!(
        dynamic_scope_preflight(&package, Some(&empty)),
        DynamicScopePreflight::Guidance(vec!["AppKey".to_owned(), "AppSecret".to_owned()])
    );
    assert_eq!(
        dynamic_scope_preflight(&package, Some(&all)),
        DynamicScopePreflight::Query
    );
}

#[test]
fn prepare_retry_removes_cache_bypasses_hits_and_recaches_the_new_result() {
    let now = std::time::Instant::now();
    let mut fixture = DynamicQueryFixture::new();
    fixture.error = Some("old error".into());
    let request = DynamicQueryRequest::new(
        "com.pipit.translate",
        "com.pipit.translate:translate",
        "translate",
        "你好",
    );
    let entry_key = DynamicQueryCacheKey::new("com.pipit.translate", "translate", "你好");
    assert!(
        fixture
            .cache
            .insert(entry_key.clone(), vec![dynamic_item("r1", "旧译文")], now)
    );
    let token = fixture.debounce.schedule(request.clone());
    {
        let mut fields = fixture.fields();
        fields.prepare_retry(&request);
    }
    assert!(fixture.cache.get(&entry_key, now).is_none());
    assert_eq!(fixture.cache.len(), 0);
    assert_eq!(fixture.debounce.pending_token(), None);
    assert_eq!(fixture.debounce.take_if_current(token, &request), None);
    assert!(fixture.items.is_empty());
    assert!(fixture.error.is_none());
    assert_eq!(fixture.generation, 8);
    assert_eq!(fixture.resolved_scope_id, request.resolved_scope_id);
    assert_eq!(fixture.query, request.query);

    // Retry mode ignores matching snapshots and cached results.
    assert_eq!(
        decide_dynamic_query(true, DynamicQueryMode::Retry, true, false),
        DynamicQueryDecision::SubmitNow
    );
    assert_eq!(
        decide_dynamic_query(false, DynamicQueryMode::Retry, false, false),
        DynamicQueryDecision::SubmitNow
    );

    let accepted = accept_and_cache_plugin_query(
        &mut fixture.cache,
        &mut fixture.query,
        &mut fixture.items,
        &mut fixture.error,
        PluginQueryAcceptContext {
            current_generation: fixture.generation,
            request_id: fixture.generation,
            owner_matches: true,
            current_resolved_scope_id: "com.pipit.translate:translate",
            event_plugin_id: "com.pipit.translate",
            event_raw_scope_id: "translate",
            event_query: "你好",
            event_items: vec![dynamic_item("r2", "新译文")],
            event_error: None,
        },
        now,
    );
    assert!(accepted);
    assert_eq!(fixture.cache.len(), 1);
    assert_eq!(
        fixture.cache.get(&entry_key, now).expect("re-cached")[0].title,
        "新译文"
    );
}

#[test]
fn reload_closes_dynamic_detail_and_closing_restores_selected_result() {
    let detail = sample_dynamic_detail();
    let active = Some(ActivePage::DynamicDetail {
        plugin_id: "com.pipit.translate".into(),
        plugin_name: "翻译".into(),
        result_key: dynamic_result_id(0),
        resolved_scope_id: "com.pipit.translate:translate".into(),
        raw_scope_id: "translate".into(),
        query: "你好".into(),
        detail,
        actions: Vec::new(),
        status: "翻译 · Esc 返回".into(),
    });
    assert!(page_closes_on_plugin_reload(&active));
    assert!(!page_closes_on_plugin_reload(&Some(ActivePage::Json {
        status: String::new(),
        output_is_error: false,
    })));
    assert!(!page_closes_on_plugin_reload(&None));

    let mut selected = Some(123);
    restore_selection_after_page_close(&active, &mut selected);
    assert_eq!(selected, Some(dynamic_result_id(0)));
    let mut other_selected = Some(99);
    restore_selection_after_page_close(
        &Some(ActivePage::Json {
            status: String::new(),
            output_is_error: false,
        }),
        &mut other_selected,
    );
    assert_eq!(other_selected, Some(99));
}

#[test]
fn plugin_query_finished_caches_success_and_rejects_stale_or_error_results() {
    let now = std::time::Instant::now();
    let mut cache = DynamicQueryCache::new();
    let mut cached_query = "hello".to_owned();
    let mut cached_items = Vec::new();
    let mut cached_error = None;
    let success_items = vec![dynamic_item("r1", "你好")];

    let accepted = accept_and_cache_plugin_query(
        &mut cache,
        &mut cached_query,
        &mut cached_items,
        &mut cached_error,
        PluginQueryAcceptContext {
            current_generation: 5,
            request_id: 5,
            owner_matches: true,
            current_resolved_scope_id: "com.pipit.translate:translate",
            event_plugin_id: "com.pipit.translate",
            event_raw_scope_id: "translate",
            event_query: "hello",
            event_items: success_items.clone(),
            event_error: None,
        },
        now,
    );
    assert!(accepted);
    assert_eq!(cached_items, success_items);
    assert_eq!(cache.len(), 1);
    let request = DynamicQueryRequest::new(
        "com.pipit.translate",
        "com.pipit.translate:translate",
        "translate",
        "hello",
    );
    assert_eq!(
        cache.get(&request.cache_key(), now),
        Some(success_items.clone())
    );

    // Error results are accepted into the UI state but never cached.
    cached_query = "bad".to_owned();
    let accepted = accept_and_cache_plugin_query(
        &mut cache,
        &mut cached_query,
        &mut cached_items,
        &mut cached_error,
        PluginQueryAcceptContext {
            current_generation: 5,
            request_id: 5,
            owner_matches: true,
            current_resolved_scope_id: "com.pipit.translate:translate",
            event_plugin_id: "com.pipit.translate",
            event_raw_scope_id: "translate",
            event_query: "bad",
            event_items: Vec::new(),
            event_error: Some("network failed".to_owned()),
        },
        now,
    );
    assert!(accepted);
    assert_eq!(cached_error.as_deref(), Some("network failed"));
    assert_eq!(cache.len(), 1);

    // A generation bump on keyboard edit rejects the in-flight response.
    cached_query = "stale".to_owned();
    let accepted = accept_and_cache_plugin_query(
        &mut cache,
        &mut cached_query,
        &mut cached_items,
        &mut cached_error,
        PluginQueryAcceptContext {
            current_generation: 4_u64.wrapping_add(1),
            request_id: 4,
            owner_matches: true,
            current_resolved_scope_id: "com.pipit.translate:translate",
            event_plugin_id: "com.pipit.translate",
            event_raw_scope_id: "translate",
            event_query: "stale",
            event_items: vec![dynamic_item("r2", "stale")],
            event_error: None,
        },
        now,
    );
    assert!(!accepted);
    assert_eq!(cache.len(), 1);
    assert_eq!(cached_query, "stale");

    // Accepted results for a snapshot that already moved on (scope/query or
    // owner mismatch) are not cached either.
    let mismatched: [(&str, bool, &str, &str); 3] = [
        ("com.pipit.translate", true, "other:translate", "hello"),
        (
            "com.pipit.translate",
            false,
            "com.pipit.translate:translate",
            "hello",
        ),
        (
            "com.pipit.translate",
            true,
            "com.pipit.translate:translate",
            "other",
        ),
    ];
    for (index, (owner, owner_matches, resolved, current_query)) in
        mismatched.into_iter().enumerate()
    {
        let generation = 10 + index as u64;
        let mut query = current_query.to_owned();
        let mut items = Vec::new();
        let mut error = None;
        let accepted = accept_and_cache_plugin_query(
            &mut cache,
            &mut query,
            &mut items,
            &mut error,
            PluginQueryAcceptContext {
                current_generation: generation,
                request_id: generation,
                owner_matches,
                current_resolved_scope_id: resolved,
                event_plugin_id: owner,
                event_raw_scope_id: "translate",
                event_query: "hello",
                event_items: vec![dynamic_item("r3", "mismatch")],
                event_error: None,
            },
            now,
        );
        assert!(accepted);
        assert_eq!(cache.len(), 1, "case {index} must not write the cache");
    }
}

struct DynamicQueryFixture {
    owner: Option<std::sync::Arc<crate::plugin_packages::InstalledPlugin>>,
    resolved_scope_id: String,
    query: String,
    items: Vec<pipit_protocol::rpc::DynamicPluginItem>,
    error: Option<String>,
    generation: u64,
    debounce: DynamicQueryDebounce,
    cache: DynamicQueryCache,
    inline: InlineQueryState,
    plugin_service: crate::plugin_runtime::PluginServiceHandle,
}

impl DynamicQueryFixture {
    fn new() -> Self {
        Self {
            owner: None,
            resolved_scope_id: "com.pipit.translate:translate".into(),
            query: "你好".into(),
            items: vec![dynamic_item("r1", "你好")],
            error: None,
            generation: 7,
            debounce: DynamicQueryDebounce::default(),
            cache: DynamicQueryCache::new(),
            inline: InlineQueryState::default(),
            plugin_service: crate::plugin_runtime::PluginServiceHandle::stopped_for_test(),
        }
    }

    fn fields(&mut self) -> DynamicQueryFieldsMut<'_> {
        DynamicQueryFieldsMut {
            owner: &mut self.owner,
            resolved_scope_id: &mut self.resolved_scope_id,
            query: &mut self.query,
            items: &mut self.items,
            error: &mut self.error,
            generation: &mut self.generation,
            debounce: &mut self.debounce,
            cache: &mut self.cache,
            inline: &mut self.inline,
            plugin_service: &self.plugin_service,
        }
    }
}

#[test]
fn dynamic_query_cleanup_cancels_pending_and_clears_cache_only_for_session_clear() {
    let now = std::time::Instant::now();
    let mut fixture = DynamicQueryFixture::new();
    fixture.error = Some("old error".into());
    let request = DynamicQueryRequest::new(
        "com.pipit.translate",
        "com.pipit.translate:translate",
        "translate",
        "你好",
    );
    let entry_key = DynamicQueryCacheKey::new("com.pipit.translate", "translate", "你好");
    assert!(
        fixture
            .cache
            .insert(entry_key.clone(), vec![dynamic_item("r1", "你好")], now,)
    );
    let token = fixture.debounce.schedule(request.clone());

    // Hiding with preserve_session cancels pending and resets the snapshot
    // but keeps the session cache for the next show.
    {
        let mut fields = fixture.fields();
        assert!(fields.cancel_pending().is_some());
        fields.reset_snapshot();
    }
    assert_eq!(fixture.debounce.pending_token(), None);
    assert_eq!(fixture.debounce.take_if_current(token, &request), None);
    assert!(fixture.owner.is_none());
    assert!(fixture.resolved_scope_id.is_empty());
    assert!(fixture.query.is_empty());
    assert!(fixture.items.is_empty());
    assert!(fixture.error.is_none());
    assert_eq!(fixture.generation, 8);
    assert_eq!(fixture.cache.len(), 1);
    assert!(fixture.cache.get(&entry_key, now).is_some());

    // Reload / hide without preserve_session / settings save clear the
    // session cache as well as the snapshot and pending debounce.
    fixture.query = "你好".into();
    fixture.items = vec![dynamic_item("r1", "你好")];
    fixture.debounce.schedule(request);
    fixture.fields().clear_session();
    assert!(fixture.debounce.pending().is_none());
    assert!(fixture.cache.is_empty());
    assert_eq!(fixture.generation, 9);
    assert!(fixture.items.is_empty());
    assert!(fixture.resolved_scope_id.is_empty());

    // Sanity-check the cache constants remain within ADR-0049 bounds.
    assert!((250..=300).contains(&crate::dynamic_query::DYNAMIC_QUERY_DEBOUNCE.as_millis()));
    assert_eq!(
        crate::dynamic_query::DYNAMIC_QUERY_DEBOUNCE,
        std::time::Duration::from_millis(300)
    );
    assert_eq!(crate::dynamic_query::DYNAMIC_QUERY_CACHE_MAX_ENTRIES, 8);
    assert_eq!(DYNAMIC_QUERY_CACHE_MAX_BYTES, 256 * 1024);
    assert_eq!(DYNAMIC_QUERY_CACHE_TTL, std::time::Duration::from_secs(60));
}

#[test]
fn dynamic_item_action_mapping_rejects_unknown_kinds_for_v5_and_keeps_v4_fallback() {
    let v5 = v5_detail_package();
    assert_eq!(v5.manifest_version, 5);
    let item = |kind: &str, value: &str| {
        let mut item = dynamic_item("r", "title");
        item.action_kind = kind.into();
        item.action_value = value.into();
        item
    };
    assert_eq!(
        map_dynamic_item_action(&v5, &item("copy_text", "Hello")),
        Ok(Action::CopyText("Hello".into()))
    );
    assert_eq!(
        map_dynamic_item_action(&v5, &item("fill_query", "你好")),
        Ok(Action::FillQuery("你好".into()))
    );
    assert_eq!(
        map_dynamic_item_action(&v5, &item("open_url", "https://example.com/a")),
        Ok(Action::OpenUri("https://example.com/a".into()))
    );
    assert_eq!(
        map_dynamic_item_action(&v5, &item("notify", "hi")),
        Ok(Action::Notify {
            title: "翻译".into(),
            body: "hi".into(),
        })
    );
    let mut command = item("plugin_command", "ping");
    command.action_argument = "arg".into();
    assert_eq!(
        map_dynamic_item_action(&v5, &command),
        Ok(Action::PluginCommand {
            plugin_id: "com.pipit.translate".into(),
            command_id: "ping".into(),
            argument: "arg".into(),
        })
    );
    let err = map_dynamic_item_action(&v5, &item("unknown_kind", "secret")).unwrap_err();
    assert!(err.contains("unknown_kind"), "{err}");
    assert!(map_dynamic_item_action(&v5, &item("open_url", "file:///C:/secret")).is_err());

    let v4 = crate::plugin_packages::parse_package(
        "PIPIT-PLUGIN-V4\n[plugin]\nid = com.example.v4\nname = V4\nversion = 1.0.0\nruntime = native\n[scope.find]\nlabel = Find\n",
    )
    .expect("valid v4 package");
    assert_eq!(v4.manifest_version, 4);
    assert_eq!(
        map_dynamic_item_action(&v4, &item("unknown_kind", "legacy")),
        Ok(Action::CopyText("legacy".into()))
    );
    assert_eq!(
        map_dynamic_item_action(&v4, &item("open_url", "file:///C:/secret")),
        Ok(Action::CopyText("file:///C:/secret".into()))
    );
    assert_eq!(
        map_dynamic_item_action(&v4, &item("open_url", "https://example.com")),
        Ok(Action::OpenUri("https://example.com".into()))
    );
}

#[test]
fn v5_dynamic_query_result_unknown_action_kind_maps_to_unsupported_action() {
    use std::sync::Arc;

    let package = crate::plugin_packages::parse_package(
        "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.dyn\nname = 动态\nversion = 1.0.0\nruntime = native\n[scope.find]\nlabel = 查找\n",
    )
    .expect("valid v5 package");
    assert_eq!(package.manifest_version, 5);
    let installed = vec![crate::plugin_packages::InstalledPlugin {
        package: package.clone(),
        enabled: true,
        bundled: false,
        bundled_policy: None,
    }];
    let mut state = test_kernel_state();
    state.scope_registry = crate::scopes::ScopeRegistry::build(&installed, &AppSettings::default());
    state.installed_plugins = installed;
    state.dynamic_plugin_owner = Some(Arc::new(crate::plugin_packages::InstalledPlugin {
        package,
        enabled: true,
        bundled: false,
        bundled_policy: None,
    }));
    state.dynamic_plugin_scope_id = "com.example.dyn:find".into();
    state.dynamic_plugin_query = "hello".into();
    let mut bad = dynamic_item("bad", "Bad");
    bad.action_kind = "unknown_kind".into();
    bad.action_value = "must-not-copy".into();
    state.dynamic_plugin_items = vec![bad, dynamic_item("good", "Good")];

    let resolved = state
        .scope_registry
        .parse_scoped_query("hello", "com.example.dyn:find");
    assert_eq!(resolved.scope_id, "com.example.dyn:find");
    assert_eq!(resolved.effective_query, "hello");
    let (_rows, results, ..) = crate::kernel::query::compute_scoped_view(
        &mut state,
        "hello",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(results.len(), 2);
    match &results[0].action {
        Action::Unsupported(message) => {
            assert!(message.contains("unknown_kind"), "{message}");
            assert!(!message.contains("must-not-copy"), "{message}");
        }
        other => panic!("unknown V5 action kind must not fall back to copy: {other:?}"),
    }
    assert_eq!(results[1].action, Action::CopyText("Good".into()));
}

fn inline_state_with(installed: Vec<crate::plugin_packages::InstalledPlugin>) -> KernelState {
    let mut state = test_kernel_state();
    // These tests exercise the inline lane mechanics; opt the deep plugin
    // sources into global search explicitly (product defaults are tab-only).
    state
        .settings
        .set_default_search_source(crate::settings::DEFAULT_SEARCH_SOURCE_AGENT_SESSIONS, true);
    state
        .settings
        .set_default_search_source(crate::settings::DEFAULT_SEARCH_SOURCE_IDE_PROJECTS, true);
    state.scope_registry = crate::scopes::ScopeRegistry::build(&installed, &state.settings);
    state.installed_plugins = installed;
    state.backend = crate::kernel::state::SearchBackend::Commands(Box::default());
    state
}

fn inline_bundled_plugin(
    manifest: &str,
    enabled: bool,
    bundled: bool,
) -> crate::plugin_packages::InstalledPlugin {
    crate::plugin_packages::InstalledPlugin {
        package: crate::plugin_packages::parse_package(manifest).expect("valid test package"),
        enabled,
        bundled,
        bundled_policy: None,
    }
}

fn compute_global(
    state: &mut KernelState,
    query: &str,
    mode: DynamicQueryMode,
) -> Vec<SearchResult> {
    let resolved = state.scope_registry.parse_scoped_query(query, "all");
    let (_rows, results, ..) =
        crate::kernel::query::compute_scoped_view(state, query, &resolved, false, false, mode);
    results
}

#[test]
fn trusted_inline_gate_requires_enabled_bundled_first_party_plugin() {
    const DEV: &str =
        include_str!("../../../../../plugins/first-party/developer-tools/manifest.pipit");
    const SYSTEM: &str =
        include_str!("../../../../../plugins/first-party/system-tools/manifest.pipit");
    let dev = inline_bundled_plugin(DEV, true, true);
    assert!(is_trusted_inline_plugin(&dev));
    assert!(is_trusted_inline_plugin(&inline_bundled_plugin(
        SYSTEM, true, true
    )));
    assert!(!is_trusted_inline_plugin(&inline_bundled_plugin(
        DEV, false, true
    )));
    assert!(!is_trusted_inline_plugin(&inline_bundled_plugin(
        DEV, true, false
    )));

    let untrusted_id = "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.untrusted\nname = Untrusted\n\
         version = 1.0.0\nruntime = native\n[scope.calc]\nlabel = Calc\ninline = true\n";
    assert!(!is_trusted_inline_plugin(&inline_bundled_plugin(
        untrusted_id,
        true,
        true
    )));

    let declarative = "PIPIT-PLUGIN-V5\n[plugin]\nid = com.pipit.translate\nname = 翻译\n\
         version = 0.1.0\n[scope.fy]\nlabel = 翻译\ninline = true\n";
    assert!(!is_trusted_inline_plugin(&inline_bundled_plugin(
        declarative,
        true,
        true
    )));

    let native_optional = "PIPIT-PLUGIN-V5\n[plugin]\nid = com.pipit.translate\nname = 翻译\n\
         version = 0.1.0\nruntime = native\n[scope.fy]\nlabel = 翻译\ninline = true\n";
    assert!(is_trusted_inline_plugin(&inline_bundled_plugin(
        native_optional,
        true,
        true
    )));
}

#[test]
fn single_character_global_query_does_not_target_inline_plugins() {
    const DEV: &str =
        include_str!("../../../../../plugins/first-party/developer-tools/manifest.pipit");
    let mut state = inline_state_with(vec![inline_bundled_plugin(DEV, true, true)]);
    for mode in [
        DynamicQueryMode::Immediate,
        DynamicQueryMode::Debounced,
        DynamicQueryMode::Retry,
    ] {
        let _ = compute_global(&mut state, "1", mode);
        assert!(
            state.inline_query.slots.is_empty(),
            "single-character query must not allocate inline slots ({mode:?})"
        );
        assert!(state.inline_query.query.is_empty());
        assert!(
            state.dynamic_query_debounce.pending().is_none(),
            "single-character query must not schedule an inline debounce ({mode:?})"
        );
    }
    // Whitespace padding does not make a one-character query eligible.
    let _ = compute_global(&mut state, "  1  ", DynamicQueryMode::Immediate);
    assert!(state.inline_query.slots.is_empty());

    // A two-character query is eligible again.
    compute_global(&mut state, "1+", DynamicQueryMode::Immediate);
    assert_eq!(state.inline_query.slots.len(), 6);

    // Typing back down to a single character clears the active inline session
    // and any pending debounce.
    compute_global(&mut state, "2+3", DynamicQueryMode::Debounced);
    assert!(state.dynamic_query_debounce.pending().is_some());
    compute_global(&mut state, "2", DynamicQueryMode::Debounced);
    assert!(state.inline_query.slots.is_empty());
    assert!(state.inline_query.query.is_empty());
    assert!(state.dynamic_query_debounce.pending().is_none());
}

#[test]
fn global_query_debounces_then_batches_trusted_inline_scopes() {
    const DEV: &str =
        include_str!("../../../../../plugins/first-party/developer-tools/manifest.pipit");
    let mut state = inline_state_with(vec![inline_bundled_plugin(DEV, true, true)]);
    let results = compute_global(&mut state, "1+2", DynamicQueryMode::Debounced);
    assert!(
        results
            .iter()
            .all(|result| result.item.group != crate::kernel::query::INLINE_PLUGIN_GROUP),
        "debounced inline query has no results before its timer fires"
    );
    assert_eq!(state.inline_query.query, "1+2");
    let scopes: Vec<String> = state
        .inline_query
        .slots
        .iter()
        .map(|slot| slot.request.raw_scope_id.clone())
        .collect();
    assert_eq!(
        scopes,
        ["encode", "generate", "calculate", "convert", "json", "diff"]
    );
    assert!(
        state
            .inline_query
            .slots
            .iter()
            .all(|slot| !slot.complete && slot.request_id.is_none())
    );
    assert!(state.inline_query.slots.len() <= MAX_INLINE_QUERY_SLOTS);
    let debounce_token = state
        .dynamic_query_debounce
        .pending_token()
        .expect("debounced global query schedules one inline batch");
    fire_dynamic_query_debounce(&mut state, debounce_token);
    assert!(state.dynamic_query_debounce.pending_token().is_none());
    let request_ids: Vec<u64> = state
        .inline_query
        .slots
        .iter()
        .map(|slot| slot.request_id.expect("batch assigns request ids"))
        .collect();
    assert!(request_ids.windows(2).all(|pair| pair[0] < pair[1]));

    // Re-evaluating the same global query explicitly reuses in-flight ids.
    compute_global(&mut state, "1+2", DynamicQueryMode::Immediate);
    let same_ids: Vec<u64> = state
        .inline_query
        .slots
        .iter()
        .map(|slot| slot.request_id.expect("in-flight request id kept"))
        .collect();
    assert_eq!(same_ids, request_ids);

    // A new query invalidates the previous slots and allocates newer ids.
    compute_global(&mut state, "2+3", DynamicQueryMode::Immediate);
    assert_eq!(state.inline_query.query, "2+3");
    let newer_ids: Vec<u64> = state
        .inline_query
        .slots
        .iter()
        .map(|slot| slot.request_id.expect("new batch request ids"))
        .collect();
    assert!(
        newer_ids
            .iter()
            .all(|id| request_ids.iter().all(|old| id != old)),
        "new query must not reuse stale request ids"
    );
}

#[test]
fn inline_results_render_before_local_results_and_cache_reuses_slots() {
    use crate::kernel::plugins::{
        InlinePluginQueryAcceptContext, accept_and_cache_inline_plugin_query,
    };
    const DEV: &str =
        include_str!("../../../../../plugins/first-party/developer-tools/manifest.pipit");
    let mut state = inline_state_with(vec![inline_bundled_plugin(DEV, true, true)]);
    let now = std::time::Instant::now();
    compute_global(&mut state, "2+3", DynamicQueryMode::Immediate);
    let calc_index = state
        .inline_query
        .slots
        .iter()
        .position(|slot| slot.request.raw_scope_id == "calculate")
        .unwrap();
    let calc_request = state.inline_query.slots[calc_index]
        .request_id
        .expect("calculate request submitted");
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id: calc_request,
            event_plugin_id: "com.pipit.developer-tools",
            event_raw_scope_id: "calculate",
            event_query: "2+3",
            event_items: vec![dynamic_item("calc", "= 5")],
            event_error: None,
        },
        now,
    ));
    assert!(state.inline_query.slots[calc_index].complete);
    assert_eq!(state.inline_query.slots[calc_index].items.len(), 1);
    assert_eq!(state.dynamic_query_cache.len(), 1);

    let results = compute_global(&mut state, "2+3", DynamicQueryMode::Immediate);
    assert_eq!(
        results[0].item.group,
        crate::kernel::query::INLINE_PLUGIN_GROUP
    );
    assert_eq!(results[0].item.title, "= 5");
    assert_eq!(results[0].item.title, "= 5");
    let resolved = state.scope_registry.parse_scoped_query("2+3", "all");
    let (rows, ..) = crate::kernel::query::compute_scoped_view(
        &mut state,
        "2+3",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(rows[0].title, "内联结果");
    assert!(rows[0].is_header);
    assert_eq!(rows[1].title, "= 5");
    assert_eq!(rows[1].group, crate::kernel::query::INLINE_PLUGIN_GROUP);

    // Switching away and back repopulates the cached scope immediately and
    // only debounces the remaining incomplete scopes.
    compute_global(&mut state, "9+9", DynamicQueryMode::Immediate);
    assert_eq!(state.inline_query.slots.len(), 6);
    assert!(state.inline_query.slots.iter().all(|slot| !slot.complete));
    let results = compute_global(&mut state, "2+3", DynamicQueryMode::Debounced);
    assert_eq!(results[0].item.title, "= 5");
    let cached = &state.inline_query.slots[calc_index];
    assert!(cached.complete);
    assert_eq!(cached.request_id, None);
    assert_eq!(cached.items.len(), 1);
    let pending = state
        .dynamic_query_debounce
        .pending_token()
        .expect("remaining scopes are debounced");
    let token = state
        .dynamic_query_debounce
        .pending()
        .expect("pending inline request")
        .request
        .clone();
    assert_eq!(token.query, "2+3");
    fire_dynamic_query_debounce(&mut state, pending);
    assert_eq!(state.inline_query.slots[calc_index].request_id, None);
    assert!(
        state
            .inline_query
            .slots
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != calc_index)
            .all(|(_, slot)| slot.request_id.is_some()),
        "only incomplete uncached scopes are batched"
    );
}

#[test]
fn inline_acceptance_rejects_stale_generation_and_errors_do_not_cache() {
    use crate::kernel::plugins::{
        InlinePluginQueryAcceptContext, accept_and_cache_inline_plugin_query,
    };
    const DEV: &str =
        include_str!("../../../../../plugins/first-party/developer-tools/manifest.pipit");
    let mut state = inline_state_with(vec![inline_bundled_plugin(DEV, true, true)]);
    let now = std::time::Instant::now();
    compute_global(&mut state, "1+2", DynamicQueryMode::Immediate);
    let old_id = state
        .inline_query
        .slots
        .iter()
        .find(|slot| slot.request.raw_scope_id == "calculate")
        .and_then(|slot| slot.request_id)
        .unwrap();
    compute_global(&mut state, "2+3", DynamicQueryMode::Immediate);
    let current_id = state
        .inline_query
        .slots
        .iter()
        .find(|slot| slot.request.raw_scope_id == "calculate")
        .and_then(|slot| slot.request_id)
        .unwrap();
    assert_ne!(old_id, current_id);

    assert!(!accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id: old_id,
            event_plugin_id: "com.pipit.developer-tools",
            event_raw_scope_id: "calculate",
            event_query: "1+2",
            event_items: vec![dynamic_item("stale", "= 3")],
            event_error: None,
        },
        now,
    ));
    assert_eq!(state.dynamic_query_cache.len(), 0);
    assert!(
        state
            .inline_query
            .slots
            .iter()
            .all(|slot| slot.items.is_empty())
    );

    // A slot tagged with an older inline generation is rejected too.
    let current_generation = state.inline_query.generation;
    let calc_pos = state
        .inline_query
        .slots
        .iter()
        .position(|slot| slot.request.raw_scope_id == "calculate")
        .unwrap();
    state.inline_query.slots[calc_pos].generation = current_generation.wrapping_sub(1);
    assert!(!accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id: current_id,
            event_plugin_id: "com.pipit.developer-tools",
            event_raw_scope_id: "calculate",
            event_query: "2+3",
            event_items: vec![dynamic_item("stale-gen", "= 5")],
            event_error: None,
        },
        now,
    ));
    state.inline_query.slots[calc_pos].generation = current_generation;

    // Matching request ids still need the current query, plugin and scope.
    for (plugin_id, scope, query) in [
        ("com.pipit.developer-tools", "calculate", "1+2"),
        ("com.pipit.developer-tools", "convert", "2+3"),
        ("com.example.other", "calculate", "2+3"),
    ] {
        assert!(!accept_and_cache_inline_plugin_query(
            &mut state,
            InlinePluginQueryAcceptContext {
                request_id: current_id,
                event_plugin_id: plugin_id,
                event_raw_scope_id: scope,
                event_query: query,
                event_items: vec![dynamic_item("bad", "bad")],
                event_error: None,
            },
            now,
        ));
    }
    assert_eq!(state.dynamic_query_cache.len(), 0);

    // Error responses mark the slot complete with no items and never cache.
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id: current_id,
            event_plugin_id: "com.pipit.developer-tools",
            event_raw_scope_id: "calculate",
            event_query: "2+3",
            event_items: vec![dynamic_item("ignored", "= 5")],
            event_error: Some("evaluation failed".into()),
        },
        now,
    ));
    let calc = state
        .inline_query
        .slots
        .iter()
        .find(|slot| slot.request.raw_scope_id == "calculate")
        .unwrap();
    assert!(calc.complete);
    assert!(calc.items.is_empty());
    assert_eq!(state.dynamic_query_cache.len(), 0);

    // A successful current response is accepted and cached, then a newer
    // query makes the same response stale.
    compute_global(&mut state, "4+5", DynamicQueryMode::Immediate);
    let success_id = state
        .inline_query
        .slots
        .iter()
        .find(|slot| slot.request.raw_scope_id == "calculate")
        .and_then(|slot| slot.request_id)
        .unwrap();
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id: success_id,
            event_plugin_id: "com.pipit.developer-tools",
            event_raw_scope_id: "calculate",
            event_query: "4+5",
            event_items: vec![dynamic_item("ok", "= 9")],
            event_error: None,
        },
        now,
    ));
    assert_eq!(state.dynamic_query_cache.len(), 1);
    compute_global(&mut state, "5+6", DynamicQueryMode::Immediate);
    assert!(!accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id: success_id,
            event_plugin_id: "com.pipit.developer-tools",
            event_raw_scope_id: "calculate",
            event_query: "4+5",
            event_items: vec![dynamic_item("late", "= 9")],
            event_error: None,
        },
        now,
    ));
    assert_eq!(state.dynamic_query_cache.len(), 1);
    assert!(
        state
            .inline_query
            .slots
            .iter()
            .all(|slot| slot.items.is_empty())
    );
}

#[test]
fn inline_routing_skips_untrusted_disabled_and_missing_settings_plugins() {
    use crate::kernel::query::INLINE_PLUGIN_GROUP;
    const DEV: &str =
        include_str!("../../../../../plugins/first-party/developer-tools/manifest.pipit");

    let untrusted_manifest = "PIPIT-PLUGIN-V5\n[plugin]\nid = com.example.untrusted\nname = Untrusted\n\
         version = 1.0.0\nruntime = native\n[scope.calc]\nlabel = Calc\ninline = true\n";
    let mut untrusted =
        inline_state_with(vec![inline_bundled_plugin(untrusted_manifest, true, true)]);
    let results = compute_global(&mut untrusted, "1+2", DynamicQueryMode::Immediate);
    assert!(untrusted.inline_query.slots.is_empty());
    assert!(results.iter().all(|r| r.item.group != INLINE_PLUGIN_GROUP));

    let mut disabled = inline_state_with(vec![inline_bundled_plugin(DEV, false, true)]);
    let results = compute_global(&mut disabled, "1+2", DynamicQueryMode::Immediate);
    assert!(disabled.inline_query.slots.is_empty());
    assert!(results.iter().all(|r| r.item.group != INLINE_PLUGIN_GROUP));

    let required_setting = "PIPIT-PLUGIN-V5\n[plugin]\nid = com.pipit.developer-tools\n\
         name = Dev\nversion = 0.1.0\nruntime = native\n[setting.token]\nlabel = Token\n\
         type = string\nrequired = true\n[scope.calc]\nlabel = Calc\ninline = true\n";
    let mut missing = inline_state_with(vec![inline_bundled_plugin(required_setting, true, true)]);
    let results = compute_global(&mut missing, "1+2", DynamicQueryMode::Immediate);
    assert!(
        missing.inline_query.slots.is_empty(),
        "missing required settings must not schedule inline queries"
    );
    assert!(results.iter().all(|r| r.item.group != INLINE_PLUGIN_GROUP));
    missing.plugin_settings_cache.insert(
        "com.pipit.developer-tools".into(),
        HashMap::from([("token".to_owned(), "configured".to_owned())]),
    );
    compute_global(&mut missing, "1+2", DynamicQueryMode::Immediate);
    assert_eq!(missing.inline_query.slots.len(), 1);
    assert_eq!(missing.inline_query.slots[0].request.raw_scope_id, "calc");

    // Acceptance also rejects forged events for a non-trusted plugin.
    let mut forged = inline_state_with(vec![inline_bundled_plugin(untrusted_manifest, true, true)]);
    forged.inline_query = InlineQueryState {
        query: "1+2".into(),
        generation: 0,
        slots: vec![InlineQuerySlot {
            request: DynamicQueryRequest::new(
                "com.example.untrusted",
                "com.example.untrusted:calc",
                "calc",
                "1+2",
            ),
            generation: 0,
            request_id: Some(7),
            items: Vec::new(),
            complete: false,
        }],
        warming_up: Default::default(),
    };
    assert!(
        !crate::kernel::plugins::accept_and_cache_inline_plugin_query(
            &mut forged,
            crate::kernel::plugins::InlinePluginQueryAcceptContext {
                request_id: 7,
                event_plugin_id: "com.example.untrusted",
                event_raw_scope_id: "calc",
                event_query: "1+2",
                event_items: vec![dynamic_item("forged", "forged")],
                event_error: None,
            },
            std::time::Instant::now(),
        )
    );
    assert_eq!(forged.inline_query.slots[0].request_id, Some(7));
    assert!(forged.inline_query.slots[0].items.is_empty());
    assert_eq!(forged.dynamic_query_cache.len(), 0);
}

#[test]
fn inline_and_scoped_plugin_sections_use_distinct_headers() {
    let mut inline = result(Action::CopyText("x".into()), "Inline");
    inline.item.group = crate::kernel::query::INLINE_PLUGIN_GROUP.into();
    let mut scoped_plugin = result(Action::CopyText("y".into()), "Scoped Plugin");
    scoped_plugin.item.group = "插件".into();
    let mut app = result(Action::CopyText("z".into()), "App");
    app.item.group = "应用".into();
    let rows =
        crate::kernel::query::rows_for_results_with_home(&[inline, app, scoped_plugin], 10, false);
    let headers: Vec<&str> = rows
        .iter()
        .filter(|row| row.is_header)
        .map(|row| row.title.as_str())
        .collect();
    assert_eq!(headers, ["内联结果", "应用", "插件"]);
    let mut unique = headers.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        unique.len(),
        headers.len(),
        "section headers must never repeat: {headers:?}"
    );
}

#[test]
fn cached_base_refresh_keeps_inline_rows_and_skips_catalog_research() {
    use crate::kernel::plugins::{
        InlinePluginQueryAcceptContext, accept_and_cache_inline_plugin_query,
    };
    use crate::kernel::query::INLINE_PLUGIN_GROUP;
    const DEV: &str =
        include_str!("../../../../../plugins/first-party/developer-tools/manifest.pipit");
    let mut state = inline_state_with(vec![inline_bundled_plugin(DEV, true, true)]);
    let resolved = state.scope_registry.parse_scoped_query("2+3", "all");
    let (_rows, _results, ..) = crate::kernel::query::compute_scoped_view(
        &mut state,
        "2+3",
        &resolved,
        false,
        false,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(state.full_results_query, "2+3");

    // A non-empty query with zero local hits is still a reusable cached base:
    // recomputing would repopulate the catalog's web results.
    state.full_results.clear();
    let (_rows, _results, ..) = crate::kernel::query::compute_scoped_view(
        &mut state,
        "2+3",
        &resolved,
        false,
        true,
        DynamicQueryMode::Immediate,
    );
    assert!(
        state.full_results.is_empty(),
        "cached empty base must be reused instead of re-running the catalog search"
    );

    // Put a sentinel local result in the cached base and accept one inline
    // scope; a cached refresh must keep the sentinel (never re-search).
    let mut local = result(Action::CopyText("local".into()), "Local Sentinel");
    local.item.id = 4242;
    local.item.group = "应用".into();
    state.full_results = vec![local];
    let calc_index = state
        .inline_query
        .slots
        .iter()
        .position(|slot| slot.request.raw_scope_id == "calculate")
        .unwrap();
    let calc_request = state.inline_query.slots[calc_index]
        .request_id
        .expect("calculate request submitted");
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id: calc_request,
            event_plugin_id: "com.pipit.developer-tools",
            event_raw_scope_id: "calculate",
            event_query: "2+3",
            event_items: vec![dynamic_item("calc", "= 5")],
            event_error: None,
        },
        std::time::Instant::now(),
    ));
    let (rows, results, ..) = crate::kernel::query::compute_scoped_view(
        &mut state,
        "2+3",
        &resolved,
        false,
        true,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(state.full_results.len(), 1);
    assert_eq!(state.full_results[0].item.id, 4242);
    assert_eq!(results[0].item.group, INLINE_PLUGIN_GROUP);
    assert_eq!(results[0].item.title, "= 5");
    assert!(
        results
            .iter()
            .any(|item| item.item.title == "Local Sentinel"),
        "cached local base must stay in the merged results"
    );
    assert_eq!(rows[0].title, "内联结果");
    assert_eq!(rows[1].title, "= 5");
    let first_row_id = rows[1].id;
    let sentinel_position = rows
        .iter()
        .position(|row| !row.is_header && row.id == 4242)
        .expect("sentinel row");
    assert!(
        rows.iter()
            .position(|row| !row.is_header && row.id == first_row_id)
            .unwrap()
            < sentinel_position,
        "inline rows stay ahead of local rows"
    );

    // A second inline scope completing for the same keystroke keeps ordering
    // stable and still reuses the cached base.
    let convert_index = state
        .inline_query
        .slots
        .iter()
        .position(|slot| slot.request.raw_scope_id == "convert")
        .unwrap();
    let convert_request = state.inline_query.slots[convert_index]
        .request_id
        .expect("convert request submitted");
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id: convert_request,
            event_plugin_id: "com.pipit.developer-tools",
            event_raw_scope_id: "convert",
            event_query: "2+3",
            event_items: vec![dynamic_item("convert", "Converted")],
            event_error: None,
        },
        std::time::Instant::now(),
    ));
    let (rows_after, results_after, ..) = crate::kernel::query::compute_scoped_view(
        &mut state,
        "2+3",
        &resolved,
        false,
        true,
        DynamicQueryMode::Immediate,
    );
    assert_eq!(state.full_results.len(), 1);
    assert_eq!(state.full_results[0].item.id, 4242);
    assert_eq!(rows_after[1].id, first_row_id);
    assert_eq!(rows_after[1].title, "= 5");
    assert_eq!(rows_after[2].title, "Converted");
    assert_eq!(
        results_after
            .iter()
            .filter(|item| item.item.group == INLINE_PLUGIN_GROUP)
            .count(),
        2
    );
    assert!(
        results_after
            .iter()
            .any(|item| item.item.title == "Local Sentinel")
    );
}

#[test]
fn spoofed_same_id_install_is_not_bundled_and_gets_no_inline_routing() {
    use crate::kernel::query::INLINE_PLUGIN_GROUP;
    const DEV: &str =
        include_str!("../../../../../plugins/first-party/developer-tools/manifest.pipit");
    let id = "com.pipit.developer-tools";
    let target = pipit_protocol::native::NativeTarget::current().expect("supported test host");
    let entry = target.archive_entry_name();
    let package_bytes = |manifest: &str, marker: u8| {
        let exe = host_executable_bytes(marker);
        crate::plugin_packages::create_stored_zip(&[
            ("manifest.pipit", manifest.as_bytes()),
            (entry.as_str(), exe.as_slice()),
        ])
    };
    let root = std::env::temp_dir().join(format!(
        "pipit-inline-spoof-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&root);
    let bundled = root.join("bundled");
    let installed = root.join("installed");
    let workers = root.join("workers");
    std::fs::create_dir_all(&bundled).unwrap();
    std::fs::write(
        bundled.join(format!("{id}.pipitpkg")),
        package_bytes(DEV, 1),
    )
    .unwrap();
    let report =
        crate::bundled_plugins::sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    let trusted_installed = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    assert_eq!(trusted_installed.len(), 1);
    assert!(trusted_installed[0].bundled);
    assert!(is_trusted_inline_plugin(&trusted_installed[0]));

    // A third-party package reusing the first-party id, installed explicitly
    // with a strictly higher version (accepted by the required policy) is
    // still not the bundled artifact.
    let spoof_manifest = DEV.replacen("version = 0.3.0", "version = 9.0.0", 1);
    let spoof_path = root.join("spoof.pipitpkg");
    std::fs::write(&spoof_path, package_bytes(&spoof_manifest, 2)).unwrap();
    let trusted_ids = crate::bundled_plugins::trusted_bundled_ids_in(Some(&bundled));
    crate::bundled_plugins::install_package_with_bundled_policy(
        &spoof_path,
        &installed,
        &workers,
        &trusted_ids,
    )
    .unwrap();
    let installed_plugins = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    assert_eq!(installed_plugins.len(), 1);
    assert_eq!(installed_plugins[0].package.version, "9.0.0");
    assert!(
        !installed_plugins[0].bundled,
        "same id with different bytes must not be bundled"
    );
    assert_eq!(installed_plugins[0].bundled_policy, None);
    assert!(!is_trusted_inline_plugin(&installed_plugins[0]));
    let mut state = inline_state_with(installed_plugins);
    let results = compute_global(&mut state, "1+2", DynamicQueryMode::Immediate);
    assert!(
        state.inline_query.slots.is_empty(),
        "spoofed same-id install must not receive inline slots"
    );
    assert!(
        results
            .iter()
            .all(|item| item.item.group != INLINE_PLUGIN_GROUP)
    );

    // Same-version tampering directly in the installed dir is untrusted too.
    std::fs::write(
        installed.join(format!("{id}.pipitpkg")),
        package_bytes(DEV, 3),
    )
    .unwrap();
    let tampered = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    assert_eq!(tampered[0].package.version, "0.3.0");
    assert!(!tampered[0].bundled);

    let _ = std::fs::remove_dir_all(&root);
}

fn manifest_without_line(manifest: &str, prefix: &str) -> String {
    manifest
        .lines()
        .filter(|line| !line.trim_start().starts_with(prefix))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn inline_routing_skips_scopes_missing_required_permissions_silently() {
    use crate::kernel::query::INLINE_PLUGIN_GROUP;
    const AGENT: &str =
        include_str!("../../../../../plugins/first-party/agent-sessions/manifest.pipit");
    const IDE: &str =
        include_str!("../../../../../plugins/first-party/ide-projects/manifest.pipit");

    // Bundled manifests that declare the needed capabilities get inline slots.
    let mut granted = inline_state_with(vec![
        inline_bundled_plugin(AGENT, true, true),
        inline_bundled_plugin(IDE, true, true),
    ]);
    let _ = compute_global(&mut granted, "fix plugin", DynamicQueryMode::Immediate);
    assert_eq!(granted.inline_query.slots.len(), 2);

    // A trusted package whose scope does not declare inline=true is not targeted.
    let no_inline = manifest_without_line(AGENT, "inline = true");
    let mut plain = inline_state_with(vec![inline_bundled_plugin(&no_inline, true, true)]);
    let _ = compute_global(&mut plain, "fix plugin", DynamicQueryMode::Immediate);
    assert!(
        plain.inline_query.slots.is_empty(),
        "scope without inline=true must not enter the inline lane"
    );

    // No filesystem_read → the scope cannot scan local data → skipped, with
    // no error row and no guidance/settings row.
    let no_fs = manifest_without_line(AGENT, "filesystem_read");
    let mut agent = inline_state_with(vec![inline_bundled_plugin(&no_fs, true, true)]);
    let results = compute_global(&mut agent, "fix plugin", DynamicQueryMode::Immediate);
    assert!(
        agent.inline_query.slots.is_empty(),
        "missing filesystem_read permission must skip the inline scope"
    );
    assert!(results.iter().all(|r| r.item.group != INLINE_PLUGIN_GROUP));
    assert!(
        results
            .iter()
            .all(|r| !r.item.title.contains("需要配置") && !r.item.title.contains("启用")),
        "a skipped inline scope must not surface error or guidance rows: {:?}",
        results
            .iter()
            .map(|r| r.item.title.as_str())
            .collect::<Vec<_>>()
    );

    // agent-sessions also needs process_spawn to open the chosen session.
    let no_spawn = manifest_without_line(AGENT, "process_spawn");
    let mut agent = inline_state_with(vec![inline_bundled_plugin(&no_spawn, true, true)]);
    let _ = compute_global(&mut agent, "fix plugin", DynamicQueryMode::Immediate);
    assert!(agent.inline_query.slots.is_empty());

    // ide-projects also needs window_control to focus the opened IDE window.
    let no_window = manifest_without_line(IDE, "window_control");
    let mut ide = inline_state_with(vec![inline_bundled_plugin(&no_window, true, true)]);
    let _ = compute_global(&mut ide, "fix plugin", DynamicQueryMode::Immediate);
    assert!(ide.inline_query.slots.is_empty());
}

#[test]
fn inline_cold_start_scan_runs_on_lane_thread_and_never_blocks_the_query_path() {
    use crate::kernel::plugins::{
        InlinePluginQueryAcceptContext, accept_and_cache_inline_plugin_query,
    };
    use crate::kernel::query::INLINE_PLUGIN_GROUP;
    use crate::plugin_runtime::PluginServiceEvent;
    use crate::plugin_runtime::cold_start_lane::service_with_blocking_scan;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    const AGENT: &str =
        include_str!("../../../../../plugins/first-party/agent-sessions/manifest.pipit");

    let events: Arc<Mutex<Vec<PluginServiceEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let (service, lane) = service_with_blocking_scan(move |event| {
        sink.lock().unwrap().push(event);
    });
    let mut state = inline_state_with(vec![inline_bundled_plugin(AGENT, true, true)]);
    state.plugin_service = service;

    // The cold scan is still blocked on the lane thread: computing the view
    // must return immediately with no inline rows instead of running the scan
    // (or waiting for it) on the caller thread.
    let started = Instant::now();
    let results = compute_global(&mut state, "修复插件", DynamicQueryMode::Immediate);
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(500),
        "query path blocked on the cold-start scan: {elapsed:?}"
    );
    assert!(results.iter().all(|r| r.item.group != INLINE_PLUGIN_GROUP));
    assert_eq!(
        lane.wait_started(1),
        vec!["com.pipit.agent-sessions:agent-sessions:修复插件".to_owned()],
        "the cold first scan must start on the plugin lane thread"
    );
    assert!(events.lock().unwrap().is_empty());

    // Releasing the lane delivers the result asynchronously; only then does
    // the host accept it and surface the inline row on the next refresh.
    lane.release();
    let query_finished = (0..200).find_map(|_| {
        let mut guard = events.lock().unwrap();
        if guard.is_empty() {
            drop(guard);
            std::thread::sleep(Duration::from_millis(10));
            None
        } else {
            Some(guard.remove(0))
        }
    });
    let Some(PluginServiceEvent::QueryFinished {
        request_id,
        plugin_id,
        scope_id,
        query,
        result,
    }) = query_finished
    else {
        panic!("lane did not deliver a QueryFinished event");
    };
    let items = result.expect("cold-start result");
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id,
            event_plugin_id: &plugin_id,
            event_raw_scope_id: &scope_id,
            event_query: &query,
            event_items: items,
            event_error: None,
        },
        Instant::now(),
    ));
    let results = compute_global(&mut state, "修复插件", DynamicQueryMode::Immediate);
    assert!(
        results
            .iter()
            .any(|r| r.item.title == "hit 修复插件" && r.item.group == INLINE_PLUGIN_GROUP),
        "inline results must arrive after the lane finishes: {:?}",
        results
            .iter()
            .map(|r| r.item.title.as_str())
            .collect::<Vec<_>>()
    );
}

#[test]
fn cold_start_timeout_gates_inline_scope_until_a_scope_query_succeeds() {
    use crate::kernel::plugins::{
        InlinePluginQueryAcceptContext, accept_and_cache_inline_plugin_query,
        mark_inline_scope_warmed,
    };
    use crate::kernel::query::INLINE_PLUGIN_GROUP;
    const AGENT: &str =
        include_str!("../../../../../plugins/first-party/agent-sessions/manifest.pipit");
    const AGENT_ID: &str = "com.pipit.agent-sessions";
    const SCOPE_KEY: &str = "com.pipit.agent-sessions:agent-sessions";

    let mut state = inline_state_with(vec![inline_bundled_plugin(AGENT, true, true)]);
    let _ = compute_global(&mut state, "修复插件", DynamicQueryMode::Immediate);
    let request_id = state.inline_query.slots[0]
        .request_id
        .expect("cold-start inline request id");

    // A cold-start timeout gates the scope until a scan completes.
    assert!(accept_and_cache_inline_plugin_query(
        &mut state,
        InlinePluginQueryAcceptContext {
            request_id,
            event_plugin_id: AGENT_ID,
            event_raw_scope_id: "agent-sessions",
            event_query: "修复插件",
            event_items: Vec::new(),
            event_error: Some(pipit_plugin_supervisor::PLUGIN_TIMEOUT_MESSAGE.to_owned()),
        },
        std::time::Instant::now(),
    ));
    assert!(state.inline_query.is_warming_up(SCOPE_KEY));

    // While waiting for its first completed scan the scope stays out of inline.
    let results = compute_global(&mut state, "会话列表", DynamicQueryMode::Immediate);
    assert!(
        state.inline_query.slots.is_empty(),
        "warming-up scope must not receive inline slots"
    );
    assert!(results.iter().all(|r| r.item.group != INLINE_PLUGIN_GROUP));

    // One successful scoped query (scan done / cache hit) clears the gate.
    mark_inline_scope_warmed(&mut state, AGENT_ID, "agent-sessions");
    assert!(!state.inline_query.is_warming_up(SCOPE_KEY));
    let _ = compute_global(&mut state, "会话列表", DynamicQueryMode::Immediate);
    assert_eq!(state.inline_query.slots.len(), 1);
    assert_eq!(
        state.inline_query.slots[0].request.raw_scope_id,
        "agent-sessions"
    );

    // Non-timeout errors keep the existing behavior: no warm-up gate.
    let mut other = inline_state_with(vec![inline_bundled_plugin(AGENT, true, true)]);
    let _ = compute_global(&mut other, "修复插件", DynamicQueryMode::Immediate);
    let request_id = other.inline_query.slots[0]
        .request_id
        .expect("inline request id");
    assert!(accept_and_cache_inline_plugin_query(
        &mut other,
        InlinePluginQueryAcceptContext {
            request_id,
            event_plugin_id: AGENT_ID,
            event_raw_scope_id: "agent-sessions",
            event_query: "修复插件",
            event_items: Vec::new(),
            event_error: Some("plugin call failed".to_owned()),
        },
        std::time::Instant::now(),
    ));
    assert!(!other.inline_query.is_warming_up(SCOPE_KEY));
    let _ = compute_global(&mut other, "会话列表", DynamicQueryMode::Immediate);
    assert_eq!(other.inline_query.slots.len(), 1);
}

#[test]
fn upgrade_from_stale_v3_bundled_bytes_restores_trust_and_inline_routing() {
    const DEV: &str =
        include_str!("../../../../../plugins/first-party/developer-tools/manifest.pipit");
    let id = "com.pipit.developer-tools";
    let target = pipit_protocol::native::NativeTarget::current().expect("supported test host");
    let entry = target.archive_entry_name();
    let package_bytes = |manifest: &str, marker: u8| {
        let exe = host_executable_bytes(marker);
        crate::plugin_packages::create_stored_zip(&[
            ("manifest.pipit", manifest.as_bytes()),
            (entry.as_str(), exe.as_slice()),
        ])
    };
    // Old V3 package still stamped 0.1.0 (the state an upgrading user has
    // before the first-party manifests were bumped and made V5 with inline).
    let old_manifest = DEV
        .replacen("PIPIT-PLUGIN-V5", "PIPIT-PLUGIN-V3", 1)
        .replace("version = 0.3.0", "version = 0.1.0")
        .replace("inline = true\r\n", "")
        .replace("inline = true\n", "");
    assert!(!old_manifest.contains("inline ="));
    let _old_package =
        crate::plugin_packages::parse_package(&old_manifest).expect("old V3 manifest parses");
    let root = std::env::temp_dir().join(format!(
        "pipit-inline-upgrade-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&root);
    let bundled = root.join("bundled");
    let installed = root.join("installed");
    let workers = root.join("workers");
    std::fs::create_dir_all(&bundled).unwrap();
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(
        bundled.join(format!("{id}.pipitpkg")),
        package_bytes(DEV, 2),
    )
    .unwrap();
    std::fs::write(
        installed.join(format!("{id}.pipitpkg")),
        package_bytes(&old_manifest, 1),
    )
    .unwrap();
    let stale = std::fs::read(installed.join(format!("{id}.pipitpkg"))).unwrap();
    let before = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].package.version, "0.1.0");
    assert!(!before[0].bundled);
    assert!(!is_trusted_inline_plugin(&before[0]));

    let report =
        crate::bundled_plugins::sync_bundled_plugins_in(Some(&bundled), &installed, &workers);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.upgraded, [id]);
    assert_ne!(
        std::fs::read(installed.join(format!("{id}.pipitpkg"))).unwrap(),
        stale
    );
    let after = crate::bundled_plugins::load_installed_with_bundled_dir(
        Some(&bundled),
        &installed,
        &workers,
    );
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].package.version, "0.3.0");
    assert!(after[0].enabled);
    assert!(after[0].bundled);
    assert!(is_trusted_inline_plugin(&after[0]));

    let mut state = inline_state_with(after);
    compute_global(&mut state, "1+2", DynamicQueryMode::Immediate);
    assert_eq!(
        state.inline_query.slots.len(),
        6,
        "upgraded bundled package must receive inline routing"
    );
    assert!(
        state
            .inline_query
            .slots
            .iter()
            .any(|slot| slot.request.raw_scope_id == "calculate" && slot.request_id.is_some()),
        "upgraded bundled package inline scopes must be submitted"
    );

    let _ = std::fs::remove_dir_all(&root);
}
