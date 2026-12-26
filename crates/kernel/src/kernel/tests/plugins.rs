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
